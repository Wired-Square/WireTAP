// io/framelink/mod.rs
//
// FrameLink protocol driver for WiredFlexLink devices.
// Connects via TCP, streams CAN and RS-485 frames.

pub mod reader;
pub mod registry;
pub mod rules;
mod shared;

use std::collections::HashMap;

use wslib_framelink_protocol::dsig;
use wslib_framelink_protocol::frame_def::{CAN_FLAG_BRS, CAN_FLAG_EXTENDED, CAN_FLAG_FD, CAN_FLAG_RTR};
use wslib_framelink_protocol::stream::{build_frame_tx, FrameMetadata, StreamFrame};
use wslib_framelink_protocol::types::{
    FLAG_ACK_REQ, IFACE_CANFD, MSG_DSIG_READ,
    MSG_DSIG_WRITE, MSG_PERSIST_SAVE,
};
use serde::Serialize;

use super::bus_mapping::BusMapping;
use super::can_task::can_frame;
use super::{now_us, FrameMessage};
use wslib_can::dlc_to_len;
use wslib_error::Chain;
use crate::io::CanTransmitFrame;

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ProbeInterface {
    pub index: u8,
    pub iface_type: u8,
    pub name: String,
    /// Human-readable interface type name from the protocol library.
    pub type_name: String,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct FrameLinkProbeResult {
    pub device_id: Option<String>,
    pub board_name: Option<String>,
    pub board_revision: Option<String>,
    pub interfaces: Vec<ProbeInterface>,
}

/// Probe a FrameLink device to discover its capabilities.
/// Returns cached data if a managed connection already exists (device accepts only 1 client).
/// Otherwise triggers a connection via connect_to_addr, which populates the probe cache.
pub async fn probe_framelink(
    host: &str,
    port: u16,
    timeout_sec: f64,
) -> Result<FrameLinkProbeResult, String> {
    // Check if this address already has a cached probe
    let addr = crate::io::net::resolve_host_port(host, port)
        .await
        .map_err(|e| e.user_message())?;

    if let Some(cached) = shared::find_probe_by_address(addr).await {
        tlog!(
            "[probe_framelink] Returning cached probe data for {}:{}",
            host, port
        );
        return Ok(cached);
    }

    tlog!(
        "[probe_framelink] Probing FrameLink device at {}:{} (timeout: {}s)",
        host, port, timeout_sec
    );

    let device_id = shared::connect_to_addr(addr, &format!("{host}:{port}"), timeout_sec).await?;

    shared::get_cached_probe(&device_id)
        .await
        .ok_or_else(|| "Connection closed before probe data could be retrieved".to_string())
}

/// Convert a FrameLink StreamFrame to a WireTAP FrameMessage.
pub fn convert_stream_frame(
    sf: &StreamFrame,
    bus_mappings: &[BusMapping],
    iface_types: &std::collections::HashMap<u8, u8>,
) -> Option<FrameMessage> {
    let iface_type = iface_types.get(&sf.iface_index).copied().unwrap_or(0);

    match &sf.metadata {
        FrameMetadata::Can { can_id, dlc, flags } => {
            let is_extended = flags & CAN_FLAG_EXTENDED != 0;
            let is_rtr = flags & CAN_FLAG_RTR != 0;
            let is_fd = flags & CAN_FLAG_FD != 0 || iface_type == IFACE_CANFD;

            // Find bus mapping for this interface index
            let output_bus = bus_mappings
                .iter()
                .find(|m| m.device_bus == sf.iface_index && m.enabled)
                .map(|m| m.output_bus)?;

            Some(FrameMessage {
                protocol: "can".to_string(),
                timestamp_us: now_us(),
                frame_id: *can_id,
                bus: output_bus,
                dlc: (*dlc).into(),
                bytes: sf.data.clone(),
                is_extended,
                is_fd,
                is_rtr,
                source_address: None,
                incomplete: None,
                direction: Some("rx".to_string()),
                ..Default::default()
            })
        }
        FrameMetadata::Rs485 { .. } => {
            let output_bus = bus_mappings
                .iter()
                .find(|m| m.device_bus == sf.iface_index && m.enabled)
                .map(|m| m.output_bus)?;

            Some(FrameMessage {
                protocol: "serial".to_string(),
                timestamp_us: now_us(),
                frame_id: 0,
                bus: output_bus,
                dlc: sf.data.len() as u16,
                bytes: sf.data.clone(),
                is_extended: false,
                is_fd: false,
                source_address: None,
                incomplete: None,
                direction: Some("rx".to_string()),
                ..Default::default()
            })
        }
        _ => {
            tlog!(
                "[framelink] Unknown frame metadata on interface {}",
                sf.iface_index
            );
            None
        }
    }
}

/// Encode a CAN transmit frame into FrameLink FRAME_TX payload.
pub fn encode_framelink_can_tx(frame: &CanTransmitFrame) -> Vec<u8> {
    let mut can = can_frame(frame);
    if can.fd {
        can.data.resize(dlc_to_len(can.dlc(), true), 0);
    }
    let flags = (u8::from(can.extended) * CAN_FLAG_EXTENDED)
        | (u8::from(can.fd) * CAN_FLAG_FD)
        | (u8::from(can.brs) * CAN_FLAG_BRS)
        | (u8::from(can.rtr) * CAN_FLAG_RTR);
    let meta = FrameMetadata::Can { can_id: can.arb_id, dlc: can.dlc(), flags };
    build_frame_tx(can.bus, &meta, &can.data)
}

/// Encode raw bytes into FrameLink FRAME_TX payload for RS-485 transmit.
pub fn encode_framelink_serial_tx(data: &[u8], iface_index: u8) -> Vec<u8> {
    let meta = FrameMetadata::Rs485 { framing_mode: 0 };
    build_frame_tx(iface_index, &meta, data)
}

// ============================================================================
// Tauri Commands
// ============================================================================

/// Probe a FrameLink device and return its interfaces.
#[tauri::command(rename_all = "snake_case")]
pub async fn framelink_probe_device(
    host: String,
    port: u16,
    timeout: Option<f64>,
) -> Result<FrameLinkProbeResult, String> {
    probe_framelink(&host, port, timeout.unwrap_or(5.0)).await
}

// ============================================================================
// Signal Types
// ============================================================================

#[derive(Debug, Serialize)]
pub struct SignalDescriptor {
    pub signal_id: u16,
    pub name: String,
    pub group: String,
    pub unit: String,
    /// Dataflow role (`types::ROLE_*`).
    pub role: u8,
    /// Quantity (`types::QTY_*`, bit 7 = per-second modifier).
    pub quantity: u8,
    /// Aspect (`types::ASPECT_*`).
    pub aspect: u8,
    /// numeric_key → label (for enum signals)
    pub enum_values: HashMap<String, String>,
    pub writable: bool,
    pub persistable: bool,
    pub value: u64,
    pub formatted_value: String,
    /// Interface type (1=CAN, 2=CANFD, 3=RS-485, 4=RS-232)
    pub iface_type: u8,
}

// ============================================================================
// Signal Tauri Commands
// ============================================================================

/// Read all device signals for a given interface, enriched with board def metadata.
#[tauri::command(rename_all = "snake_case")]
pub async fn framelink_get_interface_signals(
    device_id: String,
    iface_index: u8,
    timeout: Option<f64>,
) -> Result<Vec<SignalDescriptor>, String> {
    let timeout_sec = timeout.unwrap_or(5.0);
    let conn = shared::get_connection(&device_id, timeout_sec).await?;

    // 1. List all device signals via session method
    let all_signals = conn.session
        .list_all_signals()
        .await
        .map_err(|e| Chain::new(&e).to_string())?;

    // 2. Filter to signals targeting this interface
    let iface_signals = dsig::interface_signals(&all_signals, iface_index);
    tlog!(
        "[framelink:{}] iface={} signals_total={} iface_signals={} ids={:?}",
        device_id,
        iface_index,
        all_signals.len(),
        iface_signals.len(),
        iface_signals.iter().map(|s| s.signal_id).collect::<Vec<_>>(),
    );
    if iface_signals.is_empty() {
        return Ok(vec![]);
    }

    // 2b. Look up interface type for this index
    let iface_type = shared::get_iface_type(&device_id, iface_index).await.unwrap_or(0);

    // 3. Load board def for metadata
    let board_def = shared::load_board_def(&device_id).await;

    // 4. Read current value for each signal and build descriptors
    let mut descriptors = Vec::with_capacity(iface_signals.len());
    for sig in &iface_signals {
        let read_payload = dsig::build_read_request(sig.signal_id);
        let value = match conn.session
            .request(MSG_DSIG_READ, FLAG_ACK_REQ, &read_payload)
            .await
        {
            Ok(frame) => match dsig::parse_read_response(&frame.payload) {
                Ok(sv) => sv.value,
                Err(_) => 0,
            },
            Err(_) => 0,
        };

        let key = sig.key();
        let (name, group, unit, enum_values, formatted_value) = board_def
            .as_ref()
            .and_then(|bd| {
                let info = bd.signal_info(&key)?;
                let ev: HashMap<String, String> = info
                    .enum_values
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.clone()))
                    .collect();
                Some((
                    info.name.clone(),
                    info.group.clone(),
                    info.unit.clone(),
                    ev,
                    bd.format_value(&key, value),
                ))
            })
            .unwrap_or_else(|| default_signal_meta(sig, value, iface_type));

        descriptors.push(SignalDescriptor {
            signal_id: sig.signal_id,
            name,
            group,
            unit,
            role: sig.role,
            quantity: sig.quantity,
            aspect: sig.aspect,
            enum_values,
            writable: sig.is_writable(),
            persistable: sig.is_persistable(),
            value,
            formatted_value,
            iface_type,
        });
    }

    Ok(descriptors)
}

