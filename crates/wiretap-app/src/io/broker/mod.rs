// io/broker/mod.rs
//
// IO broker that combines frames from multiple IO devices.
// Used for multi-bus capture where frames from diverse sources are merged.

mod merge;
mod spawner;
mod types;

use async_trait::async_trait;
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc as std_mpsc, Arc, Mutex};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

/// Capacity for the async frame/bytes channel between source readers and the merge task.
const SOURCE_CHANNEL_CAPACITY: usize = 1024;

/// Past the 5 s connect timeout a network profile defaults to, so a dead host
/// fails the start; a source still connecting after this starts as `Running`.
const START_SETTLE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

use super::framelink::{encode_framelink_can_tx, encode_framelink_serial_tx};
use super::bus_mapping::BusMapping;
use super::bus_status::{BusStatus, BusStatusBoard};
use super::can_task::can_frame;
use super::lifecycle::SourceLifecycle;
use super::traits::validate_session_traits;
use super::types::{
    channel_refusal, PendingTransmit, SetFramingRequest, SourceMessage, TransmitRequest,
};
use super::FramingMode;
use super::{
    CanTransmitFrame, IOCapabilities, IOSource, IOState, InterfaceTraits, SessionDataStreams,
    TransmitPayload, TransmitResult, VirtualBusState, emit_capture_changed,
};
use crate::capture_store::{self, CaptureKind};

use merge::run_merge_task;
pub use types::{SerialOverrides, SourceConfig};
use types::{ControlChannels, SourcePauseFlags, TransmitChannels, TransmitRoute, VirtualCmdChannels};

// ============================================================================
// Virtual Bus Control (shared with generator tasks)
// ============================================================================

/// Shared runtime controls for a single virtual bus generator task
pub struct VirtualBusControl {
    /// Whether the signal generator is enabled for this bus
    pub traffic_enabled: Arc<AtomicBool>,
    /// Generator interval in microseconds (1_000_000 / frame_rate_hz)
    pub interval_us: Arc<AtomicU64>,
    /// Per-bus stop flag — set to true to stop this bus generator without stopping the session
    pub bus_stop: Arc<AtomicBool>,
}

/// Shared map of bus -> control, populated by the virtual source spawner
pub type VirtualBusControls = Arc<Mutex<HashMap<u8, VirtualBusControl>>>;

// ============================================================================
// Command Channels (for hot add/remove of sources and virtual buses)
// ============================================================================

/// Command sent to the merge task for dynamic source/bus management
pub enum MergeCommand {
    /// Add a new source reader to the running session
    AddSource(SourceConfig),
    /// Remove a source reader by profile ID
    RemoveSource(String),
    /// Respawn a source on this config once the reader it replaces has ended
    ReplaceSource(SourceConfig),
    /// Pause polling for a source (by profile ID) — source stays connected but stops emitting
    PauseSource(String),
    /// Resume polling for a paused source (by profile ID)
    ResumeSource(String),
}

/// Command sent to a virtual reader task for dynamic bus management
pub enum VirtualBusCommand {
    /// Add a new bus generator
    AddBus { bus: u8, traffic_type: String, frame_rate_hz: f64 },
    /// Remove a bus generator
    RemoveBus { bus: u8 },
}

/// Sender type for merge commands
pub type MergeCmdTx = Arc<Mutex<Option<mpsc::UnboundedSender<MergeCommand>>>>;

/// Reads the saved profiles: once when the broker starts, and again on every
/// hot-add, which exists to pick up a profile that has changed.
pub type ProfileLoader =
    Arc<dyn Fn() -> Result<Vec<crate::settings::IOProfile>, String> + Send + Sync>;

/// Sender type for virtual bus commands (one per virtual source)
pub type VirtualCmdTx = mpsc::UnboundedSender<VirtualBusCommand>;

// ============================================================================
// IO Broker
// ============================================================================

/// Broker that sits between IO device producers and session consumers,
/// routing frames and transmit requests across one or more sources.
pub struct IOBroker {
    profiles: ProfileLoader,
    session_id: String,
    sources: Vec<SourceConfig>,
    state: IOState,
    /// This run's stop, a fresh token per start.
    stop: CancellationToken,
    pause_flag: Arc<AtomicBool>,
    /// Handles to sub-reader tasks
    task_handles: Vec<tokio::task::JoinHandle<()>>,
    /// Channel to receive messages from sub-readers
    rx: Option<mpsc::Receiver<SourceMessage>>,
    /// Sender for sub-readers to send messages (kept for cloning)
    tx: mpsc::Sender<SourceMessage>,
    /// Transmit channels by profile id (populated when sources connect)
    transmit_channels: TransmitChannels,
    /// Control channels by profile id for live framing changes (serial only)
    control_channels: ControlChannels,
    /// Live framing changes by profile id (set via `set_framing`), which
    /// `data_streams` reads over the static config.
    framing_overrides: Arc<Mutex<HashMap<String, SetFramingRequest>>>,
    /// Bus mappings a source revised for itself once connected, by source index.
    ///
    /// The mappings in `sources` are a pre-connect guess read off the profile.
    /// A driver that can enumerate its interfaces replaces them here, and both
    /// `available_buses` and transmit routing read through this — otherwise
    /// receive and transmit disagree about which buses exist, which is why the
    /// first attempt at this was reverted.
    resolved_mappings: Arc<Mutex<HashMap<String, Vec<BusMapping>>>>,
    /// Whether each source's polling is paused, by profile id.
    ///
    /// Owned here rather than inside the merge task, which is where the map was
    /// built: reachable one way through `MergeCommand` and readable from nowhere,
    /// so nothing could answer "is this source paused?" and the poll switch kept
    /// its own optimistic copy in React — two panels on one session each
    /// believing something different, and a webview reload starting at "polling"
    /// over a paused device. The map is shared with the merge task, which still
    /// creates the flags (a hot-added source gets one there).
    source_pause_flags: SourcePauseFlags,
    /// Buses in trouble, written by the merge task and listed by the roster.
    bus_statuses: BusStatusBoard,
    /// Derived session traits from all interfaces
    session_traits: InterfaceTraits,
    /// Per-bus signal generator controls for virtual sources (populated on start)
    virtual_bus_controls: VirtualBusControls,
    /// Command channel to the merge task for hot source add/remove
    merge_cmd_tx: MergeCmdTx,
    virtual_cmd_txs: VirtualCmdChannels,
    /// Set by the merge task when every source has failed. Shared rather than
    /// owned because the merge task is detached and cannot reach `state`, which
    /// is why a session whose sources all failed to connect used to keep
    /// reporting `Running` to `get_session_state` indefinitely.
    fatal_error: Arc<Mutex<Option<String>>>,
    /// Stamped when the merge task returns, for any reason, error or not.
    ///
    /// `fatal_error` only covers the error case, so a session that ended
    /// *cleanly* — a Modbus source with no poll groups stands down within a
    /// millisecond of starting — went on reporting `Running` forever. That is
    /// not cosmetic: `StreamEnded` is a push on the session channel, and a
    /// subscriber that attaches after it fired never learns, so the state read
    /// at registration is the only thing left to tell it — and
    /// `endpoint_in_use_by_poller` reads it to decide whether a sweep may run.
    lifecycle: SourceLifecycle,
}

