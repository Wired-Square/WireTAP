// crates/wiretap-app/src/io_test.rs
//
// Test Pattern — drives round-trip I/O tests through existing sessions.
//
// The wire contract is `wslib_wiretap_protocol::testpattern`, documented at that
// crate's `docs/test-pattern.md`. Both ends of it live there, so this app and
// the capture server cannot disagree about what a run means. What stays here is
// everything the crate deliberately cannot see: tokio, `FrameMessage`, session
// transmit, and the serde shapes `src/api/testPattern.ts` reads.
//
// State is stored in IO_TEST_STATES and fetched by the frontend via
// get_io_test_state after receiving a TestPatternState WebSocket message.

use once_cell::sync::Lazy;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex as StdMutex;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

use wslib_wiretap_protocol::testpattern as tp;
use wslib_wiretap_protocol::testpattern::{Command, Message, Reply, Responder, SequenceTracker};

use crate::io::{self, now_us, CanTransmitFrame, FrameMessage, TransmitPayload};

/// How long a `Hello` waits for an answer, and how many times it asks. A
/// responder that is there answers in one bus round trip; the retries are for
/// the frame that collided with real traffic.
const HELLO_TIMEOUT: Duration = Duration::from_millis(400);
const HELLO_ATTEMPTS: u32 = 3;

/// A status report is four frames; this is the wait for all of them.
const STATUS_TIMEOUT: Duration = Duration::from_millis(500);

/// One sweep code's echo. The sweep is lock-step, so this is the entire cost of
/// a peer that has stopped answering.
const SWEEP_TIMEOUT: Duration = Duration::from_millis(500);

/// How often a running test pushes its counters at the UI.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(250);

/// A transmit failing this many times in a row is a broken session, not a busy
/// bus, and there is nothing to learn by carrying on.
const MAX_CONSECUTIVE_FAILURES: u32 = 10;

/// A send queue drains at bus speed, in milliseconds; one still full after this
/// is not draining, and its refusals count as failures.
const QUEUE_FULL_PATIENCE: Duration = Duration::from_secs(1);

/// Windows' default timer tick: a sleep there lasts at least this long.
const COARSE_TIMER_TICK: Duration = Duration::from_micros(15_625);

/// Half the transmit channel and the CAN writer's queue (32 each), so a burst
/// cannot fill either: a paced run counts a full queue as a failure.
const MAX_BURST: u64 = 16;

/// The longest a running test goes without checking for a reply, a stop or a
/// progress tick.
const RECEIVE_POLL: Duration = Duration::from_millis(50);

/// The device channel's "buffer full" and the CAN writer's "send queue full".
fn is_queue_full(error: &str) -> bool {
    error.contains("buffer full") || error.contains("send queue full")
}

/// A failing link can produce an error per transmitted frame, and every
/// progress tick clones the list, serialises it and broadcasts it. The panel
/// shows ten; keeping more than this buys nothing and costs the whole run.
const MAX_KEPT_ERRORS: usize = 16;

/// Likewise for sequence gaps: a run losing frames at a few thousand a second
/// accumulates them faster than anyone can read them.
const MAX_KEPT_GAPS: usize = 100;

// ============================================================================
// Types
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TestMode {
    Echo,
    Sweep,
    Throughput,
    Latency,
    Reliability,
    Loopback,
    Auto,
}

impl std::fmt::Display for TestMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            TestMode::Echo => "echo",
            TestMode::Sweep => "sweep",
            TestMode::Throughput => "throughput",
            TestMode::Latency => "latency",
            TestMode::Reliability => "reliability",
            TestMode::Loopback => "loopback",
            TestMode::Auto => "auto",
        })
    }
}

impl TestMode {
    /// The mode byte a `Start` carries; a responder only logs it. Loopback
    /// never sends a `Start` and Auto starts each phase in its own mode.
    fn code(self) -> u8 {
        match self {
            TestMode::Echo => tp::mode::ECHO,
            TestMode::Sweep => tp::mode::SWEEP,
            TestMode::Throughput => tp::mode::THROUGHPUT,
            TestMode::Latency => tp::mode::LATENCY,
            TestMode::Reliability => tp::mode::RELIABILITY,
            TestMode::Loopback | TestMode::Auto => 0x00,
        }
    }

    /// Does this mode talk to a peer at all? Loopback is answered by the
    /// interface itself, so there is nobody to greet, bind or stop.
    fn has_peer(self) -> bool {
        !matches!(self, TestMode::Loopback)
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TestRole {
    Initiator,
    Responder,
}

impl std::fmt::Display for TestRole {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            TestRole::Initiator => "initiator",
            TestRole::Responder => "responder",
        })
    }
}

/// What the run is doing, as the panel reads it.
///
/// `Listening` is a responder that has not been bound to a run yet; everything
/// after `Running` is terminal. Typed rather than a bare string because
/// `run_auto` decides a phase passed by reading it back.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TestStatus {
    Running,
    Listening,
    Completed,
    Stopped,
    Failed,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct TestConfig {
    pub mode: TestMode,
    pub role: TestRole,
    pub duration_sec: f64,
    pub rate_hz: f64,
    pub bus: u8,
    pub use_fd: bool,
    pub use_extended: bool,
}

impl TestConfig {
    fn send_rate_hz(&self) -> f64 {
        if self.rate_hz > 0.0 { self.rate_hz } else { 100.0 }
    }

    /// One CAN frame, ready to hand to the session.
    fn can(&self, frame_id: u32, data: Vec<u8>, is_extended: bool, is_fd: bool) -> TransmitPayload {
        TransmitPayload::CanFrame(CanTransmitFrame {
            frame_id,
            data,
            bus: self.bus,
            is_extended,
            is_fd,
            is_brs: is_fd,
            is_rtr: false,
        })
    }

    /// A framed message, on the id width this run asked for. `use_extended`
    /// used to set the flag and leave the id at `0x7Fx`, so an "extended" run
    /// was a standard-id run with a bit set.
    fn message(&self, msg: Message, run: u8) -> TransmitPayload {
        let arb_id = msg.arb_id();
        self.can(
            if self.use_extended {
                tp::extended_id(arb_id).expect("a framed message has a framed id")
            } else {
                arb_id
            },
            tp::encode(msg, tp::Flags::new(self.bus, run)).to_vec(),
            self.use_extended,
            self.use_fd,
        )
    }

    /// A sweep request. Always a standard id: the sweep ids have no extended
    /// form, because the length code in the low nibble is the whole of their
    /// meaning.
    fn sweep_request(&self, code: u8) -> TransmitPayload {
        self.can(
            tp::SWEEP_REQUEST_BASE + u32::from(code),
            tp::sweep_payload(code, self.use_fd),
            false,
            self.use_fd,
        )
    }

    /// A frame the crate's responder asked for, at the width and type it chose:
    /// a run using 29-bit ids that got 11-bit replies would read as a dead link.
    fn reply(&self, reply: Reply) -> TransmitPayload {
        self.can(reply.arb_id, reply.data, reply.extended, reply.fd)
    }
}

/// Round-trip times over a run. Mirrors the crate's [`tp::LatencyStats`] so the
/// frontend has a serde shape to read; the maths is the crate's.
#[derive(Clone, Debug, Serialize, Default)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct LatencyStats {
    pub min_us: u64,
    pub max_us: u64,
    pub mean_us: u64,
    pub p50_us: u64,
    pub p95_us: u64,
    pub p99_us: u64,
    pub count: u64,
}

impl From<tp::LatencyStats> for LatencyStats {
    fn from(s: tp::LatencyStats) -> Self {
        Self {
            min_us: s.min_us,
            max_us: s.max_us,
            mean_us: s.mean_us,
            p50_us: s.p50_us,
            p95_us: s.p95_us,
            p99_us: s.p99_us,
            count: s.count,
        }
    }
}

/// What `Hello` found: proof that something is out there, and what it says it
/// can do.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PeerInfo {
    pub fd: bool,
    pub extended: bool,
    pub bus: u8,
}

/// One length code's result.
///
/// The echo is compared against the payload the *code* names, not against what
/// was sent, so an endpoint that answered a different length has failed even if
/// every byte it did send was right — which is precisely how a length-versus-
/// code confusion presents.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SweepRow {
    pub code: u8,
    pub expected_len: u32,
    /// `None` when nothing came back at all.
    pub received_len: Option<u32>,
    pub passed: bool,
}