/// Write a device signal value, with optional persist.
#[tauri::command(rename_all = "snake_case")]
pub async fn framelink_write_signal(
    device_id: String,
    signal_id: u16,
    value: u64,
    persist: bool,
    timeout: Option<f64>,
) -> Result<(), String> {
    let timeout_sec = timeout.unwrap_or(5.0);
    let conn = shared::get_connection(&device_id, timeout_sec).await?;

    let write_payload = dsig::build_write_request(signal_id, value);
    conn.session
        .request(MSG_DSIG_WRITE, FLAG_ACK_REQ, &write_payload)
        .await
        .map_err(|e| Chain::new(&e).to_string())?;

    if persist {
        let persist_payload = wslib_framelink_protocol::persist::build_persist_save();
        conn.session
            .request(MSG_PERSIST_SAVE, FLAG_ACK_REQ, &persist_payload)
            .await
            .map_err(|e| Chain::new(&e).to_string())?;
    }

    Ok(())
}

/// Fallback signal metadata derived from the tuple when no board def supplies
/// an override.
fn default_signal_meta(
    sig: &dsig::SignalInfo,
    value: u64,
    iface_type: u8,
) -> (String, String, String, HashMap<String, String>, String) {
    (
        sig.semantic_name(Some(iface_type)),
        "Interface".to_string(),
        wslib_framelink_protocol::types::quantity_unit(sig.quantity).to_string(),
        HashMap::new(),
        wslib_framelink_board::display::format_iface_value(sig, value),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use wslib_framelink_protocol::stream::parse_frame_tx;
    use wslib_framelink_protocol::types;

    fn received_can(flags: u8, dlc: u8, data: Vec<u8>) -> FrameMessage {
        let sf = StreamFrame {
            timestamp_us: 0,
            iface_index: 0,
            metadata: FrameMetadata::Can { can_id: 0x123, dlc, flags },
            data,
        };
        let iface_types = HashMap::from([(0, types::IFACE_CAN)]);
        convert_stream_frame(&sf, &[BusMapping::default()], &iface_types).unwrap()
    }

    #[test]
    fn a_received_rtr_keeps_its_flag_and_requested_length() {
        let f = received_can(CAN_FLAG_RTR, 4, vec![]);
        assert!(f.is_rtr);
        assert_eq!(f.dlc, 4);
        assert!(f.bytes.is_empty());
        assert!(!received_can(0x00, 1, vec![0]).is_rtr);
    }

    #[test]
    fn the_fd_flag_bit_marks_a_frame_fd() {
        assert!(received_can(CAN_FLAG_FD, 12, vec![0; 12]).is_fd);
    }

    #[test]
    fn a_sent_frame_keeps_its_can_flags_and_fills_the_length_its_code_states() {
        let sent = |is_fd, is_brs, is_rtr, len: usize| {
            let frame = CanTransmitFrame {
                frame_id: 0x123,
                data: vec![0; len],
                bus: 0,
                is_extended: true,
                is_fd,
                is_brs,
                is_rtr,
            };
            let tx = parse_frame_tx(&encode_framelink_can_tx(&frame)).unwrap();
            let FrameMetadata::Can { dlc, flags, .. } = tx.metadata else { panic!("not CAN: {tx:?}") };
            (flags & !CAN_FLAG_EXTENDED, dlc, tx.data.len())
        };
        assert_eq!(
            [sent(false, false, false, 8), sent(false, false, true, 4), sent(true, false, false, 9), sent(true, true, false, 64)],
            [(0, 8, 8), (CAN_FLAG_RTR, 4, 0), (CAN_FLAG_FD, 9, 12), (CAN_FLAG_FD | CAN_FLAG_BRS, 15, 64)]
        );
    }

    /// `src/api/framelinkAxes.ts` hand-mirrors identity-tuple codes so the
    /// frontend can pick a control from structured values rather than sniffing
    /// display strings. Nothing generates that file, so a value renumbered in
    /// wslib-framelink-protocol would silently mis-render a control with no compile error
    /// on either side — the frontend would just start choosing the wrong widget.
    /// Pin the mirror to the crate here, where the crate is always available
    /// (a vitest would have to find the Rust source, which CI has no path to).
    #[test]
    fn framelink_axes_ts_mirrors_the_crate() {
        let source = include_str!("../../../../../frontend/wiretap-ui/src/api/framelinkAxes.ts");

        let mirrored = |name: &str| -> u8 {
            let decl = format!("export const {name} = ");
            let line = source
                .lines()
                .find(|l| l.starts_with(&decl))
                .unwrap_or_else(|| panic!("framelinkAxes.ts no longer exports {name}"));
            let literal = line[decl.len()..].trim_end_matches(';').trim();
            let parsed = literal
                .strip_prefix("0x")
                .map(|hex| u8::from_str_radix(hex, 16))
                .unwrap_or_else(|| literal.parse());
            parsed.unwrap_or_else(|_| panic!("{name} is not a u8 literal: {literal}"))
        };

        for (name, expected) in [
            ("QTY_RAW", types::QTY_RAW),
            ("QTY_BOOL", types::QTY_BOOL),
            ("QTY_ENUM", types::QTY_ENUM),
            ("QTY_DATARATE", types::QTY_DATARATE),
            ("QTY_BASE_MASK", types::QTY_BASE_MASK),
            ("ASPECT_PARITY", types::ASPECT_PARITY),
            ("ASPECT_STOP_BITS", types::ASPECT_STOP_BITS),
            ("ASPECT_DATA_BITS", types::ASPECT_DATA_BITS),
            ("IFACE_RS485", types::IFACE_RS485),
            ("IFACE_RS232", types::IFACE_RS232),
        ] {
            assert_eq!(
                mirrored(name),
                expected,
                "framelinkAxes.ts {name} has drifted from wslib_framelink_protocol::types"
            );
        }
    }
}