impl Drop for IOBroker {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

/// What `sources` emit: a virtual device with serial traffic streams bytes, any
/// other non-serial source frames; a serial source frames once it has framing
/// and streams bytes when asked to. A live `set_framing` replaces a source's
/// config for both.
///
/// `sessions::apply_serial_overrides` settles both serial fields against the
/// profile before the config reaches us, so this reads the answer rather than
/// restating the rule.
fn data_streams(
    sources: &[SourceConfig],
    live: &HashMap<String, SetFramingRequest>,
) -> SessionDataStreams {
    let mut streams = SessionDataStreams { rx_frames: false, rx_bytes: false };
    for source in sources {
        if source.is_virtual_serial() {
            streams.rx_bytes = true;
            continue;
        }
        if source.profile_kind != "serial" {
            streams.rx_frames = true;
            continue;
        }
        let (framing, raw_bytes) = match live.get(&source.profile_id) {
            Some(req) => (req.encoding, req.emit_raw_bytes),
            None => (
                source.serial.framing_encoding.unwrap_or_default(),
                source.serial.emit_raw_bytes.unwrap_or(false),
            ),
        };
        streams.rx_frames |= framing != FramingMode::Raw;
        streams.rx_bytes |= raw_bytes;
    }
    streams
}

impl IOBroker {
    /// Pause polling for a specific source (by profile ID).
    /// The source stays connected but stops emitting frames.
    pub fn pause_source(&self, profile_id: &str) -> Result<(), String> {
        let cmd_tx = self.merge_cmd_tx.lock()
            .map_err(|e| format!("Failed to lock merge command channel: {}", e))?;
        let tx = cmd_tx.as_ref()
            .ok_or_else(|| "Session not running — cannot pause source".to_string())?;
        tx.send(MergeCommand::PauseSource(profile_id.to_string()))
            .map_err(|e| format!("Failed to send pause-source command: {}", e))?;
        Ok(())
    }

    /// Resume polling for a paused source (by profile ID).
    pub fn resume_source(&self, profile_id: &str) -> Result<(), String> {
        let cmd_tx = self.merge_cmd_tx.lock()
            .map_err(|e| format!("Failed to lock merge command channel: {}", e))?;
        let tx = cmd_tx.as_ref()
            .ok_or_else(|| "Session not running — cannot resume source".to_string())?;
        tx.send(MergeCommand::ResumeSource(profile_id.to_string()))
            .map_err(|e| format!("Failed to send resume-source command: {}", e))?;
        Ok(())
    }

    /// The RTU settings opening this source's profile would frame with.
    fn opening_rtu_settings(
        &self,
        profile_id: &str,
        profiles: &[crate::settings::IOProfile],
    ) -> Option<wslib_wiretap_catalogue::RtuSettings> {
        let source = self.sources.iter().find(|s| s.profile_id == profile_id)?;
        let profile = profiles.iter().find(|p| p.id == profile_id)?;
        Some(profile.rtu_settings(&source.serial))
    }

    /// Change serial framing on every serial source in place (no reconnect).
    /// Records the request so `data_streams` reflects it, then signals each
    /// serial reader to swap its framer.
    pub fn set_framing(&self, req: SetFramingRequest) -> Result<(), String> {
        let unset_rtu_profiles = (req.encoding == FramingMode::ModbusRtu && req.modbus.is_none())
            .then(|| (self.profiles)().unwrap_or_default());
        {
            let channels = self
                .control_channels
                .lock()
                .map_err(|e| format!("Failed to lock control channels: {}", e))?;
            if channels.is_empty() {
                return Err("Session has no serial source to set framing on".to_string());
            }
            let mut overrides = self
                .framing_overrides
                .lock()
                .map_err(|e| format!("Failed to lock framing overrides: {}", e))?;
            for (profile_id, sender) in channels.iter() {
                let mut req = req.clone();
                if let Some(profiles) = &unset_rtu_profiles {
                    req.modbus = self.opening_rtu_settings(profile_id, profiles);
                }
                // Keep the WS decode path in step with the port, stock settings included: a
                // `modbus_rtu` frame from a session that published none reads as an archive's.
                if let wslib_wiretap_catalogue::FramingEncoding::ModbusRtu(options) =
                    wslib_wiretap_catalogue::FramingEncoding::from_mode(
                        req.encoding,
                        req.modbus.as_ref(),
                    )
                {
                    crate::ws::dispatch::set_serial_rtu_options(&self.session_id, options);
                }
                overrides.insert(profile_id.clone(), req.clone());
                let _ = sender.try_send(req);
            }
        }

        // If framing is now on, the source starts producing frames. A session
        // that began bytes-only (Raw) has no frame capture, so those frames would
        // be dropped (and never streamed/decoded). Create one on demand — mirrors
        // the `has_framing` branch in `start()`.
        let framing_on = req.encoding != FramingMode::Raw;
        if framing_on
            && capture_store::get_session_frame_capture_id(&self.session_id).is_none()
        {
            let capture_id = capture_store::create_session_capture(
                &self.session_id,
                CaptureKind::Frames,
                self.session_id.clone(),
            );
            emit_capture_changed(&self.session_id);
            tlog!(
                "[IOBroker] Created frame capture {} for session {} after live framing change",
                capture_id, self.session_id
            );
        }
        if req.emit_raw_bytes
            && capture_store::get_session_bytes_capture_id(&self.session_id).is_none()
        {
            capture_store::create_session_capture_inactive(
                &self.session_id,
                CaptureKind::Bytes,
                self.session_id.clone(),
            );
            emit_capture_changed(&self.session_id);
        }
        Ok(())
    }

    fn send_merge_command(&self, command: MergeCommand, action: &str) -> Result<(), String> {
        let cmd_tx = self.merge_cmd_tx.lock()
            .map_err(|e| format!("Failed to lock merge command channel: {}", e))?;
        let tx = cmd_tx.as_ref()
            .ok_or_else(|| format!("Session not running — cannot {action}"))?;
        tx.send(command).map_err(|e| format!("Failed to send {action} command: {}", e))
    }

    fn forget_source(&mut self, profile_id: &str) {
        self.sources.retain(|c| c.profile_id != profile_id);
        // A re-added reader opens on its config, not on a live change made to the one it replaces.
        if let Ok(mut overrides) = self.framing_overrides.lock() {
            overrides.remove(profile_id);
        }
    }

    /// Create a broker with exactly one source.
    /// This is the preferred way to create sessions for real-time devices,
    /// as it uses the same code path as multi-device sessions.
    pub fn single_source(
        profiles: ProfileLoader,
        session_id: String,
        source: SourceConfig,
    ) -> Result<Self, String> {
        Self::new(profiles, session_id, vec![source])
    }

    /// Create a new IO broker
    ///
    /// Validates that all interfaces have compatible traits:
    /// - All interfaces must have the same temporal mode
    /// - Timeline sessions are limited to 1 interface
    /// - Protocols must be compatible (CAN + CAN-FD OK, but not CAN + Serial)
    pub fn new(
        profiles: ProfileLoader,
        session_id: String,
        sources: Vec<SourceConfig>,
    ) -> Result<Self, String> {
        // Collect traits from all enabled interfaces across all sources
        let interface_traits: Vec<InterfaceTraits> = sources
            .iter()
            .flat_map(|source| {
                source
                    .bus_mappings
                    .iter()
                    .filter(|m| m.enabled)
                    .map(|m| m.effective_traits())
            })
            .collect();

        let validation = validate_session_traits(&interface_traits);
        if !validation.valid {
            return Err(validation
                .error
                .unwrap_or_else(|| "Unknown validation error".to_string()));
        }

        let session_traits = validation.session_traits.unwrap();

        let (tx, rx) = mpsc::channel(SOURCE_CHANNEL_CAPACITY);

        Ok(Self {
            profiles,
            session_id,
            sources,
            state: IOState::Stopped,
            stop: CancellationToken::new(),
            pause_flag: Arc::new(AtomicBool::new(false)),
            task_handles: Vec::new(),
            rx: Some(rx),
            tx,
            transmit_channels: Arc::new(Mutex::new(HashMap::new())),
            control_channels: Arc::new(Mutex::new(HashMap::new())),
            framing_overrides: Arc::new(Mutex::new(HashMap::new())),
            resolved_mappings: Arc::new(Mutex::new(HashMap::new())),
            source_pause_flags: Arc::new(Mutex::new(HashMap::new())),
            bus_statuses: BusStatusBoard::default(),
            session_traits,
            virtual_bus_controls: Arc::new(Mutex::new(HashMap::new())),
            merge_cmd_tx: Arc::new(Mutex::new(None)),
            virtual_cmd_txs: Arc::new(Mutex::new(HashMap::new())),
            fatal_error: Arc::new(Mutex::new(None)),
            lifecycle: SourceLifecycle::new(),
        })
    }