/// Result of a single phase in an Auto test.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct AutoPhaseResult {
    pub phase: String,
    pub passed: bool,
    pub tx_count: u64,
    pub rx_count: u64,
    pub drops: u64,
    pub frames_per_sec: f64,
    pub elapsed_sec: f64,
    pub latency_us: Option<LatencyStats>,
    pub remote: Option<RemoteStats>,
    pub sweep: Option<Vec<SweepRow>>,
    pub errors: Vec<String>,
}

/// Remote endpoint stats received via status report frames.
#[derive(Clone, Debug, Serialize, Default)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct RemoteStats {
    pub rx_count: u32,
    pub tx_count: u32,
    pub drops: u32,
    pub fps: u32,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct IOTestState {
    pub test_id: String,
    pub status: TestStatus,
    pub mode: TestMode,
    pub role: TestRole,
    pub tx_count: u64,
    pub rx_count: u64,
    pub drops: u64,
    pub duplicates: u64,
    pub out_of_order: u64,
    /// The first [`MAX_KEPT_GAPS`] gaps, not necessarily all of them — `drops`
    /// is the authoritative count.
    pub sequence_gaps: Vec<(u16, u16)>,
    pub latency_us: Option<LatencyStats>,
    pub elapsed_sec: f64,
    pub frames_per_sec: f64,
    pub errors: Vec<String>,
    pub remote: Option<RemoteStats>,
    /// What the `Hello` handshake found, once it has answered.
    pub peer: Option<PeerInfo>,
    /// Per-length-code results, for a Sweep run.
    pub sweep: Option<Vec<SweepRow>>,
    /// The frames this run will send, for the TX gauge's scale; `None` when
    /// unpaced (throughput) or not an initiator's run.
    pub expected_tx: Option<u64>,
    /// Phase results for Auto mode.
    pub auto_results: Option<Vec<AutoPhaseResult>>,
    /// Current phase label for Auto mode (e.g. "Echo (1/5)").
    pub auto_phase: Option<String>,
}

// ============================================================================
// State management (signal-then-fetch, same pattern as replay.rs)
// ============================================================================

struct TestTask {
    cancel_flag: std::sync::Arc<AtomicBool>,
    #[allow(dead_code)]
    handle: tauri::async_runtime::JoinHandle<()>,
}

static IO_TEST_TASKS: Lazy<tokio::sync::Mutex<HashMap<String, TestTask>>> =
    Lazy::new(|| tokio::sync::Mutex::new(HashMap::new()));

static IO_TEST_STATES: Lazy<StdMutex<HashMap<String, IOTestState>>> =
    Lazy::new(|| StdMutex::new(HashMap::new()));

/// One tap: an id to remove it by, and where its frames go.
type Tap = (u64, mpsc::UnboundedSender<FrameMessage>);

/// Frame tap senders: session_id -> the taps that want Test Pattern frames.
static FRAME_TAPS: Lazy<StdMutex<HashMap<String, Vec<Tap>>>> =
    Lazy::new(|| StdMutex::new(HashMap::new()));

static NEXT_TAP_ID: AtomicU64 = AtomicU64::new(1);

/// Run tags cycle 0-15, so two runs on one bus in quick succession cannot be
/// counted as each other's drops.
static NEXT_RUN_TAG: AtomicU64 = AtomicU64::new(1);

fn next_run_tag() -> u8 {
    (NEXT_RUN_TAG.fetch_add(1, Ordering::Relaxed) & 0x0F) as u8
}

fn store_test_state(test_id: &str, state: IOTestState) {
    if let Ok(mut states) = IO_TEST_STATES.lock() {
        states.insert(test_id.to_string(), state);
    }
}

/// A live tap on one session's Test Pattern frames.
///
/// Dropping it removes only this tap. Removing every tap for the session — what
/// the old cleanup did — meant an initiator and a responder sharing a session
/// killed each other's receive channel as soon as the first one finished.
struct FrameTap {
    session_id: String,
    id: u64,
    rx: mpsc::UnboundedReceiver<FrameMessage>,
    /// Wake only on Windows' timer ticks, so its timing is tested on any OS.
    #[cfg(test)]
    coarse: bool,
}

impl Drop for FrameTap {
    fn drop(&mut self) {
        if let Ok(mut taps) = FRAME_TAPS.lock() {
            if let Some(list) = taps.get_mut(&self.session_id) {
                list.retain(|(id, _)| *id != self.id);
                if list.is_empty() {
                    taps.remove(&self.session_id);
                }
            }
        }
    }
}

impl FrameTap {
    /// Wait for the next tapped frame, or `None` once `deadline` has passed.
    async fn recv_until(&mut self, deadline: Instant) -> Option<FrameMessage> {
        #[cfg(test)]
        let deadline = if self.coarse { tests::on_coarse_tick(deadline) } else { deadline };
        let remaining = deadline.checked_duration_since(Instant::now())?;
        tokio::time::timeout(remaining, self.rx.recv()).await.ok().flatten()
    }
}

fn register_frame_tap(session_id: &str) -> FrameTap {
    let (tx, rx) = mpsc::unbounded_channel();
    let id = NEXT_TAP_ID.fetch_add(1, Ordering::Relaxed);
    if let Ok(mut taps) = FRAME_TAPS.lock() {
        taps.entry(session_id.to_string()).or_default().push((id, tx));
    }
    FrameTap {
        session_id: session_id.to_string(),
        id,
        rx,
        #[cfg(test)]
        coarse: false,
    }
}

/// Called as frames reach a session's capture, to forward test frames.
pub fn tap_test_frames(session_id: &str, frames: &[FrameMessage]) {
    let taps = match FRAME_TAPS.lock() {
        Ok(t) => t,
        Err(_) => return,
    };
    if let Some(senders) = taps.get(session_id) {
        for frame in frames {
            if tp::is_test_pattern_frame(frame.frame_id, frame.is_extended) {
                for (_, sender) in senders {
                    let _ = sender.send(frame.clone());
                }
            }
        }
    }
}

// ============================================================================
// Publishing
// ============================================================================

/// One Auto phase's live context: how to label it, and the rows already done.
struct AutoPhase<'a> {
    label: String,
    done: &'a [AutoPhaseResult],
}

/// Where a run's state is published, and how it is labelled.
///
/// An Auto phase publishes under the suite's own id. Per-phase state used to be
/// stored under `{test_id}_phase_{i}` while the panel filters on `test_id`, so
/// nothing reached the UI until the whole suite had finished.
struct Publish<'a> {
    test_id: &'a str,
    mode: TestMode,
    role: TestRole,
    auto: Option<AutoPhase<'a>>,
}

impl<'a> Publish<'a> {
    fn new(test_id: &'a str, config: &TestConfig) -> Self {
        Self { test_id, mode: config.mode, role: config.role, auto: None }
    }

    fn phase(test_id: &'a str, label: String, done: &'a [AutoPhaseResult]) -> Self {
        Self {
            test_id,
            mode: TestMode::Auto,
            role: TestRole::Initiator,
            auto: Some(AutoPhase { label, done }),
        }
    }

    /// Serialise straight out of the state being stored, so a publish costs one
    /// copy rather than one to store and another to read back for the wire.
    fn emit(&self, state: IOTestState) {
        crate::ws::dispatch::send_io_test_state(&state);
        store_test_state(self.test_id, state);
    }

    /// Publish a run's last state. An Auto phase finishing is not the suite
    /// finishing, so a phase's terminal status is downgraded here — publishing
    /// it verbatim would tell the panel the whole run was over.
    fn emit_final(&self, state: &IOTestState) {
        let mut published = state.clone();
        if self.auto.is_some() {
            published.status = TestStatus::Running;
        }
        self.emit(published);
    }
}

/// What a run has accumulated so far.
///
/// The sequence tracker is passed in rather than held: a responder's lives
/// inside the crate's [`Responder`], which is what counts its frames.
struct RunStats {
    started: Instant,
    tx_count: u64,
    latency: tp::Latencies,
    /// Send time per outstanding latency probe, keyed by sequence number.
    pending: HashMap<u16, u64>,
    /// The first [`MAX_KEPT_ERRORS`] messages, and how many there were in all.
    errors: Vec<String>,
    error_count: u64,
    sweep: Vec<SweepRow>,
    peer: Option<PeerInfo>,
    remote: Option<RemoteStats>,
}

