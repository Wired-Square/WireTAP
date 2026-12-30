// Copyright 2026 Wired Square Pty Ltd

use std::collections::hash_map::Entry;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, RwLock};

use once_cell::sync::Lazy;

use crate::capture_store::CaptureKind;
use crate::dashboard_history::History;
use crate::io::post_session::StreamEndedInfo;
use crate::io::{FrameMessage, IOState, PlaybackPosition};
use crate::ws::protocol::{self, MsgType};
use crate::capture_inventory::FrameInventoryMsg;
use crate::ws::server::{ws_server, WsServer};
use crate::ws::decoded::{
    ChecksumVerdict, DecodedFrameMsg, DecodedHeaderField, DecodedMirrorVerdict, DecodedMuxSelector,
    DecodedSignalValue, DecodedSignalsEntry, UnroutedFrameMsg, UnroutedKind,
};
use crate::ws::tunnel_signals::{self, DecodedTunnelMessage};
use crate::ws::uds_tunnel::{self, UdsHeard, UdsTunnels};
use wiretap_analysis::FrameKey;

// ============================================================================
// Frame offset tracking
// ============================================================================

/// Tracks how many frames have been sent over WS per session.
static FRAME_OFFSETS: Lazy<RwLock<HashMap<String, usize>>> =
    Lazy::new(|| RwLock::new(HashMap::new()));

/// Held from reading a session's offset to sending what it covers: a live batch
/// straddling an attach's backlog, which replaces Modbus rows, would be lost or doubled.
static DELIVERY_LOCKS: Lazy<Mutex<HashMap<String, Arc<Mutex<()>>>>> =
    Lazy::new(|| Mutex::new(HashMap::new()));

fn delivery_lock(session_id: &str) -> Arc<Mutex<()>> {
    DELIVERY_LOCKS
        .lock()
        .map(|mut locks| locks.entry(session_id.to_string()).or_default().clone())
        .unwrap_or_default()
}

/// Catalogues attached to sessions for live decode. When a session has one,
/// [`send_new_frames`] also decodes the batch (once, in Rust) and pushes a
/// `DecodedSignals` message — raw `FrameData` still flows for the apps that
/// need bytes. `Arc` so we decode outside the lock. Keyed by session id. The
/// stored path (when known) is the session's authoritative decoder path, which
/// the frontend mirrors one-way via `ActiveSessionInfo.catalog_path`.
static ATTACHED_CATALOGS: Lazy<
    RwLock<HashMap<String, (Option<String>, Arc<wslib_wiretap_catalogue::Catalogue>)>>,
> = Lazy::new(|| RwLock::new(HashMap::new()));

/// Live `mirror_of` comparison state, one tracker per session. Built from the
/// catalogue at attach and dropped at detach, so a verdict — and the inherited
/// byte set behind it — can never outlive the catalogue that produced it.
/// Sessions whose catalogue declares no comparable mirrors get no entry.
///
/// `Arc<Mutex<_>>` for the same reason `ATTACHED_CATALOGS` holds an `Arc`: the
/// per-batch work happens outside the map's lock, so one session's frame batch
/// never blocks another's.
type SharedMirrorTracker = Arc<Mutex<wslib_wiretap_catalogue::MirrorTracker>>;
static MIRROR_TRACKERS: Lazy<RwLock<HashMap<String, SharedMirrorTracker>>> =
    Lazy::new(|| RwLock::new(HashMap::new()));

/// How a session's serial port is RTU-framed, for the `interpret` path below.
///
/// The framer's device-address filter needs no repeating here — it already
/// rejected what it rejected. The vendor list does: `interpret` refuses an
/// unmodelled function code outright, so without the same declaration a vendor
/// message would be framed on the wire and then dropped before the Modbus tab.
/// One filter is subtractive, the other additive.
static SERIAL_RTU_OPTIONS: Lazy<RwLock<HashMap<String, wslib_wiretap_catalogue::RtuSettings>>> =
    Lazy::new(|| RwLock::new(HashMap::new()));

/// Publish how a serial session is framed. Called when the source resolves its
/// framing, which may be before or after the catalogue is attached.
pub fn set_serial_rtu_options(session_id: &str, mut options: wslib_wiretap_catalogue::RtuSettings) {
    // Dropped on the way in, so the invariant holds by construction rather than
    // being restored at every read.
    options.device_address = None;
    if let Ok(mut m) = SERIAL_RTU_OPTIONS.write() {
        m.insert(session_id.to_string(), options);
    }
}

/// Reassembly state for the tunnel frames a session's catalogue declares. A
/// tunnel's payloads concatenate into a byte stream, so unlike every other
/// decode this one is order-dependent and cannot be re-run over frames it has
/// already seen — [`reset_tunnels`] exists for exactly the moments where that
/// would happen.
///
/// Held and locked like [`MIRROR_TRACKERS`], for the same reason: the per-batch
/// work happens outside the map's lock.
struct SessionTunnels {
    /// The Modbus RTU tunnels the catalogue declares, by frame id. Immutable
    /// after attach, so it sits outside the lock — a non-tunnel frame costs one
    /// lookup, no mutex.
    declared: HashMap<u32, wslib_wiretap_catalogue::FrameTunnel>,
    /// Live reassembly, one buffer per **(bus, frame id)**.
    ///
    /// Per bus, not per id: a multi-bus capture carries the same tunnel id on
    /// each bus, and those are separate serial lines. Sharing one buffer
    /// corrupts whichever messages happen to interleave — on a two-bus SBR
    /// capture (1497 frames of 0x1E0 across two buses) it loses 3 of 499
    /// responses, where a buffer per bus recovers all 499 and leaves no
    /// unconsumed bytes.
    active: Mutex<HashMap<(u8, u32), wslib_modbus::ModbusRtuStream>>,
    /// The same, for a serial port that is already RTU-framed — one stream per
    /// bus. `Some` only when the attached catalogue is a Modbus one, which is
    /// what says these frames are Modbus messages rather than some other
    /// serial framing that happens to parse as one.
    ///
    /// Nothing is reassembled here: the reader framed the port, so each frame
    /// is one whole message and `interpret` reads it as such. The stream is
    /// still per-session state, because pairing a read response with the
    /// register address it answers needs the request that came before it.
    serial: Option<Mutex<HashMap<u8, wslib_modbus::ModbusRtuStream>>>,
    /// The stamp of the last request per (bus, masked id, device, function). An
    /// unanswered request is superseded by the next rather than queued.
    requests: Mutex<HashMap<(u8, u32, u8, u8), u64>>,
    /// The ISO-TP tunnels. Apart from `declared`: no ISO-TP frame may reach the
    /// Modbus RTU reassembler.
    uds: UdsTunnels,
}

impl SessionTunnels {
    fn new(
        declared: HashMap<u32, wslib_wiretap_catalogue::FrameTunnel>,
        modbus_catalog: bool,
        uds: UdsTunnels,
    ) -> Self {
        Self {
            declared,
            active: Mutex::new(HashMap::new()),
            serial: modbus_catalog.then(|| Mutex::new(HashMap::new())),
            requests: Mutex::new(HashMap::new()),
            uds,
        }
    }

    fn carries(&self, frame: &FrameMessage, masked_id: u32) -> bool {
        frame.protocol == "can"
            && !frame.is_rtr
            && (self.declared.contains_key(&masked_id) || self.uds.carries(frame))
    }

    /// Microseconds since the request a response answers; records a request.
    fn latency_us(
        &self,
        bus: u8,
        masked_id: u32,
        msg: &wslib_modbus::ModbusRtuMessage,
        t: u64,
    ) -> Option<u64> {
        let mut requests = self.requests.lock().ok()?;
        // An exception response carries its request's function code with the high bit set.
        let key = (bus, masked_id, msg.device_address, msg.function & 0x7F);
        match msg.direction {
            wslib_modbus::Direction::Request => {
                requests.insert(key, t);
                None
            }
            wslib_modbus::Direction::Response => {
                requests.get(&key).map(|sent| t.saturating_sub(*sent))
            }
        }
    }
}

type SharedTunnels = Arc<SessionTunnels>;
static TUNNEL_DECODERS: Lazy<RwLock<HashMap<String, SharedTunnels>>> =
    Lazy::new(|| RwLock::new(HashMap::new()));

/// Attach a parsed catalogue to a session, enabling the decoded stream. `path` is
/// the source file path when known — the authoritative decoder path for the session.
pub fn attach_catalog(session_id: &str, path: Option<String>, catalog: wslib_wiretap_catalogue::Catalogue) {
    let tracker = wslib_wiretap_catalogue::MirrorTracker::new(&catalog);
    let declared: HashMap<u32, wslib_wiretap_catalogue::FrameTunnel> = catalog
        .bus_frames()
        .filter_map(|f| Some((f.frame_id, f.tunnel.clone()?)))
        .filter(|(_, t)| t.protocol == wslib_wiretap_catalogue::TunnelProtocol::ModbusRtu)
        .collect();
    let modbus_catalog = matches!(catalog.protocol, wslib_wiretap_catalogue::Protocol::Modbus);
    let uds = UdsTunnels::new(&catalog);
    // Catalogue first, then tracker: a batch landing between the two writes
    // should see the old pair, not a new tracker judging against the old
    // catalogue.
    if let Ok(mut m) = ATTACHED_CATALOGS.write() {
        m.insert(session_id.to_string(), (path, Arc::new(catalog)));
    }
    if let Ok(mut m) = MIRROR_TRACKERS.write() {
        // Replace wholesale: re-attaching is how the decoder rebinds a changed
        // catalogue, and the old verdicts describe a catalogue that is gone.
        if tracker.is_empty() {
            m.remove(session_id);
        } else {
            m.insert(session_id.to_string(), Arc::new(Mutex::new(tracker)));
        }
    }
    if let Ok(mut m) = TUNNEL_DECODERS.write() {
        // Replaced wholesale for the same reason as the mirror tracker: a
        // half-reassembled message describes a catalogue that is gone.
        if declared.is_empty() && !modbus_catalog && uds.is_empty() {
            m.remove(session_id);
        } else {
            let tunnels = SessionTunnels::new(declared, modbus_catalog, uds);
            m.insert(session_id.to_string(), Arc::new(tunnels));
        }
    }
}

fn mirror_tracker(session_id: &str) -> Option<SharedMirrorTracker> {
    MIRROR_TRACKERS
        .read()
        .ok()
        .and_then(|m| m.get(session_id).cloned())
}

fn tunnel_decoders(session_id: &str) -> Option<SharedTunnels> {
    TUNNEL_DECODERS
        .read()
        .ok()
        .and_then(|m| m.get(session_id).cloned())
}

/// Drop every tunnel's part-reassembled message. Call wherever the frame stream
/// restarts or rewinds — a tunnel fed the same bytes twice, or fed a jump in the
/// middle of a message, desyncs and takes a message or two to recover.
fn reset_tunnels(session_id: &str) {
    if let Some(tunnels) = tunnel_decoders(session_id) {
        if let Ok(mut active) = tunnels.active.lock() {
            // Dropped, not emptied in place: a bus that no longer appears
            // should not keep a buffer, and the next frame on one that does
            // rebuilds it.
            active.clear();
        }
        // The serial streams hold no part-reassembled bytes, but they do hold
        // the outstanding request a read response is paired against, which is
        // just as stale after a rewind.
        if let Some(Ok(mut streams)) = tunnels.serial.as_ref().map(|s| s.lock()) {
            streams.clear();
        }
        if let Ok(mut requests) = tunnels.requests.lock() {
            requests.clear();
        }
        tunnels.uds.reset();
    }
}

/// Detach a session's catalogue (decoded stream stops). Called explicitly, on
/// final unsubscribe and when the session is destroyed.
pub fn detach_catalog(session_id: &str) {
    if let Ok(mut m) = ATTACHED_CATALOGS.write() {
        m.remove(session_id);
    }
    if let Ok(mut m) = MIRROR_TRACKERS.write() {
        m.remove(session_id);
    }
    if let Ok(mut m) = TUNNEL_DECODERS.write() {
        m.remove(session_id);
    }
    if let Ok(mut m) = SERIAL_RTU_OPTIONS.write() {
        m.remove(session_id);
    }
}

pub(crate) fn attached_catalog(session_id: &str) -> Option<Arc<wslib_wiretap_catalogue::Catalogue>> {
    ATTACHED_CATALOGS
        .read()
        .ok()
        .and_then(|m| m.get(session_id).map(|(_, cat)| cat.clone()))
}

/// The catalogue attached to the session streaming into `capture_id`, with its
/// path when known.
pub(crate) fn capture_catalog(
    capture_id: &str,
) -> Option<(Option<String>, Arc<wslib_wiretap_catalogue::Catalogue>)> {
    // Cloned out first: the capture registry's lock is never taken under this one.
    let attached: Vec<_> = ATTACHED_CATALOGS
        .read()
        .ok()?
        .iter()
        .map(|(session, entry)| (session.clone(), entry.clone()))
        .collect();
    attached
        .into_iter()
        .find(|(session, _)| {
            crate::capture_store::get_session_frame_capture_id(session).as_deref()
                == Some(capture_id)
        })
        .map(|(_, entry)| entry)
}

/// The source file path of the catalogue attached to `session_id`, if known.
/// Authoritative for the frontend (surfaced via `ActiveSessionInfo.catalog_path`).
pub fn attached_catalog_path(session_id: &str) -> Option<String> {
    ATTACHED_CATALOGS
        .read()
        .ok()
        .and_then(|m| m.get(session_id).and_then(|(path, _)| path.clone()))
}

/// Result of running a frame batch through the session's mirror tracker: the
/// batch-final verdict per mirror, keyed as [`MirrorTracker::frame_key`] keys a frame.
///
/// [`MirrorTracker::frame_key`]: wslib_wiretap_catalogue::MirrorTracker::frame_key
struct MirrorVerdicts {
    tracker: SharedMirrorTracker,
    by_key: HashMap<FrameKey, wslib_wiretap_catalogue::MirrorVerdict>,
}

impl MirrorVerdicts {
    fn get(&self, f: &FrameMessage) -> Option<&wslib_wiretap_catalogue::MirrorVerdict> {
        if self.by_key.is_empty() {
            return None;
        }
        let key = self.tracker.lock().ok()?.frame_key(mirror_key(f)?);
        self.by_key.get(&key)
    }
}

/// `f` as the mirror tracker knows it, or `None` off CAN: only a CAN frame can be a
/// mirror, and another protocol's id can equal a CAN one.
fn mirror_key(f: &FrameMessage) -> Option<FrameKey> {
    is_can(f).then(|| FrameKey::new(f.frame_id, f.is_extended))
}

fn is_can(f: &FrameMessage) -> bool {
    matches!(f.protocol.as_str(), "can" | "canfd")
}

/// Run a frame batch through the session's mirror tracker and collect the
/// resulting verdicts.
///
/// Every CAN frame is observed, including the ones [`encode_decoded_batch`] goes on
/// to skip: a mirror can only be judged when its source is seen too, and the
/// source may carry no signals the UI has asked for. Reading the verdicts back
/// costs one entry per mirror, not one per frame.
fn mirror_verdicts(session_id: &str, frames: &[FrameMessage]) -> Option<MirrorVerdicts> {
    let shared = mirror_tracker(session_id)?;
    let by_key = {
        let mut tracker = shared.lock().ok()?;
        for (key, f) in frames.iter().filter_map(|f| Some((mirror_key(f)?, f))) {
            let seconds = f.timestamp_us as f64 / 1_000_000.0;
            tracker.observe(key, &f.bytes, seconds);
        }
        tracker.verdicts().collect()
    };
    Some(MirrorVerdicts {
        tracker: shared,
        by_key,
    })
}