    /// Get the source configurations for this multi-source session
    #[allow(dead_code)]
    pub fn sources(&self) -> &[SourceConfig] {
        &self.sources
    }

    /// The bus mappings in force for every source, in `self.sources` order:
    /// what the device reported once it connected, or the profile's pre-connect
    /// guess where it has not reported.
    ///
    /// Keyed by profile id, not source index — the merge task's index only ever
    /// grows while `self.sources` is compacted on removal, so the two spaces
    /// diverge on the first hot-remove.
    fn effective_mappings(&self) -> Vec<Vec<BusMapping>> {
        let resolved = self.resolved_mappings.lock().ok();
        self.sources
            .iter()
            .map(|source| {
                resolved
                    .as_ref()
                    .and_then(|r| r.get(&source.profile_id))
                    .unwrap_or(&source.bus_mappings)
                    .clone()
            })
            .collect()
    }

    /// Output bus → route, from whatever mappings are in force.
    ///
    /// The only definition of the routing rules: only enabled mappings route,
    /// and the last mapping wins a contested output bus.
    fn current_transmit_routes(&self) -> BTreeMap<u8, TransmitRoute> {
        let mut routes = BTreeMap::new();
        for (source, mappings) in self.sources.iter().zip(self.effective_mappings()) {
            for mapping in mappings.iter().filter(|m| m.enabled) {
                routes.insert(mapping.output_bus, source.route_to(mapping));
            }
        }
        routes
    }

    /// The route for one output bus, without building the whole table.
    ///
    /// Transmit is the hot path — a repeat queue runs at up to 1 kHz and replay
    /// bursts with no delay at all — so this scans for the one answer rather
    /// than allocating a map and two Strings per source per frame.
    fn route_for_bus(&self, output_bus: u8) -> Option<TransmitRoute> {
        let resolved = self.resolved_mappings.lock().ok();
        let mut found = None;
        for source in &self.sources {
            let mappings = resolved
                .as_ref()
                .and_then(|r| r.get(&source.profile_id))
                .unwrap_or(&source.bus_mappings);
            for mapping in mappings.iter().filter(|m| m.enabled) {
                // Last match wins, matching the table's insert semantics.
                if mapping.output_bus == output_bus {
                    found = Some(source.route_to(mapping));
                }
            }
        }
        found
    }

    /// Session traits derived from the mappings in force.
    ///
    /// Falls back to the set computed at construction when nothing has been
    /// revised, or when the revised set does not validate — capabilities are
    /// read on a poll and have nowhere to report an error to.
    fn effective_session_traits(&self) -> InterfaceTraits {
        if self.resolved_mappings.lock().map(|m| m.is_empty()).unwrap_or(true) {
            return self.session_traits.clone();
        }

        // `effective_mappings` is already one entry per source, so there is
        // nothing left for a zip against `sources` to line up.
        let interface_traits: Vec<InterfaceTraits> = self
            .effective_mappings()
            .into_iter()
            .flat_map(|mappings| {
                mappings
                    .into_iter()
                    .filter(|m| m.enabled)
                    .map(|m| m.effective_traits())
            })
            .collect();

        validate_session_traits(&interface_traits)
            .session_traits
            .unwrap_or_else(|| self.session_traits.clone())
    }

    /// Both the capability and the captures `start()` creates read this — they
    /// were two copies of the rule, and only one of them knew about overrides.
    fn data_streams(&self) -> SessionDataStreams {
        let live = self.framing_overrides.lock().unwrap_or_else(|e| e.into_inner());
        data_streams(&self.sources, &live)
    }

    /// Get combined capabilities from all sources
    fn combined_capabilities(&self) -> IOCapabilities {
        // Multi-source sessions have limited capabilities
        // - No pause (would need to coordinate all sources)
        // - No time range (real-time only for now)
        // - Real-time since we're combining live sources
        // - Transmit is supported by routing to the appropriate source

        // Check if we have any CAN-capable sources that can transmit
        // Serial sources don't count for CAN transmit capability
        let session_traits = self.effective_session_traits();
        let routes = self.current_transmit_routes();
        let routed_kinds = || routes.values().filter_map(|route| super::device_kinds::traits(&route.profile_kind));
        let has_can_transmit_routes = routed_kinds().any(|s| s.can_tx);

        // The routed output buses are exactly the enabled ones, already deduped
        let buses: Vec<u8> = routes.keys().copied().collect();

        IOCapabilities {
            can_pause: false,
            supports_time_range: false,
            supports_speed_control: false,
            supports_seek: false,
            supports_reverse: false,
            supports_extended_id: true,
            supports_rtr: routed_kinds().any(|s| s.can_tx && s.rtr_tx),
            available_buses: buses,
            traits: InterfaceTraits {
                tx_frames: session_traits.tx_frames && has_can_transmit_routes,
                tx_bytes: session_traits.tx_bytes,
                ..session_traits.clone()
            },
            data_streams: self.data_streams(),
            // The transport, not the stream: a framed serial link is still one
            // the Discovery serial view belongs on, even with no raw bytes.
            serial_link: self
                .sources
                .iter()
                .any(|s| s.profile_kind == "serial" || s.is_virtual_serial()),
        }
    }

    /// Route a CAN frame transmit to the appropriate source based on bus number
    fn route_can_frame(&self, frame: &CanTransmitFrame) -> Result<PendingTransmit, String> {
        // Read through the routes in force: a source that revised its mappings
        // once connected must be transmittable on the buses it actually has.
        let route = self.route_for_bus(frame.bus).ok_or_else(|| {
            format!(
                "No source configured for bus {} (available: {:?})",
                frame.bus,
                self.current_transmit_routes().keys().collect::<Vec<_>>()
            )
        })?;
        let route = &route;

        // Create a modified frame with the device bus number (reverse the mapping)
        let mut routed_frame = frame.clone();
        routed_frame.bus = route.device_bus;

        // Get the transmit channel for this source
        let channels = self
            .transmit_channels
            .lock()
            .map_err(|e| format!("Failed to lock transmit channels: {}", e))?;

        let tx = channels
            .get(&route.profile_id)
            .ok_or_else(|| {
                format!(
                    "No transmit channel for profile '{}' - source may not support transmit or not yet connected",
                    route.profile_id
                )
            })?
            .clone();
        drop(channels); // Release lock before blocking

        // Encode the frame based on the profile kind
        let mut frame = None;
        let data = match route.profile_kind.as_str() {
            "framelink" => encode_framelink_can_tx(&routed_frame),
            kind if super::device_kinds::traits(kind).is_some_and(|s| s.can_tx) => {
                frame = Some(can_frame(&routed_frame));
                Vec::new()
            }
            _ => {
                return Err(format!(
                    "Unsupported profile kind '{}' for transmission",
                    route.profile_kind
                ));
            }
        };

        Ok(PendingTransmit { tx, data, frame })
    }