impl RunStats {
    fn new() -> Self {
        Self {
            started: Instant::now(),
            tx_count: 0,
            latency: tp::Latencies::new(),
            pending: HashMap::new(),
            errors: Vec::new(),
            error_count: 0,
            sweep: Vec::new(),
            peer: None,
            remote: None,
        }
    }

    fn error(&mut self, msg: String) {
        if self.errors.len() < MAX_KEPT_ERRORS {
            self.errors.push(msg);
        }
        self.error_count += 1;
    }

    /// The kept errors, with a tail naming how many were dropped.
    fn reported_errors(&self) -> Vec<String> {
        let mut out = self.errors.clone();
        let dropped = self.error_count - out.len() as u64;
        if dropped > 0 {
            out.push(format!("... and {} more", dropped));
        }
        out
    }

    /// Record the outcome of one transmit, returning whether it went out.
    async fn transmit(
        &mut self,
        session_id: &str,
        payload: &TransmitPayload,
        what: impl FnOnce() -> String,
    ) -> bool {
        match io::session_transmit(session_id, payload).await {
            Ok(result) if result.success => {
                self.tx_count += 1;
                true
            }
            Ok(result) => {
                self.error(format!("{}: {}", what(), result.error.unwrap_or_default()));
                false
            }
            Err(e) => {
                self.error(format!("{}: {}", what(), e));
                false
            }
        }
    }

    /// The counters as the UI sees them. `status` is the only thing a caller
    /// decides; everything else is what the run actually did.
    fn state(&self, publish: &Publish, status: TestStatus, seq: &SequenceTracker) -> IOTestState {
        let elapsed = self.started.elapsed().as_secs_f64();
        // Each end reports the rate it drives: the initiator's is what it put on
        // the wire, the responder's is what reached it.
        let driven = match publish.role {
            TestRole::Initiator => self.tx_count,
            TestRole::Responder => seq.rx_count,
        };
        IOTestState {
            test_id: publish.test_id.to_string(),
            status,
            mode: publish.mode,
            role: publish.role,
            tx_count: self.tx_count,
            rx_count: seq.rx_count,
            drops: seq.drops,
            duplicates: seq.duplicates,
            out_of_order: seq.out_of_order,
            sequence_gaps: seq.gaps.iter().take(MAX_KEPT_GAPS).copied().collect(),
            latency_us: self.latency.stats().map(Into::into),
            elapsed_sec: elapsed,
            frames_per_sec: if elapsed > 0.0 { driven as f64 / elapsed } else { 0.0 },
            errors: self.reported_errors(),
            remote: self.remote.clone(),
            peer: self.peer.clone(),
            sweep: (!self.sweep.is_empty()).then(|| self.sweep.clone()),
            expected_tx: None,
            auto_results: publish.auto.as_ref().map(|a| a.done.to_vec()),
            auto_phase: publish.auto.as_ref().map(|a| a.label.clone()),
        }
    }

    /// Did the run prove the link works?
    ///
    /// The status is derived from this, so a run that dropped every frame can no
    /// longer report `Completed` and be read as a pass.
    fn passed(&self, mode: TestMode, seq: &SequenceTracker) -> bool {
        if self.tx_count == 0 || self.error_count > 0 {
            return false;
        }
        match mode {
            // One-way by definition — nothing comes back to be counted.
            TestMode::Throughput => true,
            // An empty sweep swept nothing, which is a failure.
            TestMode::Sweep => !self.sweep.is_empty() && self.sweep.iter().all(|r| r.passed),
            _ => seq.drops == 0 && seq.duplicates == 0,
        }
    }
}

// ============================================================================
// Tauri commands
// ============================================================================