/// Feed one frame to its tunnels, if it has any, and return whatever messages
/// that completed. Non-tunnel frames cost a hash lookup or two.
fn feed_tunnels(
    tunnels: &SessionTunnels,
    catalog: &wslib_wiretap_catalogue::Catalogue,
    session_id: &str,
    frame: &FrameMessage,
    masked_id: u32,
) -> Vec<TunnelMessage> {
    let rtu = feed_rtu(tunnels, catalog, session_id, frame, masked_id).into_iter().map(|msg| {
        let latency = tunnels.latency_us(frame.bus, masked_id, &msg, frame.timestamp_us);
        TunnelMessage::ModbusRtu(msg, latency)
    });
    rtu.chain(tunnels.uds.feed(frame).into_iter().map(TunnelMessage::Uds)).collect()
}

/// The Modbus RTU half of [`feed_tunnels`].
///
/// `masked_id` is the catalogue-lookup id, not the raw one: a catalogue keyed
/// by message type (a `frame_id_mask`) declares its tunnel under the masked id,
/// which no raw id on the wire would ever equal.
///
/// A serial frame under a Modbus catalogue takes the other path: the port was
/// framed by the reader, so the frame is a whole message and the boundary is
/// taken as given rather than searched for. So does a `modbus_rtu` frame, one
/// whole message already, whether a live line's or an archive row.
fn feed_rtu(
    tunnels: &SessionTunnels,
    catalog: &wslib_wiretap_catalogue::Catalogue,
    session_id: &str,
    frame: &FrameMessage,
    masked_id: u32,
) -> Vec<wslib_modbus::ModbusRtuMessage> {
    let archive = frame.protocol == "modbus_rtu";
    if archive || frame.protocol == "serial" {
        let Some(serial) = tunnels.serial.as_ref() else {
            return Vec::new();
        };
        let Ok(mut streams) = serial.lock() else {
            return Vec::new();
        };
        // The device address is left open: whatever filtering the profile asked
        // for was already applied by the framer that produced this frame. The
        // vendor codes are not — see `SERIAL_RTU_OPTIONS`.
        let fallback = if archive {
            wslib_wiretap_catalogue::RtuSettings::tapped()
        } else {
            Default::default()
        };
        return streams
            .entry(frame.bus)
            .or_insert_with(|| {
                let settings = SERIAL_RTU_OPTIONS
                    .read()
                    .ok()
                    .and_then(|m| m.get(session_id).cloned())
                    .unwrap_or(fallback);
                settings.options(Some(catalog)).stream()
            })
            .interpret(&frame.bytes)
            .into_iter()
            .collect();
    }
    let Some(declared) = tunnels.declared.get(&masked_id).filter(|_| is_can(frame)) else {
        return Vec::new();
    };
    let Ok(mut active) = tunnels.active.lock() else {
        return Vec::new();
    };
    let stream = match active.entry((frame.bus, masked_id)) {
        Entry::Occupied(e) => e.into_mut(),
        Entry::Vacant(e) => match catalog.tunnel_stream(declared) {
            Some(stream) => e.insert(stream),
            None => return Vec::new(),
        },
    };
    stream.push(&frame.bytes)
}

/// How many reassembled tunnel messages one batch will render. Mirrors the
/// frontend's `MAX_TUNNEL_TRANSACTIONS`, which is all it keeps — and a backlog
/// redecode can complete tens of thousands, each ~1 KB of JSON, so without this
/// `redecode_delivered` over a long capture builds a message nobody reads.
const MAX_RENDERED_TUNNEL_MESSAGES: usize = 500;

pub(crate) enum TunnelMessage {
    /// With, for a response, the time since its request.
    ModbusRtu(wslib_modbus::ModbusRtuMessage, Option<u64>),
    Uds(UdsHeard),
}

/// Encode a frame batch against `catalog` into the `DecodedSignals` JSON
/// payload, recording what decoded into `history`. `with_unrouted` adds an entry
/// for every frame the catalogue did not decode, saying why, except a tunnel's
/// part-messages; without it only decoded frames are sent. Returns an empty vec
/// when there is nothing to send.
fn encode_decoded_batch(
    session_id: &str,
    frames: &[FrameMessage],
    catalog: &wslib_wiretap_catalogue::Catalogue,
    verdicts: Option<&MirrorVerdicts>,
    tunnels: Option<&SharedTunnels>,
    with_unrouted: bool,
    history: Option<&mut History>,
) -> Vec<u8> {
    encode_decoded_page(session_id, frames, catalog, verdicts, tunnels, with_unrouted, history, &mut 0)
}

/// [`encode_decoded_batch`] for one page of a longer run, leaving the first `unrendered`
/// completed tunnel messages out and counting them off.
#[allow(clippy::too_many_arguments)]
fn encode_decoded_page(
    session_id: &str,
    frames: &[FrameMessage],
    catalog: &wslib_wiretap_catalogue::Catalogue,
    verdicts: Option<&MirrorVerdicts>,
    tunnels: Option<&SharedTunnels>,
    with_unrouted: bool,
    mut history: Option<&mut History>,
    unrendered: &mut usize,
) -> Vec<u8> {
    let mask = wslib_wiretap_catalogue::decode::frame_id_mask(catalog);
    let masked_id = |f: &FrameMessage| mask.map_or(f.frame_id, |m| f.frame_id & m);

    // Tunnels first, over the whole batch: a payload is a slice of a byte
    // stream, so every frame must be fed in order whether or not it decodes to
    // anything — a skipped frame is a hole that desyncs everything after it.
    // Only the newest messages are then rendered, and the ring bounds what is
    // held while the rest of the batch is still being fed.
    let mut completed: VecDeque<(usize, TunnelMessage)> = VecDeque::new();
    if let Some(shared) = tunnels {
        for (i, f) in frames.iter().enumerate() {
            for message in feed_tunnels(shared, catalog, session_id, f, masked_id(f)) {
                if *unrendered > 0 {
                    *unrendered -= 1;
                    continue;
                }
                if completed.len() == MAX_RENDERED_TUNNEL_MESSAGES {
                    completed.pop_front();
                }
                completed.push_back((i, message));
            }
        }
    }

    let mut per_frame: Vec<Vec<TunnelMessage>> = frames.iter().map(|_| Vec::new()).collect();
    for (i, message) in completed {
        per_frame[i].push(message);
    }

    let mut out = Vec::new();
    for (f, tunnel_messages) in frames.iter().zip(&per_frame) {
        let with_unrouted = with_unrouted && !tunnels.is_some_and(|t| t.carries(f, masked_id(f)));
        let entry = if tunnel_messages.is_empty() && below_min_length(catalog, f) {
            with_unrouted.then(|| unrouted_entry(UnroutedKind::Short, f))
        } else {
            let verdict = verdicts.and_then(|v| v.get(f));
            decode_entry(catalog, f, verdict, tunnel_messages)
                .map(DecodedSignalsEntry::Decoded)
                .or_else(|| with_unrouted.then(|| unrouted_entry(UnroutedKind::Unmatched, f)))
        };
        if let (Some(history), Some(DecodedSignalsEntry::Decoded(decoded))) = (history.as_deref_mut(), &entry) {
            history.record_decoded(f, decoded);
        }
        out.extend(entry);
    }
    if out.is_empty() {
        return Vec::new();
    }
    serde_json::to_vec(&out).unwrap_or_default()
}

/// The catalogue's serial `min_frame_length` says this is no frame of its own.
fn below_min_length(catalog: &wslib_wiretap_catalogue::Catalogue, f: &FrameMessage) -> bool {
    catalog
        .serial
        .as_ref()
        .and_then(|s| s.min_frame_length)
        .is_some_and(|min| f.bytes.len() < min as usize)
}

fn unrouted_entry(kind: UnroutedKind, f: &FrameMessage) -> DecodedSignalsEntry<'_> {
    DecodedSignalsEntry::Unrouted(UnroutedFrameMsg {
        bus: f.bus,
        bytes: &f.bytes,
        dlc: f.dlc,
        frame_id: f.frame_id,
        is_brs: f.is_brs,
        is_esi: f.is_esi,
        is_extended: f.is_extended,
        is_fd: f.is_fd,
        is_rtr: f.is_rtr,
        kind,
        protocol: &f.protocol,
        source_address: f.source_address,
        t: f.timestamp_us,
    })
}

/// The id `catalog` knows `f` by, if any. A `modbus_rtu` row's id is its unit and
/// function, which only a serial catalogue reads, and by its own `id` field. A
/// `serial` frame's id is its extracted field, never a register.
fn catalogue_id(catalog: &wslib_wiretap_catalogue::Catalogue, f: &FrameMessage) -> Option<u32> {
    if f.protocol == "serial" && catalog.protocol == wslib_wiretap_catalogue::model::Protocol::Modbus {
        return None;
    }
    if f.protocol != wslib_wiretap_protocol::ingest::MODBUS_RTU_PROTOCOL {
        return Some(f.frame_id);
    }
    if catalog.protocol != wslib_wiretap_catalogue::model::Protocol::Serial {
        return None;
    }
    let id_field = catalog.serial.as_ref().and_then(|s| {
        Some(wslib_wiretap_catalogue::FrameIdConfig {
            start_byte: s.frame_id_start_byte?,
            num_bytes: s.frame_id_bytes? as u8,
            big_endian: s.frame_id_byte_order != Some(wslib_wiretap_catalogue::model::Endianness::Little),
        })
    });
    Some(id_field.and_then(|field| field.extract(&f.bytes)).unwrap_or(f.frame_id))
}

/// One frame's entry in the `DecodedSignals` payload, or `None` when the
/// catalogue says nothing about it or it is a remote request, which carries no
/// data to decode. Shared by the live stream and the MCP
/// `get_decoded_signals` tool, so both describe a frame alike.
pub(crate) fn decode_entry<'a>(
    catalog: &'a wslib_wiretap_catalogue::Catalogue,
    f: &'a FrameMessage,
    verdict: Option<&'a wslib_wiretap_catalogue::MirrorVerdict>,
    tunnel_messages: &'a [TunnelMessage],
) -> Option<DecodedFrameMsg<'a>> {
    if f.is_rtr {
        return None;
    }
    let id = catalogue_id(catalog, f);
    // decode_by_id applies frame_id_mask, looks up the frame, decodes
    // signals/mux, and extracts header fields (CAN id / serial bytes).
    // Defaulted, not skipped, when the catalogue has no frame for this id:
    // a serial RTU message has no frame layout of its own — its registers
    // are decoded from the message — so a frame that decoded nothing still
    // has something to render when it carried a message.
    let decoded = id
        .and_then(|id| wslib_wiretap_catalogue::decode::decode_by_id(catalog, id, &f.bytes))
        .unwrap_or_default();
    if tunnel_messages.is_empty()
        && decoded.signals.is_empty()
        && decoded.selectors.is_empty()
        && decoded.header_fields.is_empty()
    {
        return None;
    }
    let id = id.unwrap_or(f.frame_id);
    let masked_id = wslib_wiretap_catalogue::decode::frame_id_mask(catalog).map_or(id, |m| id & m);
    let mismatches = verdict.zip(catalog.frame(masked_id)).map_or_else(Vec::new, |(v, frame)| {
        mirror_mismatches(v, frame, &decoded.selectors)
    });
    let mut signals: Vec<_> = decoded
        .signals
        .into_iter()
        .enumerate()
        .map(|(i, s)| DecodedSignalValue {
            mirror_mismatch: mismatches.get(i).copied().flatten(),
            ..s.into()
        })
        .collect();
    // Messages this frame completed. They belong to the frame that finished
    // them, not the one that started them, so the UI's timestamp is when the
    // exchange was actually readable.
    let mut uds = Vec::new();
    let tunnel: Vec<_> = tunnel_messages
        .iter()
        .filter_map(|message| match message {
            TunnelMessage::ModbusRtu(msg, latency_us) => {
                let decoded = tunnel_signals::decode_message(msg, catalog);
                signals.extend(decoded.signals.into_iter().map(DecodedSignalValue::from));
                Some(DecodedTunnelMessage { latency_us: *latency_us, ..decoded.transaction })
            }
            TunnelMessage::Uds(heard) => {
                uds.push(uds_tunnel::decode(catalog, heard));
                None
            }
        })
        .collect();
    Some(DecodedFrameMsg {
        bus: f.bus,
        bytes: &f.bytes,
        checksum: catalog
            .serial
            .as_ref()
            .and_then(|s| s.checksum.as_ref())
            .and_then(|c| crate::checksums::validate_serial_checksum(c, &f.bytes))
            .map(ChecksumVerdict::from),
        dlc: f.dlc,
        frame_id: f.frame_id,
        header_fields: decoded.header_fields.into_iter().map(DecodedHeaderField::from).collect(),
        is_brs: f.is_brs,
        is_esi: f.is_esi,
        is_extended: f.is_extended,
        is_fd: f.is_fd,
        masked_frame_id: masked_id,
        mirror: verdict.map(DecodedMirrorVerdict::from),
        protocol: &f.protocol,
        selectors: decoded.selectors.into_iter().map(DecodedMuxSelector::from).collect(),
        signals,
        source_address: decoded.source_address,
        t: f.timestamp_us,
        tunnel: (!tunnel.is_empty()).then_some(tunnel),
        uds: (!uds.is_empty()).then_some(uds),
    })
}

/// Each decoded signal's mirror verdict, index-aligned with the decode: whether
/// the bytes it covers differed from the source, or `None` where the tracker
/// did not compare them — a signal the mirror declares itself, or a mux case
/// signal outside the inherited plain signals' bytes.
fn mirror_mismatches(
    verdict: &wslib_wiretap_catalogue::MirrorVerdict,
    frame: &wslib_wiretap_catalogue::Frame,
    selectors: &[wslib_wiretap_catalogue::decode::MuxSelector],
) -> Vec<Option<bool>> {
    let Some(is_valid) = verdict.is_valid else {
        return Vec::new();
    };
    let compared = wslib_wiretap_catalogue::mirror::inherited_byte_indices(frame);
    decoded_signal_defs(frame, selectors)
        .into_iter()
        .map(|def| {
            let span = byte_span(def)
                .filter(|span| def.inherited && span.clone().all(|i| compared.contains(&i)))?;
            // Per-signal crosses only once the frame has latched Mismatch.
            Some(!is_valid && span.into_iter().any(|i| verdict.mismatched_byte_indices.contains(&i)))
        })
        .collect()
}

/// The catalogue signals behind a frame's decode, in the order `decode_frame`
/// emits them: the plain signals, then each matched mux case's, outermost first.
fn decoded_signal_defs<'a>(
    frame: &'a wslib_wiretap_catalogue::Frame,
    selectors: &[wslib_wiretap_catalogue::decode::MuxSelector],
) -> Vec<&'a wslib_wiretap_catalogue::Signal> {
    let mut defs: Vec<_> = frame.signals.iter().collect();
    let mut mux = frame.mux.as_ref();
    for selector in selectors {
        let Some(case) = mux.zip(selector.matched_case.as_deref()).and_then(|(m, k)| m.cases.get(k))
        else {
            break;
        };
        defs.extend(&case.signals);
        mux = case.mux.as_deref();
    }
    defs
}

fn byte_span(signal: &wslib_wiretap_catalogue::Signal) -> Option<std::ops::RangeInclusive<usize>> {
    let (start_bit, bit_length) = (signal.start_bit?, signal.bit_length?);
    (bit_length > 0).then(|| (start_bit / 8) as usize..=((start_bit + bit_length - 1) / 8) as usize)
}