    /// Route raw bytes to the serial bus with the lowest output bus.
    fn transmit_raw_bytes(&self, bytes: &[u8]) -> Result<TransmitResult, String> {
        if bytes.is_empty() {
            return Ok(TransmitResult::error("No bytes to transmit".to_string()));
        }

        let routes = self.current_transmit_routes();
        let serial_route = routes
            .values()
            .find(|route| route.raw_bytes)
            .ok_or_else(|| "No serial or FrameLink source configured in this session".to_string())?;

        let channels = self
            .transmit_channels
            .lock()
            .map_err(|e| format!("Failed to lock transmit channels: {}", e))?;

        let tx = channels
            .get(&serial_route.profile_id)
            .ok_or_else(|| {
                format!(
                    "No transmit channel for serial profile '{}' - source may not be connected",
                    serial_route.profile_id
                )
            })?
            .clone();
        drop(channels); // Release lock before blocking

        let data = if serial_route.profile_kind == "framelink" {
            encode_framelink_serial_tx(bytes, serial_route.device_bus)
        } else {
            bytes.to_vec()
        };

        let (result_tx, _result_rx) = std_mpsc::sync_channel(1);
        tx.try_send(TransmitRequest {
            data,
            frame: None,
            result_tx,
            wait_for_room: false,
        })
        .map_err(|e| format!("Serial transmit buffer full ({})", channel_refusal(&e)))?;
        Ok(TransmitResult::queued())
    }
}

#[async_trait]
impl IOSource for IOBroker {
    fn capabilities(&self) -> IOCapabilities {
        self.combined_capabilities()
    }

    async fn start(&mut self) -> Result<(), String> {
        // Ask through `state()`, not the raw field: after every source failed,
        // `self.state` is still whatever `start` last set it to, so gating on it
        // told a user staring at a failed session that it was already running.
        if matches!(self.state(), IOState::Running | IOState::Starting) {
            return Err("Session already running".to_string());
        }

        // Check that we have a receiver before changing state
        // If rx was consumed and not recreated (e.g., after error), recreate it
        if self.rx.is_none() {
            tlog!(
                "[IOBroker] Receiver was consumed, recreating channel for session '{}'",
                self.session_id
            );
            let (tx, rx) = mpsc::channel(SOURCE_CHANNEL_CAPACITY);
            self.tx = tx;
            self.rx = Some(rx);
        }

        self.state = IOState::Starting;
        self.stop = CancellationToken::new();
        if let Ok(mut slot) = self.fatal_error.lock() {
            *slot = None;
        }

        let SessionDataStreams { rx_frames: has_framing, rx_bytes: emits_raw_bytes } =
            self.data_streams();

        // Orphan any existing capture owned by this session (e.g., from a previous time-range jump)
        // This makes the old capture selectable in "Orphaned Captures" while creating a fresh one
        let _orphaned = capture_store::orphan_captures_for_session(&self.session_id);

        // Create appropriate capture(s) for this multi-source session
        // We may need both a Frames capture (for CAN, framed serial) and a Bytes capture (for raw serial)
        // Capture names use session ID (UI prefixes with "Frames:" or "Bytes:" based on type)
        let mut bytes_capture_id: Option<String> = None;

        if has_framing {
            // Create a frames capture as active (for frame operations)
            capture_store::create_session_capture(
                &self.session_id,
                CaptureKind::Frames,
                self.session_id.clone(),
            );
        }

        if emits_raw_bytes {
            if has_framing {
                // Create a bytes capture in addition to frames capture (not as active)
                bytes_capture_id = Some(capture_store::create_session_capture_inactive(
                    &self.session_id,
                    CaptureKind::Bytes,
                    self.session_id.clone(),
                ));
            } else {
                // Only raw bytes - create a bytes capture as active
                capture_store::create_session_capture(
                    &self.session_id,
                    CaptureKind::Bytes,
                    self.session_id.clone(),
                );
            }
        }

        // Emit capture-changed after all capture operations are complete
        emit_capture_changed(&self.session_id);

        // Clear any stale transmit/control channels from previous run
        if let Ok(mut channels) = self.transmit_channels.lock() {
            channels.clear();
        }
        if let Ok(mut channels) = self.control_channels.lock() {
            channels.clear();
        }

        let profiles = self.profiles.clone();
        let session_id = self.session_id.clone();
        let sources = self.sources.clone();
        let stop = self.stop.clone();
        let pause_flag = self.pause_flag.clone();
        let tx = self.tx.clone();
        let transmit_channels = self.transmit_channels.clone();
        let control_channels = self.control_channels.clone();

        // Take the receiver - we'll use it in the merge task
        // This should always succeed now since we checked/recreated above
        let rx = self.rx.take().ok_or("Receiver already taken")?;

        // Clear any previous virtual bus controls from last run
        if let Ok(mut controls) = self.virtual_bus_controls.lock() {
            controls.clear();
        }
        let virtual_bus_controls = self.virtual_bus_controls.clone();

        // Clear previous virtual command channels
        if let Ok(mut vtxs) = self.virtual_cmd_txs.lock() {
            vtxs.clear();
        }
        let virtual_cmd_txs = self.virtual_cmd_txs.clone();
        let fatal_error = self.fatal_error.clone();
        // A source that revises its mappings once connected writes them here;
        // capabilities and transmit routing read through it.
        if let Ok(mut resolved) = self.resolved_mappings.lock() {
            resolved.clear();
        }
        let resolved_mappings = self.resolved_mappings.clone();
        // A previous run's sources are gone; their pause flags must not outlive
        // them and answer for the ones replacing them.
        if let Ok(mut flags) = self.source_pause_flags.lock() {
            flags.clear();
        }
        let source_pause_flags = self.source_pause_flags.clone();
        let bus_statuses = self.bus_statuses.clone();
        let ended = self.lifecycle.guard(IOState::Stopped);

        // Create command channel for hot source add/remove
        let (merge_cmd_tx, merge_cmd_rx) = mpsc::unbounded_channel::<MergeCommand>();
        if let Ok(mut tx_slot) = self.merge_cmd_tx.lock() {
            *tx_slot = Some(merge_cmd_tx);
        }

        let (started_tx, started) = oneshot::channel();
        // Spawn the merge task that collects frames from all sources
        let merge_handle = tokio::spawn(async move {
            // Held for the task's life rather than set at the end: `run_merge_task`
            // also returns early when settings fail to load, and a flag stored at
            // one of two exit points is exactly the hole this closes. The
            // invariant is "the task has returned ⇒ nothing is running".
            let _ended = ended;
            run_merge_task(
                profiles,
                session_id,
                sources,
                bytes_capture_id,
                stop,
                pause_flag,
                rx,
                tx,
                transmit_channels,
                control_channels,
                virtual_bus_controls,
                merge_cmd_rx,
                virtual_cmd_txs,
                fatal_error,
                resolved_mappings,
                source_pause_flags,
                bus_statuses,
                started_tx,
            )
            .await;
        });

        self.task_handles.push(merge_handle);
        match tokio::time::timeout(START_SETTLE_TIMEOUT, started).await {
            Ok(Ok(Err(error))) => {
                if let Ok(mut slot) = self.fatal_error.lock() {
                    *slot = Some(error.clone());
                }
                let run_captures = [
                    capture_store::get_session_frame_capture_id(&self.session_id),
                    capture_store::get_session_bytes_capture_id(&self.session_id),
                ];
                for capture_id in run_captures.into_iter().flatten() {
                    let _ = capture_store::delete_capture(&capture_id);
                }
                return Err(error);
            }
            Ok(_) => {}
            Err(_) => tlog!(
                "[IOBroker] Session '{}' still connecting after {:?}; reporting it running",
                self.session_id,
                START_SETTLE_TIMEOUT
            ),
        }
        self.state = IOState::Running;

        Ok(())
    }

