// Copyright 2026 Wired Square Pty Ltd

use wslib_can::{CanFlags, CanFrame};
use wslib_wiretap_protocol::ingest::{ID_ARB_MASK, ID_EXTENDED, ID_TX};

pub const PROTOCOL_VERSION: u8 = 3;
pub const HEADER_SIZE: usize = 4;

/// Named constants as a table, for the frontend's generated copy.
macro_rules! wire_table {
    ($table:ident: $ty:ty = [$($name:ident),* $(,)?]) => {
        pub const $table: &[(&str, $ty)] = &[$((stringify!($name), $name),)*];
    };
}

// The CAN `id_flags` word's bits that `encode_frame_batch` sets.
wire_table!(ID_FLAGS: u32 = [ID_ARB_MASK, ID_EXTENDED, ID_TX]);

/// The state byte of `SessionState` and `SessionLifecycle` indexes this table.
pub const SESSION_STATES: [&str; 5] = ["stopped", "starting", "running", "paused", "error"];

/// The reason byte of `StreamEnded` indexes this table.
pub const STREAM_END_REASONS: [&str; 5] = ["complete", "disconnected", "error", "stopped", "paused"];

/// The severity byte of `SessionError` indexes this table.
pub const SESSION_ERROR_SEVERITIES: [&str; 2] = ["fault", "routine"];

/// The transition byte of a scoped `SessionLifecycle` indexes this table.
pub const SESSION_TRANSITIONS: [&str; 5] =
    ["suspended", "switched_to_capture", "resuming", "returned_to_live", "capabilities_changed"];

/// The mode byte of a scoped `SessionLifecycle` indexes this table.
pub const SESSION_MODES: [&str; 4] = ["live", "recorded", "capture", "replaying"];

pub const CAPTURE_AVAILABLE: u8 = 1 << 0;
pub const HAS_CAPTURE_ID: u8 = 1 << 1;
pub const HAS_CAPTURE_KIND: u8 = 1 << 2;
pub const HAS_TIME_RANGE: u8 = 1 << 3;
wire_table!(STREAM_ENDED_FLAGS: u8 = [CAPTURE_AVAILABLE, HAS_CAPTURE_ID, HAS_CAPTURE_KIND, HAS_TIME_RANGE]);