/// Read new frames from capture_store since the last send, encode as binary, and send via WS.
/// Called from signal_frames_ready at the 2Hz throttle cadence.
pub fn send_new_frames(session_id: &str) {
    let Some(server) = ws_server() else { return };
    let Some(channel) = server.channel_for_session(session_id) else { return };

    let capture_id = match crate::capture_store::get_session_frame_capture_id(session_id) {
        Some(id) => id,
        None => return,
    };

    let lock = delivery_lock(session_id);
    let _delivering = lock.lock();
    let offset = FRAME_OFFSETS
        .read()
        .ok()
        .and_then(|m| m.get(session_id).copied())
        .unwrap_or(0);

    // Check how many new frames exist before reading — avoids unbounded allocation
    let total = crate::capture_store::get_capture_count(&capture_id);
    let new_count = total.saturating_sub(offset);
    if new_count == 0 {
        return;
    }

    let frames = match crate::capture_db::wait(crate::capture_store::get_capture_frames_paginated(&capture_id, offset, new_count)) {
        Ok((frames, _, _)) if !frames.is_empty() => frames,
        Ok(_) => return,
        Err(e) => {
            tlog!("[ws] {session_id}: new frames not read, retrying on the next signal: {e}");
            return;
        }
    };

    let new_offset = offset + frames.len();

    deliver_frames(session_id, &frames);

    // Push live counts so the frontend renders Frames/Unique straight from the
    // backend (no TS-side counting). total is the capture count; unique is the
    // distinct (bus, frame_id) count maintained as frames are appended.
    send_frame_counts(server, channel, &capture_id, total);
    send_frame_inventory(server, channel, &capture_id, false);

    // Update offset — use total as a ceiling so we never fall behind a cleared capture.
    let next = new_offset.max(total);
    if let Ok(mut offsets) = FRAME_OFFSETS.write() {
        offsets.insert(session_id.to_string(), next);
    }
}

/// Push the live byte total for a session's byte capture, with the capture's id.
/// Called from signal_bytes_ready at the 2Hz throttle cadence.
///
/// Unlike frames, the bytes themselves are never sent: the frontend reads rows from the
/// capture on demand. That keeps the wire cost independent of baud rate — one small
/// message twice a second, whether the link is 9600 or 921600 — and avoids a second copy
/// of data the capture already holds durably.
pub fn send_new_bytes(session_id: &str) {
    let Some(server) = ws_server() else { return };
    let Some(channel) = server.channel_for_session(session_id) else { return };

    let capture_id = match crate::capture_store::get_session_bytes_capture_id(session_id) {
        Some(id) => id,
        None => return,
    };

    let total = crate::capture_store::get_capture_count(&capture_id);
    if total == 0 {
        return;
    }

    let counts = protocol::encode_byte_counts(total as u64, &capture_id);
    server.send_to_channel(channel, protocol::encode_message(MsgType::ByteCounts, channel, &counts));
    crate::framing::follow(session_id);
}

/// Push a session's framing state; `None` once its framing is off.
pub fn send_framing_state(session_id: &str, state: Option<&crate::framing::FramingStateMsg>) {
    send_to_session(session_id, MsgType::FramingState, || serde_json::to_vec(&state).ok());
}

/// Push the capture's inventory rows that changed since the last push; `reset` sends
/// every row, for a reader that holds nothing yet or holds a cleared capture's rows.
fn send_frame_inventory(server: &WsServer, channel: u8, capture_id: &str, reset: bool) {
    let rows = crate::capture_store::take_frame_inventory(capture_id, reset);
    if rows.is_empty() && !reset {
        return;
    }
    let Ok(payload) = serde_json::to_vec(&FrameInventoryMsg { reset, rows }) else { return };
    server.send_to_channel(channel, protocol::encode_message(MsgType::FrameInventory, channel, &payload));
}

fn send_frame_counts(server: &WsServer, channel: u8, capture_id: &str, total: usize) {
    let unique = crate::capture_store::get_capture_unique_count(capture_id);
    let counts = protocol::encode_frame_counts(total as u64, unique as u32);
    server.send_to_channel(channel, protocol::encode_message(MsgType::FrameCounts, channel, &counts));
}

/// Start a session's frame offset at the current capture length, unless a subscriber
/// already holds one, and send its whole inventory. Called on subscribe so that only frames
/// arriving after the first subscription are sent; the offset is shared by every subscriber.
pub fn reset_frame_offset(session_id: &str) {
    start_frame_offset(session_id, false);
}

/// Restart a session's frame offset at the length of its cleared or new capture, and send
/// that capture's counts and inventory.
pub fn restart_frame_offset(session_id: &str) {
    start_frame_offset(session_id, true);
}

/// Send a session's new frames capture from its start. Without a subscriber there is no
/// offset to restart, and the first subscribe sets it.
pub fn follow_new_frame_capture(session_id: &str) {
    if FRAME_OFFSETS.read().is_ok_and(|offsets| offsets.contains_key(session_id)) {
        restart_frame_offset(session_id);
    }
}

fn start_frame_offset(session_id: &str, restart: bool) {
    let capture_id = crate::capture_store::get_session_frame_capture_id(session_id);
    let count = capture_id.as_deref().map(crate::capture_store::get_capture_count).unwrap_or(0);

    let lock = delivery_lock(session_id);
    let _delivering = lock.lock();
    let starts = FRAME_OFFSETS.write().is_ok_and(|mut offsets| {
        let starts = restart || !offsets.contains_key(session_id);
        if starts {
            offsets.insert(session_id.to_string(), count);
        }
        starts
    });
    if let (Some(server), Some(capture_id)) = (ws_server(), capture_id) {
        if let Some(channel) = server.channel_for_session(session_id) {
            if restart {
                send_frame_counts(server, channel, &capture_id, count);
            }
            send_frame_inventory(server, channel, &capture_id, true);
        }
    }

    if starts {
        reset_decode_state(session_id);
    }
}

/// Drop the order-dependent decode state — mirror samples and part-built tunnel
/// messages — wherever the frame stream restarts or jumps. Without this the
/// tracker keeps its pre-clear samples and latch, so the next batch re-asserts
/// the verdict the user just cleared (and after a rewind, timestamps jump
/// backwards past the fuzz window and it can never be re-compared away).
pub fn reset_decode_state(session_id: &str) {
    if let Some(tracker) = mirror_tracker(session_id) {
        if let Ok(mut tracker) = tracker.lock() {
            tracker.reset();
        }
    }
    reset_tunnels(session_id);
    if let Some(history) = crate::dashboard_history::get(session_id) {
        if let Ok(mut history) = history.lock() {
            history.reset_toggles();
        }
    }
}

/// Clear frame offset for a session.
/// Called on unsubscribe or when the channel is released.
pub fn clear_frame_offset(session_id: &str) {
    if let Ok(mut offsets) = FRAME_OFFSETS.write() {
        offsets.remove(session_id);
    }
    if let Ok(mut locks) = DELIVERY_LOCKS.lock() {
        locks.remove(session_id);
    }
    crate::adhoc::forget_session(session_id);
}

/// Frames re-decoded per `DecodedBacklog` message.
const BACKLOG_PAGE_FRAMES: usize = 2_000;

/// Decode the frames already delivered to this session's client (everything up to the
/// current send offset) against the attached catalogue and push DecodedSignals — without
/// re-sending the FrameData. `send_new_frames` only decodes frames *past* the offset, so a
/// catalogue attached after frames were delivered (e.g. a capture replay that started
/// streaming before the decoder bound its catalogue) would otherwise leave those frames
/// undecoded. Called right after `attach_catalog`, and sent only to `conn_id`, the window
/// that attached, for `subscriber`, the app in it that attached: a `DecodedBacklog` to
/// replace what it holds with — sent even when empty, so rows from the previous catalogue
/// go too — then a `DecodedBacklogMore` per further page. Blocks; not for an async worker.
pub fn redecode_delivered(session_id: &str, conn_id: usize, subscriber: &str) {
    let Some(server) = ws_server() else { return };
    let Some(channel) = server.channel_for_session(session_id) else { return };
    let Ok(name_len) = u16::try_from(subscriber.len()) else { return };
    let mut backlog = None;
    redecode_pages(session_id, BACKLOG_PAGE_FRAMES, |decoded, first| {
        let kind = if first { MsgType::DecodedBacklog } else { MsgType::DecodedBacklogMore };
        let payload = [&name_len.to_be_bytes(), subscriber.as_bytes(), &decoded].concat();
        backlog
            .get_or_insert_with(|| server.stream_to_conn(conn_id))
            .send(protocol::encode_message(kind, channel, &payload))
    });
}

/// The backlog `page` frames at a time, each page's decode handed to `send` with whether it
/// is the first; `send` answering false stops it. The delivery lock is held throughout: the
/// tunnels, mirror verdicts and history are fed in frame order, so no newer batch may be
/// decoded, or sent, between two pages.
fn redecode_pages(session_id: &str, page: usize, mut send: impl FnMut(Vec<u8>, bool) -> bool) {
    let Some(catalog) = attached_catalog(session_id) else { return };
    let Some(capture_id) = crate::capture_store::get_session_frame_capture_id(session_id) else {
        return;
    };
    let lock = delivery_lock(session_id);
    let _delivering = lock.lock();
    let offset = FRAME_OFFSETS
        .read()
        .ok()
        .and_then(|m| m.get(session_id).copied())
        .unwrap_or(0);
    if offset == 0 {
        return; // nothing delivered yet — send_new_frames will decode going forward
    }

    // Only the newest tunnel messages are rendered, so count them all first.
    reset_tunnels(session_id);
    let tunnels = tunnel_decoders(session_id);
    let mut unrendered = 0;
    if let Some(shared) = &tunnels {
        let mask = wslib_wiretap_catalogue::decode::frame_id_mask(&catalog);
        let completed: usize = delivered_pages(&capture_id, offset, page)
            .map_while(Result::ok)
            .flatten()
            .map(|f| {
                let masked_id = mask.map_or(f.frame_id, |m| f.frame_id & m);
                feed_tunnels(shared, &catalog, session_id, &f, masked_id).len()
            })
            .sum();
        unrendered = completed.saturating_sub(MAX_RENDERED_TUNNEL_MESSAGES);
        reset_tunnels(session_id);
    }

    let shared = crate::dashboard_history::get(session_id);
    if let Some(mut history) = shared.as_ref().and_then(|h| h.lock().ok()) {
        history.drop_catalogue_series();
    }
    let mut first = true;
    for frames in delivered_pages(&capture_id, offset, page) {
        let frames = match frames {
            Ok(frames) => frames,
            Err(e) => {
                tlog!("[ws] {session_id}: delivered frames not read, the rest not re-decoded: {e}");
                break;
            }
        };
        let verdicts = mirror_verdicts(session_id, &frames);
        let mut history = shared.as_ref().and_then(|h| h.lock().ok());
        let decoded = encode_decoded_page(
            session_id,
            &frames,
            &catalog,
            verdicts.as_ref(),
            tunnels.as_ref(),
            false,
            history.as_deref_mut(),
            &mut unrendered,
        );
        drop(history);
        if (first || !decoded.is_empty()) && !send(decoded, first) {
            return;
        }
        first = false;
    }
    // Unread still sends the empty backlog, so the old catalogue's rows go.
    if first {
        send(Vec::new(), true);
    }
}

/// The first `count` frames of a capture, `page` at a time, each read under the database lock
/// on its own.
fn delivered_pages(
    capture_id: &str,
    count: usize,
    page: usize,
) -> impl Iterator<Item = Result<Vec<FrameMessage>, String>> + '_ {
    let (mut after_rowid, mut left) = (0, count);
    std::iter::from_fn(move || {
        if left == 0 {
            return None;
        }
        match crate::capture_db::wait(crate::capture_db::read_frame_chunk(capture_id, after_rowid, page.min(left))) {
            Ok(rows) => {
                after_rowid = rows.last()?.0;
                left -= rows.len();
                Some(Ok(rows.into_iter().map(|(_, frame)| frame).collect()))
            }
            Err(e) => {
                left = 0;
                Some(Err(e))
            }
        }
    })
}

/// Send a batch of frames to all WebSocket subscribers for this session.
pub fn send_frames(session_id: &str, frames: &[FrameMessage]) {
    let lock = delivery_lock(session_id);
    let _delivering = lock.lock();
    deliver_frames(session_id, frames);
}

fn deliver_frames(session_id: &str, frames: &[FrameMessage]) {
    let Some(server) = ws_server() else { return };
    let Some(channel) = server.channel_for_session(session_id) else { return };
    let shared = crate::dashboard_history::get(session_id);
    let mut history = shared.as_ref().and_then(|h| h.lock().ok());
    for (kind, payload) in frame_batch_messages(session_id, frames, history.as_deref_mut()) {
        server.send_to_channel(channel, protocol::encode_message(kind, channel, &payload));
    }
    let mask = attached_catalog(session_id).and_then(|c| wslib_wiretap_catalogue::decode::frame_id_mask(&c));
    if let Some(history) = history.as_deref_mut() {
        crate::adhoc::record(session_id, frames, mask, history);
        history.record_toggles(frames, mask);
    }
    for (conn_id, payload) in crate::adhoc::batch_messages(session_id, frames, mask, history.as_deref()) {
        server.send_to_conn(conn_id, protocol::encode_message(MsgType::AdhocSignals, channel, &payload));
    }
}

/// Live capture and playback both deliver through here, so neither can skip the decode.
fn frame_batch_messages(
    session_id: &str,
    frames: &[FrameMessage],
    history: Option<&mut History>,
) -> Vec<(MsgType, Vec<u8>)> {
    let mut messages = vec![(MsgType::FrameData, protocol::encode_frame_batch(frames))];
    if let Some(catalog) = attached_catalog(session_id) {
        let verdicts = mirror_verdicts(session_id, frames);
        let tunnels = tunnel_decoders(session_id);
        let decoded =
            encode_decoded_batch(session_id, frames, &catalog, verdicts.as_ref(), tunnels.as_ref(), true, history);
        if !decoded.is_empty() {
            messages.push((MsgType::DecodedSignals, decoded));
        }
    }
    messages
}

/// Send on a session's own channel. The payload is built only once a subscriber
/// is known to exist, so a headless session never pays for it; `None` sends nothing.
fn send_to_session<P: Into<Option<Vec<u8>>>>(session_id: &str, msg_type: MsgType, payload: impl FnOnce() -> P) {
    let Some(server) = ws_server() else { return };
    let Some(channel) = server.channel_for_session(session_id) else { return };
    let Some(payload) = payload().into() else { return };
    server.send_to_channel(channel, protocol::encode_message(msg_type, channel, &payload));
}

/// Send on the global channel, to every connected client; `None` sends nothing.
fn send_to_all<P: Into<Option<Vec<u8>>>>(msg_type: MsgType, payload: impl FnOnce() -> P) {
    let Some(server) = ws_server() else { return };
    let Some(payload) = payload().into() else { return };
    server.send_global(protocol::encode_message(msg_type, 0, &payload));
}

fn send_json_to_all<T: serde::Serialize + ?Sized>(msg_type: MsgType, value: &T) {
    send_to_all(msg_type, || serde_json::to_vec(value).ok());
}

/// Send session state change.
pub fn send_session_state(session_id: &str, current: &IOState) {
    let error_msg = match current {
        IOState::Error(msg) => Some(msg.as_str()),
        _ => None,
    };
    send_to_session(session_id, MsgType::SessionState, || protocol::encode_session_state(current.code(), error_msg));
}

/// Send stream-ended info.
pub fn send_stream_ended(session_id: &str, info: &StreamEndedInfo) {
    send_to_session(session_id, MsgType::StreamEnded, || stream_ended_payload(info));
}

fn stream_ended_payload(info: &StreamEndedInfo) -> Vec<u8> {
    protocol::encode_stream_ended(
        info.reason.code(),
        info.capture_available,
        info.capture_id.as_deref(),
        info.capture_kind.map(CaptureKind::as_str),
        info.count as u32,
        info.time_range,
    )
}

