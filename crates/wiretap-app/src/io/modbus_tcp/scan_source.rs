// io/modbus_tcp/scan_source.rs
//
// A discovery sweep as an IOSource.
//
// "Scan without a session" is the requirement; "produce no session" is not. A
// sweep that owns a session gets, for nothing:
//
//   - a frame capture, so results survive the panel closing and can be replayed
//   - the Discovery analysis tools, which work on captures — including Changes,
//     which is what turns two scan passes into "these registers are live"
//   - `get_capture_frames` paging, so an agent reads a wide sweep in pages
//     instead of one enormous tool response
//   - TOML export via the existing Save flow
//   - cancellation as `stop_session`, which also means the session id *is* the
//     scan id, so two scans against different devices can run at once
//
// The alternative — writing to a bare capture with no session — would mean
// reimplementing capture ownership and the WebSocket channel lookup, and the
// results would be invisible until something forced a refresh.

/// What the roster's `source_type` says for a sweep, as opposed to a poller.
pub const MODBUS_SCAN_SOURCE_TYPE: &str = "modbus_scan";

use async_trait::async_trait;
use once_cell::sync::Lazy;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, RwLock,
};

use super::poll::FrameSink;
use super::scanner::{
    clear_scan_state, scan_registers, scan_unit_ids, store_scan_result, ModbusScanConfig,
    UnitIdScanConfig,
};
use crate::capture_store::{self, CaptureKind};
use crate::io::{
    emit_device_connected, emit_session_error, emit_stream_ended, lifecycle::SourceLifecycle,
    IOCapabilities, IOSource, IOState, Protocol, StreamEndReason,
};

// ============================================================================
// In-flight sweep registry
// ============================================================================

/// session_id → `host:port` for every sweep currently holding a connection.
///
/// `ActiveSessionInfo` carries no device address, and the thing worth guarding
/// is the endpoint rather than the session, so scans track their own.
static ACTIVE_SCANS: Lazy<RwLock<HashMap<String, String>>> =
    Lazy::new(|| RwLock::new(HashMap::new()));

/// The session already sweeping `endpoint`, if any.
pub fn scan_holding(endpoint: &str) -> Option<String> {
    ACTIVE_SCANS
        .read()
        .ok()?
        .iter()
        .find(|(_, e)| e.as_str() == endpoint)
        .map(|(sid, _)| sid.clone())
}

/// Refuse a poller the endpoint a sweep holds: the device may serve one Modbus
/// connection at a time.
pub fn refuse_if_swept(endpoint: &str) -> Result<(), String> {
    match scan_holding(endpoint) {
        Some(holder) => Err(format!(
            "A Modbus scan of {endpoint} is running as session '{holder}' — that device may \
             only serve one Modbus connection at a time. Wait for the scan, or stop it."
        )),
        None => Ok(()),
    }
}

pub(crate) fn register_scan(session_id: &str, endpoint: &str) {
    if let Ok(mut scans) = ACTIVE_SCANS.write() {
        scans.insert(session_id.to_string(), endpoint.to_string());
    }
}

pub(crate) fn unregister_scan(session_id: &str) {
    if let Ok(mut scans) = ACTIVE_SCANS.write() {
        scans.remove(session_id);
    }
}

/// Which sweep this session runs.
///
/// The function-code probe is deliberately absent: it makes at most four
/// requests, produces no frames and needs no capture, so it runs as a plain
/// call rather than dragging a session along behind it.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum ScanJob {
    Registers { config: ModbusScanConfig },
    UnitIds { config: UnitIdScanConfig },
}

impl ScanJob {
    /// `host:port` — used both for the connected event and to detect two scans
    /// contending for one device's connection.
    pub fn endpoint(&self) -> String {
        match self {
            ScanJob::Registers { config } => format!("{}:{}", config.host, config.port),
            ScanJob::UnitIds { config } => format!("{}:{}", config.host, config.port),
        }
    }

    fn describe(&self) -> String {
        match self {
            ScanJob::Registers { config } => format!(
                "registers {}..{} on unit {}",
                config.start_register, config.end_register, config.unit_id
            ),
            ScanJob::UnitIds { config } => {
                format!("unit IDs {}..{}", config.start_unit_id, config.end_unit_id)
            }
        }
    }
}

/// A Modbus discovery sweep, driven as a session.
pub struct ModbusScanSource {
    session_id: String,
    job: ScanJob,
    state: IOState,
    /// The sweep runs on a detached task, so `state` alone would report `Running`
    /// for a sweep that finished — which is what Discovery's poller latch was
    /// compensating for.
    lifecycle: SourceLifecycle,
    cancel_flag: Arc<AtomicBool>,
    handle: Option<tauri::async_runtime::JoinHandle<()>>,
}

impl ModbusScanSource {
    pub fn new(session_id: String, job: ScanJob) -> Self {
        Self {
            session_id,
            job,
            state: IOState::Stopped,
            lifecycle: SourceLifecycle::new(),
            cancel_flag: Arc::new(AtomicBool::new(false)),
            handle: None,
        }
    }
}

/// Runs the sweep, parks its outcome for `await_scan_result`, and returns the
/// stream-end reason.
async fn sweep_and_park(job: ScanJob, cancel: &Arc<AtomicBool>, session_id: &str) -> StreamEndReason {
    let sink = FrameSink::SessionCapture {
        session_id: session_id.to_string(),
    };
    let outcome = match job {
        ScanJob::Registers { config } => {
            scan_registers(config, cancel.clone(), Some(session_id.to_string()), &sink).await
        }
        ScanJob::UnitIds { config } => {
            scan_unit_ids(config, cancel.clone(), Some(session_id.to_string()), &sink).await
        }
    };

    // Park the outcome so a caller that didn't await the sweep — an MCP client
    // that passed wait=false, say — can still collect it afterwards.
    store_scan_result(session_id, outcome.clone());
    match outcome {
        Ok(payload) => swept_end_reason(payload.truncated),
        Err(e) => {
            emit_session_error(session_id, format!("Modbus scan failed: {e}"));
            StreamEndReason::Error
        }
    }
}