#[tauri::command(rename_all = "snake_case")]
pub async fn io_test_start(
    session_id: String,
    test_id: String,
    config: TestConfig,
) -> Result<String, String> {
    {
        let tasks = IO_TEST_TASKS.lock().await;
        if tasks.contains_key(&test_id) {
            return Err(format!("Test '{}' is already running", test_id));
        }
    }

    let cancel_flag = std::sync::Arc::new(AtomicBool::new(false));
    let cancel = cancel_flag.clone();
    let id = test_id.clone();
    let session = session_id.clone();

    let handle = tauri::async_runtime::spawn(async move {
        match (config.mode, config.role) {
            (TestMode::Auto, _) => run_auto(&session, &id, &config, &cancel).await,
            (_, TestRole::Initiator) => {
                Run::new(&session, &Publish::new(&id, &config), &config, &cancel)
                    .initiate()
                    .await;
            }
            (_, TestRole::Responder) => {
                run_responder(&session, &Publish::new(&id, &config), &config, &cancel).await;
            }
        }
        IO_TEST_TASKS.lock().await.remove(&id);
    });

    let mut tasks = IO_TEST_TASKS.lock().await;
    tasks.insert(test_id.clone(), TestTask { cancel_flag, handle });

    Ok(test_id)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn io_test_stop(test_id: String) -> Result<(), String> {
    let mut tasks = IO_TEST_TASKS.lock().await;
    if let Some(task) = tasks.remove(&test_id) {
        task.cancel_flag.store(true, Ordering::SeqCst);
        tlog!("[io_test] Cancelled test '{}'", test_id);
    }
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
pub fn get_io_test_state(test_id: String) -> Option<IOTestState> {
    IO_TEST_STATES.lock().ok().and_then(|s| s.get(&test_id).cloned())
}

// ============================================================================
// Initiator
// ============================================================================

/// One run in flight: where it transmits, what it has counted, and the tap it
/// listens on.
///
/// Bundling these is what lets the phase runners be methods — they were passing
/// the same six values through argument lists long enough to need a clippy
/// exemption.
struct Run<'a> {
    session_id: &'a str,
    config: &'a TestConfig,
    publish: &'a Publish<'a>,
    cancel: &'a AtomicBool,
    /// This run's tag, stamped on every framed message it sends. A receiver
    /// discards any other run's, so two initiators can share a bus.
    run: u8,
    tap: FrameTap,
    stats: RunStats,
    tracker: SequenceTracker,
}

impl<'a> Run<'a> {
    fn new(
        session_id: &'a str,
        publish: &'a Publish<'a>,
        config: &'a TestConfig,
        cancel: &'a AtomicBool,
    ) -> Self {
        Self {
            session_id,
            config,
            publish,
            cancel,
            run: next_run_tag(),
            tap: register_frame_tap(session_id),
            stats: RunStats::new(),
            tracker: SequenceTracker::new(),
        }
    }

    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    fn state(&self, status: TestStatus) -> IOTestState {
        IOTestState {
            expected_tx: expected_tx(self.config),
            ..self.stats.state(self.publish, status, &self.tracker)
        }
    }

    fn emit(&self, status: TestStatus) {
        self.publish.emit(self.state(status));
    }

    /// Send a control message. Control frames carry no sequence number, so they
    /// are not counted as test traffic and a failure is not the run's failure.
    async fn control(&self, c: Command) -> bool {
        io::session_transmit(self.session_id, &self.config.message(Message::Control(c), self.run))
            .await
            .is_ok()
    }

    /// Broadcast `Hello` and wait for whatever answers.
    ///
    /// It is the only message a responder answers while idle, so it is how a run
    /// finds out anything is there at all — and the reply doubles as the
    /// capability exchange.
    async fn say_hello(&mut self) -> Option<PeerInfo> {
        for _ in 0..HELLO_ATTEMPTS {
            if !self.control(Command::Hello).await {
                return None;
            }
            let deadline = Instant::now() + HELLO_TIMEOUT;
            while let Some(frame) = self.tap.recv_until(deadline).await {
                if let Some((Message::Control(Command::HelloReply { capabilities, bus }), _)) =
                    tp::decode(&frame.bytes)
                {
                    return Some(PeerInfo {
                        fd: capabilities & tp::capability::FD != 0,
                        extended: capabilities & tp::capability::EXTENDED != 0,
                        bus,
                    });
                }
            }
        }
        None
    }

    /// Ask the remote for its counters and collect the four status frames.
    async fn request_remote_status(&mut self) -> Option<RemoteStats> {
        if !self.control(Command::RequestStatus).await {
            return None;
        }
        let mut remote = RemoteStats::default();
        let mut seen = 0u8;
        let deadline = Instant::now() + STATUS_TIMEOUT;
        while seen != 0x0F {
            let Some(frame) = self.tap.recv_until(deadline).await else { break };
            if let Some((Message::Status { field, value }, _)) = tp::decode(&frame.bytes) {
                match field {
                    tp::status_field::RX_COUNT => (remote.rx_count, seen) = (value, seen | 1),
                    tp::status_field::TX_COUNT => (remote.tx_count, seen) = (value, seen | 2),
                    tp::status_field::DROPS => (remote.drops, seen) = (value, seen | 4),
                    tp::status_field::FPS => (remote.fps, seen) = (value, seen | 8),
                    _ => {}
                }
            }
        }
        (seen != 0).then_some(remote)
    }

    /// Fold one tapped frame into the run's counters.
    ///
    /// A frame belonging to another run, and a reply this mode did not ask for,
    /// are both ignored.
    fn receive(&mut self, frame: &FrameMessage) {
        let Some((msg, flags)) = tp::decode(&frame.bytes) else { return };
        if flags.run != self.run {
            return;
        }
        let seq = match (self.config.mode, msg) {
            (TestMode::Echo | TestMode::Reliability, Message::PingReply { seq }) => seq,
            // Loopback hands the request back unchanged, so the reply *is* the
            // request — there is no responder in the exchange at all.
            (TestMode::Loopback, Message::PingRequest { seq }) => seq,
            (TestMode::Latency, Message::LatencyReply { seq, .. }) => seq,
            (TestMode::Throughput, Message::Throughput { seq, .. }) => seq,
            _ => return,
        };
        self.tracker.track(seq);
        // Only latency mode records send times, so this costs nothing elsewhere.
        if let Some(sent_us) = self.stats.pending.remove(&seq) {
            self.stats.latency.record(now_us().wrapping_sub(sent_us));
        }
    }

    /// Run the whole exchange and publish its result, which it also returns.
    async fn initiate(mut self) -> IOTestState {
        self.emit(TestStatus::Running);

        // ── Handshake: find the peer, then bind it to this run ──
        if self.config.mode.has_peer() {
            self.stats.peer = self.say_hello().await;
            match &self.stats.peer {
                Some(p) => tlog!(
                    "[io_test] '{}' peer answered: bus {} fd={} extended={}",
                    self.publish.test_id, p.bus, p.fd, p.extended
                ),
                None => tlog!("[io_test] '{}' no peer answered Hello", self.publish.test_id),
            }
            // Surface the peer before any traffic starts.
            self.emit(TestStatus::Running);

            let mode = self.config.mode;
            self.control(Command::Start { mode: mode.code(), run: self.run }).await;
            self.stats.started = Instant::now();
        }

        let tx_aborted = if matches!(self.config.mode, TestMode::Sweep) {
            self.sweep().await;
            false
        } else {
            self.stream().await
        };

        // Latency probes still outstanding never came back.
        self.tracker.drops += self.stats.pending.len() as u64;

        // Any TX/RX mismatch is a drop for modes that expect a reply per frame.
        // Throughput is one-way, so nothing is expected back.
        if !matches!(self.config.mode, TestMode::Throughput)
            && self.stats.tx_count > self.tracker.rx_count
        {
            self.tracker.drops = self.tracker.drops.max(self.stats.tx_count - self.tracker.rx_count);
        }

        if self.config.mode.has_peer() {
            self.stats.remote = self.request_remote_status().await;
            if let Some(r) = &self.stats.remote {
                tlog!(
                    "[io_test] '{}' remote stats: RX={} TX={} drops={} fps={}",
                    self.publish.test_id, r.rx_count, r.tx_count, r.drops, r.fps
                );
            }
            self.control(Command::Stop).await;
        }

        // The pass predicate decides the status: a run that dropped every frame
        // used to report "completed" and be read as a pass.
        let status = if self.cancelled() {
            TestStatus::Stopped
        } else if !tx_aborted && self.stats.passed(self.config.mode, &self.tracker) {
            TestStatus::Completed
        } else {
            TestStatus::Failed
        };
        let state = self.state(status);

        tlog!(
            "[io_test] '{}' {} {:?}: TX={} RX={} drops={} errors={} elapsed={:.1}s",
            self.publish.test_id, self.config.mode, state.status, state.tx_count,
            state.rx_count, state.drops, self.stats.error_count, state.elapsed_sec
        );

        self.publish.emit_final(&state);
        state
    }

    /// One frame per length code, lock-step: request, echo, next code.
    ///
    /// The part that validates CAN FD, and the only part that can. Every other
    /// message is exactly eight bytes, and 8 is where a payload length and a
    /// data length code are the same number.
    async fn sweep(&mut self) {
        // Under loopback the interface hands the request straight back on the id
        // it was sent on; a peer answers on the echo id.
        let want_echo = self.config.mode.has_peer();
        let fd = self.config.use_fd;

        for code in tp::sweep_codes(fd) {
            if self.cancelled() {
                break;
            }
            let expected_len = wslib_can::dlc_to_len(code, fd) as u32;
            let mut row = SweepRow { code, expected_len, received_len: None, passed: false };

            let request = self.config.sweep_request(code);
            if self
                .stats
                .transmit(self.session_id, &request, || format!("sweep code {}", code))
                .await
            {
                let deadline = Instant::now() + SWEEP_TIMEOUT;
                while let Some(frame) = self.tap.recv_until(deadline).await {
                    if tp::sweep_code(frame.frame_id) != Some((code, want_echo)) {
                        continue;
                    }
                    // Sweep frames carry no sequence number, so the tracker never
                    // sees them; count the echo as the crate's responder does.
                    self.tracker.rx_count += 1;
                    row.received_len = Some(frame.bytes.len() as u32);
                    row.passed = tp::sweep_echo_matches(code, fd, &frame.bytes);
                    break;
                }
                if !row.passed {
                    self.stats.error(match row.received_len {
                        Some(got) => format!(
                            "sweep code {}: expected {} bytes, got {}",
                            code, expected_len, got
                        ),
                        None => format!("sweep code {}: no echo ({} bytes)", code, expected_len),
                    });
                }
            }

            self.stats.sweep.push(row);
            self.emit(TestStatus::Running);
        }
    }

    /// Send at a rate and receive replies, until the duration expires.
    ///
    /// Sending stops a little before the end so in-flight replies have somewhere
    /// to arrive; frames still outstanding at the end are drops, not a slow
    /// link. Returns whether it gave up on a session that stopped transmitting.
    async fn stream(&mut self) -> bool {
        let config = self.config;
        let duration = Duration::from_secs_f64(config.duration_sec);
        let drain_secs = drain_secs(config.duration_sec);
        let send_deadline = Duration::from_secs_f64(config.duration_sec - drain_secs);

        let start = Instant::now();
        let mut pacer = (!matches!(config.mode, TestMode::Throughput))
            .then(|| Pacer::new(start, config.send_rate_hz()));
        let mut seq: u16 = 0;
        let mut sending = true;
        let mut last_progress = start;
        let mut consecutive_failures: u32 = 0;
        let mut queue_full_since: Option<Instant> = None;

        'run: loop {
            // One clock read per iteration: the throughput loop spins as fast as
            // the transport allows, so four would be four times the syscalls.
            let now = Instant::now();
            if self.cancelled() || now - start >= duration {
                return false;
            }

            if sending && now - start >= send_deadline {
                sending = false;
                tlog!(
                    "[io_test] '{}' send phase complete (TX={}), draining for {:.1}s",
                    self.publish.test_id, self.stats.tx_count, drain_secs
                );
            }

            while let Ok(frame) = self.tap.rx.try_recv() {
                self.receive(&frame);
            }

            let due = match &mut pacer {
                _ if !sending => 0,
                Some(pacer) => pacer.take(now),
                None => 1,
            };
            for _ in 0..due {
                match self.send(seq).await {
                    Ok(()) => {
                        consecutive_failures = 0;
                        queue_full_since = None;
                    }
                    // Throughput outruns the adapter by design, so a full queue
                    // is back-pressure: retry the same seq until it drains. A
                    // timed back-off would wait out a whole tick on a coarse
                    // timer, so yield instead.
                    Err(e)
                        if pacer.is_none()
                            && is_queue_full(&e)
                            && now - *queue_full_since.get_or_insert(now) < QUEUE_FULL_PATIENCE =>
                    {
                        tokio::task::yield_now().await;
                        continue 'run;
                    }
                    Err(e) => {
                        consecutive_failures += 1;
                        self.stats.error(format!("seq {}: {}", seq, e));
                    }
                }

                if consecutive_failures >= MAX_CONSECUTIVE_FAILURES {
                    tlog!(
                        "[io_test] '{}' aborting: {} consecutive transmit failures",
                        self.publish.test_id, consecutive_failures
                    );
                    return true;
                }
                seq = seq.wrapping_add(1);
            }

            if sending && pacer.is_none() {
                tokio::task::yield_now().await;
            } else {
                let wake = match &pacer {
                    Some(pacer) if sending => pacer.next_due().min(now + RECEIVE_POLL),
                    _ => now + RECEIVE_POLL,
                };
                // Waiting on the tap rather than sleeping stamps a reply the
                // moment it arrives, which is what a latency reading needs.
                if let Some(frame) = self.tap.recv_until(wake).await {
                    self.receive(&frame);
                }
            }

            if now - last_progress >= PROGRESS_INTERVAL {
                self.emit(TestStatus::Running);
                last_progress = now;
            }
        }
    }

    /// Send the stream's next frame, counting it if it went out.
    async fn send(&mut self, seq: u16) -> Result<(), String> {
        let msg = match self.config.mode {
            TestMode::Throughput => Message::Throughput { seq, pattern: tp::pattern::NONE },
            TestMode::Latency => {
                // Read per frame, so a probe sent late in a burst is timed from
                // when it left, not from when it fell due.
                let ts = now_us();
                self.stats.pending.insert(seq, ts);
                Message::LatencyProbe { seq, ts_us: ts as u32 }
            }
            _ => Message::PingRequest { seq },
        };
        let payload = self.config.message(msg, self.run);
        match io::session_transmit(self.session_id, &payload).await {
            Ok(result) if result.success => {
                self.stats.tx_count += 1;
                Ok(())
            }
            Ok(result) => Err(result.error.unwrap_or_default()),
            Err(e) => Err(e),
        }
    }
}