/// Send session error.
pub fn send_session_error(session_id: &str, severity: crate::io::ErrorSeverity, error: &crate::io::IoFailure) {
    send_to_session(session_id, MsgType::SessionError, || protocol::encode_session_error(severity.code(), error));
}

/// Send playback position update.
pub fn send_playback_position(session_id: &str, pos: &PlaybackPosition) {
    send_to_session(session_id, MsgType::PlaybackPosition, || {
        protocol::encode_playback_position(
            pos.timestamp_us as u64,
            pos.frame_index as u32,
            pos.frame_count.unwrap_or(0) as u32,
        )
    });
}

/// Send device-connected info.
pub fn send_device_connected(
    session_id: &str,
    device_type: &str,
    address: &str,
    bus: Option<u8>,
) {
    send_to_session(session_id, MsgType::DeviceConnected, || {
        protocol::encode_device_connected(device_type, address, bus)
    });
}

/// Send capture-changed, carrying the session's frames capture id (empty: none).
pub fn send_capture_changed(session_id: &str) {
    send_to_session(session_id, MsgType::CaptureChanged, || {
        let capture_id = crate::capture_store::get_session_frame_capture_id(session_id).unwrap_or_default();
        protocol::encode_capture_changed(&capture_id)
    });
}

/// Send session info (speed + subscriber count).
pub fn send_session_info(session_id: &str, speed: f64, subscriber_count: u16) {
    send_to_session(session_id, MsgType::SessionInfo, || protocol::encode_session_info(speed, subscriber_count));
}

/// Send session-reconfigured signal.
pub fn send_reconfigured(session_id: &str) {
    // Empty payload — the frontend clears stale frames on receipt
    send_to_session(session_id, MsgType::Reconfigured, Vec::new);
}

/// Send transmit-updated signal with the history revision (global, channel 0).
pub fn send_transmit_updated(revision: i64) {
    send_to_all(MsgType::TransmitUpdated, || revision.to_le_bytes().to_vec());
}

// ============================================================================
// Command dispatch (0x20 → 0x21)
// ============================================================================

/// Route a WS command to the appropriate handler.
/// Returns Ok(json_value) on success, Err(error_string) on failure.
pub async fn dispatch_command(
    op_name: &str,
    params: &[u8],
    conn_id: usize,
) -> Result<serde_json::Value, String> {
    let params: serde_json::Value = if params.is_empty() {
        serde_json::Value::Null
    } else {
        serde_json::from_slice(params).map_err(|e| format!("Invalid JSON params: {e}"))?
    };

    match op_name {
        name if name.starts_with("framelink.") => {
            crate::io::framelink::rules::dispatch_framelink_command(name, params).await
        }
        name if name.starts_with("registry.") => {
            crate::io::framelink::registry::dispatch_registry_command(name, params).await
        }
        name if name.starts_with("smp.") => {
            crate::ws::smp::dispatch(name, params).await
        }
        name if name.starts_with("adhoc.") => crate::adhoc::dispatch_adhoc_command(name, params, conn_id),
        name if name.starts_with("dashboard.") => crate::dashboard_history::dispatch(name, params),
        name if name.starts_with("catalog.") => {
            crate::catalog::dispatch_catalog_command(name, params, conn_id).await
        }
        "app.startup_notices" => Ok(serde_json::json!(crate::boot::startup_notices())),
        _ => Err(format!("Unknown command: {op_name}")),
    }
}

/// Push an OTA event payload to all connected WS clients on the global
/// channel. Payload is opaque JSON — the frontend decodes the
/// discriminated union by `type` field.
pub fn send_ota_event(event: &serde_json::Value) {
    send_json_to_all(MsgType::OtaEvent, event);
}

/// Push the open-app roster snapshot to all connected WS clients on the global
/// channel. Payload is opaque JSON (`Vec<AppInstanceInfo>`); the frontend replaces
/// its roster state. Mirrors `send_ota_event` / `send_replay_state`.
pub fn send_open_apps_changed(roster: &[crate::io::AppInstanceInfo]) {
    send_json_to_all(MsgType::OpenAppsChanged, roster);
}

/// Signal all connected WS clients that the decoder-catalogue list changed.
/// Payload is the fresh list as JSON; the frontend treats this as a "re-sync"
/// trigger and reconciles via `list_catalogs`. Mirrors `send_open_apps_changed`.
pub fn send_catalog_list_changed(catalogs: &[crate::catalog::CatalogFile]) {
    send_json_to_all(MsgType::CatalogListChanged, catalogs);
}

/// Signal all connected WS clients that the capture list changed.
pub fn send_capture_list_changed() {
    send_to_all(MsgType::CaptureListChanged, Vec::new);
}

pub fn send_session_log_entry(entry: &crate::io::session_log::SessionLogEntry) {
    if let Some(server) = ws_server() {
        server.send_global(session_log_message(entry));
    }
}

fn session_log_message(entry: &crate::io::session_log::SessionLogEntry) -> Vec<u8> {
    protocol::encode_message(MsgType::SessionLogAppended, 0, &serde_json::to_vec(entry).unwrap_or_default())
}

/// Send replay state update (global, channel 0).
pub fn send_replay_state(state: &crate::replay::ReplayState) {
    send_json_to_all(MsgType::ReplayState, state);
}

/// Push the whole Transmit queue after a change (global, channel 0).
pub fn send_transmit_queue(queue: &crate::transmit_queue::TransmitQueue) {
    send_json_to_all(MsgType::TransmitQueue, queue);
}

/// Push the whole Query queue after a change (global, channel 0).
pub fn send_query_queue(queue: &crate::query::QueryQueue) {
    send_json_to_all(MsgType::QueryQueue, queue);
}

#[derive(serde::Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct AttachToPanelMsg<'a> {
    pub panel: &'a str,
    pub session_id: &'a str,
}

/// Ask the frontend to surface a session in a source-aware tab (open/focus the
/// panel and point it at the session).
pub fn send_attach_to_panel(panel: &str, session_id: &str) {
    send_json_to_all(MsgType::AttachToPanel, &AttachToPanelMsg { panel, session_id });
}

/// Send Test Pattern state update (global, channel 0).
///
/// Takes the state rather than an id: the caller is about to store this very
/// value, so reading it back out of the map would copy the whole thing again.
pub fn send_io_test_state(state: &crate::io_test::IOTestState) {
    send_json_to_all(MsgType::TestPatternState, state);
}

/// Send a JSON-payload message on a session's own channel.
pub fn send_session_json<T: serde::Serialize>(
    session_id: &str,
    msg_type: MsgType,
    value: &T,
) {
    send_to_session(session_id, msg_type, || serde_json::to_vec(value).ok());
}

/// Send session lifecycle event (global, channel 0).
pub fn send_session_lifecycle(payload: &crate::io::SessionLifecyclePayload) {
    send_to_all(MsgType::SessionLifecycle, || session_lifecycle_payload(payload));
}

fn session_lifecycle_payload(payload: &crate::io::SessionLifecyclePayload) -> Vec<u8> {
    protocol::encode_session_lifecycle(
        payload.event_type.code(),
        &payload.session_id,
        payload.source_type.as_deref(),
        payload.state.as_ref().map(IOState::code),
        payload.subscriber_count as u16,
    )
}

/// Send a session's transition on its own channel.
pub fn send_session_transition(session_id: &str, payload: &crate::io::SessionTransitionPayload) {
    send_to_session(session_id, MsgType::SessionLifecycle, || session_transition_payload(payload));
}

