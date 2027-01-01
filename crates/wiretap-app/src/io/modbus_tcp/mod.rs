// io/modbus_tcp/mod.rs
//
// Modbus TCP client driver for polling registers and scanning Modbus devices.
// - Source: catalog-driven polling of known registers
// - Scanner: one-shot discovery of registers and active unit IDs

pub mod poll;
pub mod ranges;
mod reader;
pub mod scan_source;
pub mod scanner;

pub use ranges::{build_polls_from_ranges, ModbusRange, ModbusRangeSpec};
pub use scan_source::{ModbusScanSource, ScanJob};
pub use reader::{PollEmitMode, PollGroup, RegisterType};
pub use scanner::{
    FcProbeConfig, FcProbeEntry, ModbusScanConfig, ScanCompletePayload, UnitIdScanConfig,
};

/// Read `host`/`port`/`unit_id` off a Modbus profile's connection map.
///
/// The values come from the kind table in `crate::io::profile`, which is also what the form seeds
/// from — this function used to carry its own `127.0.0.1`/502/1 while the form
/// pre-filled `192.168.1.100`, so a profile with a blank host was dialled
/// somewhere the user had never been shown.
pub fn modbus_endpoint(profile: &crate::settings::IOProfile) -> (String, u16, u8) {
    (
        profile.conn_str("host").unwrap_or_default(),
        profile.conn_i64("port").unwrap_or_default() as u16,
        profile.conn_i64("unit_id").unwrap_or_default() as u8,
    )
}

/// A Modbus profile's `host:port`, spelled the one way.
///
/// The contention guards — `scan_holding`, `endpoint_in_use_by_poller` and the
/// resume check — compare these strings against each other and against
/// `ScanJob::endpoint()`, so the spelling has to come from one place or the
/// guards silently stop matching.
pub fn modbus_endpoint_str(profile: &crate::settings::IOProfile) -> String {
    let (host, port, _) = modbus_endpoint(profile);
    format!("{host}:{port}")
}

/// The session's first *Modbus* source profile — not simply its first, since a
/// multi-source session may list a CAN source ahead of the Modbus one.
///
/// Takes already-loaded settings so a caller checking several sessions reads the
/// settings file once.
///
/// Call this **before** stopping the session. Stopping swaps a session's profile
/// ids for its capture id (`swap_session_profiles_for_capture` in `stop_and_switch_to_capture`),
/// so a stopped session resolves to a capture and no longer names its device.
pub fn session_modbus_profile<'a>(
    settings: &'a crate::settings::AppSettings,
    session_id: &str,
) -> Option<&'a crate::settings::IOProfile> {
    crate::sessions::get_session_profile_ids(session_id)
        .iter()
        .find_map(|id| {
            settings
                .io_profiles
                .iter()
                .find(|p| &p.id == id && p.kind == "modbus_tcp")
        })
}

/// Build Modbus poll groups from a catalogue's `[frame.modbus.*]` entries via the
/// `wslib-wiretap-catalogue` crate (which resolves the register-from-key and
/// signal-less-register shorthands, the `register_base` protocol address, the
/// per-register slave address, and the poll interval). The single source of truth
/// for catalogue → polls, shared by the interactive editor (`catalog.polls` WS
/// command) and the MCP/headless open flow. A catalogue with no Modbus frames
/// yields no polls (not an error).
///
/// Frames marked `disabled` are skipped — the catalogue crate defines that flag
/// as "the poll task skips this frame entirely", which WireTAP previously ignored.
pub fn build_polls_from_catalog(catalog_toml: &str) -> Result<Vec<PollGroup>, String> {
    use wslib_modbus::{ManifestError, ModbusManifest};
    let manifest = match ModbusManifest::parse(catalog_toml) {
        Ok(m) => m,
        Err(ManifestError::NoFrames) => return Ok(vec![]),
        Err(e) => return Err(format!("Failed to parse catalog: {e}")),
    };
    Ok(manifest
        .poll_items(|_, f| f.register_number as u32)
        .into_iter()
        // Catalogue signals are bit offsets into the whole block.
        .map(|item| {
            let frame_id = item.tag;
            PollGroup { from_catalogue: true, ..PollGroup::from_item(item, frame_id, PollEmitMode::Block) }
        })
        .collect())
}

/// Whether a catalogue's `opened` polls are no longer what it reads `now`. A register
/// range's never are, nor are any while the catalogue reads nothing to reopen on.
pub fn polls_outdated(opened: &[PollGroup], now: &[PollGroup]) -> bool {
    let same = opened.len() == now.len() && opened.iter().all(|poll| now.contains(poll));
    opened.iter().any(|poll| poll.from_catalogue) && !now.is_empty() && !same
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE_READ: &str = "[meta]\nname = \"m\"\n\n[frame.modbus.volts]\nregister_number = 10\nlength = 2\n";

    fn polls(toml: &str) -> Vec<PollGroup> {
        build_polls_from_catalog(toml).unwrap()
    }

    #[test]
    fn polls_are_outdated_by_a_changed_read_until_it_is_changed_back() {
        let opened = polls(ONE_READ);
        assert_eq!(opened.len(), 1);
        let moved = polls(&ONE_READ.replace("10", "20"));
        let added = polls(&format!("{ONE_READ}\n[frame.modbus.amps]\nregister_number = 30\nlength = 1\n"));
        assert!(polls_outdated(&opened, &moved));
        assert!(polls_outdated(&opened, &added));
        assert!(polls_outdated(&added, &opened));
        assert!(!polls_outdated(&opened, &polls(ONE_READ)));
        assert!(!polls_outdated(&opened, &[]), "a catalogue that reads nothing has nothing to reopen on");
    }

    #[test]
    fn a_register_ranges_polls_are_never_outdated() {
        let spec = ModbusRangeSpec {
            ranges: vec![ModbusRange { start: 0, end: 9, register_type: RegisterType::Holding, interval_ms: None, device_address: None }],
            emit_mode: PollEmitMode::Block,
            ..Default::default()
        };
        let opened = build_polls_from_ranges(&spec).unwrap();
        assert!(!polls_outdated(&opened, &polls(ONE_READ)));
    }

    #[test]
    fn a_catalogues_polls_are_still_known_as_its_own_after_the_app_hands_them_back() {
        let opened = polls(ONE_READ);
        let handed_back: Vec<PollGroup> = serde_json::from_str(&serde_json::to_string(&opened).unwrap()).unwrap();
        assert_eq!(handed_back, opened);
        assert!(handed_back[0].from_catalogue);
    }
}