    async fn stop(&mut self) -> Result<(), String> {
        tlog!(
            "[IOBroker] Stopping session '{}'",
            self.session_id
        );

        self.stop.cancel();

        // Drop the merge command channel so the merge task sees it as closed
        if let Ok(mut tx_slot) = self.merge_cmd_tx.lock() {
            *tx_slot = None;
        }

        // Wait for all tasks to finish
        for handle in self.task_handles.drain(..) {
            if let Err(e) = handle.await {
                tlog!("[IOBroker] Task panicked during stop: {:?}", e);
            }
        }

        // Recreate the channel so the session can be started again
        let (tx, rx) = mpsc::channel(SOURCE_CHANNEL_CAPACITY);
        self.tx = tx;
        self.rx = Some(rx);

        // A deliberate stop clears the error: the session is stopped, not broken.
        if let Ok(mut slot) = self.fatal_error.lock() {
            *slot = None;
        }
        self.state = IOState::Stopped;
        Ok(())
    }

    async fn pause(&mut self) -> Result<(), String> {
        Err("Multi-source sessions do not support session-level pause. Use per-source pause instead.".to_string())
    }

    async fn resume(&mut self) -> Result<(), String> {
        Err("Multi-source sessions do not support session-level resume. Use per-source resume instead.".to_string())
    }

    fn set_speed(&mut self, _speed: f64) -> Result<(), String> {
        Err("Multi-source sessions do not support speed control".to_string())
    }

    fn set_time_range(&mut self, _start: Option<String>, _end: Option<String>) -> Result<(), String> {
        Err("Multi-source sessions do not support time range".to_string())
    }

    fn transmit(&self, payload: &TransmitPayload) -> Result<TransmitResult, String> {
        match payload {
            TransmitPayload::CanFrame(frame) => self.route_can_frame(frame)?.send_now(),
            TransmitPayload::RawBytes(bytes) => self.transmit_raw_bytes(bytes),
        }
    }

    fn pending_can_transmit(&self, frame: &CanTransmitFrame) -> Result<PendingTransmit, String> {
        self.route_can_frame(frame)
    }

    fn set_framing(&self, req: SetFramingRequest) -> Result<(), String> {
        IOBroker::set_framing(self, req)
    }

    /// A fatal error outranks the last state `start`/`stop` set, because the
    /// merge task discovers it after `start` has already recorded `Running`.
    fn state(&self) -> IOState {
        if let Ok(slot) = self.fatal_error.lock() {
            if let Some(msg) = slot.as_ref() {
                return IOState::Error(msg.clone());
            }
        }
        // A merge task that has exited leaves nothing running, whatever `state`
        // was set to at start.
        self.lifecycle.state_or(&self.state)
    }

    fn session_id(&self) -> &str {
        &self.session_id
    }

    fn source_type(&self) -> &'static str {
        "realtime"
    }

    fn set_traffic_enabled(&mut self, enabled: bool) -> Result<(), String> {
        let controls = self.virtual_bus_controls.lock()
            .map_err(|e| format!("Failed to lock virtual bus controls: {}", e))?;
        if controls.is_empty() {
            return Err("No virtual bus controls available (no virtual sources)".to_string());
        }
        for ctrl in controls.values() {
            ctrl.traffic_enabled.store(enabled, Ordering::Relaxed);
        }
        let state = if enabled { "ON" } else { "OFF" };
        tlog!("[MultiSource:{}] Signal generator {} (all buses)", self.session_id, state);
        Ok(())
    }

    fn set_bus_traffic_enabled(&mut self, bus: u8, enabled: bool) -> Result<(), String> {
        let controls = self.virtual_bus_controls.lock()
            .map_err(|e| format!("Failed to lock virtual bus controls: {}", e))?;
        let ctrl = controls.get(&bus)
            .ok_or_else(|| format!("No virtual bus control for bus {}", bus))?;
        ctrl.traffic_enabled.store(enabled, Ordering::Relaxed);
        let state = if enabled { "ON" } else { "OFF" };
        tlog!("[MultiSource:{}] Signal generator {} (bus {})", self.session_id, state, bus);
        Ok(())
    }

    fn set_bus_cadence(&mut self, bus: u8, frame_rate_hz: f64) -> Result<(), String> {
        let hz = frame_rate_hz.clamp(0.1, 1000.0);
        let interval_us = (1_000_000.0 / hz) as u64;
        let controls = self.virtual_bus_controls.lock()
            .map_err(|e| format!("Failed to lock virtual bus controls: {}", e))?;
        let ctrl = controls.get(&bus)
            .ok_or_else(|| format!("No virtual bus control for bus {}", bus))?;
        ctrl.interval_us.store(interval_us, Ordering::Relaxed);
        tlog!("[MultiSource:{}] Cadence set to {:.1} Hz (bus {})", self.session_id, hz, bus);
        Ok(())
    }

    fn virtual_bus_states(&self) -> Result<Vec<VirtualBusState>, String> {
        let controls = self.virtual_bus_controls.lock()
            .map_err(|e| format!("Failed to lock virtual bus controls: {}", e))?;
        if controls.is_empty() {
            return Err("No virtual bus controls available (no virtual sources)".to_string());
        }
        let mut states: Vec<VirtualBusState> = controls.iter().map(|(&bus, ctrl)| {
            let interval_us = ctrl.interval_us.load(Ordering::Relaxed) as f64;
            let frame_rate_hz = if interval_us > 0.0 { 1_000_000.0 / interval_us } else { 0.0 };
            VirtualBusState {
                bus,
                enabled: ctrl.traffic_enabled.load(Ordering::Relaxed),
                frame_rate_hz,
            }
        }).collect();
        states.sort_by_key(|s| s.bus);
        Ok(states)
    }

    fn add_source_hot(&mut self, source: SourceConfig) -> Result<(), String> {
        self.send_merge_command(MergeCommand::AddSource(source.clone()), "hot-add source")?;
        self.sources.push(source);
        Ok(())
    }

    fn remove_source_hot(&mut self, profile_id: &str) -> Result<(), String> {
        self.send_merge_command(MergeCommand::RemoveSource(profile_id.to_string()), "hot-remove source")?;
        self.forget_source(profile_id);
        Ok(())
    }

    fn update_source_bus_mappings(&mut self, profile_id: &str, bus_mappings: Vec<BusMapping>) -> Result<(), String> {
        // Find the existing source config for this profile
        let existing = self.sources.iter()
            .find(|c| c.profile_id == profile_id)
            .ok_or_else(|| format!("Profile '{}' is not a source in this session", profile_id))?
            .clone();

        let has_enabled = bus_mappings.iter().any(|m| m.enabled);

        if !has_enabled {
            // No enabled mappings — remove the source entirely
            if self.sources.len() <= 1 {
                return Err("Cannot disable all buses on the last source — destroy the session instead".to_string());
            }
            self.remove_source_hot(profile_id)?;
            return Ok(());
        }

        // Build updated config with new bus mappings
        let mut updated = existing;
        updated.bus_mappings = bus_mappings;

        self.send_merge_command(MergeCommand::ReplaceSource(updated.clone()), "hot-swap source")?;
        self.forget_source(profile_id);
        self.sources.push(updated);
        Ok(())
    }