fn session_transition_payload(payload: &crate::io::SessionTransitionPayload) -> Vec<u8> {
    protocol::encode_session_transition(
        payload.state.code(),
        payload.transition.code(),
        payload.mode.code(),
        &serde_json::to_string(&payload.capabilities).unwrap_or_default(),
        payload.capture_id.as_deref(),
        payload.capture_count as u32,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use wslib_checksum::algorithms::crc16_modbus_checksum;

    /// A Modbus RTU message: the body plus the CRC a device would append.
    fn rtu(body: &[u8]) -> Vec<u8> {
        let mut m = body.to_vec();
        m.extend(crc16_modbus_checksum(body).to_le_bytes());
        m
    }

    #[test]
    fn a_created_session_sends_its_state_byte() {
        use crate::io::{LifecycleEvent, SessionLifecyclePayload};
        let created = |event_type, state| SessionLifecyclePayload {
            session_id: "f_1".into(),
            event_type,
            source_type: None,
            state,
            subscriber_count: 1,
            source_profile_ids: vec![],
            subscriber_id: None,
            reset: false,
        };
        let running = session_lifecycle_payload(&created(LifecycleEvent::Created, Some(IOState::Running)));
        assert_eq!(running, [0, 1, 0, 3, 0, b'f', b'_', b'1', 2, IOState::Running.code()]);
        let destroyed = session_lifecycle_payload(&created(LifecycleEvent::Destroyed, None));
        assert_eq!(destroyed, [1, 1, 0, 3, 0, b'f', b'_', b'1', 0]);
    }

    #[test]
    fn a_session_log_entry_goes_out_globally_as_json() {
        use crate::io::session_log::{SessionLogEntry, SessionLogEvent};
        let entry = SessionLogEntry {
            id: 9,
            timestamp_ms: 1_700_000_000_000,
            session_id: Some("f_1".into()),
            profile_ids: vec!["p1".into()],
            subscriber_id: Some("decoder_1".into()),
            app_name: Some("decoder".into()),
            event: SessionLogEvent::Joined { subscriber_count: 2 },
        };
        let message = session_log_message(&entry);
        let header = protocol::Header::decode(&message).unwrap();
        assert_eq!((header.msg_type, header.channel), (MsgType::SessionLogAppended, 0));
        let body: serde_json::Value = serde_json::from_slice(&message[protocol::HEADER_SIZE..]).unwrap();
        assert_eq!(
            body,
            serde_json::json!({
                "id": 9, "timestamp_ms": 1_700_000_000_000u64, "session_id": "f_1", "profile_ids": ["p1"],
                "subscriber_id": "decoder_1", "app_name": "decoder",
                "event": { "kind": "joined", "subscriber_count": 2 },
            })
        );
    }

    #[test]
    fn a_transition_carries_its_codes_capabilities_and_capture() {
        use crate::io::{IOCapabilities, SessionMode, SessionTransition, SessionTransitionPayload};
        let capabilities = IOCapabilities::realtime_can();
        let json = serde_json::to_string(&capabilities).unwrap();
        let bytes = session_transition_payload(&SessionTransitionPayload {
            transition: SessionTransition::SwitchedToCapture,
            state: IOState::Stopped,
            capabilities,
            mode: SessionMode::Replaying,
            capture_id: Some("c1".into()),
            capture_count: 42,
        });
        let mut want = vec![IOState::Stopped.code(), SessionTransition::SwitchedToCapture.code(), SessionMode::Replaying.code()];
        want.extend((json.len() as u16).to_le_bytes());
        want.extend(json.as_bytes());
        want.extend([2, 0, b'c', b'1', 42, 0, 0, 0]);
        assert_eq!(bytes, want);
    }

    #[test]
    fn stream_ended_keeps_its_wire_and_json() {
        use crate::io::StreamEndReason;
        let cases = [
            (
                StreamEndedInfo {
                    reason: StreamEndReason::Paused,
                    capture_available: true,
                    capture_id: Some("buf1".into()),
                    capture_kind: Some(CaptureKind::Frames),
                    count: 42,
                    time_range: None,
                },
                vec![4, 7, 42, 0, 0, 0, 4, 0, 98, 117, 102, 49, 6, 0, 102, 114, 97, 109, 101, 115],
                r#"{"reason":"paused","capture_available":true,"capture_id":"buf1","capture_kind":"frames","count":42,"time_range":null}"#,
            ),
            (
                StreamEndedInfo {
                    reason: StreamEndReason::Error,
                    capture_available: true,
                    capture_id: Some("b_2".into()),
                    capture_kind: Some(CaptureKind::Bytes),
                    count: 42,
                    time_range: Some((1000, 2000)),
                },
                vec![
                    2, 15, 42, 0, 0, 0, 3, 0, 98, 95, 50, 5, 0, 98, 121, 116, 101, 115, 232, 3, 0, 0, 0, 0, 0, 0,
                    208, 7, 0, 0, 0, 0, 0, 0,
                ],
                r#"{"reason":"error","capture_available":true,"capture_id":"b_2","capture_kind":"bytes","count":42,"time_range":[1000,2000]}"#,
            ),
            (
                StreamEndedInfo {
                    reason: StreamEndReason::Complete,
                    capture_available: false,
                    capture_id: None,
                    capture_kind: None,
                    count: 42,
                    time_range: None,
                },
                vec![0, 0, 42, 0, 0, 0],
                r#"{"reason":"complete","capture_available":false,"capture_id":null,"capture_kind":null,"count":42,"time_range":null}"#,
            ),
        ];
        for (info, wire, json) in cases {
            assert_eq!(stream_ended_payload(&info), wire);
            assert_eq!(serde_json::to_string(&info).unwrap(), json);
        }
    }

    fn serial_frame(bytes: Vec<u8>) -> FrameMessage {
        framed("serial", 0, bytes)
    }

    /// An archive row: one whole message, `frame_id` = unit << 8 | function.
    fn archive_frame(bytes: Vec<u8>) -> FrameMessage {
        let id = (u32::from(bytes[0]) << 8) | u32::from(bytes[1]);
        framed("modbus_rtu", id, bytes)
    }

    fn framed(protocol: &str, frame_id: u32, bytes: Vec<u8>) -> FrameMessage {
        FrameMessage {
            protocol: protocol.to_string(),
            timestamp_us: 0,
            frame_id,
            bus: 2,
            dlc: bytes.len() as u16,
            bytes,
            is_extended: false,
            is_fd: false,
            source_address: None,
            incomplete: None,
            direction: None,
            ..Default::default()
        }
    }

    fn bare() -> wslib_wiretap_catalogue::Catalogue {
        wslib_wiretap_catalogue::Catalogue::parse("[meta]\nname = \"bare\"\n").expect("catalogue parses")
    }

    /// A 0x60 of 19 bytes whose first 18 also pass their CRC.
    fn dispatch_short_by_one() -> Vec<u8> {
        let msg = rtu(&[
            0x00, 0x60, 0x12, 0x34, 0x00, 0x01, 0x0A, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07,
            0x00, 0x00, 0x64,
        ]);
        assert_eq!(rtu(&msg[..16]), msg[..18], "the fixture is not ambiguous");
        msg
    }

    fn tunnel_catalogue(function_code: &str) -> wslib_wiretap_catalogue::Catalogue {
        wslib_wiretap_catalogue::Catalogue::parse(&tunnel_catalogue_toml(function_code)).expect("catalogue parses")
    }

    fn tunnel_catalogue_toml(function_code: &str) -> String {
        format!(
            r#"
[meta]
name = "tunnel"
{function_code}
[frame.can."0x1E0"]
length = 8
[frame.can."0x1E0".tunnel]
protocol = "modbus_rtu"
vendor_functions = [0x60]
allow_broadcast = true
"#
        )
    }

    /// The tunnel's own table declares 0x60, which only a CRC search can frame
    /// and which stops a byte short; the catalogue's length rule frames it whole.
    #[test]
    fn a_tunnel_frames_a_vendor_code_by_its_catalogue_rule() {
        let msg = dispatch_short_by_one();
        let framed_by = |catalog: wslib_wiretap_catalogue::Catalogue| -> Vec<usize> {
            let session = "tunnel-catalogue-rule";
            attach_catalog(session, None, catalog.clone());
            let tunnels = tunnel_decoders(session).expect("a Modbus RTU tunnel");
            let lengths = msg
                .chunks(8)
                .map(|chunk| framed("can", 0x1E0, chunk.to_vec()))
                .flat_map(|f| feed_rtu(&tunnels, &catalog, session, &f, 0x1E0))
                .map(|m| m.raw.len())
                .collect();
            detach_catalog(session);
            lengths
        };
        assert_eq!(framed_by(tunnel_catalogue("")), [18]);
        let ruled = "[meta.modbus.function_code.0x60]\nlengths = [{ len = { count_at = 6, overhead = 9 } }]";
        assert_eq!(framed_by(tunnel_catalogue(ruled)), [19]);
    }

    const UDS_CATALOGUE: &str =
        include_str!("../../../../frontend/wiretap-ui/src/tests/fixtures/catalog/uds.toml");

    /// The fixture's ECU on 0x7E0/0x7E8 answering a VIN read (a multi-frame
    /// answer), a read of two DIDs at once, and a DID it refuses.
    fn uds_conversation() -> Vec<FrameMessage> {
        use wslib_isotp::testing::{Conversation, Responder};
        use wslib_uds::testing::{Did, Ecu};
        let mut ecu = Ecu::new()
            .with_did(0xF190, Did::readable(*b"5YJ3E1EA7KF000001"))
            .with_did(0x0100, Did::readable([0x0F, 0xA0]));
        let responder = Responder::new(Default::default(), move |request: &[u8]| ecu.answer(request));
        let mut talk = Conversation::new(0x7E0, 0x7E8, false, 1_000_000, responder);
        talk.exchange(&[0x22, 0xF1, 0x90]);
        talk.exchange(&[0x22, 0xF1, 0x90, 0x01, 0x00]);
        talk.exchange(&[0x22, 0xBE, 0xEF]);
        talk.into_frames().into_iter().map(|f| can(f.id, f.at_us, f.data)).collect()
    }

    fn uds_messages(batch: &[serde_json::Value]) -> Vec<&serde_json::Value> {
        batch.iter().flat_map(|e| each_of(e, "uds")).collect()
    }

    fn each_of<'a>(json: &'a serde_json::Value, key: &str) -> impl Iterator<Item = &'a serde_json::Value> {
        json.get(key).and_then(|v| v.as_array()).into_iter().flatten()
    }

    fn decoded_uds(session: &str, frames: &[FrameMessage]) -> Vec<serde_json::Value> {
        decoded_through(session, UDS_CATALOGUE, frames)
    }

    fn decoded_through(session: &str, toml: &str, frames: &[FrameMessage]) -> Vec<serde_json::Value> {
        let catalog = wslib_wiretap_catalogue::Catalogue::parse(toml).expect("catalogue parses");
        attach_catalog(session, None, catalog.clone());
        let tunnels = tunnel_decoders(session);
        let json = encode_decoded_batch(session, frames, &catalog, None, tunnels.as_ref(), true, None);
        detach_catalog(session);
        serde_json::from_slice(&json).expect("JSON array")
    }

    fn routed(batch: &[serde_json::Value]) -> Vec<(u64, Option<&str>)> {
        batch.iter().map(|e| (e["t"].as_u64().unwrap(), e["kind"].as_str())).collect()
    }

    #[test]
    fn a_modbus_rtu_tunnels_part_message_is_not_unmatched() {
        let request = rtu(&[0x01, 0x04, 0x4D, 0xE2, 0x00, 0x02]);
        let reply = rtu(&[0x01, 0x04, 0x04, 0x01, 0xF4, 0x00, 0x00]);
        let exchange = |id| {
            [
                can(id, 1, request.clone()),
                can(id, 2, reply[..8].to_vec()),
                can(id, 3, reply[8..].to_vec()),
                FrameMessage { is_rtr: true, dlc: 8, ..can(id, 4, vec![]) },
                can(0x2A0, 5, vec![1, 2]),
                FrameMessage { timestamp_us: 6, ..framed("modbus", id, vec![0, 1]) },
            ]
        };
        let expected =
            [(1, None), (3, None), (4, Some("unmatched")), (5, Some("unmatched")), (6, Some("unmatched"))];

        let whole_id = decoded_through("rtu-parts", &tunnel_catalogue_toml(""), &exchange(0x1E0));
        assert_eq!(routed(&whole_id), expected);

        let masked = tunnel_catalogue_toml("[meta.can]\nframe_id_mask = 0xFF0");
        assert_eq!(routed(&decoded_through("rtu-parts-masked", &masked, &exchange(0x1E5))), expected);
    }

    #[test]
    fn only_can_frames_feed_a_can_tunnel_of_their_id() {
        let reply = rtu(&[0x01, 0x04, 0x04, 0x01, 0xF4, 0x00, 0x00]);
        let poll = framed("modbus", 0x1E0, vec![0, 1]);
        let fd = |t, bytes: &[u8]| FrameMessage { protocol: "canfd".into(), ..can(0x1E0, t, bytes.to_vec()) };
        let frames = [
            can(0x1E0, 1, reply[..8].to_vec()),
            poll,
            can(0x1E0, 2, reply[8..].to_vec()),
            fd(3, &reply[..8]),
            fd(4, &reply[8..]),
        ];
        let batch = decoded_through("rtu-poll", &tunnel_catalogue_toml(""), &frames);
        let finished: Vec<_> = batch.iter().filter(|e| e.get("tunnel").is_some()).map(|e| e["t"].as_u64()).collect();
        assert_eq!(finished, [Some(2), Some(4)]);
    }

    #[test]
    fn a_uds_tunnels_part_message_is_not_unmatched() {
        let mut frames = uds_conversation();
        frames.extend([
            FrameMessage { is_rtr: true, dlc: 8, ..can(0x7E8, 1, vec![]) },
            FrameMessage { is_extended: true, ..can(0x7E8, 2, vec![0x10; 8]) },
            can(0x123, 3, vec![1, 2]),
        ]);
        let batch = decoded_uds("uds-parts", &frames);
        let unmatched: Vec<_> = routed(&batch).into_iter().filter(|(_, kind)| kind.is_some()).collect();
        assert_eq!(unmatched, [(1, Some("unmatched")), (2, Some("unmatched")), (3, Some("unmatched"))]);
        assert_eq!(uds_messages(&batch).len(), 3);
    }

    #[test]
    fn a_raw_isotp_tunnels_frames_are_not_unmatched() {
        let catalogue = r#"
[meta]
name = "raw"
[frame.can.0x6F0]
length = 8
[frame.can.0x6F0.tunnel]
protocol = "iso_tp"
peer = "0x6F8"
functional = "0x6FF"
"#;
        assert_eq!(wslib_wiretap_catalogue::validate::validate(catalogue), []);
        let single = vec![2, 1, 2];
        let frames = [
            can(0x6F0, 1, single.clone()),
            can(0x6F8, 2, single.clone()),
            can(0x6FF, 3, single.clone()),
            FrameMessage { is_rtr: true, dlc: 8, ..can(0x6F8, 4, vec![]) },
            FrameMessage { is_extended: true, ..can(0x6F8, 5, single.clone()) },
            can(0x123, 6, single),
        ];
        let expected = [(4, Some("unmatched")), (5, Some("unmatched")), (6, Some("unmatched"))];
        assert_eq!(routed(&decoded_through("raw-isotp", catalogue, &frames)), expected);
    }

    #[test]
    fn an_isotp_tunnel_never_feeds_the_modbus_rtu_reassembler() {
        assert_eq!(wslib_wiretap_catalogue::validate::validate(UDS_CATALOGUE), []);
        let catalog = wslib_wiretap_catalogue::Catalogue::parse(UDS_CATALOGUE).expect("catalogue parses");
        let session = "uds-no-rtu";
        attach_catalog(session, None, catalog.clone());
        let tunnels = tunnel_decoders(session).expect("the ISO-TP tunnel is read");
        let frames = uds_conversation();
        let json = encode_decoded_batch(session, &frames, &catalog, None, Some(&tunnels), true, None);
        detach_catalog(session);

        assert!(tunnels.declared.is_empty() && tunnels.serial.is_none());
        assert!(tunnels.active.lock().unwrap().is_empty(), "no RTU stream was built");
        let batch: Vec<serde_json::Value> = serde_json::from_slice(&json).expect("JSON array");
        assert!(batch.iter().all(|e| e.get("tunnel").is_none()));
        assert_eq!(uds_messages(&batch).len(), 3);
    }

    #[test]
    fn a_multi_frame_uds_answer_through_a_declared_tunnel_decodes_to_named_signals() {
        let batch = decoded_uds("uds-decodes", &uds_conversation());
        let messages = uds_messages(&batch);
        let read: Vec<_> = messages
            .iter()
            .map(|m| {
                let records: Vec<_> = each_of(m, "records")
                    .map(|r| {
                        let signal = &r["signals"][0];
                        (r["frame"].as_str().unwrap(), signal["name"].as_str().unwrap(), signal["display"].as_str().unwrap())
                    })
                    .collect();
                (m["exchange"]["negative"].as_str(), records)
            })
            .collect();
        assert_eq!(
            read,
            [
                (None, vec![("vin", "VIN", "5YJ3E1EA7KF000001")]),
                (None, vec![("vin", "VIN", "5YJ3E1EA7KF000001"), ("pack_voltage", "PackVoltage", "400")]),
                (Some("requestOutOfRange (0x31)"), vec![]),
            ]
        );
        assert_eq!(
            (messages[0]["channel"].as_str(), messages[0]["node"].as_str(), &messages[0]["requestId"], &messages[0]["peerId"]),
            (Some("0x7E0"), Some("BMS"), &serde_json::json!(0x7E0), &serde_json::json!(0x7E8))
        );
        let carrier = batch.iter().find(|e| e.get("uds").is_some()).expect("a frame carries the answer");
        assert_eq!(carrier["frameId"], 0x7E8, "the ECU's frame finished it");
        assert_eq!(carrier["signals"], serde_json::json!([]), "UDS values never pose as the carrier's");
    }

    /// The `vin` frame's request bytes pack to 0x22F190, which is also a CAN id
    /// in the fixture.
    #[test]
    fn a_uds_frame_and_a_bus_frame_sharing_a_number_stay_apart() {
        let bus_frame = FrameMessage { is_extended: true, ..can(0x22F190, 900_000, vec![7]) };
        let frames: Vec<_> = std::iter::once(bus_frame).chain(uds_conversation()).collect();
        let batch = decoded_uds("uds-apart", &frames);

        let bus = batch.iter().find(|e| e["frameId"] == 0x22F190).expect("the bus frame decodes");
        assert_eq!(bus["signals"].as_array().unwrap().len(), 1);
        assert_eq!(bus["signals"][0]["name"], "Bus_Value");
        assert!(bus.get("uds").is_none());
        let vin = &uds_messages(&batch)[0]["records"][0];
        assert_eq!((vin["frame"].as_str(), vin["signals"][0]["name"].as_str()), (Some("vin"), Some("VIN")));
    }

    #[test]
    fn a_rewind_drops_a_half_read_uds_answer() {
        let catalog = wslib_wiretap_catalogue::Catalogue::parse(UDS_CATALOGUE).expect("catalogue parses");
        let session = "uds-rewind";
        attach_catalog(session, None, catalog.clone());
        let tunnels = tunnel_decoders(session).expect("the ISO-TP tunnel is read");
        let frames = uds_conversation();
        let fed = |frames: &[FrameMessage]| -> usize {
            frames.iter().map(|f| feed_tunnels(&tunnels, &catalog, session, f, f.frame_id).len()).sum()
        };
        let vin_answered = (0..frames.len()).find(|&i| fed(&frames[i..=i]) > 0).expect("the VIN read is answered");
        reset_tunnels(session);
        fed(&frames[..vin_answered]);
        reset_tunnels(session);
        assert_eq!(fed(&frames[vin_answered..]), 2, "the VIN answer's tail alone is no message");
        detach_catalog(session);
    }

    fn modbus_session() -> SessionTunnels {
        SessionTunnels::new(HashMap::new(), true, UdsTunnels::default())
    }

    /// The serial port is already framed, so each frame is one whole message —
    /// and the response inherits its register address from the request before
    /// it, which only works because the stream is kept per session.
    #[test]
    fn a_framed_serial_port_yields_one_message_per_frame() {
        let tunnels = Arc::new(modbus_session());
        let request = serial_frame(rtu(&[0x01, 0x03, 0x00, 0x6B, 0x00, 0x03]));
        let response = serial_frame(rtu(&[
            0x01, 0x03, 0x06, 0x02, 0x2B, 0x00, 0x00, 0x00, 0x64,
        ]));

        let out = feed_rtu(&tunnels, &bare(), "test", &request, 0);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].direction, wslib_modbus::Direction::Request);
        assert_eq!(out[0].start_register, Some(0x6B));
        assert_eq!(out[0].quantity, Some(3));
        assert!(out[0].crc_valid);

        let out = feed_rtu(&tunnels, &bare(), "test", &response, 0);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].direction, wslib_modbus::Direction::Response);
        // Carried over from the request: a read response has no address of its own.
        assert_eq!(out[0].start_register, Some(0x6B));
        assert_eq!(out[0].registers(), [0x022B, 0x0000, 0x0064]);
    }

    /// An archive row takes the same path, and interprets under codes and
    /// addresses a stock stream would refuse: the Sungrow line is 90% vendor
    /// codes and unit-0 broadcasts, and a tap already decided they were messages.
    /// The FC04 pair still decodes through a catalogue frame at its register.
    #[test]
    fn an_archive_message_interprets_whole_and_decodes_by_register() {
        let tunnels = Arc::new(modbus_session());
        let catalog = wslib_wiretap_catalogue::Catalogue::parse(
            r#"
[meta]
name = "line"

[frame.modbus.block]
register_number = 7815
register_type = "input"
length = 2

[[frame.modbus.block.signals]]
name = "First"
start_bit = 0
bit_length = 16
"#,
        )
        .expect("catalogue parses");

        let request = archive_frame(rtu(&[0x01, 0x04, 0x1E, 0x87, 0x00, 0x02]));
        let response = archive_frame(rtu(&[0x01, 0x04, 0x04, 0x12, 0x34, 0x00, 0x01]));
        let vendor = archive_frame(rtu(&[0x02, 0x65, 0x03, 0x00, 0x2E, 0x00, 0x0E]));
        let broadcast = archive_frame(rtu(&[0x00, 0x60, 0x00, 0x00, 0x00, 0x05]));

        assert_eq!(
            feed_rtu(&tunnels, &catalog, "test", &request, 0).len(),
            1
        );
        let out = feed_rtu(&tunnels, &catalog, "test", &response, 0);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].start_register, Some(7815));
        let decoded = tunnel_signals::decode_message(&out[0], &catalog);
        assert!(decoded.signals.iter().any(|s| s.name == "First" && s.value == 0x1234 as f64));
        assert_eq!(decoded.transaction.frame, Some("block"));

        let out = feed_rtu(&tunnels, &catalog, "test", &vendor, 0);
        assert_eq!(out.len(), 1, "a vendor code frames without being declared");
        let decoded = tunnel_signals::decode_message(&out[0], &catalog);
        assert_eq!(decoded.transaction.register, None);
        assert!(!decoded.transaction.data.is_empty());

        assert_eq!(feed_rtu(&tunnels, &catalog, "test", &broadcast, 0).len(), 1, "a broadcast is a message");
    }

    /// A live line publishes how it frames, and its `modbus_rtu` rows interpret
    /// under that; only a row from a session that published nothing reads as
    /// an archive's, which interprets any code.
    #[test]
    fn a_live_lines_rtu_rows_interpret_under_its_own_settings() {
        let vendor = archive_frame(rtu(&[0x02, 0x65, 0x03, 0x00, 0x2E, 0x00, 0x0E]));
        let interpreted = |session: &str| {
            let tunnels = Arc::new(modbus_session());
            feed_rtu(&tunnels, &bare(), session, &vendor, 0).len()
        };

        set_serial_rtu_options("live-rtu-line", wslib_wiretap_catalogue::RtuSettings::default());
        assert_eq!(interpreted("live-rtu-line"), 0, "a stock line refuses an undeclared code");
        detach_catalog("live-rtu-line");
        assert_eq!(interpreted("archive-rtu-rows"), 1);
    }

    /// A message whose CRC disagrees is still reported, flagged — that flag is
    /// the whole of what a lenient policy has to be honest with.
    #[test]
    fn a_bad_crc_is_flagged_rather_than_dropped() {
        let tunnels = Arc::new(modbus_session());
        let mut bytes = rtu(&[0x01, 0x03, 0x00, 0x6B, 0x00, 0x03]);
        *bytes.last_mut().expect("crc appended") ^= 0xFF;

        let out = feed_rtu(&tunnels, &bare(), "test", &serial_frame(bytes), 0);
        assert_eq!(out.len(), 1);
        assert!(!out[0].crc_valid);
    }

    /// Only a Modbus catalogue opens this path. Without it a serial frame that
    /// happens to parse as Modbus must not be reported as a message.
    #[test]
    fn a_non_modbus_catalogue_interprets_nothing() {
        let tunnels = Arc::new(SessionTunnels::new(HashMap::new(), false, UdsTunnels::default()));
        let frame = serial_frame(rtu(&[0x01, 0x03, 0x00, 0x6B, 0x00, 0x03]));
        assert!(feed_rtu(&tunnels, &bare(), "test", &frame, 0).is_empty());
    }

    /// The Modbus tab renders a message's id by its carrier: a CAN id, or a
    /// `modbus_rtu` row's unit and function.
    #[test]
    fn a_decoded_message_names_its_carriers_protocol() {
        let (tunnels, catalog) = (Arc::new(modbus_session()), bare());
        let row = archive_frame(rtu(&[0x01, 0x03, 0x00, 0x6B, 0x00, 0x03]));
        let messages: Vec<TunnelMessage> =
            feed_rtu(&tunnels, &catalog, "carrier", &row, 0).into_iter().map(|m| TunnelMessage::ModbusRtu(m, None)).collect();
        let entry = decode_entry(&catalog, &row, None, &messages).expect("the message decodes");
        assert_eq!(serde_json::to_value(entry).unwrap()["protocol"], "modbus_rtu");
    }

    /// Its id is a unit and function, not a register: unit 8's read is not
    /// register 0x0803, nor 0x0803 a CAN id.
    #[test]
    fn a_modbus_rtu_row_is_not_decoded_as_the_frame_its_id_spells() {
        let modbus = wslib_wiretap_catalogue::Catalogue::parse(
            r#"
[meta]
name = "registers"

[frame.modbus.at_0803]
register_number = 0x0803
register_type = "holding"
length = 1

[[frame.modbus.at_0803.signals]]
name = "Spelt"
start_bit = 0
bit_length = 16
"#,
        )
        .expect("catalogue parses");
        let can = wslib_wiretap_catalogue::Catalogue::parse(
            "[meta]\nname = \"can\"\n[frame.can.\"0x803\"]\nlength = 8\n[[frame.can.\"0x803\".signals]]\nname = \"Spelt\"\nstart_bit = 0\nbit_length = 16\n",
        )
        .expect("catalogue parses");
        let request = archive_frame(rtu(&[0x08, 0x03, 0x08, 0x03, 0x00, 0x01]));
        for catalog in [&modbus, &can] {
            assert!(decode_entry(catalog, &request, None, &[]).is_none());
        }
    }

    #[test]
    fn a_serial_frame_without_an_id_is_not_decoded_as_register_zero() {
        let catalog = wslib_wiretap_catalogue::Catalogue::parse(
            r#"
[meta]
name = "registers"

[frame.modbus.at_zero]
register_number = 0
register_type = "holding"
length = 1

[[frame.modbus.at_zero.signals]]
name = "Zero"
start_bit = 0
bit_length = 16
"#,
        )
        .expect("catalogue parses");
        let frame = serial_frame(rtu(&[0x01, 0x03, 0x00, 0x6B, 0x00, 0x03]));
        assert!(decode_entry(&catalog, &frame, None, &[]).is_none());
    }

    #[test]
    fn a_serial_catalogue_decodes_a_serial_frame_by_its_extracted_id() {
        let catalog = wslib_wiretap_catalogue::Catalogue::parse(
            "[meta]\nname = \"serial\"\n[meta.serial]\nencoding = \"slip\"\n[frame.serial.\"0x00\"]\nlength = 4\n[[frame.serial.\"0x00\".signals]]\nname = \"Value\"\nstart_bit = 16\nbit_length = 16\nbyte_order = \"big\"\n",
        )
        .expect("catalogue parses");
        let frame = serial_frame(vec![0x00, 0x00, 0x12, 0x34]);
        let entry = decode_entry(&catalog, &frame, None, &[]).expect("found by its id");
        assert_eq!(serde_json::to_value(entry).unwrap()["signals"][0]["value"], f64::from(0x1234));
    }

    /// A serial catalogue that frames RTU keys its frames by its own `id` field,
    /// which still finds the message the line now stores by unit and function.
    #[test]
    fn a_serial_catalogue_finds_an_rtu_row_by_its_id_field() {
        let catalog = wslib_wiretap_catalogue::Catalogue::parse(
            r#"
[meta]
name = "rtu as serial"
[meta.serial]
encoding = "modbus_rtu"
[meta.serial.fields.id]
start_byte = 1
bytes = 1
[frame.serial."0x04"]
length = 8
[[frame.serial."0x04".signals]]
name = "Register"
start_bit = 16
bit_length = 16
byte_order = "big"
"#,
        )
        .expect("catalogue parses");
        let request = archive_frame(rtu(&[0x08, 0x04, 0x4D, 0xE2, 0x00, 0x02]));

        let entry = decode_entry(&catalog, &request, None, &[]).expect("found by its id field");
        let entry = serde_json::to_value(entry).unwrap();
        assert_eq!((entry["frameId"].clone(), entry["maskedFrameId"].clone()), (0x0804.into(), 0x04.into()));
        assert_eq!(entry["signals"][0]["value"], f64::from(0x4DE2));

        let no_id_field = wslib_wiretap_catalogue::Catalogue::parse(
            "[meta]\nname = \"by unit and function\"\n[meta.serial]\nencoding = \"modbus_rtu\"\n[frame.serial.\"0x0804\"]\nlength = 8\n[[frame.serial.\"0x0804\".signals]]\nname = \"Register\"\nstart_bit = 16\nbit_length = 16\nbyte_order = \"big\"\n",
        )
        .expect("catalogue parses");
        assert!(decode_entry(&no_id_field, &request, None, &[]).is_some(), "keyed by unit and function");
    }

    /// Serial bytes that are not a whole RTU message yield nothing rather than
    /// being buffered — the reader owns framing on this path.
    #[test]
    fn a_frame_that_is_not_a_whole_message_yields_nothing() {
        let tunnels = Arc::new(modbus_session());
        for bytes in [vec![0x01, 0x03], vec![0x01, 0x03, 0x00, 0x6B, 0x00]] {
            assert!(
                feed_rtu(&tunnels, &bare(), "test", &serial_frame(bytes), 0).is_empty()
            );
        }
    }

    /// `interpret` refuses a code nothing declares, so a catalogue's code has to
    /// reach it too or the framed message never reaches the Modbus tab.
    #[test]
    fn a_framed_serial_port_interprets_the_catalogues_vendor_codes() {
        let tunnels = Arc::new(modbus_session());
        let vendor = serial_frame(rtu(&[0x01, 0x60, 0x00, 0x01, 0x0A]));
        assert!(feed_rtu(&tunnels, &bare(), "test", &vendor, 0).is_empty());
        let catalog = wslib_wiretap_catalogue::Catalogue::parse(
            "[meta]\nname = \"x\"\n[meta.modbus.function_code.0x60]\n",
        )
        .expect("catalogue parses");
        let tunnels = Arc::new(modbus_session());
        assert_eq!(
            feed_rtu(&tunnels, &catalog, "test", &vendor, 0).len(),
            1
        );
    }

    fn can(frame_id: u32, t: u64, bytes: Vec<u8>) -> FrameMessage {
        FrameMessage {
            timestamp_us: t,
            ..framed("can", frame_id, bytes)
        }
    }

    fn entries(
        catalog: &wslib_wiretap_catalogue::Catalogue,
        frames: &[FrameMessage],
        with_unrouted: bool,
    ) -> Vec<serde_json::Value> {
        let json = encode_decoded_batch("routing", frames, catalog, None, None, with_unrouted, None);
        if json.is_empty() {
            return Vec::new();
        }
        serde_json::from_slice(&json).expect("batch is a JSON array")
    }

    const ROUTED: &str = r#"
