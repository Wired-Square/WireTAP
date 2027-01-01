use crate::io::{
    device_kinds, get_session_source_configs, resume_to_live_session, IOBroker, IOCapabilities, IOSource,
    ProfileLoader, SerialOverrides, SourceConfig,
};

use super::source_config::create_source_config_from_profile;
use super::tracking::{get_session_origin_profile_ids, restore_session_profiles};

/// Swap a session's capture playback for a live reader over its sources.
/// Uses stored source configs to rebuild the reader (supports multi-source).
/// Falls back to the profile for single-source sessions without stored configs.
/// Re-registers device profiles with the tracker before reconnecting.
pub async fn rebuild_live_reader(session_id: &str, profiles: ProfileLoader) -> Result<IOCapabilities, String> {
    let load_profiles = || profiles().map_err(|e| format!("Failed to load settings: {}", e));

    // Prefer stored source configs (set during session creation)
    let stored_configs: Vec<SourceConfig> = get_session_source_configs(session_id).await;

    let configs = if !stored_configs.is_empty() {
        stored_configs
    } else {
        // Fallback: load from settings (legacy single-source path)
        let profile_ids = get_session_origin_profile_ids(session_id);
        if profile_ids.is_empty() {
            return Err(format!(
                "No profile IDs or source configs found for session '{}'. Cannot resume to live.",
                session_id
            ));
        }

        let saved = load_profiles()?;

        let profile_id = &profile_ids[0];
        let profile = saved
            .iter()
            .find(|p| p.id == *profile_id)
            .ok_or_else(|| format!("Profile '{}' not found in settings", profile_id))?;

        if !device_kinds::is_multi_source(&profile.kind) {
            return Err(format!(
                "Cannot resume to live for '{}' device type.",
                profile.kind
            ));
        }

        // No session overrides on this path — the original ones went with the
        // stored configs this branch is the fallback for, so the profile decides.
        let source_config = create_source_config_from_profile(profile, None, SerialOverrides::default())
            .ok_or_else(|| format!("Failed to create source config for profile '{}'", profile_id))?;

        vec![source_config]
    };

    // Check profile availability before committing
    let saved = load_profiles()?;
    for config in &configs {
        crate::profile_tracker::can_use_profile(&config.profile_id, &config.profile_kind, None)?;
        crate::profile_tracker::can_use_adapter(&config.profile_id, &saved, &[], None)?;
    }

    let profile_ids: Vec<String> = configs.iter().map(|c| c.profile_id.clone()).collect();
    restore_session_profiles(session_id, &profile_ids);

    // Build the new live reader
    let new_reader: Box<dyn IOSource> = if configs.len() == 1 {
        Box::new(IOBroker::single_source(
            profiles,
            session_id.to_string(),
            configs.into_iter().next().unwrap(),
        )?)
    } else {
        Box::new(IOBroker::new(profiles, session_id.to_string(), configs)?)
    };

    resume_to_live_session(session_id, new_reader).await
}

#[cfg(test)]
mod tests {
    use super::super::get_session_profile_ids;
    use super::*;
    use crate::capture_store::{self, CaptureKind};
    use crate::io::lifecycle::SourceLifecycle;
    use crate::io::test_source::TestSource;
    use crate::io::{current_session_of_app, FrameMessage, IOState, StreamEndReason};
    use crate::settings::{AppSettings, IOProfile, SettingsSource};
    use std::sync::Arc;

    fn loader(profiles: Vec<IOProfile>) -> ProfileLoader {
        Arc::new(move || Ok(profiles.clone()))
    }