fn swept_end_reason(truncated: bool) -> StreamEndReason {
    if truncated { StreamEndReason::Stopped } else { StreamEndReason::Complete }
}

#[async_trait]
impl IOSource for ModbusScanSource {
    fn capabilities(&self) -> IOCapabilities {
        let mut caps = IOCapabilities::realtime_can()
            .with_buses(vec![])
            .with_protocols(vec![Protocol::Modbus]);
        // A sweep runs to completion or is stopped; there is no coherent
        // half-way state to pause into.
        caps.can_pause = false;
        caps.supports_extended_id = false;
        caps.supports_rtr = false;
        caps
    }

    async fn start(&mut self) -> Result<(), String> {
        if self.state == IOState::Running {
            return Err("Scan is already running".to_string());
        }

        self.state = IOState::Starting;
        self.cancel_flag.store(false, Ordering::Relaxed);

        capture_store::create_session_capture(&self.session_id, CaptureKind::Frames, self.session_id.clone());

        let endpoint = self.job.endpoint();
        register_scan(&self.session_id, &endpoint);
        emit_device_connected(&self.session_id, "modbus_scan", &endpoint, None);

        tlog!(
            "[ModbusScan:{}] Sweeping {} on {}",
            self.session_id,
            self.job.describe(),
            endpoint
        );

        let session_id = self.session_id.clone();
        let job = self.job.clone();
        let cancel = self.cancel_flag.clone();
        let ended = self.lifecycle.guard(IOState::Stopped);

        self.handle = Some(tauri::async_runtime::spawn(async move {
            let _ended = ended;
            let reason = sweep_and_park(job, &cancel, &session_id).await;

            // Release the device before announcing the end, so a follow-up sweep
            // queued off the completion event isn't rejected by the guard.
            unregister_scan(&session_id);
            // Finalises the capture, so the results are queryable the moment the
            // sweep ends rather than only after the session is torn down.
            emit_stream_ended(&session_id, reason, "ModbusScan");
        }));

        self.state = IOState::Running;
        Ok(())
    }

    async fn stop(&mut self) -> Result<(), String> {
        self.cancel_flag.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.await;
        }
        unregister_scan(&self.session_id);
        clear_scan_state(&self.session_id);
        tlog!("[ModbusScan:{}] Stopped", self.session_id);
        self.state = IOState::Stopped;
        Ok(())
    }

    async fn pause(&mut self) -> Result<(), String> {
        Err("A Modbus scan cannot be paused — stop it and start a new sweep.".to_string())
    }

    async fn resume(&mut self) -> Result<(), String> {
        Err("A Modbus scan cannot be paused.".to_string())
    }

    fn set_speed(&mut self, _speed: f64) -> Result<(), String> {
        Err("A Modbus scan runs at the device's pace; use the inter-request delay.".to_string())
    }

    fn set_time_range(
        &mut self,
        _start: Option<String>,
        _end: Option<String>,
    ) -> Result<(), String> {
        Err("A Modbus scan does not support time range filtering.".to_string())
    }

    fn state(&self) -> IOState {
        self.lifecycle.state_or(&self.state)
    }

    fn session_id(&self) -> &str {
        &self.session_id
    }

    fn source_type(&self) -> &'static str {
        MODBUS_SCAN_SOURCE_TYPE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn register_job(port: u16) -> ScanJob {
        serde_json::from_str(&format!(
            r#"{{"kind":"registers","config":{{"host":"127.0.0.1","port":{port},"unit_id":1,
                "register_type":"holding","start_register":0,"end_register":9,
                "chunk_size":10,"inter_request_delay_ms":50}}}}"#
        ))
        .unwrap()
    }

    #[tokio::test]
    async fn a_failed_scan_connect_wakes_the_waiter_with_its_error() {
        use super::super::scanner::await_scan_result;
        use std::time::{Duration, Instant};

        let closed_port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let job = register_job(closed_port);
        let sid = "scan-connect-refused";
        clear_scan_state(sid);

        let waiter = tokio::spawn(await_scan_result(sid, Duration::from_secs(10)));
        tokio::time::sleep(Duration::from_millis(20)).await;
        sweep_and_park(job, &Arc::new(AtomicBool::new(false)), sid).await;
        let swept = Instant::now();
        let outcome = waiter.await.unwrap();

        assert!(
            swept.elapsed() < Duration::from_secs(1),
            "waited out the timeout"
        );
        let error = outcome
            .expect("the waiter was never given the failure")
            .unwrap_err();
        assert!(error.contains("Failed to connect"), "{error}");
        clear_scan_state(sid);
    }

    #[test]
    fn a_cut_short_scan_ends_its_stream_as_stopped() {
        assert_eq!(swept_end_reason(true), StreamEndReason::Stopped);
        assert_eq!(swept_end_reason(false), StreamEndReason::Complete);
    }

    #[tokio::test]
    async fn a_failed_scan_ends_its_stream_as_an_error() {
        let closed_port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let sid = "scan-ends-in-error";
        clear_scan_state(sid);
        let reason = sweep_and_park(register_job(closed_port), &Arc::new(AtomicBool::new(false)), sid).await;
        assert_eq!(reason, StreamEndReason::Error);
        clear_scan_state(sid);
    }
}