[meta]
name = "routed"
[meta.can]
frame_id_mask = 0xFF00
[frame.can."0x100"]
length = 8
[[frame.can."0x100".signals]]
name = "Level"
start_bit = 0
bit_length = 8
"#;

    #[test]
    fn every_frame_is_routed_and_a_backlog_carries_decoded_only() {
        let catalog = wslib_wiretap_catalogue::Catalogue::parse(ROUTED).expect("catalogue parses");
        let frames = [can(0x1A5, 10, vec![7; 8]), can(0x2A5, 20, vec![1, 2])];

        let live = entries(&catalog, &frames, true);
        assert_eq!(live.len(), 2);
        assert!(live[0].get("kind").is_none(), "absent kind means decoded");
        assert_eq!(live[0]["frameId"], 0x1A5);
        assert_eq!(live[0]["maskedFrameId"], 0x100);
        assert_eq!(live[1]["kind"], "unmatched");
        assert_eq!(live[1]["frameId"], 0x2A5);
        assert_eq!(live[1]["t"], 20);
        assert_eq!(live[1]["bytes"], serde_json::json!([1, 2]));
        assert_eq!(live[1]["protocol"], "can");

        let backlog = entries(&catalog, &frames, false);
        assert_eq!(backlog.len(), 1);
        assert!(backlog[0].get("kind").is_none());
    }

    #[test]
    fn a_decoded_frame_carries_no_rtr_flag() {
        let value = golden_mirror_entry(|entry| serde_json::to_value(entry).unwrap());
        assert!(value.get("isRtr").is_none(), "{value}");
    }

    #[test]
    fn a_remote_frame_does_not_decode_signals() {
        let catalog = wslib_wiretap_catalogue::Catalogue::parse(ROUTED).expect("catalogue parses");
        let rtr = FrameMessage { is_rtr: true, dlc: 8, ..can(0x1A5, 10, vec![]) };
        let decoded = decode_entry(&catalog, &rtr, None, &[]).map(|e| serde_json::to_value(e).unwrap());
        assert_eq!(decoded, None);
        assert_eq!(entries(&catalog, &[rtr], true)[0]["kind"], "unmatched");
    }

    const SERIAL: &str = r#"
[meta]
name = "serial"
[meta.serial]
encoding = "slip"
min_frame_length = 4
[meta.serial.checksum]
algorithm = "xor"
start_byte = -1
byte_length = 1
[frame.serial."0x01"]
length = 4
[[frame.serial."0x01".signals]]
name = "Value"
start_bit = 8
bit_length = 8
"#;

    #[test]
    fn a_frame_under_the_catalogues_minimum_length_is_short_not_decoded() {
        let catalog = wslib_wiretap_catalogue::Catalogue::parse(SERIAL).expect("catalogue parses");
        let live = entries(&catalog, &[framed("serial", 1, vec![0x01, 0x02])], true);
        assert_eq!(live.len(), 1);
        assert_eq!(live[0]["kind"], "short");
        assert_eq!(live[0]["protocol"], "serial");
        assert!(entries(&catalog, &[framed("serial", 1, vec![0x01, 0x02])], false).is_empty());
    }

    #[test]
    fn a_framed_serial_frame_carries_its_checksum_verdict() {
        let catalog = wslib_wiretap_catalogue::Catalogue::parse(SERIAL).expect("catalogue parses");
        let good = framed("serial", 1, vec![0x01, 0x02, 0x03, 0x01 ^ 0x02 ^ 0x03]);
        let bad = framed("serial", 1, vec![0x01, 0x02, 0x03, 0xFF]);
        let live = entries(&catalog, &[good, bad], true);
        assert_eq!(live[0]["checksum"]["valid"], true);
        assert_eq!(live[0]["checksum"]["extracted"], 0x00);
        assert_eq!(live[1]["checksum"]["valid"], false);
        assert_eq!(live[1]["checksum"]["extracted"], 0xFF);

        let can_catalog = wslib_wiretap_catalogue::Catalogue::parse(ROUTED).expect("catalogue parses");
        let live = entries(&can_catalog, &[can(0x100, 0, vec![0; 8])], true);
        assert!(live[0].get("checksum").is_none(), "no serial checksum, no verdict");
    }

    const MIRRORED_MUX: &str = r#"