/// A wire enum: the type, its `TryFrom` and the name/value table the
/// frontend's constants are generated from, from one list.
macro_rules! wire_enum {
    (
        $(#[$meta:meta])*
        pub enum $name:ident: $repr:ty, $error:ident {
            $($(#[$vmeta:meta])* $variant:ident = $value:literal,)*
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        #[repr($repr)]
        pub enum $name {
            $($(#[$vmeta])* $variant = $value,)*
        }

        impl $name {
            pub const VARIANTS: &[(&str, $name)] = &[$((stringify!($variant), $name::$variant),)*];
        }

        impl TryFrom<$repr> for $name {
            type Error = ProtocolError;

            fn try_from(value: $repr) -> Result<Self, Self::Error> {
                match value {
                    $($value => Ok($name::$variant),)*
                    other => Err(ProtocolError::$error(other)),
                }
            }
        }
    };
}

wire_enum! {
    pub enum MsgType: u8, InvalidMsgType {
        FrameData        = 0x01,
        SessionState     = 0x02,
        StreamEnded      = 0x03,
        SessionError     = 0x04,
        PlaybackPosition = 0x05,
        DeviceConnected  = 0x06,
        CaptureChanged   = 0x07,
        SessionLifecycle = 0x08,
        SessionInfo      = 0x09,
        Reconfigured     = 0x0A,
        TransmitUpdated  = 0x0B,
        ReplayState      = 0x0C,
        TestPatternState = 0x0D,
        OtaEvent         = 0x0E,
        // The whole Transmit queue as JSON (`TransmitQueue`) after every change.
        TransmitQueue    = 0x0F,
        Subscribe        = 0x10,
        Unsubscribe      = 0x11,
        SubscribeAck     = 0x12,
        SubscribeNack    = 0x13,
        // Decoded signals pushed alongside FrameData when a catalogue is attached to
        // the session (decode happens once, in Rust). Raw FrameData still flows for
        // Discovery/Analysis/raw-hex/Calculator.
        DecodedSignals   = 0x14,
        AttachToPanel    = 0x15,
        // Live frame counters for a streaming session, pushed on the frame cadence so
        // the frontend renders counts straight from the backend (no TS-side counting).
        FrameCounts      = 0x16,
        // Cross-window open-app roster snapshot (every open session-aware app instance,
        // across all windows). Opaque JSON; the frontend replaces its roster state.
        OpenAppsChanged  = 0x17,
        // Global signal: the decoder-catalogue list changed (mutation, decoder-dir
        // change, or filesystem watcher). The frontend reconciles via list_catalogs.
        CatalogListChanged = 0x18,
        // Live byte total for a session's byte capture, plus that capture's id. Raw serial
        // bytes are read from the capture, not streamed, so this is the whole byte signal.
        ByteCounts       = 0x19,
        // Modbus discovery sweep progress, on the scan session's own channel — the
        // frames it finds ride the same channel, so the terminal state is ordered
        // against StreamEnded rather than racing it on a separate transport.
        ModbusScanState  = 0x1A,
        // An attach's DecodedSignals for the frames already delivered, sent only to
        // the attaching window: a u16 BE length and the attaching subscriber's id,
        // then the batch. That subscriber replaces what it holds with it.
        DecodedBacklog   = 0x1B,
        // A Dashboard window's ad-hoc signal values, seen frame ids and heatmap
        // toggle counts for a frame batch, sent only to the window that set them.
        AdhocSignals     = 0x1C,
        // Global signal: the capture list changed (create, delete, rename, pin, owner,
        // orphan, finalise, copy, clear). The frontend reconciles via list_orphaned_captures.
        CaptureListChanged = 0x1D,
        // Global: one entry appended to the session log, as JSON. Catch up with get_session_log.
        SessionLogAppended = 0x1E,
        // A session's buses in trouble and the sends a transmit timeout lost, as JSON
        // (`BusStatusMsg`). The whole list each time; the frontend replaces what it holds.
        BusStatus        = 0x1F,
        Command          = 0x20,
        CommandResponse  = 0x21,
        // A session's frame inventory as JSON (`FrameInventoryMsg`): every identity on
        // subscribe or clear (`reset`), then only the rows that changed, on the frame cadence.
        FrameInventory   = 0x22,
        // The whole Query queue as JSON (`QueryQueue`) after every change.
        QueryQueue       = 0x23,
        // The rest of a DecodedBacklog, in order and laid out the same; the subscriber adds
        // it to what the first replaced.
        DecodedBacklogMore = 0x24,
        // A session's framing of its byte capture as JSON (`FramingStateMsg`, `null` once
        // framing is off), on the byte cadence while it moves.
        FramingState     = 0x25,
        // Global: a catalogue file's contents changed, as JSON (`CatalogChanged`), sent once
        // the sessions attached to it decode by them. Each app on the file reloads it.
        CatalogChanged   = 0x26,
        // Reverse RPC: server (Rust/MCP) → frontend request, frontend → server reply.
        BridgeRequest    = 0x30,
        BridgeResponse   = 0x31,
        Heartbeat        = 0xFE,
        Auth             = 0xFF,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    pub version: u8,
    pub flags: u8,
    pub msg_type: MsgType,
    pub channel: u8,
}

impl Header {
    pub fn new(msg_type: MsgType, channel: u8) -> Self {
        Self {
            version: PROTOCOL_VERSION,
            flags: 0,
            msg_type,
            channel,
        }
    }

    pub fn encode(&self) -> [u8; 4] {
        [
            (self.version << 4) | (self.flags & 0x0F),
            self.msg_type as u8,
            self.channel,
            0, // reserved
        ]
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, ProtocolError> {
        if bytes.len() < HEADER_SIZE {
            return Err(ProtocolError::TooShort);
        }

        let version = bytes[0] >> 4;
        if version != PROTOCOL_VERSION {
            return Err(ProtocolError::UnsupportedVersion(version));
        }

        let flags = bytes[0] & 0x0F;
        let msg_type = MsgType::try_from(bytes[1])?;
        let channel = bytes[2];

        Ok(Self { version, flags, msg_type, channel })
    }
}

/// Convenience function: encode header + payload into a single buffer.
pub fn encode_message(msg_type: MsgType, channel: u8, payload: &[u8]) -> Vec<u8> {
    let header = Header::new(msg_type, channel);
    let mut out = Vec::with_capacity(HEADER_SIZE + payload.len());
    out.extend_from_slice(&header.encode());
    out.extend_from_slice(payload);
    out
}

#[derive(Debug, PartialEq, Eq)]
pub enum ProtocolError {
    TooShort,
    InsufficientData { needed: usize, available: usize },
    UnsupportedVersion(u8),
    InvalidMsgType(u8),
    InvalidFrameType(u8),
}

// ============================================================================
// Frame Type Identifiers
// ============================================================================

wire_enum! {
    pub enum FrameType: u8, InvalidFrameType {
        Can    = 0x01,
        CanFd  = 0x02,
        Modbus = 0x03,
        Serial = 0x04,
        /// A whole Modbus RTU message; the 4-byte prefix is `unit << 8 | function`
        ModbusRtu = 0x05,
    }
}

// ============================================================================
// Frame Envelope  (15-byte header + data)
//
// Layout: [timestamp_us: u64 LE][bus: u8][type: u8][can_flags: u8][len: u32 LE][data: len bytes]
//
// `can_flags` is the frame's `CanFlags`, zero for anything but CAN, and an RTR's
// payload is its requested length in zero bytes. Until protocol 3 the type and
// flags bytes were one u16 type, so a frame without flags is the same bytes.
// ============================================================================

pub const ENVELOPE_HEADER_SIZE: usize = 15;

#[derive(Debug, PartialEq, Eq)]
pub struct FrameEnvelope {
    pub timestamp_us: u64,
    pub bus: u8,
    pub frame_type: FrameType,
    pub can_flags: u8,
    pub data: Vec<u8>,
}

impl FrameEnvelope {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(ENVELOPE_HEADER_SIZE + self.data.len());
        out.extend_from_slice(&self.timestamp_us.to_le_bytes());
        out.push(self.bus);
        out.push(self.frame_type as u8);
        out.push(self.can_flags);
        out.extend_from_slice(&(self.data.len() as u32).to_le_bytes());
        out.extend_from_slice(&self.data);
        out
    }

    /// Parse one envelope from `bytes`, returning the envelope and the number
    /// of bytes consumed so the caller can advance through a batch buffer.
    pub fn decode(bytes: &[u8]) -> Result<(FrameEnvelope, usize), ProtocolError> {
        if bytes.len() < ENVELOPE_HEADER_SIZE {
            return Err(ProtocolError::InsufficientData {
                needed:    ENVELOPE_HEADER_SIZE,
                available: bytes.len(),
            });
        }

        let timestamp_us = u64::from_le_bytes(bytes[0..8].try_into().unwrap());
        let bus          = bytes[8];
        let frame_type   = FrameType::try_from(bytes[9])?;
        let can_flags    = bytes[10];
        let len          = u32::from_le_bytes(bytes[11..15].try_into().unwrap()) as usize;

        let total = ENVELOPE_HEADER_SIZE + len;
        if bytes.len() < total {
            return Err(ProtocolError::InsufficientData {
                needed:    total,
                available: bytes.len(),
            });
        }

        let data = bytes[ENVELOPE_HEADER_SIZE..total].to_vec();
        Ok((FrameEnvelope { timestamp_us, bus, frame_type, can_flags, data }, total))
    }
}

// ============================================================================
// Non-frame message encoding / decoding helpers
// ============================================================================

/// Reusable helper: u16 LE length prefix + UTF-8 bytes.
fn encode_length_prefixed_str(s: &str) -> Vec<u8> {
    let bytes = s.as_bytes();
    let len = bytes.len() as u16;
    let mut out = Vec::with_capacity(2 + bytes.len());
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(bytes);
    out
}

/// Read a length-prefixed string from `src` at `pos`, advancing `pos` past it.
/// Returns `Err(ProtocolError::InsufficientData)` if there is not enough data.
fn decode_length_prefixed_str(src: &[u8], pos: &mut usize) -> Result<String, ProtocolError> {
    if src.len() < *pos + 2 {
        return Err(ProtocolError::InsufficientData { needed: *pos + 2, available: src.len() });
    }
    let len = u16::from_le_bytes(src[*pos..*pos + 2].try_into().unwrap()) as usize;
    *pos += 2;
    if src.len() < *pos + len {
        return Err(ProtocolError::InsufficientData { needed: *pos + len, available: src.len() });
    }
    let s = String::from_utf8_lossy(&src[*pos..*pos + len]).into_owned();
    *pos += len;
    Ok(s)
}

// ----------------------------------------------------------------------------
// 0x02 — Session State
// ----------------------------------------------------------------------------

fn is_error_state(state_type: u8) -> bool {
    SESSION_STATES.get(usize::from(state_type)) == Some(&"error")
}

/// Encode a SessionState payload: the [`SESSION_STATES`] byte, then for an
/// error the message as a length-prefixed UTF-8 string.
pub fn encode_session_state(state_type: u8, error_msg: Option<&str>) -> Vec<u8> {
    let mut out = vec![state_type];
    if is_error_state(state_type) {
        if let Some(msg) = error_msg {
            out.extend_from_slice(&encode_length_prefixed_str(msg));
        } else {
            // Zero-length string so the decoder always finds a prefix.
            out.extend_from_slice(&0u16.to_le_bytes());
        }
    }
    out
}

#[derive(Debug, PartialEq)]
pub struct SessionStateMsg {
    pub state_type: u8,
    pub error_msg: Option<String>,
}

pub fn decode_session_state(payload: &[u8]) -> Result<SessionStateMsg, ProtocolError> {
    if payload.is_empty() {
        return Err(ProtocolError::TooShort);
    }
    let state_type = payload[0];
    let error_msg = if is_error_state(state_type) {
        let mut pos = 1;
        Some(decode_length_prefixed_str(payload, &mut pos)?)
    } else {
        None
    };
    Ok(SessionStateMsg { state_type, error_msg })
}

// ----------------------------------------------------------------------------
// 0x03 — Stream Ended
// ----------------------------------------------------------------------------

/// Encode a StreamEnded payload: the [`STREAM_END_REASONS`] byte, the
/// [`STREAM_ENDED_FLAGS`] byte, the count, then what the flags say is present.
pub fn encode_stream_ended(
    reason: u8,
    capture_available: bool,
    capture_id: Option<&str>,
    capture_kind: Option<&str>,
    count: u32,
    time_range: Option<(u64, u64)>,
) -> Vec<u8> {
    let mut flags: u8 = 0;
    if capture_available      { flags |= CAPTURE_AVAILABLE; }
    if capture_id.is_some()   { flags |= HAS_CAPTURE_ID; }
    if capture_kind.is_some() { flags |= HAS_CAPTURE_KIND; }
    if time_range.is_some()   { flags |= HAS_TIME_RANGE; }

    let mut out = Vec::new();
    out.push(reason);
    out.push(flags);
    out.extend_from_slice(&count.to_le_bytes());
    if let Some(id) = capture_id {
        out.extend_from_slice(&encode_length_prefixed_str(id));
    }
    if let Some(ck) = capture_kind {
        out.extend_from_slice(&encode_length_prefixed_str(ck));
    }
    if let Some((start, end)) = time_range {
        out.extend_from_slice(&start.to_le_bytes());
        out.extend_from_slice(&end.to_le_bytes());
    }
    out
}

// ----------------------------------------------------------------------------
// 0x04 — Session Error
// ----------------------------------------------------------------------------

/// Encode a SessionError payload: the [`SESSION_ERROR_SEVERITIES`] byte, the
/// [`IoErrorKind`](crate::io::IoErrorKind) byte, then the UTF-8 message.
pub fn encode_session_error(severity: u8, error: &crate::io::IoFailure) -> Vec<u8> {
    let mut out = Vec::with_capacity(2 + error.message.len());
    out.extend([severity, error.kind.code()]);
    out.extend_from_slice(error.message.as_bytes());
    out
}

// ----------------------------------------------------------------------------
// 0x05 — Playback Position
// ----------------------------------------------------------------------------

/// Encode a PlaybackPosition payload — fixed 16 bytes.
pub fn encode_playback_position(timestamp_us: u64, frame_index: u32, frame_count: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(16);
    out.extend_from_slice(&timestamp_us.to_le_bytes());
    out.extend_from_slice(&frame_index.to_le_bytes());
    out.extend_from_slice(&frame_count.to_le_bytes());
    out
}

#[derive(Debug, PartialEq)]
pub struct PlaybackPositionMsg {
    pub timestamp_us: u64,
    pub frame_index: u32,
    pub frame_count: u32,
}

pub fn decode_playback_position(payload: &[u8]) -> Result<PlaybackPositionMsg, ProtocolError> {
    if payload.len() < 16 {
        return Err(ProtocolError::InsufficientData { needed: 16, available: payload.len() });
    }
    let timestamp_us = u64::from_le_bytes(payload[0..8].try_into().unwrap());
    let frame_index  = u32::from_le_bytes(payload[8..12].try_into().unwrap());
    let frame_count  = u32::from_le_bytes(payload[12..16].try_into().unwrap());
    Ok(PlaybackPositionMsg { timestamp_us, frame_index, frame_count })
}

// ----------------------------------------------------------------------------
// 0x06 — Device Connected
// ----------------------------------------------------------------------------

/// Encode a DeviceConnected payload.
///
/// Flags byte: bit 0 = has_bus.
pub fn encode_device_connected(device_type: &str, address: &str, bus: Option<u8>) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&encode_length_prefixed_str(device_type));
    out.extend_from_slice(&encode_length_prefixed_str(address));
    let flags: u8 = if bus.is_some() { 1 } else { 0 };
    out.push(flags);
    if let Some(b) = bus {
        out.push(b);
    }
    out
}

// ----------------------------------------------------------------------------
// 0x07 — Capture Changed
// ----------------------------------------------------------------------------

/// Encode a CaptureChanged payload — entire payload is the raw UTF-8 capture ID.
pub fn encode_capture_changed(capture_id: &str) -> Vec<u8> {
    capture_id.as_bytes().to_vec()
}

// ----------------------------------------------------------------------------
// 0x08 — Session Lifecycle
// ----------------------------------------------------------------------------

/// Encode a SessionLifecycle payload.
///
/// `event_type`: 0=created, 1=destroyed.
/// Flags byte: bit 0 = has_device_type, bit 1 = has_state.
pub fn encode_session_lifecycle(
    event_type: u8,
    session_id: &str,
    device_type: Option<&str>,
    state: Option<u8>,
    subscriber_count: u16,
) -> Vec<u8> {
    let mut flags: u8 = 0;
    if device_type.is_some() { flags |= 1 << 0; }
    if state.is_some()       { flags |= 1 << 1; }

    let mut out = Vec::new();
    out.push(event_type);
    out.extend_from_slice(&subscriber_count.to_le_bytes());
    out.extend_from_slice(&encode_length_prefixed_str(session_id));
    out.push(flags);
    if let Some(dt) = device_type {
        out.extend_from_slice(&encode_length_prefixed_str(dt));
    }
    if let Some(s) = state {
        out.push(s);
    }
    out
}

/// Encode a session's scoped SessionLifecycle payload: the [`SESSION_STATES`],
/// [`SESSION_TRANSITIONS`] and [`SESSION_MODES`] bytes, the capabilities JSON and the
/// capture id (both length-prefixed, the id empty for none), then the capture count as u32.
pub fn encode_session_transition(
    state: u8,
    transition: u8,
    mode: u8,
    capabilities_json: &str,
    capture_id: Option<&str>,
    capture_count: u32,
) -> Vec<u8> {
    let mut out = vec![state, transition, mode];
    out.extend_from_slice(&encode_length_prefixed_str(capabilities_json));
    out.extend_from_slice(&encode_length_prefixed_str(capture_id.unwrap_or_default()));
    out.extend_from_slice(&capture_count.to_le_bytes());
    out
}

// ----------------------------------------------------------------------------
// 0x09 — Session Info
// ----------------------------------------------------------------------------

/// Encode a SessionInfo payload — fixed 10 bytes: f64 LE + u16 LE.
pub fn encode_session_info(speed: f64, subscriber_count: u16) -> Vec<u8> {
    let mut out = Vec::with_capacity(10);
    out.extend_from_slice(&speed.to_le_bytes());
    out.extend_from_slice(&subscriber_count.to_le_bytes());
    out
}

#[derive(Debug, PartialEq)]
pub struct SessionInfoMsg {
    pub speed: f64,
    pub subscriber_count: u16,
}

// ----------------------------------------------------------------------------
// 0x16 — Frame Counts
// ----------------------------------------------------------------------------

/// Encode a FrameCounts payload — fixed 12 bytes: total u64 LE + unique u32 LE.
pub fn encode_frame_counts(total: u64, unique: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(12);
    out.extend_from_slice(&total.to_le_bytes());
    out.extend_from_slice(&unique.to_le_bytes());
    out
}

// ----------------------------------------------------------------------------
// 0x19 — Byte Counts
// ----------------------------------------------------------------------------

/// Encode a ByteCounts payload: total u64 LE + length-prefixed capture id.
///
/// The capture id rides along rather than being fetched separately because the byte
/// capture is created after subscribe, and can be replaced mid-session — carrying it
/// on every count means the reader never holds a stale id.
pub fn encode_byte_counts(total: u64, capture_id: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(10 + capture_id.len());
    out.extend_from_slice(&total.to_le_bytes());
    out.extend_from_slice(&encode_length_prefixed_str(capture_id));
    out
}

pub fn decode_session_info(payload: &[u8]) -> Result<SessionInfoMsg, ProtocolError> {
    if payload.len() < 10 {
        return Err(ProtocolError::InsufficientData { needed: 10, available: payload.len() });
    }
    let speed          = f64::from_le_bytes(payload[0..8].try_into().unwrap());
    let subscriber_count = u16::from_le_bytes(payload[8..10].try_into().unwrap());
    Ok(SessionInfoMsg { speed, subscriber_count })
}

// ----------------------------------------------------------------------------
// 0x12 — Subscribe Ack
// ----------------------------------------------------------------------------

/// Encode a SubscribeAck payload: channel byte + length-prefixed session_id.
pub fn encode_subscribe_ack(channel: u8, session_id: &str) -> Vec<u8> {
    let mut out = vec![channel];
    out.extend_from_slice(&encode_length_prefixed_str(session_id));
    out
}

#[derive(Debug, PartialEq)]
pub struct SubscribeAckMsg {
    pub channel: u8,
    pub session_id: String,
}

pub fn decode_subscribe_ack(payload: &[u8]) -> Result<SubscribeAckMsg, ProtocolError> {
    if payload.is_empty() {
        return Err(ProtocolError::TooShort);
    }
    let channel = payload[0];
    let mut pos = 1;
    let session_id = decode_length_prefixed_str(payload, &mut pos)?;
    Ok(SubscribeAckMsg { channel, session_id })
}

// ----------------------------------------------------------------------------
// 0x13 — Subscribe Nack
// ----------------------------------------------------------------------------

/// Encode a SubscribeNack payload: the length-prefixed session id, then the
/// rest of the payload is the UTF-8 error.
pub fn encode_subscribe_nack(session_id: &str, error: &str) -> Vec<u8> {
    let mut out = encode_length_prefixed_str(session_id);
    out.extend_from_slice(error.as_bytes());
    out
}

// ============================================================================
// Batch encoding
// ============================================================================

pub fn encode_frame_batch(frames: &[crate::io::FrameMessage]) -> Vec<u8> {
    // Encode straight into one pre-sized buffer — this runs per send cycle at
    // full frame rate, so avoid the per-frame Vec/clone churn of building
    // FrameEnvelope intermediates. Worst case per frame: envelope
    // header + 4-byte id/register prefix + payload.
    let mut out = Vec::with_capacity(
        frames.iter().map(|f| ENVELOPE_HEADER_SIZE + 4 + f.bytes.len().max(f.dlc as usize)).sum(),
    );
    for frame in frames {
        let direction_tx = frame.direction.as_deref() == Some("tx");

        let id_flags = (frame.frame_id & ID_ARB_MASK)
            | if frame.is_extended  { ID_EXTENDED } else { 0 }
            | if direction_tx       { ID_TX } else { 0 };

        // 4-byte LE prefix preceding the payload inside the envelope data:
        // CAN id_flags, Modbus register number or RTU unit/function word, none
        // for serial/raw.
        let (frame_type, can_flags, prefix) = if frame.is_fd {
            (FrameType::CanFd, can_flags(frame, true, direction_tx), Some(id_flags))
        } else if frame.protocol == "can" {
            (FrameType::Can, can_flags(frame, false, direction_tx), Some(id_flags))
        } else if frame.protocol == "modbus" {
            (FrameType::Modbus, 0, Some(frame.frame_id))
        } else if frame.protocol == "modbus_rtu" {
            (FrameType::ModbusRtu, 0, Some(frame.frame_id))
        } else {
            (FrameType::Serial, 0, None)
        };

        let rtr_len = (can_flags & CanFlags::RTR.0 != 0).then(|| frame.dlc.min(8) as usize);
        let data_len = prefix.map_or(0, |_| 4) + rtr_len.unwrap_or(frame.bytes.len());
        out.extend_from_slice(&frame.timestamp_us.to_le_bytes());
        out.push(frame.bus);
        out.push(frame_type as u8);
        out.push(can_flags);
        out.extend_from_slice(&(data_len as u32).to_le_bytes());
        if let Some(p) = prefix {
            out.extend_from_slice(&p.to_le_bytes());
        }
        match rtr_len {
            Some(len) => out.resize(out.len() + len, 0),
            None => out.extend_from_slice(&frame.bytes),
        }
    }
    out
}

fn can_flags(frame: &crate::io::FrameMessage, fd: bool, transmitted: bool) -> u8 {
    let mut can = CanFrame::data(frame.bus, frame.frame_id, frame.is_extended, fd, frame.is_brs, Vec::new());
    can.rtr = frame.is_rtr;
    can.esi = frame.is_esi;
    CanFlags::of(&can, transmitted).0
}

// ============================================================================
// Command / CommandResponse  (0x20 / 0x21)
//
// Command payload (client → server):
//   [correlation_id: u32 LE][op_name_len: u16 LE][op_name: UTF-8][params: JSON bytes]
//
// CommandResponse payload (server → client):
//   [correlation_id: u32 LE][status: u8 (0=ok, 1=error)][payload: JSON bytes or error string]
// ============================================================================

pub struct CommandMsg {
    pub correlation_id: u32,
    pub op_name: String,
    pub params: Vec<u8>,
}

pub fn decode_command(payload: &[u8]) -> Result<CommandMsg, ProtocolError> {
    if payload.len() < 6 {
        return Err(ProtocolError::InsufficientData {
            needed: 6,
            available: payload.len(),
        });
    }
    let correlation_id = u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]);
    let op_name_len = u16::from_le_bytes([payload[4], payload[5]]) as usize;
    let op_start = 6;
    let op_end = op_start + op_name_len;
    if payload.len() < op_end {
        return Err(ProtocolError::InsufficientData {
            needed: op_end,
            available: payload.len(),
        });
    }
    let op_name = std::str::from_utf8(&payload[op_start..op_end])
        .map_err(|_| ProtocolError::TooShort)?
        .to_string();
    let params = payload[op_end..].to_vec();
    Ok(CommandMsg {
        correlation_id,
        op_name,
        params,
    })
}

pub fn encode_command_response(correlation_id: u32, status: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(5 + payload.len());
    out.extend_from_slice(&correlation_id.to_le_bytes());
    out.push(status);
    out.extend_from_slice(payload);
    out
}

// ============================================================================
// BridgeRequest / BridgeResponse  (0x30 / 0x31)
//
// Reverse RPC so the Rust backend (driven by the MCP server) can ask the
// frontend for state it alone holds (payload analysis, decoded signals).
//
// BridgeRequest payload (server → frontend):
//   [correlation_id: u32 LE][method_len: u16 LE][method: UTF-8][params: JSON bytes]
//
// BridgeResponse payload (frontend → server):
//   [correlation_id: u32 LE][status: u8 (0=ok, 1=error)][payload: JSON bytes or error string]
// ============================================================================

pub fn encode_bridge_request(correlation_id: u32, method: &str, params: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(6 + method.len() + params.len());
    out.extend_from_slice(&correlation_id.to_le_bytes());
    out.extend_from_slice(&(method.len() as u16).to_le_bytes());
    out.extend_from_slice(method.as_bytes());
    out.extend_from_slice(params);
    out
}

#[derive(Debug, PartialEq, Eq)]
pub struct BridgeResponseMsg {
    pub correlation_id: u32,
    pub status: u8,
    pub payload: Vec<u8>,
}

pub fn decode_bridge_response(payload: &[u8]) -> Result<BridgeResponseMsg, ProtocolError> {
    if payload.len() < 5 {
        return Err(ProtocolError::InsufficientData { needed: 5, available: payload.len() });
    }
    let correlation_id = u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]);
    let status = payload[4];
    let body = payload[5..].to_vec();
    Ok(BridgeResponseMsg { correlation_id, status, payload: body })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_round_trip() {
        let original = Header::new(MsgType::FrameData, 3);
        let encoded = original.encode();
        let decoded = Header::decode(&encoded).unwrap();
        assert_eq!(decoded, original);
    }

    #[test]
    fn version_in_high_nibble() {
        let header = Header::new(MsgType::Heartbeat, 0);
        let encoded = header.encode();
        assert_eq!(encoded[0] >> 4, PROTOCOL_VERSION);
    }

    #[test]
    fn flags_in_low_nibble() {
        let header = Header {
            version: PROTOCOL_VERSION,
            flags: 0x0B,
            msg_type: MsgType::Auth,
            channel: 0,
        };
        let encoded = header.encode();
        assert_eq!(encoded[0] & 0x0F, 0x0B);
        // Version must still be intact in the high nibble.
        assert_eq!(encoded[0] >> 4, PROTOCOL_VERSION);
    }

    #[test]
    fn all_msg_types_round_trip() {
        for (name, msg_type) in MsgType::VARIANTS {
            assert_eq!(MsgType::try_from(*msg_type as u8), Ok(*msg_type), "failed for {name}");
        }
    }

    #[test]
    fn invalid_msg_type_returns_error() {
        let result = MsgType::try_from(0x42u8);
        assert_eq!(result, Err(ProtocolError::InvalidMsgType(0x42)));
    }

    #[test]
    fn too_short_buffer_returns_error() {
        let result = Header::decode(&[0x10, 0x01]);
        assert_eq!(result, Err(ProtocolError::TooShort));
    }

    #[test]
    fn encode_message_length() {
        let payload = b"hello";
        let msg = encode_message(MsgType::SessionInfo, 1, payload);
        assert_eq!(msg.len(), HEADER_SIZE + payload.len());
    }

    // -----------------------------------------------------------------------
    // FrameType
    // -----------------------------------------------------------------------

    #[test]
    fn frame_type_round_trip() {
        for (name, frame_type) in FrameType::VARIANTS {
            assert_eq!(FrameType::try_from(*frame_type as u8), Ok(*frame_type), "failed for {name}");
        }
    }

    #[test]
    fn invalid_frame_type_returns_error() {
        assert_eq!(FrameType::try_from(0xFFu8), Err(ProtocolError::InvalidFrameType(0xFF)));
    }

    // -----------------------------------------------------------------------
    // FrameEnvelope round-trip
    // -----------------------------------------------------------------------

    #[test]
    fn envelope_round_trip_can() {
        let inner = vec![0x42, 0, 0, 0, 0xAA, 0xBB];
        let env = FrameEnvelope { timestamp_us: 1_000_000, bus: 2, frame_type: FrameType::Can, can_flags: 0, data: inner };
        let encoded = env.encode();
        assert_eq!(encoded.len(), ENVELOPE_HEADER_SIZE + 4 + 2);
        let (decoded, consumed) = FrameEnvelope::decode(&encoded).unwrap();
        assert_eq!(consumed, encoded.len());
        assert_eq!(decoded.timestamp_us, 1_000_000);
        assert_eq!(decoded.bus, 2);
        assert_eq!(decoded.frame_type, FrameType::Can);
        assert_eq!(decoded.data, env.data);
    }

    #[test]
    fn envelope_decode_insufficient_header_returns_error() {
        let short = [0u8; 5];
        let result = FrameEnvelope::decode(&short);
        assert_eq!(result, Err(ProtocolError::InsufficientData { needed: ENVELOPE_HEADER_SIZE, available: 5 }));
    }

    #[test]
    fn envelope_decode_insufficient_body_returns_error() {
        let mut buf = vec![0u8; ENVELOPE_HEADER_SIZE];
        buf[9]  = 0x01; // frame_type = Can
        buf[11] = 10;   // len = 10, but no body follows
        let result = FrameEnvelope::decode(&buf);
        assert_eq!(result, Err(ProtocolError::InsufficientData { needed: ENVELOPE_HEADER_SIZE + 10, available: ENVELOPE_HEADER_SIZE }));
    }

    /// Pins the wire layout `decodeByteCounts` in wsProtocol.ts reads. There is no Rust
    /// decoder to round-trip against, so assert the bytes.
    #[test]
    fn byte_counts_layout() {
        let payload = encode_byte_counts(0x0102, "cap_7");

        assert_eq!(&payload[0..8], &[0x02, 0x01, 0, 0, 0, 0, 0, 0]);
        assert_eq!(u16::from_le_bytes([payload[8], payload[9]]), 5);
        assert_eq!(&payload[10..], b"cap_7");
        assert_eq!(payload.len(), 15);
    }

    /// An empty capture id still produces a well-formed payload rather than a short read.
    #[test]
    fn byte_counts_empty_capture_id() {
        let payload = encode_byte_counts(0, "");

        assert_eq!(payload.len(), 10);
        assert_eq!(u16::from_le_bytes([payload[8], payload[9]]), 0);
    }

    #[test]
    fn msg_type_byte_counts_round_trips() {
        assert_eq!(MsgType::try_from(0x19).unwrap(), MsgType::ByteCounts);
        assert_eq!(MsgType::ByteCounts as u8, 0x19);
    }

    #[test]
    fn envelope_serial_raw_bytes() {
        let raw = b"hello world".to_vec();
        let env = FrameEnvelope { timestamp_us: 42, bus: 0, frame_type: FrameType::Serial, can_flags: 0, data: raw.clone() };
        let encoded = env.encode();
        let (decoded, _) = FrameEnvelope::decode(&encoded).unwrap();
        assert_eq!(decoded.frame_type, FrameType::Serial);
        assert_eq!(decoded.data, raw);
    }

    #[test]
    fn multiple_envelopes_decoded_sequentially() {
        let env1 = FrameEnvelope { timestamp_us: 100, bus: 0, frame_type: FrameType::Can, can_flags: 0, data: vec![1, 2, 3, 4] };
        let env2 = FrameEnvelope { timestamp_us: 200, bus: 1, frame_type: FrameType::Serial, can_flags: 0, data: b"abc".to_vec() };

        let mut batch = env1.encode();
        batch.extend_from_slice(&env2.encode());

        let (d1, n1) = FrameEnvelope::decode(&batch).unwrap();
        assert_eq!(d1.timestamp_us, 100);

        let (d2, n2) = FrameEnvelope::decode(&batch[n1..]).unwrap();
        assert_eq!(d2.timestamp_us, 200);
        assert_eq!(d2.frame_type, FrameType::Serial);

        assert_eq!(n1 + n2, batch.len());
    }

    // -----------------------------------------------------------------------
    // encode_frame_batch
    // -----------------------------------------------------------------------

    fn make_frame_message(protocol: &str, is_fd: bool, frame_id: u32, bus: u8, bytes: Vec<u8>, direction: Option<&str>) -> crate::io::FrameMessage {
        crate::io::FrameMessage {
            protocol: protocol.to_string(),
            timestamp_us: 999,
            frame_id,
            bus,
            dlc: bytes.len() as u16,
            bytes,
            is_extended: false,
            is_fd,
            source_address: None,
            incomplete: None,
            direction: direction.map(|s| s.to_string()),
            ..Default::default()
        }
    }

    fn id_flags(data: &[u8]) -> u32 {
        u32::from_le_bytes(data[..4].try_into().unwrap())
    }

    #[test]
    fn batch_empty_returns_empty_vec() {
        assert!(encode_frame_batch(&[]).is_empty());
    }

    #[test]
    fn batch_can_frame_encodes_correctly() {
        let msg = make_frame_message("can", false, 0x123, 0, vec![0xAA, 0xBB], Some("rx"));
        let batch = encode_frame_batch(&[msg]);
        let (env, consumed) = FrameEnvelope::decode(&batch).unwrap();
        assert_eq!(consumed, batch.len());
        assert_eq!(env.frame_type, FrameType::Can);
        assert_eq!(id_flags(&env.data), 0x123);
        assert_eq!(&env.data[4..], &[0xAA, 0xBB]);
    }

    #[test]
    fn batch_canfd_frame_encodes_correctly() {
        let payload: Vec<u8> = (0u8..64).collect();
        let msg = make_frame_message("can", true, 0x1FF, 1, payload.clone(), Some("tx"));
        let batch = encode_frame_batch(&[msg]);
        let (env, _) = FrameEnvelope::decode(&batch).unwrap();
        assert_eq!(env.frame_type, FrameType::CanFd);
        assert_eq!(id_flags(&env.data), 0x1FF | ID_TX);
        assert_eq!(env.can_flags, CanFlags::FD.0 | CanFlags::TX.0);
        assert_eq!(&env.data[4..], &payload[..]);
    }

    #[test]
    fn batch_rtr_carries_its_requested_length_as_zero_payload_bytes() {
        let msg = crate::io::FrameMessage { is_rtr: true, dlc: 4, ..make_frame_message("can", false, 0x321, 0, vec![], None) };
        let (env, _) = FrameEnvelope::decode(&encode_frame_batch(&[msg])).unwrap();
        assert_eq!(env.frame_type, FrameType::Can);
        assert_eq!(env.can_flags, CanFlags::RTR.0);
        assert_eq!(env.data, [0x21, 0x03, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn batch_fd_frame_carries_brs_and_esi() {
        let msg = crate::io::FrameMessage { is_brs: true, is_esi: true, ..make_frame_message("can", true, 0x10, 0, vec![0; 12], None) };
        let (env, _) = FrameEnvelope::decode(&encode_frame_batch(&[msg])).unwrap();
        assert_eq!(env.frame_type, FrameType::CanFd);
        assert_eq!(env.can_flags, CanFlags::FD.0 | CanFlags::BRS.0 | CanFlags::ESI.0);
    }

    #[test]
    fn a_can_frame_is_typed_by_its_fd_flag_alone() {
        let typed = |protocol, is_fd| {
            let msg = make_frame_message(protocol, is_fd, 0x10, 0, vec![1], None);
            FrameEnvelope::decode(&encode_frame_batch(&[msg])).unwrap().0.frame_type
        };
        assert_eq!(typed("can", true), FrameType::CanFd);
        assert_eq!(typed("can", false), FrameType::Can);
        assert_ne!(typed("canfd", false), FrameType::CanFd);
    }

    #[test]
    fn batch_can_flags_byte_is_the_frames_can_flags() {
        let ext_tx = crate::io::FrameMessage { is_extended: true, ..make_frame_message("can", false, 0x1234, 0, vec![1], Some("tx")) };
        let fd = make_frame_message("can", true, 0x10, 0, vec![1], None);
        let classic_brs = crate::io::FrameMessage { is_brs: true, is_esi: true, ..make_frame_message("can", false, 0x10, 0, vec![1], None) };
        let batch = encode_frame_batch(&[ext_tx, fd, classic_brs]);
        let (e1, n1) = FrameEnvelope::decode(&batch).unwrap();
        let (e2, n2) = FrameEnvelope::decode(&batch[n1..]).unwrap();
        let (e3, _) = FrameEnvelope::decode(&batch[n1 + n2..]).unwrap();
        assert_eq!(e1.can_flags, CanFlags::EXT.0 | CanFlags::TX.0);
        assert_eq!(e2.can_flags, CanFlags::FD.0);
        assert_eq!(e3.can_flags, 0, "a classic frame has no BRS or ESI");
    }

    #[test]
    fn batch_classic_frame_bytes_are_the_previous_layout() {
        let msg = make_frame_message("can", false, 0x123, 3, vec![0xAA], Some("rx"));
        let mut want = 999u64.to_le_bytes().to_vec();
        want.extend_from_slice(&[3, 0x01, 0x00, 5, 0, 0, 0, 0x23, 0x01, 0, 0, 0xAA]);
        assert_eq!(encode_frame_batch(&[msg]), want);
    }

    #[test]
    fn batch_serial_frame_encodes_correctly() {
        let msg = make_frame_message("serial", false, 0, 0, b"raw bytes".to_vec(), None);
        let batch = encode_frame_batch(&[msg]);
        let (env, _) = FrameEnvelope::decode(&batch).unwrap();
        assert_eq!(env.frame_type, FrameType::Serial);
        assert_eq!(env.data, b"raw bytes");
    }

    #[test]
    fn batch_modbus_rtu_message_keeps_its_unit_function_word() {
        let raw = vec![0x02, 0x65, 0x03, 0x00, 0x2E, 0x3A, 0xCA];
        let msg = make_frame_message("modbus_rtu", false, 0x0265, 2, raw.clone(), Some("rx"));
        let batch = encode_frame_batch(&[msg]);
        let (env, _) = FrameEnvelope::decode(&batch).unwrap();
        assert_eq!(env.frame_type, FrameType::ModbusRtu);
        assert_eq!(env.bus, 2);
        assert_eq!(u32::from_le_bytes(env.data[..4].try_into().unwrap()), 0x0265);
        assert_eq!(&env.data[4..], &raw[..]);
    }

    #[test]
    fn batch_carries_a_message_longer_than_a_byte_can_count() {
        let rtu: Vec<u8> = (0..300).map(|i| i as u8).collect();
        let serial = vec![0x5A; 300];
        let batch = encode_frame_batch(&[
            make_frame_message("modbus_rtu", false, 0x0110, 1, rtu.clone(), None),
            make_frame_message("serial", false, 0, 0, serial.clone(), None),
            make_frame_message("can", false, 0x123, 0, vec![0xAA], None),
        ]);

        let (e1, n1) = FrameEnvelope::decode(&batch).unwrap();
        let (e2, n2) = FrameEnvelope::decode(&batch[n1..]).unwrap();
        let (e3, n3) = FrameEnvelope::decode(&batch[n1 + n2..]).unwrap();

        assert_eq!(&e1.data[4..], &rtu[..]);
        assert_eq!(e2.data, serial);
        assert_eq!(id_flags(&e3.data), 0x123);
        assert_eq!(n1 + n2 + n3, batch.len());
    }

    #[test]
    fn batch_mixed_types_decoded_sequentially() {
        let can_msg   = make_frame_message("can",    false, 0x100, 0, vec![1, 2], None);
        let fd_msg    = make_frame_message("can",    true,  0x200, 0, vec![3, 4], None);
        let ser_msg   = make_frame_message("serial", false, 0,     0, b"hi".to_vec(), None);

        let batch = encode_frame_batch(&[can_msg, fd_msg, ser_msg]);

        let (e1, n1) = FrameEnvelope::decode(&batch).unwrap();
        let (e2, n2) = FrameEnvelope::decode(&batch[n1..]).unwrap();
        let (e3, n3) = FrameEnvelope::decode(&batch[n1 + n2..]).unwrap();

        assert_eq!(e1.frame_type, FrameType::Can);
        assert_eq!(e2.frame_type, FrameType::CanFd);
        assert_eq!(e3.frame_type, FrameType::Serial);
        assert_eq!(n1 + n2 + n3, batch.len());
    }

    // -----------------------------------------------------------------------
    // encode_length_prefixed_str / decode_length_prefixed_str
    // -----------------------------------------------------------------------

    #[test]
    fn length_prefixed_str_round_trip() {
        for s in ["", "hello", "café", "a".repeat(300).as_str()] {
            let encoded = encode_length_prefixed_str(s);
            let mut pos = 0;
            let decoded = decode_length_prefixed_str(&encoded, &mut pos).unwrap();
            assert_eq!(decoded, s);
            assert_eq!(pos, encoded.len());
        }
    }

    #[test]
    fn length_prefixed_str_too_short_returns_error() {
        // Only the length prefix bytes, no body
        let buf = 5u16.to_le_bytes();
        let mut pos = 0;
        let result = decode_length_prefixed_str(&buf, &mut pos);
        assert!(result.is_err());
    }

    // -----------------------------------------------------------------------
    // 0x02 Session State
    // -----------------------------------------------------------------------

    #[test]
    fn session_state_stopped_round_trip() {
        let payload = encode_session_state(0, None);
        let msg = decode_session_state(&payload).unwrap();
        assert_eq!(msg.state_type, 0);
        assert_eq!(msg.error_msg, None);
    }

    #[test]
    fn session_state_running_round_trip() {
        let payload = encode_session_state(2, None);
        let msg = decode_session_state(&payload).unwrap();
        assert_eq!(msg.state_type, 2);
        assert_eq!(msg.error_msg, None);
    }

    #[test]
    fn session_state_error_with_message_round_trip() {
        let payload = encode_session_state(4, Some("device lost"));
        let msg = decode_session_state(&payload).unwrap();
        assert_eq!(msg.state_type, 4);
        assert_eq!(msg.error_msg.as_deref(), Some("device lost"));
    }

    #[test]
    fn session_state_error_with_empty_message_round_trip() {
        let payload = encode_session_state(4, Some(""));
        let msg = decode_session_state(&payload).unwrap();
        assert_eq!(msg.state_type, 4);
        assert_eq!(msg.error_msg.as_deref(), Some(""));
    }

    #[test]
    fn session_state_error_with_none_message_round_trip() {
        // None error_msg on an Error state should still produce a decodable payload.
        let payload = encode_session_state(4, None);
        let msg = decode_session_state(&payload).unwrap();
        assert_eq!(msg.state_type, 4);
        assert_eq!(msg.error_msg.as_deref(), Some(""));
    }

    #[test]
    fn session_state_empty_payload_returns_error() {
        assert_eq!(decode_session_state(&[]), Err(ProtocolError::TooShort));
    }

    // -----------------------------------------------------------------------
    // 0x03 Stream Ended
    // -----------------------------------------------------------------------

    #[test]
    fn stream_ended_minimal_round_trip() {
        // reason=0, no capture, no time range
        let payload = encode_stream_ended(0, false, None, None, 42, None);
        // Manual decode to verify layout
        assert_eq!(payload[0], 0);    // reason
        assert_eq!(payload[1], 0);    // flags: all clear
        assert_eq!(u32::from_le_bytes(payload[2..6].try_into().unwrap()), 42);
        assert_eq!(payload.len(), 6);
    }

    #[test]
    fn stream_ended_all_optional_fields_present() {
        let payload = encode_stream_ended(
            2,
            true,
            Some("buf-001"),
            Some("recording"),
            100,
            Some((1000, 2000)),
        );
        assert_eq!(payload[0], 2); // reason
        let flags = payload[1];
        assert!(flags & (1 << 0) != 0, "capture_available");
        assert!(flags & (1 << 1) != 0, "has_capture_id");
        assert!(flags & (1 << 2) != 0, "has_capture_kind");
        assert!(flags & (1 << 3) != 0, "has_time_range");

        let count = u32::from_le_bytes(payload[2..6].try_into().unwrap());
        assert_eq!(count, 100);

        let mut pos = 6usize;
        let buf_id = decode_length_prefixed_str(&payload, &mut pos).unwrap();
        assert_eq!(buf_id, "buf-001");
        let buf_type = decode_length_prefixed_str(&payload, &mut pos).unwrap();
        assert_eq!(buf_type, "recording");

        let start = u64::from_le_bytes(payload[pos..pos + 8].try_into().unwrap());
        let end   = u64::from_le_bytes(payload[pos + 8..pos + 16].try_into().unwrap());
        assert_eq!(start, 1000);
        assert_eq!(end,   2000);
    }

    #[test]
    fn stream_ended_capture_available_flag_only() {
        let payload = encode_stream_ended(3, true, None, None, 0, None);
        assert_eq!(payload[1] & (1 << 0), 1);  // capture_available set
        assert_eq!(payload[1] & !(1u8),   0);  // no other flags
    }

    // -----------------------------------------------------------------------
    // 0x04 Session Error
    // -----------------------------------------------------------------------

    #[test]
    fn every_severity_names_its_byte() {
        use crate::io::ErrorSeverity::*;
        for (severity, name) in [(Fault, "fault"), (Routine, "routine")] {
            assert_eq!(SESSION_ERROR_SEVERITIES[usize::from(severity.code())], name);
        }
    }

    // The TS half is src/tests/wsSessionErrors.test.ts, which decodes these bytes.
    #[test]
    fn session_error_leads_with_its_severity_and_kind() {
        use crate::io::{IoErrorKind, IoFailure};
        let boom = IoFailure::new(IoErrorKind::Other, "boom");
        assert_eq!(encode_session_error(1, &boom), [1, 11, b'b', b'o', b'o', b'm']);
        let gone = IoFailure::new(IoErrorKind::DeviceDisconnected, "");
        assert_eq!(encode_session_error(0, &gone), [0, 8]);
    }

    // -----------------------------------------------------------------------
    // 0x05 Playback Position
    // -----------------------------------------------------------------------

    #[test]
    fn playback_position_round_trip() {
        let payload = encode_playback_position(9_876_543_210, 1234, 9999);
        assert_eq!(payload.len(), 16);
        let msg = decode_playback_position(&payload).unwrap();
        assert_eq!(msg.timestamp_us, 9_876_543_210);
        assert_eq!(msg.frame_index, 1234);
        assert_eq!(msg.frame_count, 9999);
    }

    #[test]
    fn playback_position_zero_values() {
        let payload = encode_playback_position(0, 0, 0);
        let msg = decode_playback_position(&payload).unwrap();
        assert_eq!(msg, PlaybackPositionMsg { timestamp_us: 0, frame_index: 0, frame_count: 0 });
    }

    #[test]
    fn playback_position_max_values() {
        let payload = encode_playback_position(u64::MAX, u32::MAX, u32::MAX);
        let msg = decode_playback_position(&payload).unwrap();
        assert_eq!(msg.timestamp_us, u64::MAX);
        assert_eq!(msg.frame_index,  u32::MAX);
        assert_eq!(msg.frame_count,  u32::MAX);
    }

    #[test]
    fn playback_position_too_short_returns_error() {
        let result = decode_playback_position(&[0u8; 10]);
        assert_eq!(result, Err(ProtocolError::InsufficientData { needed: 16, available: 10 }));
    }

    // -----------------------------------------------------------------------
    // 0x06 Device Connected
    // -----------------------------------------------------------------------

    #[test]
    fn device_connected_with_bus_round_trip() {
        let payload = encode_device_connected("gvret", "192.168.1.100:23", Some(1));
        let mut pos = 0;
        let dt  = decode_length_prefixed_str(&payload, &mut pos).unwrap();
        let addr = decode_length_prefixed_str(&payload, &mut pos).unwrap();
        let flags = payload[pos]; pos += 1;
        assert_eq!(dt,   "gvret");
        assert_eq!(addr, "192.168.1.100:23");
        assert!(flags & 1 != 0, "has_bus flag");
        assert_eq!(payload[pos], 1);
    }

    #[test]
    fn device_connected_without_bus() {
        let payload = encode_device_connected("slcan", "/dev/tty.usbserial", None);
        let mut pos = 0;
        let _ = decode_length_prefixed_str(&payload, &mut pos).unwrap();
        let _ = decode_length_prefixed_str(&payload, &mut pos).unwrap();
        let flags = payload[pos];
        assert_eq!(flags & 1, 0, "has_bus should be clear");
        assert_eq!(payload.len(), pos + 1); // flags byte only, no bus byte
    }

    #[test]
    fn device_connected_empty_strings() {
        let payload = encode_device_connected("", "", None);
        let mut pos = 0;
        let dt   = decode_length_prefixed_str(&payload, &mut pos).unwrap();
        let addr = decode_length_prefixed_str(&payload, &mut pos).unwrap();
        assert!(dt.is_empty());
        assert!(addr.is_empty());
    }

    // -----------------------------------------------------------------------
    // 0x07 Capture Changed
    // -----------------------------------------------------------------------

    #[test]
    fn capture_changed_encodes_raw_bytes() {
        let payload = encode_capture_changed("live-session-42");
        assert_eq!(payload, b"live-session-42");
    }

    #[test]
    fn capture_changed_empty_id() {
        assert!(encode_capture_changed("").is_empty());
    }

    // -----------------------------------------------------------------------
    // 0x08 Session Lifecycle
    // -----------------------------------------------------------------------

    #[test]
    fn session_lifecycle_created_full_round_trip() {
        let payload = encode_session_lifecycle(0, "sess-abc", Some("gvret"), Some(2), 3);
        let mut pos = 0usize;

        let event_type     = payload[pos]; pos += 1;
        let subscriber_count = u16::from_le_bytes(payload[pos..pos + 2].try_into().unwrap()); pos += 2;
        let session_id     = decode_length_prefixed_str(&payload, &mut pos).unwrap();
        let flags          = payload[pos]; pos += 1;
        let device_type    = decode_length_prefixed_str(&payload, &mut pos).unwrap();
        let state          = payload[pos];

        assert_eq!(event_type,     0);
        assert_eq!(subscriber_count, 3);
        assert_eq!(session_id,     "sess-abc");
        assert!(flags & (1 << 0) != 0, "has_device_type");
        assert!(flags & (1 << 1) != 0, "has_state");
        assert_eq!(device_type, "gvret");
        assert_eq!(state, 2);
    }

    #[test]
    fn every_transition_names_its_byte() {
        use crate::io::SessionTransition::*;
        for transition in [Suspended, SwitchedToCapture, Resuming, ReturnedToLive, CapabilitiesChanged] {
            assert_eq!(serde_json::to_value(transition).unwrap(), SESSION_TRANSITIONS[usize::from(transition.code())]);
        }
    }

    #[test]
    fn every_session_mode_names_its_byte() {
        use crate::io::SessionMode::*;
        for mode in [Live, Recorded, Capture, Replaying] {
            assert_eq!(serde_json::to_value(mode).unwrap(), SESSION_MODES[usize::from(mode.code())]);
        }
    }

    // The TS half is src/tests/wsSessionTransition.test.ts, which decodes these bytes.
    #[test]
    fn session_transition_leads_with_state_transition_and_mode() {
        assert_eq!(
            encode_session_transition(0, 1, 3, "{}", Some("c1"), 42),
            [0, 1, 3, 2, 0, b'{', b'}', 2, 0, b'c', b'1', 42, 0, 0, 0]
        );
        assert_eq!(encode_session_transition(2, 3, 0, "{}", None, 0), [2, 3, 0, 2, 0, b'{', b'}', 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn session_lifecycle_destroyed_no_optionals() {
        let payload = encode_session_lifecycle(1, "sess-xyz", None, None, 0);
        let mut pos = 0usize;

        let event_type     = payload[pos]; pos += 1;
        let subscriber_count = u16::from_le_bytes(payload[pos..pos + 2].try_into().unwrap()); pos += 2;
        let session_id     = decode_length_prefixed_str(&payload, &mut pos).unwrap();
        let flags          = payload[pos];

        assert_eq!(event_type,     1);
        assert_eq!(subscriber_count, 0);
        assert_eq!(session_id,     "sess-xyz");
        assert_eq!(flags,          0);
        // No further bytes expected after flags
        assert_eq!(pos + 1, payload.len());
    }

    // -----------------------------------------------------------------------
    // 0x09 Session Info
    // -----------------------------------------------------------------------

    #[test]
    fn session_info_round_trip() {
        let payload = encode_session_info(2.5, 7);
        assert_eq!(payload.len(), 10);
        let msg = decode_session_info(&payload).unwrap();
        assert!((msg.speed - 2.5).abs() < f64::EPSILON);
        assert_eq!(msg.subscriber_count, 7);
    }

    #[test]
    fn session_info_zero_values() {
        let payload = encode_session_info(0.0, 0);
        let msg = decode_session_info(&payload).unwrap();
        assert_eq!(msg, SessionInfoMsg { speed: 0.0, subscriber_count: 0 });
    }

    #[test]
    fn session_info_too_short_returns_error() {
        let result = decode_session_info(&[0u8; 8]);
        assert_eq!(result, Err(ProtocolError::InsufficientData { needed: 10, available: 8 }));
    }

    // -----------------------------------------------------------------------
    // 0x12 Subscribe Ack
    // -----------------------------------------------------------------------

    #[test]
    fn subscribe_ack_round_trip() {
        let payload = encode_subscribe_ack(3, "session-999");
        let msg = decode_subscribe_ack(&payload).unwrap();
        assert_eq!(msg.channel, 3);
        assert_eq!(msg.session_id, "session-999");
    }

    #[test]
    fn subscribe_ack_channel_zero_empty_session_id() {
        let payload = encode_subscribe_ack(0, "");
        let msg = decode_subscribe_ack(&payload).unwrap();
        assert_eq!(msg.channel, 0);
        assert!(msg.session_id.is_empty());
    }

    #[test]
    fn subscribe_ack_max_channel() {
        let payload = encode_subscribe_ack(255, "ch255-session");
        let msg = decode_subscribe_ack(&payload).unwrap();
        assert_eq!(msg.channel, 255);
        assert_eq!(msg.session_id, "ch255-session");
    }

    #[test]
    fn subscribe_ack_empty_payload_returns_error() {
        assert_eq!(decode_subscribe_ack(&[]), Err(ProtocolError::TooShort));
    }

    // -----------------------------------------------------------------------
    // 0x13 Subscribe Nack
    // -----------------------------------------------------------------------

    // The TS half is src/tests/wsSessionErrors.test.ts, which decodes these bytes.
    #[test]
    fn subscribe_nack_names_its_session() {
        assert_eq!(encode_subscribe_nack("f_1", "full"), [3, 0, b'f', b'_', b'1', b'f', b'u', b'l', b'l']);
        assert_eq!(encode_subscribe_nack("f_1", ""), [3, 0, b'f', b'_', b'1']);
    }

    #[test]
    fn modbus_scan_state_msg_type_round_trips() {
        assert_eq!(MsgType::try_from(0x1Au8), Ok(MsgType::ModbusScanState));
        assert_eq!(MsgType::ModbusScanState as u8, 0x1A);
    }

    #[test]
    fn attach_to_panel_msg_type_round_trips() {
        assert_eq!(MsgType::try_from(0x15u8), Ok(MsgType::AttachToPanel));
        assert_eq!(MsgType::AttachToPanel as u8, 0x15);
    }

    // -----------------------------------------------------------------------
    // 0x30 / 0x31 Bridge request / response
    // -----------------------------------------------------------------------

    #[test]
    fn bridge_request_layout() {
        let payload = encode_bridge_request(7, "discovery.analysis", br#"{"a":1}"#);
        assert_eq!(u32::from_le_bytes(payload[0..4].try_into().unwrap()), 7);
        let method_len = u16::from_le_bytes(payload[4..6].try_into().unwrap()) as usize;
        assert_eq!(method_len, "discovery.analysis".len());
        let method = std::str::from_utf8(&payload[6..6 + method_len]).unwrap();
        assert_eq!(method, "discovery.analysis");
        assert_eq!(&payload[6 + method_len..], br#"{"a":1}"#);
    }

    #[test]
    fn bridge_response_round_trip_ok() {
        let payload = encode_command_response(42, 0, br#"{"ok":true}"#);
        let msg = decode_bridge_response(&payload).unwrap();
        assert_eq!(msg.correlation_id, 42);
        assert_eq!(msg.status, 0);
        assert_eq!(msg.payload, br#"{"ok":true}"#);
    }

    #[test]
    fn bridge_response_error_status() {
        let payload = encode_command_response(1, 1, b"boom");
        let msg = decode_bridge_response(&payload).unwrap();
        assert_eq!(msg.status, 1);
        assert_eq!(msg.payload, b"boom");
    }

    #[test]
    fn bridge_response_too_short_returns_error() {
        assert_eq!(
            decode_bridge_response(&[0u8; 4]),
            Err(ProtocolError::InsufficientData { needed: 5, available: 4 })
        );
    }
}