    fn device(id: &str, kind: &str) -> IOProfile {
        IOProfile {
            id: id.into(),
            name: id.into(),
            kind: kind.into(),
            connection: [
                ("traffic_type".to_string(), "can".into()),
                ("signal_generator".to_string(), false.into()),
            ]
            .into(),
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn a_session_with_no_sources_cannot_resume() {
        assert_eq!(
            rebuild_live_reader("f_live_nothing", loader(vec![])).await.unwrap_err(),
            "No profile IDs or source configs found for session 'f_live_nothing'. Cannot resume to live."
        );
    }

    #[tokio::test]
    async fn the_fallback_needs_a_saved_multi_source_profile() {
        let session_id = "f_live_fallback";
        super::super::register_session_profile(session_id, "live-mqtt");
        let unreadable: ProfileLoader = Arc::new(|| Err("unreadable".into()));

        let failed_load = rebuild_live_reader(session_id, unreadable).await;
        let missing = rebuild_live_reader(session_id, loader(vec![])).await;
        let single = rebuild_live_reader(session_id, loader(vec![device("live-mqtt", "mqtt")])).await;
        super::super::release_session_profiles(session_id);

        assert_eq!(failed_load.unwrap_err(), "Failed to load settings: unreadable");
        assert_eq!(missing.unwrap_err(), "Profile 'live-mqtt' not found in settings");
        assert_eq!(single.unwrap_err(), "Cannot resume to live for 'mqtt' device type.");
    }

    #[tokio::test]
    async fn a_session_returns_to_live_on_its_virtual_device() {
        crate::capture_db::use_in_memory_database();
        let session_id = "f_live_virtual";
        crate::io::create_session(session_id.into(), Box::new(TestSource::new(session_id)), None, None, None, vec![])
            .await;
        super::super::register_session_profile(session_id, "live-virtual");

        let resumed = rebuild_live_reader(session_id, loader(vec![device("live-virtual", "virtual")])).await;
        let state = crate::io::get_session_state(session_id).await;
        let held = super::super::get_session_profile_ids(session_id);
        crate::io::destroy_session(session_id, false).await.unwrap();

        assert!(resumed.is_ok(), "{resumed:?}");
        assert_eq!(state, Some(crate::io::IOState::Running));
        assert_eq!(held, ["live-virtual"]);
    }

    struct Saved(Vec<IOProfile>);

    impl SettingsSource for Saved {
        fn load(&self) -> Result<AppSettings, String> {
            Ok(AppSettings { io_profiles: self.0.clone(), ..Default::default() })
        }

        fn saved_profiles(&self) -> ProfileLoader {
            loader(self.0.clone())
        }
    }

    #[tokio::test]
    async fn a_session_opened_from_one_profile_returns_to_live_after_its_stop() {
        crate::capture_db::use_in_memory_database();
        let session_id = "f_live_one_profile";
        let saved = Saved(vec![device("live-one-profile", "virtual")]);
        let opts = super::super::OpenSessionOptions { source_id: Some("live-one-profile".into()), ..Default::default() };
        super::super::open_from(&saved, Some(session_id), "live-one-profile-app", None, opts).await.unwrap();
        crate::io::stop_and_switch_to_capture(session_id, 1.0).await.unwrap();

        let resumed = rebuild_live_reader(session_id, saved.saved_profiles()).await;
        let held = super::super::get_session_profile_ids(session_id);
        crate::io::destroy_session(session_id, false).await.unwrap();

        assert!(resumed.is_ok(), "{resumed:?}");
        assert_eq!(held, ["live-one-profile"]);
    }

    #[tokio::test]
    async fn the_fallback_names_the_device_and_not_the_capture_shown_since_its_stop() {
        let session_id = "f_live_swapped";
        super::super::register_session_profile(session_id, "live-swapped-mqtt");
        super::super::swap_session_profiles_for_capture(session_id, "cap1");

        let refused = rebuild_live_reader(session_id, loader(vec![device("live-swapped-mqtt", "mqtt")])).await;
        super::super::release_session_profiles(session_id);

        assert_eq!(refused.unwrap_err(), "Cannot resume to live for 'mqtt' device type.");
    }

    #[tokio::test]
    async fn stored_source_configs_win_over_the_profile_ids() {
        crate::capture_db::use_in_memory_database();
        let session_id = "f_live_stored";
        let virtual_device = device("live-stored", "virtual");
        let config = SourceConfig {
            profile_id: virtual_device.id.clone(),
            profile_kind: virtual_device.kind.clone(),
            display_name: virtual_device.name.clone(),
            bus_mappings: super::super::profile_bus_mappings(&virtual_device),
            ..Default::default()
        };
        let source = Box::new(TestSource::new(session_id));
        crate::io::create_session(session_id.into(), source, None, None, None, vec![config]).await;
        super::super::register_session_profile(session_id, "live-stale");

        let resumed = rebuild_live_reader(session_id, loader(vec![virtual_device])).await;
        let held = super::super::get_session_profile_ids(session_id);
        crate::io::destroy_session(session_id, false).await.unwrap();

        assert!(resumed.is_ok(), "{resumed:?}");
        assert_eq!(held, ["live-stored"]);
    }

    /// A device session two apps are on, whose device has gone away after one frame.
    async fn ended_by_itself(session_id: &str, device: &IOProfile) -> String {
        crate::capture_db::use_in_memory_database();
        let config = create_source_config_from_profile(device, None, SerialOverrides::default()).unwrap();
        let run = SourceLifecycle::new();
        let source = Box::new(TestSource::new(session_id).ending_with(&run));
        super::super::register_session_profile(session_id, &device.id);
        crate::io::create_session(session_id.into(), source, None, None, None, vec![config]).await;
        for app in apps(session_id) {
            crate::io::register_subscriber_from(None, session_id, &app, None).await.unwrap();
        }
        crate::io::start_session(session_id).await.unwrap();
        let capture = capture_store::create_session_capture(session_id, CaptureKind::Frames, session_id.into());
        let frame = FrameMessage { protocol: "can".into(), timestamp_us: 1, ..Default::default() };
        capture_store::append_frames_to_session(session_id, vec![frame]).await;
        drop(run.guard(IOState::Stopped));
        crate::io::emit_stream_ended(session_id, StreamEndReason::Complete, "test");
        capture
    }

    fn apps(session_id: &str) -> [String; 2] {
        ["decoder", "dashboard"].map(|app| format!("{session_id}-{app}"))
    }

    fn apps_on(session_id: &str) -> usize {
        apps(session_id).iter().filter(|app| current_session_of_app(app).as_deref() == Some(session_id)).count()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_session_whose_device_went_away_keeps_its_apps_and_can_return_to_live() {
        let session_id = "f_live_lost";
        let device = device("live-lost", "virtual");
        let capture = ended_by_itself(session_id, &device).await;

        super::super::session_stop_to_capture(session_id.into(), None).await.unwrap();
        let on_capture = (apps_on(session_id), get_session_profile_ids(session_id), get_session_origin_profile_ids(session_id));
        let resumed = rebuild_live_reader(session_id, loader(vec![device])).await;
        let on_live = (apps_on(session_id), get_session_profile_ids(session_id));
        crate::io::destroy_session(session_id, false).await.unwrap();

        assert_eq!(on_capture, (2, vec![capture], vec!["live-lost".to_string()]));
        assert!(resumed.is_ok(), "{resumed:?}");
        assert_eq!(on_live, (2, vec!["live-lost".to_string()]));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_second_app_moving_the_session_to_its_capture_changes_nothing() {
        let session_id = "f_live_lost_twice";
        let capture = ended_by_itself(session_id, &device("live-lost-twice", "virtual")).await;

        let mut seen = Vec::new();
        for _ in apps(session_id) {
            super::super::session_stop_to_capture(session_id.into(), None).await.unwrap();
            seen.push((
                apps_on(session_id),
                get_session_profile_ids(session_id),
                get_session_origin_profile_ids(session_id),
                capture_store::get_session_frame_capture_id(session_id),
                crate::io::get_session_state(session_id).await,
            ));
        }
        crate::io::destroy_session(session_id, false).await.unwrap();

        let origin = vec!["live-lost-twice".to_string()];
        assert_eq!(seen[0], (2, vec![capture.clone()], origin, Some(capture), Some(IOState::Stopped)));
        assert_eq!(seen[1], seen[0]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_import_already_on_its_capture_stays_on_it() {
        let session_id = "f_live_imported";
        let capture = ended_by_itself(session_id, &device("live-imported", "virtual")).await;
        crate::io::switch_to_capture_replay(session_id, 1.0).await.unwrap();

        super::super::session_stop_to_capture(session_id.into(), None).await.unwrap();
        let held = capture_store::get_session_frame_capture_id(session_id);
        let apps = apps_on(session_id);
        crate::io::destroy_session(session_id, false).await.unwrap();

        assert_eq!((held, apps), (Some(capture), 2));
    }
}