/// A paced stream's schedule: frame `n` falls due `n` intervals after the
/// start, so a late wake catches up instead of losing the time it overslept.
struct Pacer {
    start: Instant,
    interval_ns: u64,
    /// Frames scheduled so far, sent or skipped.
    taken: u64,
    /// The most frames one wake may send: two coarse ticks' worth, enough to
    /// catch up from any wake a coarse timer delivers. A wake later than that
    /// is a stall, and what fell due during it is skipped rather than flooded.
    burst: u64,
}

impl Pacer {
    fn new(start: Instant, rate_hz: f64) -> Self {
        let ticks = (2 * COARSE_TIMER_TICK).as_secs_f64();
        Self {
            start,
            interval_ns: ((1e9 / rate_hz).round() as u64).max(1),
            taken: 0,
            burst: ((rate_hz * ticks).ceil() as u64).clamp(1, MAX_BURST),
        }
    }

    /// How many frames to send now.
    fn take(&mut self, now: Instant) -> u64 {
        let elapsed_ns = now.saturating_duration_since(self.start).as_nanos();
        let due = (elapsed_ns / u128::from(self.interval_ns)) as u64 + 1;
        let owed = due.saturating_sub(self.taken);
        self.taken = self.taken.max(due);
        owed.min(self.burst)
    }

    fn next_due(&self) -> Instant {
        self.start + Duration::from_nanos(self.interval_ns.saturating_mul(self.taken))
    }
}

// ============================================================================
// Auto test orchestrator
// ============================================================================

/// Sending stops this long before the end so in-flight responses can drain: a
/// second, or a third of a run shorter than three.
fn drain_secs(duration_sec: f64) -> f64 {
    if duration_sec >= 3.0 { 1.0 } else { duration_sec / 3.0 }
}

fn expected_tx(config: &TestConfig) -> Option<u64> {
    match config.mode {
        TestMode::Throughput | TestMode::Auto => None,
        TestMode::Sweep => Some(tp::sweep_codes(config.use_fd).count() as u64),
        _ => Some(
            (config.send_rate_hz() * (config.duration_sec - drain_secs(config.duration_sec))).ceil()
                as u64,
        ),
    }
}

fn suite_status(cancelled: bool, phases_passed: &[bool], total: usize) -> TestStatus {
    if cancelled {
        TestStatus::Stopped
    } else if phases_passed.len() == total && phases_passed.iter().all(|&p| p) {
        TestStatus::Completed
    } else {
        TestStatus::Failed
    }
}

async fn run_auto(session_id: &str, test_id: &str, config: &TestConfig, cancel: &AtomicBool) {
    let mut results: Vec<AutoPhaseResult> = Vec::new();

    // (label, mode, rate_hz, duration_sec)
    let phases: &[(&str, TestMode, f64, f64)] = &[
        ("Echo", TestMode::Echo, 100.0, 10.0),
        // The only phase that can prove CAN FD carried what it claimed to.
        ("Sweep", TestMode::Sweep, 0.0, 20.0),
        ("Latency", TestMode::Latency, 10.0, 10.0),
        ("Throughput", TestMode::Throughput, 0.0, 10.0),
        // Rate is replaced below by the echo phase's achieved rate.
        ("Reliability", TestMode::Reliability, 100.0, 60.0),
    ];

    let total = phases.len();
    let mut achieved_echo_fps: f64 = 100.0;
    let mut peer: Option<PeerInfo> = None;

    for (i, (label, mode, rate_hz, duration_sec)) in phases.iter().enumerate() {
        if cancel.load(Ordering::SeqCst) {
            break;
        }

        let sub_config = TestConfig {
            mode: *mode,
            role: TestRole::Initiator,
            duration_sec: *duration_sec,
            // Reliability runs at the rate echo actually achieved, backed off to
            // 80% so it is measuring loss rather than causing it.
            rate_hz: match mode {
                TestMode::Reliability => (achieved_echo_fps * 0.8).max(10.0),
                _ => *rate_hz,
            },
            bus: config.bus,
            use_fd: config.use_fd,
            use_extended: config.use_extended,
        };

        let phase_label = format!("{} ({}/{})", label, i + 1, total);
        tlog!(
            "[io_test] '{}' auto phase: {} (rate={:.0} Hz, dur={:.0}s)",
            test_id, phase_label, sub_config.rate_hz, sub_config.duration_sec
        );

        let publish = Publish::phase(test_id, phase_label, &results);
        let state = Run::new(session_id, &publish, &sub_config, cancel).initiate().await;
        let passed = state.status == TestStatus::Completed;

        if matches!(mode, TestMode::Echo) {
            achieved_echo_fps = state.frames_per_sec;
        }
        peer = state.peer.or(peer);

        results.push(AutoPhaseResult {
            phase: label.to_string(),
            passed,
            tx_count: state.tx_count,
            rx_count: state.rx_count,
            drops: state.drops,
            frames_per_sec: state.frames_per_sec,
            elapsed_sec: state.elapsed_sec,
            latency_us: state.latency_us,
            remote: state.remote,
            sweep: state.sweep,
            errors: state.errors,
        });

        // A failed echo is a connectivity problem; the rest would only restate it.
        if matches!(mode, TestMode::Echo) && !passed {
            tlog!("[io_test] '{}' auto: echo failed, skipping remaining phases", test_id);
            break;
        }
    }

    let total_elapsed: f64 = results.iter().map(|r| r.elapsed_sec).sum();
    let passed: Vec<bool> = results.iter().map(|r| r.passed).collect();
    let status = suite_status(cancel.load(Ordering::SeqCst), &passed, total);

    tlog!(
        "[io_test] '{}' auto {:?}: {} phases, elapsed={:.1}s",
        test_id, status, results.len(), total_elapsed
    );

    let summary = IOTestState {
        test_id: test_id.to_string(),
        status,
        mode: TestMode::Auto,
        role: TestRole::Initiator,
        tx_count: results.iter().map(|r| r.tx_count).sum(),
        rx_count: results.iter().map(|r| r.rx_count).sum(),
        drops: results.iter().map(|r| r.drops).sum(),
        duplicates: 0,
        out_of_order: 0,
        sequence_gaps: Vec::new(),
        latency_us: results.iter().find_map(|r| r.latency_us.clone()),
        elapsed_sec: total_elapsed,
        frames_per_sec: 0.0,
        errors: Vec::new(),
        remote: results.iter().rev().find_map(|r| r.remote.clone()),
        peer,
        sweep: results.iter().find_map(|r| r.sweep.clone()),
        expected_tx: None,
        auto_results: Some(results),
        auto_phase: None,
    };
    crate::ws::dispatch::send_io_test_state(&summary);
    store_test_state(test_id, summary);
}