[meta]
name = "mirror"
[meta.can]
default_interval = 100
[frame.can."0x705"]
length = 8
[[frame.can."0x705".signals]]
name = "Plain"
start_bit = 0
bit_length = 16
[[frame.can."0x705".signals]]
name = "Own"
start_bit = 32
bit_length = 8
[frame.can."0x705".mux]
start_bit = 16
bit_length = 8
[[frame.can."0x705".mux."1".signals]]
name = "Case_Over_Plain"
start_bit = 8
bit_length = 8
[[frame.can."0x705".mux."1".signals]]
name = "Case_Alone"
start_bit = 24
bit_length = 8
[frame.can."0x005"]
length = 8
mirror_of = "0x705"
[[frame.can."0x005".signals]]
name = "Own"
start_bit = 32
bit_length = 8
"#;

    fn mirror_signals(source: [u8; 8], mirror: [u8; 8]) -> HashMap<String, serde_json::Value> {
        let catalog = wslib_wiretap_catalogue::Catalogue::parse(MIRRORED_MUX).expect("catalogue parses");
        let mut tracker = wslib_wiretap_catalogue::MirrorTracker::new(&catalog);
        for k in 0..3 {
            tracker.observe(FrameKey::new(0x705, false), &source, f64::from(k));
            tracker.observe(FrameKey::new(0x005, false), &mirror, f64::from(k) + 0.01);
        }
        let (_, verdict) = tracker.verdicts().next().expect("0x005 is tracked");
        let frame = can(0x005, 0, mirror.to_vec());
        let entry = decode_entry(&catalog, &frame, Some(&verdict), &[]).expect("mirror decodes");
        serde_json::to_value(entry.signals)
            .expect("signals serialise")
            .as_array()
            .expect("signals")
            .iter()
            .map(|s| (s["name"].as_str().expect("named").to_string(), s.clone()))
            .collect()
    }

    /// Byte 1 differs. The mux case signal reading it was compared, through the
    /// plain signal over the same byte; the one at byte 3 was not, so it has no
    /// verdict rather than the frame's; the mirror's own signal is never compared.
    #[test]
    fn a_mirror_signal_takes_the_verdict_of_the_bytes_it_covers() {
        let source = [0x10, 0x20, 0x01, 0x40, 0x50, 0, 0, 0];
        let mut mirror = source;
        mirror[1] = 0x21;
        mirror[3] = 0x41;
        let signals = mirror_signals(source, mirror);
        assert_eq!(signals["Plain"]["mirrorMismatch"], true);
        assert_eq!(signals["Case_Over_Plain"]["mirrorMismatch"], true);
        assert!(signals["Case_Alone"].get("mirrorMismatch").is_none());
        assert!(signals["Own"].get("mirrorMismatch").is_none());

        let signals = mirror_signals(source, source);
        assert_eq!(signals["Plain"]["mirrorMismatch"], false);
        assert_eq!(signals["Case_Over_Plain"]["mirrorMismatch"], false);
        assert!(signals["Case_Alone"].get("mirrorMismatch").is_none());
    }

    /// A vendor message between the request and its response neither pairs
    /// with either nor displaces the request's stamp.
    #[test]
    fn a_tunnel_response_carries_its_latency_past_an_interleaved_vendor_message() {
        let catalog = tunnel_catalogue("");
        let session = "tunnel-latency";
        attach_catalog(session, None, catalog.clone());
        let tunnels = tunnel_decoders(session);
        let mut frames = Vec::new();
        for (t, body) in [
            (1_000, vec![0x01, 0x04, 0x4D, 0xE2, 0x00, 0x02]),
            (2_000, vec![0x01, 0x60, 0x00, 0x01, 0x0A]),
            (5_000, vec![0x01, 0x04, 0x04, 0x01, 0x2C, 0x00, 0x00]),
        ] {
            frames.extend(rtu(&body).chunks(8).map(|c| can(0x1E0, t, c.to_vec())));
        }
        let json = encode_decoded_batch(session, &frames, &catalog, None, tunnels.as_ref(), true, None);
        detach_catalog(session);

        let batch: Vec<serde_json::Value> = serde_json::from_slice(&json).expect("JSON array");
        let transactions: Vec<_> = batch
            .iter()
            .filter_map(|e| e["tunnel"].as_array())
            .flatten()
            .map(|t| (t["function"].as_u64().expect("function"), t.get("latencyUs").cloned()))
            .collect();
        assert_eq!(
            transactions,
            [
                (0x04, None),
                (0x60, None),
                (0x04, Some(serde_json::json!(4_000))),
            ]
        );
    }

    /// The wire cost of routing every frame, on a bus where the catalogue
    /// covers a third of the ids. Run with `--nocapture` for the numbers.
    #[test]
    fn routing_every_frame_costs_less_than_doubling_the_batch() {
        let mut toml = String::from("[meta]\nname = \"third\"\n");
        for id in 0x100..0x10A {
            toml += &format!("[frame.can.\"0x{id:X}\"]\nlength = 8\n");
            for (n, name) in ["Pack_Voltage", "Pack_Current", "Cell_Temperature_Max", "State_Of_Charge"]
                .iter()
                .enumerate()
            {
                toml += &format!(
                    "[[frame.can.\"0x{id:X}\".signals]]\nname = \"{name}\"\nstart_bit = {}\nbit_length = 16\nfactor = 0.1\nunit = \"V\"\n",
                    n * 16
                );
            }
        }
        let catalog = wslib_wiretap_catalogue::Catalogue::parse(&toml).expect("catalogue parses");
        let frames: Vec<_> = (0..300u32)
            .map(|i| can(0x100 + (i % 30), u64::from(i) * 1_000, vec![0x12, 0x34, 0x56, 0x78, 0x9A, 0xBC, 0xDE, 0xF0]))
            .collect();
        let decoded_only = encode_decoded_batch("size", &frames, &catalog, None, None, false, None).len();
        let routed = encode_decoded_batch("size", &frames, &catalog, None, None, true, None).len();
        eprintln!(
            "DecodedSignals bytes per 300-frame batch: decoded only {decoded_only}, routed {routed} ({:.2}x)",
            routed as f64 / decoded_only as f64
        );
        assert!(routed < decoded_only * 2);
    }

    /// Capture playback delivers frames through `send_frames`, not the
    /// capture-offset path, and must reach the Decoder all the same.
    #[test]
    fn a_playback_batch_carries_its_decode_at_the_captures_stamp() {
        let session = "playback-decode";
        attach_catalog(session, None, wslib_wiretap_catalogue::Catalogue::parse(ROUTED).expect("catalogue parses"));
        let messages = frame_batch_messages(session, &[can(0x1A5, 1_234_567, vec![7; 8])], None);
        detach_catalog(session);

        let decoded = messages
            .iter()
            .find(|(kind, _)| *kind == MsgType::DecodedSignals)
            .expect("a DecodedSignals batch");
        let batch: Vec<serde_json::Value> = serde_json::from_slice(&decoded.1).expect("JSON array");
        assert_eq!(batch[0]["t"], 1_234_567);
        assert_eq!(batch[0]["maskedFrameId"], 0x100);
    }

    #[test]
    fn a_joining_window_alone_receives_the_tunnel_backlog_addressed_to_its_subscriber() {
        use crate::ws::server::outbox::{self, Recipient};
        const JOINING: usize = 7_001;
        const CHANNEL: u8 = 201;
        let session = "joining-window-backlog";
        crate::capture_db::use_in_memory_database();
        crate::capture_store::create_session_capture(
            session,
            crate::capture_store::CaptureKind::Frames,
            session.to_string(),
        );
        let mut frames = Vec::new();
        for (t, body) in [
            (1_000, vec![0x01, 0x04, 0x4D, 0xE2, 0x00, 0x02]),
            (5_000, vec![0x01, 0x04, 0x04, 0x01, 0x2C, 0x00, 0x00]),
        ] {
            frames.extend(rtu(&body).chunks(8).map(|c| can(0x1E0, t, c.to_vec())));
        }
        crate::capture_db::wait(crate::capture_store::append_frames_to_session(session, frames));
        outbox::subscribe(session, CHANNEL);
        send_new_frames(session);

        tauri::async_runtime::block_on(crate::catalog::dispatch_catalog_command(
            "catalog.attach",
            serde_json::json!({ "session_id": session, "content": tunnel_catalogue_toml(""), "subscriber": "main_dashboard" }),
            JOINING,
        ))
        .expect("attach");
        detach_catalog(session);

        let sent = outbox::sent(CHANNEL, MsgType::DecodedBacklog);
        let [(recipient, payload)] = sent.as_slice() else { panic!("one backlog, got {}", sent.len()) };
        assert_eq!(*recipient, Recipient::Conn(JOINING));
        assert_eq!(payload[..2], [0, 14]);
        assert_eq!(&payload[2..16], b"main_dashboard");
        assert!(serde_json::from_slice::<Vec<serde_json::Value>>(&payload[16..]).is_ok_and(|d| !d.is_empty()));
    }

    #[test]
    fn a_watched_session_records_its_history_and_an_attach_backlog_replaces_it_once() {
        use crate::ws::server::outbox;
        use serde_json::json;
        const CHANNEL: u8 = 203;
        const WINDOW: usize = 7_002;
        let session = "dashboard-history-recording";
        let _db = crate::capture_db::use_own_database();
        crate::capture_store::create_session_capture(session, CaptureKind::Frames, session.to_string());
        attach_catalog(session, None, wslib_wiretap_catalogue::Catalogue::parse(ROUTED).expect("catalogue parses"));
        let watch = json!({ "session_id": session, "signals": [{ "frameId": 0x100, "name": "byte[1]" }], "heatmaps": [0x100] });
        crate::adhoc::dispatch_adhoc_command("adhoc.set", watch, WINDOW).unwrap();
        let on_bus_1 = FrameMessage { bus: 1, ..can(0x1A5, 1_000, vec![1, 10, 0, 0, 0, 0, 0, 0]) };
        crate::capture_db::wait(crate::capture_store::append_frames_to_session(session, vec![can(0x100, 3_000, vec![3, 30, 0, 0, 0, 0, 0, 0]), on_bus_1]));
        outbox::subscribe(session, CHANNEL);
        let values = |name: &str| {
            let series = crate::dashboard_history::dispatch(
                "dashboard.series",
                json!({ "session_id": session, "signals": [{ "frameId": 0x100, "name": name }] }),
            )
            .unwrap();
            series[0]["v"].clone()
        };

        send_new_frames(session);
        assert_eq!((values("Level"), values("byte[1]")), (json!([1.0, 3.0]), json!([10.0, 30.0])));

        redecode_delivered(session, WINDOW, "main_dashboard");
        assert_eq!((values("Level"), values("byte[1]")), (json!([1.0, 3.0]), json!([10.0, 30.0])));
        let toggles = crate::dashboard_history::dispatch("dashboard.bitChanges", json!({ "session_id": session })).unwrap();
        assert_eq!(toggles[0]["frames"], 2);

        crate::adhoc::dispatch_adhoc_command("adhoc.clear", json!({ "session_id": session }), WINDOW).unwrap();
        detach_catalog(session);
        assert_eq!(values("Level"), json!([]));
    }

    fn json_entries(decoded: &[u8]) -> Vec<serde_json::Value> {
        if decoded.is_empty() { Vec::new() } else { serde_json::from_slice(decoded).expect("JSON array") }
    }

    /// Each page's entries' stamps, and whether it was sent as the first.
    fn backlog_pages(session: &str, page: usize, mut on_page: impl FnMut()) -> Vec<(Vec<u64>, bool)> {
        let mut pages = Vec::new();
        redecode_pages(session, page, |decoded, first| {
            on_page();
            pages.push((json_entries(&decoded).iter().map(|e| e["t"].as_u64().expect("t")).collect(), first));
            true
        });
        pages
    }

    #[test]
    fn a_long_backlog_goes_out_page_by_page_in_order_before_newer_frames() {
        use crate::ws::server::outbox;
        const CHANNEL: u8 = 204;
        let session = "paged-backlog";
        crate::capture_db::use_in_memory_database();
        crate::capture_store::create_session_capture(session, CaptureKind::Frames, session.to_string());
        let level = |t| can(0x100, t, vec![t as u8; 8]);
        crate::capture_db::wait(crate::capture_store::append_frames_to_session(session, (1..=7).map(level).collect()));
        attach_catalog(session, None, wslib_wiretap_catalogue::Catalogue::parse(ROUTED).expect("catalogue parses"));
        outbox::subscribe(session, CHANNEL);
        send_new_frames(session);
        assert_eq!(outbox::sent(CHANNEL, MsgType::FrameData).len(), 1);

        let delivered = Arc::new(Mutex::new(Vec::new()));
        let mut newer = None;
        let pages = backlog_pages(session, 3, || {
            newer.get_or_insert_with(|| {
                let delivered = delivered.clone();
                std::thread::spawn(move || {
                    crate::capture_db::wait(crate::capture_store::append_frames_to_session(session, vec![level(8)]));
                    send_new_frames(session);
                    delivered.lock().unwrap().push("newer");
                })
            });
            std::thread::sleep(std::time::Duration::from_millis(20));
            delivered.lock().unwrap().push("page");
        });
        newer.expect("a page was sent").join().unwrap();
        detach_catalog(session);

        assert_eq!(pages, [(vec![1, 2, 3], true), (vec![4, 5, 6], false), (vec![7], false)]);
        assert_eq!(*delivered.lock().unwrap(), ["page", "page", "page", "newer"]);
        assert_eq!(outbox::sent(CHANNEL, MsgType::FrameData).len(), 1, "the newer frames went once the backlog had");
    }

    #[test]
    fn a_backlog_that_decodes_nothing_is_still_sent_once() {
        use crate::ws::server::outbox;
        let session = "empty-backlog";
        let _db = crate::capture_db::use_own_database();
        crate::capture_store::create_session_capture(session, CaptureKind::Frames, session.to_string());
        crate::capture_db::wait(crate::capture_store::append_frames_to_session(session, (1..=5).map(|t| can(0x2A5, t, vec![0; 8])).collect()));
        attach_catalog(session, None, wslib_wiretap_catalogue::Catalogue::parse(ROUTED).expect("catalogue parses"));
        outbox::subscribe(session, 205);
        send_new_frames(session);

        let pages = backlog_pages(session, 2, || {});
        detach_catalog(session);
        assert_eq!(pages, [(vec![], true)]);
    }

    #[test]
    fn a_paged_backlog_renders_only_the_newest_tunnel_messages() {
        use crate::ws::server::outbox;
        const REQUESTS: u64 = MAX_RENDERED_TUNNEL_MESSAGES as u64 + 100;
        let session = "paged-tunnel-backlog";
        let _db = crate::capture_db::use_own_database();
        crate::capture_store::create_session_capture(session, CaptureKind::Frames, session.to_string());
        let request = rtu(&[0x01, 0x04, 0x4D, 0xE2, 0x00, 0x02]);
        crate::capture_db::wait(crate::capture_store::append_frames_to_session(session, (1..=REQUESTS).map(|t| can(0x1E0, t, request.clone())).collect()));
        attach_catalog(session, None, tunnel_catalogue(""));
        outbox::subscribe(session, 206);
        send_new_frames(session);

        let mut rendered = Vec::new();
        redecode_pages(session, 64, |decoded, _| {
            rendered.extend(json_entries(&decoded).iter().filter(|e| e["tunnel"].as_array().is_some_and(|t| !t.is_empty())).map(|e| e["t"].as_u64()));
            true
        });
        detach_catalog(session);

        assert_eq!(rendered.len(), MAX_RENDERED_TUNNEL_MESSAGES);
        assert_eq!(rendered[0], Some(REQUESTS - MAX_RENDERED_TUNNEL_MESSAGES as u64 + 1));
    }

    #[test]
    fn a_second_subscriber_does_not_skip_frames_the_first_has_not_been_sent() {
        use crate::ws::server::outbox;
        const CHANNEL: u8 = 214;
        let session = "second-subscriber-offset";
        let _db = crate::capture_db::use_own_database();
        crate::capture_store::create_session_capture(session, CaptureKind::Frames, session.to_string());
        crate::capture_db::wait(crate::capture_store::append_frames_to_session(session, vec![can(0x100, 1, vec![0; 8])]));
        outbox::subscribe(session, CHANNEL);
        reset_frame_offset(session);

        crate::capture_db::wait(crate::capture_store::append_frames_to_session(session, vec![can(0x100, 2, vec![0; 8])]));
        reset_frame_offset(session);
        send_new_frames(session);

        assert_eq!(outbox::sent(CHANNEL, MsgType::FrameData).len(), 1, "the frame after the first subscribe was sent");
    }

    #[test]
    fn a_modbus_row_is_no_sample_of_a_mirror_sharing_its_id() {
        let session = "modbus-row-mirror-id";
        attach_catalog(session, None, wslib_wiretap_catalogue::Catalogue::parse(MIRRORED_MUX).expect("catalogue parses"));
        let source = vec![0x10, 0x20, 0x01, 0x40, 0x50, 0, 0, 0];
        let row = |id, t| FrameMessage { protocol: "modbus_rtu".to_string(), ..can(id, t, vec![0xFF; 8]) };
        let frames = [can(0x705, 0, source.clone()), can(0x005, 10_000, source), row(0x705, 20_000)];
        let verdicts = mirror_verdicts(session, &frames);
        detach_catalog(session);
        let verdicts = verdicts.expect("0x005 is tracked");
        let mirror = verdicts.get(&frames[1]).expect("the mirror has a verdict");
        assert_eq!(mirror.mismatched_byte_indices, [0usize; 0], "the row was not compared");
        assert!(verdicts.get(&row(0x005, 30_000)).is_none(), "a Modbus row is no mirror");
    }

    #[test]
    fn a_second_subscriber_keeps_the_mirror_state() {
        use crate::ws::server::outbox;
        const CHANNEL: u8 = 217;
        let session = "second-subscriber-mirror";
        let _db = crate::capture_db::use_own_database();
        crate::capture_store::create_session_capture(session, CaptureKind::Frames, session.to_string());
        attach_catalog(session, None, wslib_wiretap_catalogue::Catalogue::parse(MIRRORED_MUX).expect("catalogue parses"));
        outbox::subscribe(session, CHANNEL);
        reset_frame_offset(session);
        let source = vec![0x10, 0x20, 0x01, 0x40, 0x50, 0, 0, 0];
        let frames = (0..3u64).flat_map(|k| [can(0x705, k * 1_000_000, source.clone()), can(0x005, k * 1_000_000 + 10_000, source.clone())]);
        crate::capture_db::wait(crate::capture_store::append_frames_to_session(session, frames.collect()));
        send_new_frames(session);
        let compared = || mirror_tracker(session).expect("tracked").lock().unwrap().verdicts().any(|(_, v)| v.is_valid.is_some());
        assert!(compared(), "the first subscriber's frames were compared");

        reset_frame_offset(session);
        let kept = compared();
        detach_catalog(session);
        assert!(kept, "the second subscribe kept the mirror verdicts");
    }

    #[test]
    fn a_restarted_session_sends_its_new_capture_from_the_start() {
        use crate::ws::server::outbox;
        const CHANNEL: u8 = 200;
        let session = "restart-new-capture-offset";
        let _db = crate::capture_db::use_own_database();
        let start_capture = || crate::capture_store::create_session_capture(session, CaptureKind::Frames, session.to_string());
        let receive = |frames| {
            crate::capture_db::wait(crate::capture_store::append_frames_to_session(session, frames));
            send_new_frames(session);
            outbox::sent(CHANNEL, MsgType::FrameData).len()
        };
        start_capture();
        outbox::subscribe(session, CHANNEL);
        reset_frame_offset(session);
        assert_eq!(receive((1..=3).map(|t| can(0x100, t, vec![0; 8])).collect()), 1);

        crate::capture_store::orphan_captures_for_session(session);
        start_capture();
        assert_eq!(receive(vec![can(0x100, 4, vec![0; 8])]), 1, "the new capture's first frame was sent");
    }

    #[test]
    fn a_capture_created_before_anyone_subscribes_is_not_sent_as_new() {
        use crate::ws::server::outbox;
        const CHANNEL: u8 = 207;
        let session = "unsubscribed-new-capture-offset";
        let _db = crate::capture_db::use_own_database();
        crate::capture_store::create_session_capture(session, CaptureKind::Frames, session.to_string());
        crate::capture_db::wait(crate::capture_store::append_frames_to_session(session, vec![can(0x100, 1, vec![0; 8])]));
        outbox::subscribe(session, CHANNEL);
        reset_frame_offset(session);
        send_new_frames(session);
        assert!(outbox::sent(CHANNEL, MsgType::FrameData).is_empty());
    }

    #[test]
    fn frames_after_a_clear_are_sent_from_the_cleared_capture_start() {
        use crate::ws::server::outbox;
        const CHANNEL: u8 = 215;
        let session = "clear-restarts-offset";
        let _db = crate::capture_db::use_own_database();
        let capture = crate::capture_store::create_session_capture(session, CaptureKind::Frames, session.to_string());
        outbox::subscribe(session, CHANNEL);
        reset_frame_offset(session);
        crate::capture_db::wait(crate::capture_store::append_frames_to_session(
            session,
            vec![can(0x100, 1, vec![0; 8]), can(0x100, 2, vec![0; 8]), can(0x100, 3, vec![0; 8])],
        ));
        send_new_frames(session);
        outbox::sent(CHANNEL, MsgType::FrameData);
        outbox::sent(CHANNEL, MsgType::FrameCounts);

        crate::capture_store::clear_capture(&capture).expect("clear");
        let counts = || outbox::sent(CHANNEL, MsgType::FrameCounts).into_iter().map(|(_, p)| p).collect::<Vec<_>>();
        assert_eq!(counts(), [protocol::encode_frame_counts(0, 0)], "the clear zeroes the counts");

        crate::capture_db::wait(crate::capture_store::append_frames_to_session(session, vec![can(0x200, 4, vec![0; 8])]));
        send_new_frames(session);
        assert_eq!(outbox::sent(CHANNEL, MsgType::FrameData).len(), 1, "the frame after the clear was sent");
        assert_eq!(counts(), [protocol::encode_frame_counts(1, 1)]);
    }

    #[test]
    fn the_inventory_is_sent_whole_on_subscribe_then_only_as_it_changes() {
        use crate::ws::server::outbox;
        const CHANNEL: u8 = 202;
        let session = "frame-inventory-push";
        let _db = crate::capture_db::use_own_database();
        let capture = crate::capture_store::create_session_capture(
            session,
            crate::capture_store::CaptureKind::Frames,
            session.to_string(),
        );
        let inventories = || -> Vec<FrameInventoryMsg> {
            outbox::sent(CHANNEL, MsgType::FrameInventory)
                .into_iter()
                .map(|(_, payload)| serde_json::from_slice(&payload).expect("FrameInventoryMsg JSON"))
                .collect()
        };
        let ids = |msg: &FrameInventoryMsg| msg.rows.iter().map(|r| r.frame_id).collect::<Vec<_>>();

        crate::capture_db::wait(crate::capture_store::append_frames_to_session(session, vec![can(0x100, 1, vec![0; 8]), can(0x101, 2, vec![0; 8])]));
        outbox::subscribe(session, CHANNEL);
        reset_frame_offset(session);
        let [whole] = inventories().try_into().expect("one inventory on subscribe");
        assert!(whole.reset);
        assert_eq!(ids(&whole), [0x100, 0x101]);

        crate::capture_db::wait(crate::capture_store::append_frames_to_session(session, vec![can(0x100, 3, vec![0; 8]), can(0x101, 4, vec![0; 4])]));
        send_new_frames(session);
        let [delta] = inventories().try_into().expect("one delta");
        assert!(!delta.reset);
        assert_eq!(ids(&delta), [0x101]);
        assert!(delta.rows[0].has_dlc_mismatch);

        crate::capture_db::wait(crate::capture_store::append_frames_to_session(session, vec![can(0x100, 5, vec![0; 8])]));
        send_new_frames(session);
        assert!(inventories().is_empty(), "nothing changed, nothing sent");

        crate::capture_store::clear_capture(&capture).expect("clear");
        let [cleared] = inventories().try_into().expect("one inventory on clear");
        assert_eq!(cleared, FrameInventoryMsg { reset: true, rows: Vec::new() });
    }

    #[tokio::test]
    async fn a_session_recreated_under_its_id_is_sent_its_new_captures_frames() {
        use crate::io::test_source::TestSource;
        use crate::ws::server::outbox;
        const CHANNEL: u8 = 218;
        let session = "f_recreated-offset";
        let _db = crate::capture_db::use_own_database();
        let open = || async {
            crate::io::create_session(session.into(), Box::new(TestSource::new(session)), None, None, None, vec![]).await;
            crate::capture_store::create_session_capture(session, CaptureKind::Frames, session.to_string());
        };
        let append = |count: u64| {
            crate::capture_db::wait(crate::capture_store::append_frames_to_session(
                session,
                (0..count).map(|t| can(0x100, t, vec![0; 8])).collect(),
            ))
        };
        open().await;
        outbox::subscribe(session, CHANNEL);
        reset_frame_offset(session);
        append(3);
        send_new_frames(session);
        outbox::sent(CHANNEL, MsgType::FrameData);

        crate::io::destroy_session(session, false).await.unwrap();
        open().await;
        append(1);
        send_new_frames(session);

        assert_eq!(outbox::sent(CHANNEL, MsgType::FrameData).len(), 1, "the recreated session's first frame was sent");
    }

    const HEADERED: &str = r#"