    fn add_virtual_bus(&mut self, bus: u8, traffic_type: String, frame_rate_hz: f64) -> Result<(), String> {
        // Send to all virtual source command channels
        let vtxs = self.virtual_cmd_txs.lock()
            .map_err(|e| format!("Failed to lock virtual command channels: {}", e))?;
        if vtxs.is_empty() {
            return Err("No virtual sources in this session".to_string());
        }
        for tx in vtxs.values() {
            let _ = tx.send(VirtualBusCommand::AddBus {
                bus,
                traffic_type: traffic_type.clone(),
                frame_rate_hz,
            });
        }
        Ok(())
    }

    fn remove_virtual_bus(&mut self, bus: u8) -> Result<(), String> {
        // Send to all virtual source command channels
        let vtxs = self.virtual_cmd_txs.lock()
            .map_err(|e| format!("Failed to lock virtual command channels: {}", e))?;
        if vtxs.is_empty() {
            return Err("No virtual sources in this session".to_string());
        }
        for tx in vtxs.values() {
            let _ = tx.send(VirtualBusCommand::RemoveBus { bus });
        }
        // Also remove from bus controls so virtual_bus_states() reflects the change
        if let Ok(mut controls) = self.virtual_bus_controls.lock() {
            if let Some(ctrl) = controls.get(&bus) {
                ctrl.bus_stop.store(true, Ordering::Relaxed);
            }
            controls.remove(&bus);
        }
        Ok(())
    }

    fn broker_configs(&self) -> Option<Vec<SourceConfig>> {
        // Report the mappings in force, not the pre-connect guess: this is what
        // the session graph draws its bus handles from, and showing a bus the
        // session is not carrying (or hiding one it is) is the bug this whole
        // reconciliation exists to fix.
        Some(
            self.sources
                .iter()
                .zip(self.effective_mappings())
                .map(|(source, bus_mappings)| SourceConfig {
                    bus_mappings,
                    ..source.clone()
                })
                .collect(),
        )
    }

    fn pause_source_polling(&self, profile_id: &str) -> Result<(), String> {
        self.pause_source(profile_id)
    }

    fn paused_source_profile_ids(&self) -> Vec<String> {
        let Ok(flags) = self.source_pause_flags.lock() else {
            return vec![];
        };
        let mut paused: Vec<String> = flags
            .iter()
            .filter(|(_, flag)| flag.load(Ordering::Relaxed))
            .map(|(profile_id, _)| profile_id.clone())
            .collect();
        // A HashMap's order is arbitrary; the roster diffs this list to decide
        // whether a session entry changed, so it has to be stable.
        paused.sort();
        paused
    }

    fn resume_source_polling(&self, profile_id: &str) -> Result<(), String> {
        self.resume_source(profile_id)
    }