// ============================================================================
// Responder task
// ============================================================================

/// Answer whatever an initiator asks, for as long as the panel leaves it up.
///
/// It starts idle, answers `Hello` so an initiator can find it, adopts a run on
/// `Start`, and goes back to listening on `Stop` — so one responder serves every
/// phase of an Auto suite instead of needing its own duration set to match.
async fn run_responder(
    session_id: &str,
    publish: &Publish<'_>,
    config: &TestConfig,
    cancel: &AtomicBool,
) {
    let mut tap = register_frame_tap(session_id);
    let mut stats = RunStats::new();

    let capabilities = if config.use_fd { tp::capability::FD } else { 0 }
        | if config.use_extended { tp::capability::EXTENDED } else { 0 };
    let mut responder = Responder::new(capabilities, config.bus);

    let status = |bound: bool| if bound { TestStatus::Running } else { TestStatus::Listening };
    publish.emit(stats.state(publish, status(false), &responder.sequence));

    // One long-lived timer for the progress tick, rather than a fresh timeout
    // registered and cancelled for every frame that arrives.
    let mut ticker = tokio::time::interval(PROGRESS_INTERVAL);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    while !cancel.load(Ordering::SeqCst) {
        tokio::select! {
            received = tap.rx.recv() => {
                let Some(frame) = received else { break }; // The session's tap closed.
                let was_bound = responder.run().is_some();
                let replies = responder.on_frame(
                    frame.frame_id,
                    frame.is_extended,
                    frame.is_fd,
                    &frame.bytes,
                    now_us(),
                );
                for reply in replies {
                    stats.transmit(session_id, &config.reply(reply), || "reply".into()).await;
                }

                // A run beginning or ending is worth showing straight away
                // rather than at the next tick.
                let bound = responder.run().is_some();
                if bound != was_bound {
                    if bound {
                        // Elapsed measures the run, not how long it waited.
                        stats = RunStats::new();
                    }
                    tlog!(
                        "[io_test] responder '{}' {}",
                        publish.test_id,
                        match responder.run() {
                            Some(run) => format!("bound to run {}", run),
                            None => "run ended, listening".to_string(),
                        }
                    );
                    publish.emit(stats.state(publish, status(bound), &responder.sequence));
                }
            }
            _ = ticker.tick() => {
                let bound = responder.run().is_some();
                publish.emit(stats.state(publish, status(bound), &responder.sequence));
            }
        }
    }

    tlog!(
        "[io_test] responder '{}' stopped: RX={} TX={} drops={}",
        publish.test_id, responder.sequence.rx_count, stats.tx_count, responder.sequence.drops
    );
    publish.emit(stats.state(publish, TestStatus::Stopped, &responder.sequence));
}