[meta]
name = "headered"
[meta.can]
frame_id_mask = 0x1FFFFF00
[meta.can.fields]
pgn = { mask = 0x1FFFFF00, format = "hex" }
source_address = { mask = 0x000000FF, format = "decimal" }
[frame.can.0x18EF0000]
length = 8
[[frame.can.0x18EF0000.signals]]
name = "Mode"
start_bit = 0
bit_length = 8
format = "enum"
enum = { 1 = "run", 2 = "stop" }
[[frame.can.0x18EF0000.signals]]
name = "Volts"
start_bit = 8
bit_length = 16
factor = 0.1
unit = "V"
[[frame.can.0x18EF0000.signals]]
name = "Huge"
start_bit = 0
bit_length = 64
factor = 1e10
"#;

    fn golden_mirror_entry<R>(read: impl FnOnce(&DecodedFrameMsg) -> R) -> R {
        let catalog = wslib_wiretap_catalogue::Catalogue::parse(MIRRORED_MUX).expect("catalogue parses");
        let source = [0x10, 0x20, 0x01, 0x40, 0x50, 0, 0, 0];
        let mirror = [0x10, 0x21, 0x01, 0x41, 0x50, 0, 0, 0];
        let mut tracker = wslib_wiretap_catalogue::MirrorTracker::new(&catalog);
        for k in 0..3 {
            tracker.observe(FrameKey::new(0x705, false), &source, f64::from(k));
            tracker.observe(FrameKey::new(0x005, false), &mirror, f64::from(k) + 0.01);
        }
        let (_, verdict) = tracker.verdicts().next().expect("0x005 is tracked");
        let frame = can(0x005, 3, mirror.to_vec());
        read(&decode_entry(&catalog, &frame, Some(&verdict), &[]).expect("mirror decodes"))
    }

    /// `DecodedSignals` bytes for every entry shape: header fields and a source
    /// address, a mux and a mirror verdict, a tunnel message with its latency,
    /// a checksum, the unmatched and short entries, and UDS exchanges.
    fn golden_batches() -> Vec<String> {
        let headered = wslib_wiretap_catalogue::Catalogue::parse(HEADERED).expect("catalogue parses");
        let unmatched = FrameMessage { source_address: Some(0x42), ..can(0x18EE0042, 7, vec![9]) };
        let headered_batch =
            encode_decoded_batch("golden", &[can(0x18EF0042, 5, vec![2, 0x01, 0x02, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]), unmatched], &headered, None, None, true, None);

        let mirror_entry = golden_mirror_entry(|entry| serde_json::to_vec(entry).unwrap());

        let tunnelled = tunnel_catalogue("");
        let session = "golden-tunnel";
        attach_catalog(session, None, tunnelled.clone());
        let tunnels = tunnel_decoders(session);
        let mut frames = Vec::new();
        for (t, body) in [
            (1_000, vec![0x01, 0x04, 0x4D, 0xE2, 0x00, 0x02]),
            (5_000, vec![0x01, 0x04, 0x04, 0x01, 0x2C, 0x00, 0x00]),
            (6_000, vec![0x01, 0x81, 0x02]),
        ] {
            frames.extend(rtu(&body).chunks(8).map(|c| can(0x1E0, t, c.to_vec())));
        }
        let tunnel_batch = encode_decoded_batch(session, &frames, &tunnelled, None, tunnels.as_ref(), true, None);
        detach_catalog(session);

        let serial = wslib_wiretap_catalogue::Catalogue::parse(SERIAL).expect("catalogue parses");
        let serial_batch = encode_decoded_batch(
            "golden",
            &[framed("serial", 1, vec![0x01, 0x02, 0x03, 0x00]), framed("serial", 1, vec![0x01])],
            &serial,
            None,
            None,
            true,
            None,
        );

        let uds = wslib_wiretap_catalogue::Catalogue::parse(UDS_CATALOGUE).expect("catalogue parses");
        let session = "golden-uds";
        attach_catalog(session, None, uds.clone());
        let tunnels = tunnel_decoders(session);
        let uds_batch = encode_decoded_batch(session, &uds_conversation(), &uds, None, tunnels.as_ref(), false, None);
        detach_catalog(session);

        [headered_batch, mirror_entry, tunnel_batch, serial_batch, uds_batch]
            .into_iter()
            .map(|bytes| String::from_utf8(bytes).unwrap())
            .collect()
    }

    /// Captured from the `json!` builders these structs replaced.
    const GOLDEN: &str = include_str!("decoded-golden.jsonl");

    #[test]
    fn decoded_signals_bytes_are_unchanged() {
        assert_eq!(golden_batches(), GOLDEN.lines().collect::<Vec<_>>());
    }

    /// MCP's `get_decoded_signals` reads `decode_entry` as a JSON value.
    #[test]
    fn decode_entry_reads_as_the_same_json_value() {
        let value = golden_mirror_entry(|entry| serde_json::to_value(entry).unwrap());
        assert_eq!(value.to_string(), GOLDEN.lines().nth(1).unwrap());
    }

    #[test]
    fn decoded_and_unmatched_entries_carry_the_frames_can_flags_and_an_rtrs_requested_length() {
        let headered = wslib_wiretap_catalogue::Catalogue::parse(HEADERED).expect("catalogue parses");
        let fd = |id| FrameMessage { is_fd: true, is_brs: true, ..can(id, 0, vec![2, 0x01, 0x02, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]) };
        let rtr = |id| FrameMessage { is_rtr: true, dlc: 6, ..can(id, 0, vec![]) };
        let frames = [fd(0x18EF0042), fd(0x18EE0042), rtr(0x18EF0042), rtr(0x18EE0042)];
        let bytes = encode_decoded_batch("can-flags", &frames, &headered, None, None, true, None);
        let entries: Vec<serde_json::Value> = serde_json::from_slice(&bytes).unwrap();

        let seen: Vec<_> =
            entries.iter().map(|e| serde_json::json!([e["kind"], e["isFd"], e["isBrs"], e["isRtr"], e["dlc"]])).collect();
        assert_eq!(
            seen,
            [
                serde_json::json!([null, true, true, null, 8]),
                serde_json::json!(["unmatched", true, true, false, 8]),
                serde_json::json!(["unmatched", false, false, true, 6]),
                serde_json::json!(["unmatched", false, false, true, 6]),
            ]
        );
    }

    #[test]
    fn decoded_and_unmatched_entries_carry_the_frames_id_format() {
        let catalog = wslib_wiretap_catalogue::Catalogue::parse(ROUTED).expect("catalogue parses");
        let extended = |id| FrameMessage { is_extended: true, ..can(id, 0, vec![7; 8]) };
        let seen: Vec<_> = entries(&catalog, &[extended(0x1A5), extended(0x2A5)], true)
            .iter()
            .map(|e| e["isExtended"].clone())
            .collect();
        assert_eq!(seen, [true, true]);
    }

    #[test]
    fn decoded_and_unmatched_entries_carry_the_frames_esi_flag() {
        let headered = wslib_wiretap_catalogue::Catalogue::parse(HEADERED).expect("catalogue parses");
        let esi = |id| FrameMessage { is_fd: true, is_esi: true, ..can(id, 0, vec![2, 0x01, 0x02, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]) };
        let bytes = encode_decoded_batch("can-esi", &[esi(0x18EF0042), esi(0x18EE0042)], &headered, None, None, true, None);
        let entries: Vec<serde_json::Value> = serde_json::from_slice(&bytes).unwrap();
        let seen: Vec<_> = entries.iter().map(|e| serde_json::json!([e["kind"], e["isEsi"]])).collect();
        assert_eq!(seen, [serde_json::json!([null, true]), serde_json::json!(["unmatched", true])]);
    }

    #[test]
    fn an_out_of_range_signal_sends_a_null_scaled_value() {
        let catalog = wslib_wiretap_catalogue::Catalogue::parse(
            r#"
[meta]
name = "huge"

[frame.can.0x104]
length = 8

[[frame.can.0x104.signals]]
name = "Huge"
start_bit = 0
bit_length = 64
factor = 1e10
"#,
        )
        .expect("catalogue parses");

        let decoded = wslib_wiretap_catalogue::decode::decode_by_id(&catalog, 0x104, &[0xFF; 8]).expect("decodes");
        let json = serde_json::to_value(DecodedSignalValue::from(decoded.signals[0].clone())).unwrap();

        assert_eq!(json["scaled"], serde_json::Value::Null);
        assert_eq!(json["display"], "(out of range)");
    }
}