    fn bus_statuses(&self) -> Vec<BusStatus> {
        self.bus_statuses.buses()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::io::Protocol;

    fn serial(framing: &str, emit_raw_bytes: bool) -> SourceConfig {
        SourceConfig {
            profile_kind: "serial".into(),
            serial: SerialOverrides {
                framing_encoding: Some(crate::io::types::framing_named(framing)),
                emit_raw_bytes: Some(emit_raw_bytes),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn set_framing(encoding: &str, emit_raw_bytes: bool) -> SetFramingRequest {
        SetFramingRequest {
            encoding: crate::io::types::framing_named(encoding),
            frame_id_start_byte: None,
            frame_id_bytes: None,
            frame_id_big_endian: true,
            source_address_start_byte: None,
            source_address_bytes: None,
            source_address_big_endian: true,
            min_frame_length: 0,
            emit_raw_bytes,
            modbus: None,
        }
    }

    /// Live changes by position in `sources`, each source named for its position.
    fn streams(sources: &[SourceConfig], live: &[(usize, SetFramingRequest)]) -> (bool, bool) {
        let sources: Vec<_> = sources
            .iter()
            .enumerate()
            .map(|(idx, s)| SourceConfig { profile_id: idx.to_string(), ..s.clone() })
            .collect();
        let live = live.iter().map(|(idx, req)| (idx.to_string(), req.clone())).collect();
        let s = data_streams(&sources, &live);
        (s.rx_frames, s.rx_bytes)
    }

    #[test]
    fn a_serial_source_streams_what_its_config_says() {
        assert_eq!(streams(&[serial("raw", true)], &[]), (false, true));
        assert_eq!(streams(&[serial("slip", false)], &[]), (true, false));
        assert_eq!(streams(&[serial("slip", true)], &[]), (true, true));
    }

    #[test]
    fn a_live_framing_change_moves_both_streams() {
        let framed_only = [serial("slip", false)];
        assert_eq!(streams(&framed_only, &[(0, set_framing("delimiter", true))]), (true, true));
        assert_eq!(streams(&framed_only, &[(0, set_framing("raw", true))]), (false, true));

        let raw = [serial("raw", true)];
        assert_eq!(streams(&raw, &[(0, set_framing("slip", false))]), (true, false));
    }

    #[test]
    fn a_live_change_applies_only_to_its_own_source() {
        let sources = [serial("slip", false), serial("raw", true)];
        assert_eq!(streams(&sources, &[(0, set_framing("raw", false))]), (false, true));
    }

    #[test]
    fn a_non_serial_source_always_frames_and_never_streams_bytes() {
        let can = SourceConfig { profile_kind: "gvret_tcp".into(), ..Default::default() };
        assert_eq!(streams(&[can], &[]), (true, false));
    }

    #[test]
    fn a_virtual_device_streams_bytes_only_when_its_traffic_is_serial() {
        let virtual_device = |protocol| SourceConfig {
            profile_kind: "virtual".into(),
            bus_mappings: vec![BusMapping::default().with_protocol(protocol)],
            ..Default::default()
        };
        assert_eq!(streams(&[virtual_device(Protocol::Serial)], &[]), (false, true));
        assert_eq!(streams(&[virtual_device(Protocol::Can)], &[]), (true, false));
    }

    /// A broker on one RS485 line with non-stock RTU settings, and the framing an open would use.
    fn rtu_line(session_id: &str) -> (IOBroker, wslib_wiretap_catalogue::FramingEncoding) {
        let profile = crate::settings::IOProfile {
            id: "rtu-line".into(),
            name: "RS485".into(),
            kind: "serial".into(),
            connection: [
                ("port".to_string(), "/dev/ttyUSB0".into()),
                ("framing_encoding".to_string(), "raw".into()),
                ("modbus_validate_crc".to_string(), false.into()),
                ("modbus_vendor_functions".to_string(), "0x41 0x42".into()),
            ]
            .into(),
            preferred_catalog: None,
            ephemeral: false,
        };
        let source = SourceConfig {
            profile_id: profile.id.clone(),
            profile_kind: profile.kind.clone(),
            bus_mappings: crate::sessions::profile_bus_mappings(&profile),
            serial: SerialOverrides {
                modbus_device_address: Some(7),
                ..Default::default()
            },
            ..Default::default()
        };
        let opened = crate::io::profile::SerialSourceConfig::from_profile(
            &profile,
            &SerialOverrides {
                framing_encoding: Some(FramingMode::ModbusRtu),
                ..source.serial.clone()
            },
        )
        .unwrap()
        .framing_encoding;
        let profiles: ProfileLoader = Arc::new(move || Ok(vec![profile.clone()]));
        (IOBroker::single_source(profiles, session_id.into(), source).unwrap(), opened)
    }

    /// The framing a live switch to RTU sends down the line's control channel.
    fn live_rtu_switch(broker: &IOBroker) -> wslib_wiretap_catalogue::FramingEncoding {
        let (control, received) = std::sync::mpsc::sync_channel(1);
        broker.control_channels.lock().unwrap().insert("rtu-line".into(), control);
        broker.set_framing(set_framing("modbus_rtu", true)).unwrap();
        let req = received.try_recv().unwrap();
        wslib_wiretap_catalogue::FramingEncoding::from_mode(req.encoding, req.modbus.as_ref())
    }

    #[test]
    fn a_live_switch_to_rtu_frames_with_the_settings_an_open_would() {
        let (broker, opened) = rtu_line("live-rtu-switch");
        assert_eq!(live_rtu_switch(&broker), opened);
    }

    #[test]
    fn a_re_added_source_switches_to_rtu_with_its_own_settings() {
        let (mut broker, opened) = rtu_line("live-rtu-switch-readded");
        let (merge_cmd_tx, _merge_cmds) = mpsc::unbounded_channel();
        *broker.merge_cmd_tx.lock().unwrap() = Some(merge_cmd_tx);
        let mappings = broker.sources[0].bus_mappings.clone();
        broker.update_source_bus_mappings("rtu-line", mappings).unwrap();

        assert_eq!(live_rtu_switch(&broker), opened);
    }

    #[test]
    fn a_virtual_device_takes_raw_bytes_only_when_its_traffic_is_serial() {
        let device = SourceConfig { profile_kind: "virtual".into(), ..Default::default() };
        let takes = |protocol| device.transmits_raw_bytes_on(&BusMapping::default().with_protocol(protocol));
        assert!(takes(Protocol::Serial));
        assert!(!takes(Protocol::Can));
    }
}

#[cfg(test)]
mod bus_status_tests {
    use super::*;
    use crate::io::bus_status::BusErrorState;
    use std::time::Duration;

    fn virtual_device(session_id: &str) -> IOBroker {
        let profile = crate::settings::IOProfile {
            id: format!("{session_id}-device"),
            name: "Virtual".into(),
            kind: "virtual".into(),
            connection: [
                ("traffic_type".to_string(), "can".into()),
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
        IOBroker::single_source(profiles, session_id.into(), config).unwrap()
    }

    async fn settles(broker: &IOBroker, expected: &[BusStatus]) {
        for _ in 0..100 {
            if broker.bus_statuses() == expected {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(broker.bus_statuses(), expected);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_bus_report_is_session_state_until_its_source_reconnects_or_the_session_stops() {
        let mut broker = virtual_device("bus_status_held");
        broker.start().await.unwrap();
        let passive = BusStatus {
            bus: 4,
            state: BusErrorState::Passive,
            no_ack: true,
            tx_errors: Some(136),
            rx_errors: None,
        };
        let report = || SourceMessage::BusState(0, passive.clone(), 3);

        broker.tx.send(report()).await.unwrap();
        settles(&broker, std::slice::from_ref(&passive)).await;

        let reconnected = SourceMessage::Connected(0, "gs_usb".into(), "0:5".into(), Some(1));
        broker.tx.send(reconnected).await.unwrap();
        settles(&broker, &[]).await;

        broker.tx.send(report()).await.unwrap();
        settles(&broker, std::slice::from_ref(&passive)).await;
        broker.stop().await.unwrap();
        assert_eq!(broker.bus_statuses(), []);
    }
}

#[cfg(test)]
mod hot_remove_tests {
    use super::*;
    use crate::io::types::{transmit_channel, ControlSender, TransmitSender};
    use crate::settings::IOProfile;
    use std::time::Duration;

    #[tokio::test(flavor = "multi_thread")]
    async fn a_transmit_reaches_its_own_source_after_another_is_removed() {
        let devices = ["a", "b", "c"].map(|id| virtual_profile(id, "can"));
        let sources = devices
            .iter()
            .zip(0..)
            .map(|(p, bus)| (p.clone(), source(p, "virtual", bus)))
            .collect();
        let mut broker = started("hot-remove-transmit", sources).await;
        let ((b, _b_rx), (c, _c_rx)) = (transmit_channel(), transmit_channel());
        broker.tx.send(SourceMessage::TransmitReady(1, b.clone())).await.unwrap();
        broker.tx.send(SourceMessage::TransmitReady(2, c.clone())).await.unwrap();
        let stand_ins = [("b", &b), ("c", &c)];
        until(|| reached(&broker, 2, &stand_ins) == Ok("c")).await;

        remove(&mut broker, "a").await;

        assert_eq!(reached(&broker, 2, &stand_ins), Ok("c"));
        assert_eq!(reached(&broker, 1, &stand_ins), Ok("b"));
        broker.stop().await.unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_live_framing_change_is_credited_to_its_own_source_after_another_is_removed() {
        let other = virtual_profile("bytes", "serial");
        let mut broker = started(
            "hot-remove-framing",
            vec![(other.clone(), source(&other, "virtual", 1)), serial_line("line")],
        )
        .await;
        let _control = control_ready(&broker, 1).await;
        remove(&mut broker, "bytes").await;

        broker.set_framing(raw_with_bytes()).unwrap();

        assert_eq!(streams(&broker), (false, true));
        broker.stop().await.unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_re_added_source_reports_the_framing_it_was_reopened_with() {
        let mut broker = started("readd-framing", vec![serial_line("line")]).await;
        let _control = control_ready(&broker, 0).await;
        broker.set_framing(raw_with_bytes()).unwrap();

        let mappings = broker.sources[0].bus_mappings.clone();
        broker.update_source_bus_mappings("line", mappings).unwrap();

        assert_eq!(streams(&broker), (true, false));
        broker.stop().await.unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_removed_source_is_sent_no_framing_change() {
        let (first, second) = (serial_line("first"), serial_line("second"));
        let mut broker = started("hot-remove-control", vec![first, second]).await;
        let removed = control_ready(&broker, 0).await;
        remove(&mut broker, "first").await;

        let _ = broker.set_framing(raw_with_bytes());

        assert!(removed.try_recv().is_err(), "the removed source's reader was sent the change");
        assert!(broker.control_channels.lock().unwrap().is_empty());
        broker.stop().await.unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_virtual_bus_change_with_no_virtual_source_left_is_refused() {
        let device = virtual_profile("device", "can");
        let mut broker = started("no-virtual-left", vec![(device.clone(), source(&device, "virtual", 0))]).await;
        remove(&mut broker, "device").await;

        let refusal = Err("No virtual sources in this session".to_string());
        assert_eq!(broker.add_virtual_bus(1, "can".into(), 1.0), refusal);
        assert_eq!(broker.remove_virtual_bus(0), refusal);
        broker.stop().await.unwrap();
    }

    fn virtual_profile(id: &str, traffic_type: &str) -> IOProfile {
        IOProfile {
            id: id.into(),
            name: id.into(),
            kind: "virtual".into(),
            connection: serde_json::from_value(serde_json::json!({
                "traffic_type": traffic_type,
                "interfaces": [{ "bus": 0, "signal_generator": false, "frame_rate_hz": 1.0 }],
            }))
            .unwrap(),
            preferred_catalog: None,
            ephemeral: true,
        }
    }

    fn source(profile: &IOProfile, kind: &str, output_bus: u8) -> SourceConfig {
        let mut bus_mappings = crate::sessions::profile_bus_mappings(profile);
        bus_mappings[0].output_bus = output_bus;
        SourceConfig {
            profile_id: profile.id.clone(),
            profile_kind: kind.into(),
            bus_mappings,
            ..Default::default()
        }
    }

    /// A serial line whose reader is a virtual device, so it runs without a port.
    fn serial_line(id: &str) -> (IOProfile, SourceConfig) {
        let profile = virtual_profile(id, "serial");
        let mut source = source(&profile, "serial", 0);
        source.serial.framing_encoding = Some(crate::io::types::framing_named("slip"));
        source.serial.emit_raw_bytes = Some(false);
        (profile, source)
    }

    async fn started(session_id: &str, sources: Vec<(IOProfile, SourceConfig)>) -> IOBroker {
        let (profiles, sources): (Vec<_>, Vec<_>) = sources.into_iter().unzip();
        let count = sources.len();
        let loader: ProfileLoader = Arc::new(move || Ok(profiles.clone()));
        let mut broker = IOBroker::new(loader, session_id.into(), sources).unwrap();
        broker.start().await.unwrap();
        until(|| broker.transmit_channels.lock().unwrap().len() == count).await;
        broker
    }

    async fn until(done: impl Fn() -> bool) {
        for _ in 0..200 {
            if done() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("timed out");
    }

    async fn remove(broker: &mut IOBroker, profile_id: &str) {
        let before = broker.transmit_channels.lock().unwrap().len();
        broker.remove_source_hot(profile_id).unwrap();
        until(|| broker.transmit_channels.lock().unwrap().len() == before - 1).await;
    }

    async fn control_ready(
        broker: &IOBroker,
        merge_idx: usize,
    ) -> std::sync::mpsc::Receiver<SetFramingRequest> {
        let (control, received): (ControlSender, _) = std::sync::mpsc::sync_channel(8);
        broker.tx.send(SourceMessage::ControlReady(merge_idx, control)).await.unwrap();
        until(|| !broker.control_channels.lock().unwrap().is_empty()).await;
        received
    }

    fn reached<'a>(
        broker: &IOBroker,
        bus: u8,
        channels: &[(&'a str, &TransmitSender)],
    ) -> Result<&'a str, String> {
        let frame = CanTransmitFrame {
            frame_id: 0x100,
            data: vec![1],
            bus,
            is_extended: false,
            is_fd: false,
            is_brs: false,
            is_rtr: false,
        };
        let pending = broker.pending_can_transmit(&frame)?;
        channels
            .iter()
            .find(|(_, tx)| pending.tx.same_channel(tx))
            .map(|(name, _)| *name)
            .ok_or_else(|| "a channel of no stand-in".into())
    }

    fn raw_with_bytes() -> SetFramingRequest {
        SetFramingRequest {
            encoding: FramingMode::Raw,
            frame_id_start_byte: None,
            frame_id_bytes: None,
            frame_id_big_endian: true,
            source_address_start_byte: None,
            source_address_bytes: None,
            source_address_big_endian: true,
            min_frame_length: 0,
            emit_raw_bytes: true,
            modbus: None,
        }
    }

    fn streams(broker: &IOBroker) -> (bool, bool) {
        let streams = broker.capabilities().data_streams;
        (streams.rx_frames, streams.rx_bytes)
    }
}

#[cfg(test)]
mod raw_bytes_route_tests {
    use super::*;
    use crate::io::types::transmit_channel;
    use crate::io::Protocol;

    /// Which source raw bytes reach, asked often enough to catch an arbitrary pick.
    fn sources_reached(sources: &[(&str, &str, u8, Protocol)]) -> Vec<String> {
        let configs = sources
            .iter()
            .map(|&(id, kind, output_bus, protocol)| SourceConfig {
                profile_id: id.to_string(),
                profile_kind: kind.to_string(),
                bus_mappings: vec![BusMapping { output_bus, ..Default::default() }.with_protocol(protocol)],
                ..Default::default()
            })
            .collect();
        let broker = IOBroker::new(Arc::new(|| Ok(Vec::new())), "raw-bytes-route".into(), configs).unwrap();
        let mut receivers = Vec::new();
        for (id, ..) in sources {
            let (tx, rx) = transmit_channel();
            broker.transmit_channels.lock().unwrap().insert(id.to_string(), tx);
            receivers.push((id.to_string(), rx));
        }
        let mut reached = std::collections::BTreeSet::new();
        for _ in 0..50 {
            broker.transmit_raw_bytes(b"hi").unwrap();
            reached.extend(receivers.iter_mut().filter_map(|(id, rx)| rx.try_recv().ok().map(|_| id.clone())));
        }
        reached.into_iter().collect()
    }

    #[test]
    fn raw_bytes_go_to_the_lowest_output_bus() {
        let sources = [
            ("third", "serial", 3, Protocol::Serial),
            ("first", "serial", 1, Protocol::Serial),
            ("second", "virtual", 2, Protocol::Serial),
        ];
        assert_eq!(sources_reached(&sources), ["first"]);
    }

    #[test]
    fn raw_bytes_never_go_to_a_framelink_can_bus() {
        let sources = [
            ("can-only", "framelink", 0, Protocol::Can),
            ("rs485", "framelink", 1, Protocol::Serial),
        ];
        assert_eq!(sources_reached(&sources), ["rs485"]);
    }
}

#[cfg(test)]
mod rtr_capability_tests {
    use super::*;

    fn offers_rtr(kinds: &[&str]) -> bool {
        let sources = kinds
            .iter()
            .zip(0..)
            .map(|(kind, output_bus)| SourceConfig {
                profile_id: kind.to_string(),
                profile_kind: kind.to_string(),
                bus_mappings: vec![BusMapping { output_bus, ..Default::default() }],
                ..Default::default()
            })
            .collect();
        IOBroker::new(Arc::new(|| Ok(Vec::new())), "rtr-offer".into(), sources).unwrap().capabilities().supports_rtr
    }

    #[test]
    fn rtr_is_offered_only_when_a_source_can_send_it() {
        let offered: Vec<&str> = ["framelink", "gs_usb", "gvret_tcp", "gvret_usb", "slcan", "socketcan", "virtual"]
            .into_iter()
            .filter(|kind| offers_rtr(&[kind]))
            .collect();
        assert_eq!(offered, ["gs_usb", "slcan", "socketcan", "virtual"]);
        assert!(offers_rtr(&["gvret_tcp", "slcan"]));
    }
}

#[cfg(test)]
mod failed_start_tests {
    use super::*;

    #[tokio::test(flavor = "multi_thread")]
    async fn a_failed_modbus_tcp_open_leaves_no_capture() {
        let closed_port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let profile = crate::settings::IOProfile {
            id: "unreachable-modbus".into(),
            name: "Unreachable".into(),
            kind: "modbus_tcp".into(),
            connection: serde_json::from_value(serde_json::json!({ "host": "127.0.0.1", "port": closed_port, "unit_id": 1 }))
                .unwrap(),
            preferred_catalog: None,
            ephemeral: true,
        };
        let poll = serde_json::from_value(serde_json::json!({
            "register_type": "holding", "start_register": 0, "count": 1, "interval_ms": 1000, "frame_id": 1,
        }))
        .unwrap();
        let config = SourceConfig {
            profile_id: profile.id.clone(),
            profile_kind: profile.kind.clone(),
            bus_mappings: crate::sessions::profile_bus_mappings(&profile),
            modbus_polls: Some(vec![poll]),
            ..Default::default()
        };
        let session_id = "failed-modbus-open";
        let profiles: ProfileLoader = Arc::new(move || Ok(vec![profile.clone()]));
        let mut broker = IOBroker::single_source(profiles, session_id.into(), config).unwrap();

        assert!(broker.start().await.is_err());
        assert_eq!(capture_store::list_captures().iter().filter(|c| c.name == session_id).count(), 0);
    }
}