// ============================================================================
// Tests
// ============================================================================
//
// Every run goes through a real session in the registry. Loopback is a Virtual
// Device; the far end of every other bus is a `TestSource` answering with the
// crate's own `Responder`, so a run is measured against the reply side of the
// contract rather than against an echo of itself. Either way the answer comes
// back through the capture store's frame tap, as it does on a real bus.

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::io::test_source::TestSource;
    use crate::io::{IOBroker, IOSource, ProfileLoader, SourceConfig, TransmitResult};
    use std::sync::Arc;

    static TICK_EPOCH: Lazy<Instant> = Lazy::new(Instant::now);

    /// The first coarse timer tick at or after `deadline`.
    pub(super) fn on_coarse_tick(deadline: Instant) -> Instant {
        let tick = COARSE_TIMER_TICK.as_nanos();
        let since = deadline.saturating_duration_since(*TICK_EPOCH).as_nanos();
        *TICK_EPOCH + Duration::from_nanos((since.div_ceil(tick) * tick) as u64)
    }

    /// The far end of a test session's bus.
    enum Wire {
        /// The crate's reply side: a peer on the far end of the bus.
        Peer(Responder),
        /// A peer whose echo is capped at eight bytes — a codec that read a
        /// length code as a byte count, which is the fault the sweep exists to
        /// catch.
        Truncating(Responder),
        /// A bus that swallows everything: frames leave and nothing comes back.
        Deaf,
        /// A peer behind an adapter whose send queue refuses this many
        /// throughput frames before it drains.
        Backlogged(Responder, u32),
    }

    impl Wire {
        /// What comes back for one transmitted frame; `None` is a full send queue.
        fn answer(&mut self, tx: &CanTransmitFrame) -> Option<Vec<FrameMessage>> {
            let reply =
                |r: &mut Responder| r.on_frame(tx.frame_id, tx.is_extended, tx.is_fd, &tx.data, now_us());
            Some(match self {
                Wire::Backlogged(_, refusals)
                    if *refusals > 0 && tx.frame_id == tp::ID_THROUGHPUT_TX =>
                {
                    *refusals -= 1;
                    return None;
                }
                Wire::Peer(r) | Wire::Backlogged(r, _) => reply(r)
                    .into_iter()
                    .map(|r| received(r.arb_id, r.extended, r.fd, r.data))
                    .collect(),
                Wire::Truncating(r) => reply(r)
                    .into_iter()
                    .map(|mut r| {
                        r.data.truncate(8);
                        received(r.arb_id, r.extended, r.fd, r.data)
                    })
                    .collect(),
                Wire::Deaf => Vec::new(),
            })
        }
    }

    fn received(arb_id: u32, extended: bool, fd: bool, data: Vec<u8>) -> FrameMessage {
        FrameMessage {
            protocol: "can".into(),
            timestamp_us: now_us(),
            frame_id: arb_id,
            bus: 0,
            dlc: data.len() as u16,
            bytes: data,
            is_extended: extended,
            is_fd: fd,
            source_address: None,
            incomplete: None,
            direction: Some("rx".into()),
            ..Default::default()
        }
    }

    async fn open_session(session_id: &str, source: Box<dyn IOSource>) {
        crate::capture_db::use_in_memory_database();
        io::create_session(session_id.into(), source, None, None, None, vec![]).await;
        io::start_session(session_id).await.unwrap();
    }

    async fn open_wire(session_id: &str, wire: Wire) {
        let wire = StdMutex::new(wire);
        let echoes = crate::capture_store::SessionAppender::spawn(session_id.into(), |_, _| {});
        let far_end = TestSource::new(session_id).transmitting(move |_, payload| {
            let TransmitPayload::CanFrame(tx) = payload else {
                return TransmitResult::error("Not a CAN frame".into());
            };
            match wire.lock().unwrap().answer(tx) {
                Some(back) => {
                    echoes.append(back);
                    TransmitResult::success()
                }
                None => TransmitResult::error("Transmit refused: send queue full".into()),
            }
        });
        open_session(session_id, Box::new(far_end)).await;
        crate::capture_store::create_session_capture(
            session_id,
            crate::capture_store::CaptureKind::Frames,
            session_id.into(),
        );
    }

    /// A running session on a Virtual Device, which answers every frame it is
    /// sent with the same frame.
    pub(crate) async fn open_virtual_loopback(session_id: &str) {
        let profile = crate::settings::IOProfile {
            id: format!("{session_id}-device"),
            name: "Virtual loopback".into(),
            kind: "virtual".into(),
            connection: [
                ("traffic_type".to_string(), "can".into()),
                ("loopback".to_string(), true.into()),
                ("signal_generator".to_string(), false.into()),
            ]
            .into(),
            preferred_catalog: None,
            ephemeral: true,
        };
        let config = SourceConfig {
            profile_id: profile.id.clone(),
            profile_kind: profile.kind.clone(),
            display_name: profile.name.clone(),
            bus_mappings: crate::sessions::profile_bus_mappings(&profile),
            ..Default::default()
        };
        let profiles: ProfileLoader = Arc::new(move || Ok(vec![profile.clone()]));
        let broker = IOBroker::single_source(profiles, session_id.into(), config).unwrap();
        open_session(session_id, Box::new(broker)).await;
    }

    fn config(mode: TestMode, use_fd: bool) -> TestConfig {
        TestConfig {
            mode,
            role: TestRole::Initiator,
            duration_sec: 2.0,
            rate_hz: 200.0,
            bus: 0,
            use_fd,
            use_extended: false,
        }
    }

    async fn run_on(session_id: &str, config: &TestConfig, coarse: bool) -> IOTestState {
        let state = initiate_on(session_id, config, coarse).await;
        io::destroy_session(session_id, false).await.unwrap();
        state
    }

    async fn initiate_on(session_id: &str, config: &TestConfig, coarse: bool) -> IOTestState {
        let cancel = AtomicBool::new(false);
        let publish = Publish::new("test", config);
        let mut run = Run::new(session_id, &publish, config, &cancel);
        run.tap.coarse = coarse;
        run.initiate().await
    }

    async fn run(session_id: &str, wire: Wire, config: &TestConfig) -> IOTestState {
        open_wire(session_id, wire).await;
        run_on(session_id, config, false).await
    }

    /// The test the protocol exists for: every length code round-trips at
    /// exactly the length its code names. A codec that confused a byte count
    /// for a length code fails here, at a nameable byte count, with no bus.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_full_fd_sweep_round_trips_with_no_drops() {
        let peer = Wire::Peer(Responder::new(tp::capability::FD, 0));
        let state = run("test_sweep_fd", peer, &config(TestMode::Sweep, true)).await;

        let rows = state.sweep.expect("sweep rows");
        assert_eq!(rows.len(), 16, "every FD length code is swept");
        for row in &rows {
            assert_eq!(
                row.received_len,
                Some(row.expected_len),
                "code {} echoed {:?} bytes, wanted {}",
                row.code, row.received_len, row.expected_len
            );
            assert!(row.passed, "code {} did not match", row.code);
        }
        // 64 bytes: the length no classic frame can carry, and so the one a
        // silent downgrade to classic CAN cannot fake.
        assert_eq!(rows[15].expected_len, 64);
        assert_eq!(rows[0].expected_len, 0, "length zero is reachable");
        assert_eq!((state.drops, state.duplicates), (0, 0));
        assert_eq!(state.status, TestStatus::Completed, "errors: {:?}", state.errors);
        assert!(state.peer.is_some(), "Hello found the peer");
    }

    /// A classic sweep stops at code 8: codes above it are legal on the wire
    /// and still mean 8 bytes, so sweeping them tests the same length nine
    /// times.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_classic_sweep_covers_zero_through_eight() {
        let peer = Wire::Peer(Responder::new(0, 0));
        let state = run("test_sweep_classic", peer, &config(TestMode::Sweep, false)).await;

        let rows = state.sweep.expect("sweep rows");
        assert_eq!(rows.len(), 9);
        assert!(rows.iter().all(|r| r.passed), "{:?}", state.errors);
        assert_eq!(state.status, TestStatus::Completed);
    }

    /// The whole reason the sweep exists. Every framed message is eight bytes,
    /// so a peer that caps its payloads at eight answers all of them perfectly
    /// — and every length code above 8 wrong. The failure has to name the byte
    /// count that broke.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_peer_that_truncates_past_eight_bytes_is_caught() {
        let peer = Wire::Truncating(Responder::new(tp::capability::FD, 0));
        let state = run("test_sweep_truncated", peer, &config(TestMode::Sweep, true)).await;

        let rows = state.sweep.expect("sweep rows");
        assert!(rows[..=8].iter().all(|r| r.passed), "8 bytes and under survive");
        for row in &rows[9..] {
            assert!(!row.passed, "code {} should have failed", row.code);
            assert_eq!(row.received_len, Some(8), "capped at eight");
        }
        assert_eq!(state.status, TestStatus::Failed);
        assert!(
            state.errors.iter().any(|e| e.contains("expected 64 bytes, got 8")),
            "the failure names the byte count: {:?}",
            state.errors
        );
    }

    /// Loopback echoes the ping request unchanged, so the reply *is* the
    /// request — no responder is in the exchange at all.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_loopback_echo_run_reports_no_drops() {
        open_virtual_loopback("test_echo_loop").await;
        let state = run_on("test_echo_loop", &config(TestMode::Loopback, false), false).await;

        assert!(state.tx_count > 0, "nothing was transmitted");
        assert_eq!(state.rx_count, state.tx_count, "every frame came back");
        assert_eq!((state.drops, state.duplicates), (0, 0));
        assert_eq!(state.status, TestStatus::Completed, "errors: {:?}", state.errors);
    }

    #[test]
    fn a_loopback_run_loses_nothing_while_another_writer_holds_the_database() {
        const SESSION: &str = "test_echo_busy_database";
        let store = crate::capture_db::wait(crate::capture_db::scratch_store());
        let _own_store = crate::capture_db::use_own_store(store.clone());
        let lent = store.clone();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .on_thread_start(move || crate::capture_db::LENT.set(Some(lent.clone())))
            .build()
            .unwrap();
        let state = runtime.block_on(async {
            open_virtual_loopback(SESSION).await;
            let lock = crate::capture_store::tests::hold_write_lock(&store).await;
            let state = initiate_on(SESSION, &config(TestMode::Loopback, false), false).await;
            drop(lock);
            io::destroy_session(SESSION, false).await.unwrap();
            state
        });

        assert!(state.tx_count > 0, "nothing was transmitted");
        assert_eq!((state.rx_count, state.drops), (state.tx_count, 0), "(frames back, drops)");
    }

    /// A run that lost every frame has proved nothing, and must not report
    /// "completed" — the status it used to report, whatever the drop count.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_run_that_lost_everything_reports_failed() {
        let mut config = config(TestMode::Echo, false);
        config.duration_sec = 1.0;
        let state = run("test_echo_deaf", Wire::Deaf, &config).await;

        assert!(state.tx_count > 0, "frames did leave");
        assert_eq!(state.rx_count, 0, "and none came back");
        assert_eq!(state.drops, state.tx_count);
        assert!(state.peer.is_none(), "nothing answered Hello");
        assert_eq!(state.status, TestStatus::Failed);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn throughput_waits_out_a_full_send_queue() {
        let mut config = config(TestMode::Throughput, false);
        config.duration_sec = 1.0;
        let peer = Wire::Backlogged(Responder::new(0, 0), 200);
        let state = run("test_throughput_backlogged", peer, &config).await;

        assert!(state.tx_count > 0, "frames went out once the queue drained");
        assert_eq!(state.status, TestStatus::Completed, "errors: {:?}", state.errors);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn throughput_gives_up_on_a_send_queue_that_never_drains() {
        let mut config = config(TestMode::Throughput, false);
        config.duration_sec = 5.0;
        let peer = Wire::Backlogged(Responder::new(0, 0), u32::MAX);
        let started = Instant::now();
        let state = run("test_throughput_stuck", peer, &config).await;

        assert_eq!(state.tx_count, 0);
        assert_eq!(state.status, TestStatus::Failed);
        assert!(state.errors.iter().any(|e| e.contains("send queue full")), "{:?}", state.errors);
        assert!(started.elapsed() < Duration::from_secs(3), "gave up before the send phase ended");
    }

    #[test]
    fn a_start_names_each_mode_by_the_crates_byte() {
        for (test_mode, byte) in [
            (TestMode::Echo, tp::mode::ECHO),
            (TestMode::Sweep, tp::mode::SWEEP),
            (TestMode::Throughput, tp::mode::THROUGHPUT),
            (TestMode::Latency, tp::mode::LATENCY),
            (TestMode::Reliability, tp::mode::RELIABILITY),
        ] {
            assert_eq!(test_mode.code(), byte, "{test_mode}");
        }
    }

    /// `testPatternGauge.json`'s `expected_tx` and `testPatternSuite.json`'s `rust` column.
    #[test]
    fn expected_tx_and_suite_status_match_the_rule_tables() {
        for row in crate::small_twin_tables::rows("testPatternGauge.json") {
            let config = TestConfig {
                mode: serde_json::from_value(row["mode"].clone()).unwrap(),
                rate_hz: row["rate_hz"].as_f64().unwrap(),
                duration_sec: row["duration_sec"].as_f64().unwrap(),
                use_fd: row["use_fd"].as_bool().unwrap(),
                ..config(TestMode::Echo, false)
            };
            assert_eq!(expected_tx(&config), row["expected_tx"].as_u64(), "{row}");
        }
        for row in crate::small_twin_tables::rows("testPatternSuite.json") {
            let passed: Vec<bool> =
                row["phases_passed"].as_array().unwrap().iter().map(|p| p.as_bool().unwrap()).collect();
            let status = suite_status(row["cancelled"].as_bool().unwrap(), &passed, 5);
            assert_eq!(serde_json::to_value(status).unwrap(), row["rust"], "{row}");
        }
    }

    /// The TX gauge's scale is the run's own `expected_tx`, so an answered run
    /// fills it, even waking only on Windows' timer ticks.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_echo_run_reaches_its_expected_tx() {
        let mut config = config(TestMode::Echo, false);
        config.duration_sec = 1.0;
        open_wire("test_echo_gauge", Wire::Peer(Responder::new(0, 0))).await;
        let state = run_on("test_echo_gauge", &config, true).await;

        let expected = state.expected_tx.expect("a paced run has an expected count");
        assert!(state.tx_count <= expected, "{} > {expected}", state.tx_count);
        assert!(state.tx_count * 10 >= expected * 9, "{} of {expected}", state.tx_count);
    }

    /// Woken only on ticks, a run sends several probes per wake and every
    /// reply still comes back and is timed.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_latency_run_on_a_coarse_timer_loses_nothing() {
        let config = config(TestMode::Latency, false);
        open_wire("test_latency_coarse", Wire::Peer(Responder::new(0, 0))).await;
        let state = run_on("test_latency_coarse", &config, true).await;

        assert!(state.tx_count * 10 >= state.expected_tx.unwrap() * 9, "{} sent", state.tx_count);
        assert_eq!(state.rx_count, state.tx_count);
        assert_eq!(state.drops, 0);
        assert_eq!(state.status, TestStatus::Completed, "errors: {:?}", state.errors);
    }

    /// Drive a pacer for `secs` on a timer that wakes only on tick boundaries,
    /// as Windows' does, returning what it sent and its largest burst.
    fn pace_on_ticks(rate_hz: f64, tick: Duration, secs: u64) -> (u64, u64) {
        let start = Instant::now();
        let end = start + Duration::from_secs(secs);
        let mut pacer = Pacer::new(start, rate_hz);
        let (mut sent, mut largest) = (0, 0);
        let mut now = start;
        while now < end {
            let burst = pacer.take(now);
            sent += burst;
            largest = largest.max(burst);
            let ticks = (pacer.next_due() - start).as_nanos().div_ceil(tick.as_nanos());
            now = start + tick * ticks as u32;
        }
        (sent, largest)
    }

    #[test]
    fn a_coarse_timer_still_paces_at_the_configured_rate() {
        for rate_hz in [10.0, 64.0, 200.0, 1000.0] {
            let (sent, largest) = pace_on_ticks(rate_hz, COARSE_TIMER_TICK, 10);
            let wanted = rate_hz as u64 * 10;
            // Only the frames due after the last tick before the end are short.
            let one_tick = (rate_hz * COARSE_TIMER_TICK.as_secs_f64()).ceil() as u64;
            assert!(sent <= wanted && sent + one_tick >= wanted, "{rate_hz} Hz sent {sent} of {wanted}");
            assert!(largest <= Pacer::new(Instant::now(), rate_hz).burst, "{rate_hz} Hz burst {largest}");
        }
    }

    #[test]
    fn a_burst_never_exceeds_two_coarse_ticks_or_the_queue() {
        assert_eq!(Pacer::new(Instant::now(), 10.0).burst, 1);
        assert_eq!(Pacer::new(Instant::now(), 200.0).burst, 7);
        assert_eq!(Pacer::new(Instant::now(), 10_000.0).burst, MAX_BURST);
    }

    /// A wake a second late has fallen behind by 200 frames at 200 Hz. They
    /// are skipped, not flooded onto the bus, and the pace resumes.
    #[test]
    fn a_stall_skips_what_fell_due_rather_than_flooding() {
        let start = Instant::now();
        let mut pacer = Pacer::new(start, 200.0);
        assert_eq!(pacer.take(start), 1);

        let late = start + Duration::from_secs(1);
        assert_eq!(pacer.take(late), pacer.burst);
        assert!(pacer.next_due() > late, "nothing is still owed");
        assert_eq!(pacer.take(late), 0);
        assert_eq!(pacer.take(pacer.next_due()), 1);
    }

    /// Two taps on one session are independent. Dropping every tap for the
    /// session — what the old cleanup did — meant an initiator and a responder
    /// sharing one killed each other's receive channel.
    #[test]
    fn dropping_one_tap_leaves_the_others_receiving() {
        let session = "test_taps";
        let mut first = register_frame_tap(session);
        let mut second = register_frame_tap(session);
        let frame = received(tp::ID_PING_REQUEST, false, false, vec![0; 8]);

        tap_test_frames(session, std::slice::from_ref(&frame));
        assert!(first.rx.try_recv().is_ok());
        assert!(second.rx.try_recv().is_ok());

        drop(first);
        tap_test_frames(session, std::slice::from_ref(&frame));
        assert!(second.rx.try_recv().is_ok(), "the surviving tap still receives");
    }

    /// A frame stamped with another run's tag is neither answered nor counted,
    /// which is what lets two initiators share a bus.
    #[test]
    fn another_runs_frames_are_not_counted() {
        let config = config(TestMode::Echo, false);
        let publish = Publish::new("t", &config);
        let cancel = AtomicBool::new(false);
        let mut run = Run::new("test_run_tags", &publish, &config, &cancel);

        let theirs = tp::encode(Message::PingReply { seq: 2 }, tp::Flags::new(0, run.run ^ 1));
        run.receive(&received(tp::ID_PING_REPLY, false, false, theirs.to_vec()));
        assert_eq!(run.tracker.rx_count, 0);

        let mine = tp::encode(Message::PingReply { seq: 1 }, tp::Flags::new(0, run.run));
        run.receive(&received(tp::ID_PING_REPLY, false, false, mine.to_vec()));
        assert_eq!(run.tracker.rx_count, 1);
    }

    /// An extended run has to send on 29-bit ids. `use_extended` used to set
    /// the flag and leave the id at `0x7Fx`.
    #[test]
    fn an_extended_run_sends_on_extended_ids() {
        let mut config = config(TestMode::Echo, false);
        config.use_extended = true;
        let TransmitPayload::CanFrame(frame) =
            config.message(Message::PingRequest { seq: 0 }, 1)
        else {
            panic!("expected a CAN frame");
        };
        assert!(frame.is_extended);
        assert_eq!(Some(frame.frame_id), tp::extended_id(tp::ID_PING_REQUEST));
        assert!(tp::is_test_pattern_frame(frame.frame_id, frame.is_extended));

        // Sweep ids have no extended form: the length code is their meaning.
        let TransmitPayload::CanFrame(sweep) = config.sweep_request(9) else {
            panic!("expected a CAN frame");
        };
        assert!(!sweep.is_extended);
        assert_eq!(sweep.frame_id, tp::SWEEP_REQUEST_BASE + 9);
    }

    #[test]
    fn a_panic_with_a_virtual_loopback_open_does_not_hang_its_runtime() {
        const SESSION: &str = "test_virtual_panic";
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Runtime::new().unwrap();
            let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                runtime.block_on(async {
                    open_virtual_loopback(SESSION).await;
                    panic!("a test failing with its session open");
                })
            }));
            drop(runtime);
            let _ = done_tx.send(panicked.is_err());
        });

        let shut_down = done_rx.recv_timeout(Duration::from_secs(10));
        tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(io::destroy_session(SESSION, false))
            .ok();
        assert_eq!(shut_down, Ok(true), "the runtime never shut down");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_virtual_loopback_echo_keeps_the_id_bus_fd_and_brs() {
        const SESSION: &str = "test_virtual_codec";
        open_virtual_loopback(SESSION).await;
        let sent = io::CanTransmitFrame {
            frame_id: 0x1ABC_DEF0,
            data: (1..=12).collect(),
            bus: 0,
            is_extended: true,
            is_fd: true,
            is_brs: true,
            is_rtr: false,
        };
        let transmitted = io::transmit_frame(SESSION, &sent).await;
        let capture = crate::capture_store::get_session_frame_capture_id(SESSION).unwrap();
        let echo = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                if let Some(frame) = crate::capture_store::get_capture_frames(&capture).await.unwrap().and_then(|f| f.into_iter().next()) {
                    return frame;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await;
        io::destroy_session(SESSION, false).await.ok();

        assert!(transmitted.unwrap().success);
        let echo = echo.expect("the frame came back");
        assert_eq!((echo.frame_id, echo.bus, echo.dlc, echo.bytes), (sent.frame_id, 0, 12, sent.data));
        assert_eq!((echo.is_extended, echo.is_fd, echo.is_brs), (true, true, true));
        assert_eq!(echo.direction.as_deref(), Some("rx"));
    }
}
