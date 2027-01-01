use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;

use once_cell::sync::Lazy;

use serde::{Deserialize, Serialize};

use crate::io::device_kinds;
use crate::io::{
    attach_app, create_session, current_session_of_app, lock_session, register_subscriber_from, reopen_session,
    session_exists, settle_session, start_session, BackendApiConfig, BackendApiSource, BackendApiSourceOptions, BusMapping,
    CaptureSource, IOBroker, IOSource, IoErrorKind, IoFailure, MqttConfig, MqttSource, RegisterSubscriberResult,
    SerialOverrides,
};
use crate::settings::{self, AppSettings, IOProfile};
use crate::{capture_store, credentials, profile_tracker};

use super::ids::session_for_source;
use super::source_config::{attach_modbus_polls, parse_modbus_polls, reader_source_config, resolve_source_configs, MultiSourceInput};
use super::tracking::{claim_session_profile, register_session_profiles};

/// What `open_session` creates when nothing is under the session id yet.
#[derive(Debug, Default, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(default)]
pub struct OpenSessionOptions {
    /// The saved profile or capture to create the session from when nothing is under its id.
    #[cfg_attr(test, ts(optional))]
    pub source_id: Option<String>,
    /// Devices merged into one session, replacing the source of whatever is under the id.
    #[cfg_attr(test, ts(optional))]
    pub sources: Option<Vec<MultiSourceInput>>,
    #[cfg_attr(test, ts(optional))]
    pub start_time: Option<String>,
    #[cfg_attr(test, ts(optional))]
    pub end_time: Option<String>,
    #[cfg_attr(test, ts(optional))]
    pub speed: Option<f64>,
    #[cfg_attr(test, ts(optional))]
    pub limit: Option<i64>,
    #[cfg_attr(test, ts(optional))]
    pub bus_override: Option<u8>,
    #[cfg_attr(test, ts(optional))]
    pub modbus_polls: Option<String>,
    #[cfg_attr(test, ts(optional))]
    pub serial: Option<SerialOverrides>,
    /// Leave a session this open creates stopped.
    #[cfg_attr(test, ts(optional))]
    pub connect_only: Option<bool>,
}

/// The session an open joined or created, and how the start it made went.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OpenedSession {
    pub session_id: String,
    #[serde(flatten)]
    pub registration: RegisterSubscriberResult,
    pub created: bool,
    /// Why the start this open made failed. The session stays, in its error state.
    pub start_error: Option<String>,
    /// The buses each source was given, when `sources` opened the session.
    pub bus_mappings: Option<HashMap<String, Vec<BusMapping>>>,
}

/// An operation's refusal on `session_id`, as not-found once the session is gone.
pub(super) async fn refused_on<T>(session_id: &str, result: Result<T, String>) -> Result<T, IoFailure> {
    match result {
        Ok(value) => Ok(value),
        Err(message) if session_exists(session_id).await => Err(message.into()),
        Err(message) => Err(not_found(message)),
    }
}

fn not_found(message: impl Into<String>) -> IoFailure {
    IoFailure::new(IoErrorKind::SessionNotFound, message)
}

/// Join the session under `session_id`, or create it from `opts` and start it,
/// then register the subscriber. One call, so nothing can land between the
/// create, the start and the registration. Without a `session_id`, the session
/// is the one open on `opts.source_id`, or on a lone `opts.sources`, alone, else a new one.
#[tauri::command(rename_all = "snake_case")]
pub async fn open_session(
    app: tauri::AppHandle,
    session_id: Option<String>,
    subscriber_id: String,
    app_name: Option<String>,
    opts: OpenSessionOptions,
) -> Result<OpenedSession, IoFailure> {
    open_from(&app, session_id.as_deref(), &subscriber_id, app_name.as_deref(), opts).await
}

/// `open_session` without a webview. A subscriber is on one session at a time, so
/// the one it leaves is torn down if this empties it.
pub async fn open_from(
    source: &dyn settings::SettingsSource,
    session_id: Option<&str>,
    subscriber_id: &str,
    app_name: Option<&str>,
    mut opts: OpenSessionOptions,
) -> Result<OpenedSession, IoFailure> {
    let connect_only = opts.connect_only.unwrap_or(false);
    let replaces = opts.sources.is_some();
    let alone = match (&opts.source_id, opts.sources.as_deref()) {
        (Some(source_id), None) => Some((source_id.clone(), None)),
        (None, Some([only])) => Some((only.profile_id.clone(), only.serial.emit_raw_bytes)),
        _ => None,
    };
    let named = (subscriber_id.to_string(), app_name.map(str::to_string));
    let create = |session_id: String| async move {
        match opts.sources.take() {
            Some(sources) => {
                create_from_sources(source, &session_id, sources, opts.modbus_polls.take(), !connect_only, named).await
            }
            None => {
                let settings = source.load()?;
                match source_of(&settings, &session_id, opts.source_id.take())? {
                    Source::Capture(capture_id) => create_from_capture(&session_id, capture_id, opts.speed, named).await,
                    Source::Profile(profile) => create_from_profile(source, &settings, &session_id, profile, opts, named).await,
                }
            }
        }
    };
    match (session_id, alone) {
        (Some(id), _) => open_or_join(id, subscriber_id, app_name, connect_only, replaces, create(id.to_string())).await,
        (None, Some((source_id, emit_raw_bytes))) => {
            let settings = source.load()?;
            open_source(&source_id, emit_raw_bytes, &settings, subscriber_id, app_name, connect_only, create).await
        }
        (None, None) => Err(not_found("No session id, and no single source to open")),
    }
}

/// Opens of one source queue here, so the second joins the session the first made.
static SOURCE_OPENS: Lazy<std::sync::Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>> = Lazy::new(Default::default);

fn source_open_lock(source_id: &str) -> Arc<tokio::sync::Mutex<()>> {
    SOURCE_OPENS.lock().unwrap_or_else(|e| e.into_inner()).entry(source_id.to_string()).or_default().clone()
}

/// Open `source_id` under the session open on it alone, else under a new one.
async fn open_source<F: Future<Output = Result<Made, IoFailure>>>(
    source_id: &str,
    emit_raw_bytes: Option<bool>,
    settings: &AppSettings,
    subscriber_id: &str,
    app_name: Option<&str>,
    connect_only: bool,
    create: impl FnOnce(String) -> F,
) -> Result<OpenedSession, IoFailure> {
    let lock = source_open_lock(source_id);
    let _opening = lock.lock().await;
    let session_id = session_for_source(source_id, settings, emit_raw_bytes).await;
    open_or_join(&session_id, subscriber_id, app_name, connect_only, false, create(session_id.clone())).await
}

/// What an open that joined nothing made of the session under its id.
pub(super) struct Made {
    how: Making,
    bus_mappings: Option<HashMap<String, Vec<BusMapping>>>,
}

impl Made {
    fn created(starts: bool) -> Self {
        Self { how: Making::Created { starts }, bus_mappings: None }
    }
}

enum Making {
    /// A new session, still to be started when `starts`.
    Created { starts: bool },
    /// The live session, on its new source. The swap started it, so no one could come between.
    Reopened { start_error: Option<String> },
}

pub(super) async fn open_or_join(
    session_id: &str,
    subscriber_id: &str,
    app_name: Option<&str>,
    connect_only: bool,
    replaces: bool,
    create: impl Future<Output = Result<Made, IoFailure>>,
) -> Result<OpenedSession, IoFailure> {
    let leaving = current_session_of_app(subscriber_id);
    settle_session(session_id).await;
    let made = if replaces || !session_exists(session_id).await {
        Some(create.await?)
    } else {
        None
    };
    let (how, bus_mappings) = match made {
        Some(made) => (Some(made.how), made.bus_mappings),
        None => (None, crate::io::get_session_bus_mappings(session_id).await),
    };
    let created = matches!(how, Some(Making::Created { .. }));
    let start_error = match how {
        Some(Making::Created { starts: true }) if !connect_only => start_session(session_id).await.err(),
        Some(Making::Reopened { start_error }) => start_error,
        _ => None,
    };
    let registered = register_subscriber_from(leaving, session_id, subscriber_id, app_name).await;
    let registration = refused_on(session_id, registered).await?;
    Ok(OpenedSession {
        session_id: session_id.to_string(),
        registration,
        created,
        start_error,
        bus_mappings,
    })
}

enum Source {
    Capture(String),
    Profile(IOProfile),
}

fn source_of(settings: &AppSettings, session_id: &str, source_id: Option<String>) -> Result<Source, IoFailure> {
    let Some(source_id) = source_id else {
        return Err(not_found(format!("No session '{session_id}'")));
    };
    if capture_store::is_known_capture(&source_id) {
        return Ok(Source::Capture(source_id));
    }
    match settings.io_profiles.iter().find(|p| p.id == source_id) {
        Some(profile) => Ok(Source::Profile(profile.clone())),
        None => Err(not_found(format!(
            "No session '{session_id}', and no profile or capture '{source_id}' to open it from"
        ))),
    }
}

async fn create_from_capture(
    session_id: &str,
    capture_id: String,
    speed: Option<f64>,
    (subscriber_id, app_name): (String, Option<String>),
) -> Result<Made, IoFailure> {
    claim_session_profile(session_id, &capture_id).await;
    let reader = CaptureSource::new(session_id.to_string(), capture_id, speed.unwrap_or(1.0));
    crate::telemetry::emit_feature_usage("io_source_start", "capture");
    create_session(session_id.to_string(), Box::new(reader), Some(subscriber_id), app_name, None, vec![]).await;
    Ok(Made::created(false))
}

async fn create_from_profile(
    source: &dyn settings::SettingsSource,
    settings: &AppSettings,
    session_id: &str,
    profile: IOProfile,
    opts: OpenSessionOptions,
    (subscriber_id, app_name): (String, Option<String>),
) -> Result<Made, IoFailure> {
    // A same-id open racing this one is about to join, not contend.
    profile_tracker::can_use_profile(&profile.id, &profile.kind, Some(session_id))?;
    profile_tracker::can_use_adapter(&profile.id, &settings.io_profiles, &[], Some(session_id))?;
    crate::telemetry::emit_feature_usage("io_source_start", &profile.kind);

    let reader = profile_reader(source, settings, session_id, &profile, opts)?;
    claim_session_profile(session_id, &profile.id).await;
    let source_configs = reader.broker_configs().unwrap_or_default();
    let result = create_session(session_id.to_string(), reader, Some(subscriber_id), app_name, None, source_configs).await;
    Ok(Made::created(result.is_new))
}

/// A fresh source for `profile_id` under `session_id`, as its saved profile now reads.
pub fn saved_profile_reader(
    source: &dyn settings::SettingsSource,
    session_id: &str,
    profile_id: &str,
) -> Result<Box<dyn IOSource>, String> {
    let settings = source.load()?;
    let profile = settings
        .io_profiles
        .iter()
        .find(|p| p.id == profile_id)
        .ok_or_else(|| format!("Profile '{profile_id}' not found"))?;
    profile_reader(source, &settings, session_id, profile, OpenSessionOptions::default())
}

fn profile_reader(
    source: &dyn settings::SettingsSource,
    settings: &AppSettings,
    session_id: &str,
    profile: &IOProfile,
    opts: OpenSessionOptions,
) -> Result<Box<dyn IOSource>, String> {
    if device_kinds::is_multi_source(&profile.kind) {
        let source_config = reader_source_config(
            profile,
            opts.bus_override,
            opts.serial.unwrap_or_default(),
            opts.modbus_polls.as_deref(),
            settings.modbus_max_register_errors,
        )?;
        return Ok(Box::new(IOBroker::single_source(
            source.saved_profiles(),
            session_id.to_string(),
            source_config,
        )?));
    }
    match profile.kind.as_str() {
        "wiretap" => {
            let config = BackendApiConfig {
                base_url: profile.req_str("url")?.trim_end_matches('/').to_string(),
                api_key: credentials::resolve_secret(profile, "api_key").unwrap_or_default(),
                database: profile.req_str("database")?,
                protocol: crate::apiclient::archive_protocol(&profile.connection)?,
            };
            let options = BackendApiSourceOptions {
                start: opts.start_time.or_else(|| profile.conn_str("start")),
                end: opts.end_time.or_else(|| profile.conn_str("end")),
                limit: opts.limit.or_else(|| profile.conn_i64("limit")),
                speed: opts.speed.or_else(|| profile.conn_f64("speed")).unwrap_or(0.0),
                batch_size: profile.conn_i64("batch_size").unwrap_or(1000) as i32,
            };
            Ok(Box::new(BackendApiSource::new(session_id.to_string(), config, options)))
        }
        "mqtt" => {
            let topic = profile
                .connection
                .get("formats")
                .and_then(|f| f.get("savvycan"))
                .and_then(|s| s.get("topic"))
                .and_then(|v| v.as_str())
                .unwrap_or("wiretap/#")
                .to_string();
            let config = MqttConfig {
                host: profile.req_str("host")?,
                port: profile.req_i64("port")? as u16,
                username: profile.conn_str("username"),
                password: credentials::resolve_secret(profile, "password"),
                topic,
                client_id: None,
            };
            Ok(Box::new(MqttSource::new(session_id.to_string(), config)))
        }
        kind => Err(format!("Unsupported reader type '{kind}'")),
    }
}

/// Merge `sources` into one session under `session_id`, reopening any session
/// already there so the buses are the ones asked for now.
async fn create_from_sources(
    source: &dyn settings::SettingsSource,
    session_id: &str,
    sources: Vec<MultiSourceInput>,
    modbus_polls: Option<String>,
    starts: bool,
    (subscriber_id, app_name): (String, Option<String>),
) -> Result<Made, IoFailure> {
    if sources.is_empty() {
        return Err("At least one source is required".to_string().into());
    }
    let settings = source.load()?;
    let parsed_polls = parse_modbus_polls(modbus_polls.as_deref())?;
    let mut source_configs = resolve_source_configs(sources, &settings, 0)?;
    for config in &mut source_configs {
        attach_modbus_polls(config, &parsed_polls, settings.modbus_max_register_errors);
    }

    for (idx, config) in source_configs.iter().enumerate() {
        if !device_kinds::is_multi_source(&config.profile_kind) {
            return Err(format!(
                "Profile '{}' has unsupported type '{}' for multi-source mode.",
                config.profile_id, config.profile_kind
            )
            .into());
        }
        if !device_kinds::traits(&config.profile_kind).is_some_and(|s| s.available) {
            return Err(format!(
                "Profile '{}' uses {}, which this platform cannot open.",
                config.profile_id, config.profile_kind
            )
            .into());
        }
        profile_tracker::can_use_profile(&config.profile_id, &config.profile_kind, Some(session_id))?;
        let joining: Vec<&str> = source_configs[..idx].iter().map(|c| c.profile_id.as_str()).collect();
        profile_tracker::can_use_adapter(&config.profile_id, &settings.io_profiles, &joining, Some(session_id))?;
    }

    let bus_mappings = Some(source_configs.iter().map(|c| (c.profile_id.clone(), c.bus_mappings.clone())).collect());
    let stored_configs = source_configs.clone();
    let reader = Box::new(IOBroker::new(source.saved_profiles(), session_id.to_string(), source_configs)?);

    let mut seen = std::collections::HashSet::new();
    for config in &stored_configs {
        if seen.insert(config.profile_kind.as_str()) {
            crate::telemetry::emit_feature_usage("io_source_start", &config.profile_kind);
        }
    }

    if let Ok(session) = lock_session(session_id).await {
        // Before the swap, so the others leaving meanwhile do not empty the session.
        attach_app(&subscriber_id, app_name.as_deref().unwrap_or(&subscriber_id), session_id);
        let start_error = reopen_session(session, reader, stored_configs, starts).await;
        return Ok(Made { how: Making::Reopened { start_error }, bus_mappings });
    }

    let profile_ids: Vec<String> = stored_configs.iter().map(|c| c.profile_id.clone()).collect();
    let display_names = stored_configs.iter().map(|c| c.display_name.clone()).collect();
    register_session_profiles(session_id, &profile_ids);
    create_session(session_id.to_string(), reader, Some(subscriber_id), app_name, Some(display_names), stored_configs).await;
    Ok(Made { how: Making::Created { starts: true }, bus_mappings })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::io::test_source::{Gate, TestSource};
    use crate::io::{destroy_session, IOState, SessionMode, SessionSourceKind, SourceConfig};
    use std::time::Duration;

    fn create_test_source(session_id: &str) -> impl Future<Output = Result<Made, IoFailure>> + '_ {
        async move {
            let result =
                create_session(session_id.into(), Box::new(TestSource::new(session_id)), None, None, None, vec![]).await;
            Ok(Made::created(result.is_new))
        }
    }

    async fn not_created() -> Result<Made, IoFailure> {
        panic!("a join created a session")
    }

    async fn open(session_id: &str, subscriber: &str) -> Result<OpenedSession, IoFailure> {
        open_or_join(session_id, subscriber, None, false, false, create_test_source(session_id)).await
    }

    #[tokio::test]
    async fn an_open_creates_starts_and_registers_in_one_call() {
        let id = "f_open_creates";
        let opened = open(id, "open-creates-app").await.unwrap();
        assert!(opened.created);
        assert_eq!(opened.start_error, None);
        assert_eq!(opened.registration.state, IOState::Running);
        assert_eq!(opened.registration.subscriber_count, 1);
        assert_eq!(opened.registration.source_kind, SessionSourceKind::Device);
        assert_eq!(opened.registration.mode, SessionMode::Live);
        destroy_session(id, false).await.unwrap();
    }

    #[tokio::test]
    async fn concurrent_opens_of_one_source_end_in_one_session() {
        let source = "p-open-concurrent";
        let settings = AppSettings::default();
        let create = |id: String| async move {
            tokio::task::yield_now().await;
            super::super::register_session_profile(&id, source);
            create_test_source(&id).await
        };
        let opened = futures::future::join_all(
            ["concurrent-a", "concurrent-b", "concurrent-c"]
                .map(|subscriber| open_source(source, None, &settings, subscriber, None, false, create)),
        )
        .await;

        let ids: std::collections::BTreeSet<String> = opened.into_iter().map(|o| o.unwrap().session_id).collect();
        let subscribers: Vec<usize> = ids.iter().map(|id| crate::io::subscriber_count_for_session(id)).collect();
        for id in &ids {
            destroy_session(id, false).await.unwrap();
        }
        assert_eq!(subscribers, [3], "{ids:?}");
    }

    #[tokio::test]
    async fn a_capture_session_reports_the_capture_it_replays() {
        crate::capture_db::use_in_memory_database();
        let capture = capture_store::create_standalone_capture(capture_store::CaptureKind::Frames, "replayed".into());
        let id = "c_open_capture";
        let create = create_from_capture(id, capture.clone(), None, ("open-capture-app".into(), None));
        let opened = open_or_join(id, "open-capture-app", None, false, false, create).await.unwrap();
        assert_eq!(opened.registration.capture_id.as_deref(), Some(capture.as_str()));
        assert_eq!(opened.registration.mode, SessionMode::Capture);
        destroy_session(id, false).await.unwrap();
    }

    #[tokio::test]
    async fn an_open_of_a_live_session_joins_it() {
        let id = "f_open_joins";
        open(id, "open-joins-first").await.unwrap();
        let joined = open_or_join(id, "open-joins-second", None, false, false, not_created()).await.unwrap();
        assert!(!joined.created);
        assert_eq!(joined.registration.subscriber_count, 2);
        destroy_session(id, false).await.unwrap();
    }

    #[tokio::test]
    async fn a_join_reports_the_buses_of_the_session_it_joins() {
        crate::capture_db::use_in_memory_database();
        let id = "f_open_join_buses";
        let profile = slcan_at(500_000);
        let mappings = super::super::profile_bus_mappings(&profile);
        create_session(id.into(), Box::new(slcan_broker(id, &profile).unwrap()), None, None, None, vec![]).await;

        let joined = open_or_join(id, "join-buses-app", None, false, false, not_created()).await;
        destroy_session(id, false).await.unwrap();

        let joined = joined.unwrap();
        assert!(!joined.created);
        assert_eq!(
            serde_json::to_value(joined.bus_mappings).unwrap(),
            serde_json::json!({ (profile.id): mappings }),
        );
    }

    struct DefaultSettings;

    impl settings::SettingsSource for DefaultSettings {
        fn load(&self) -> Result<AppSettings, String> {
            Ok(AppSettings::default())
        }

        fn saved_profiles(&self) -> crate::io::ProfileLoader {
            Arc::new(|| Ok(Vec::new()))
        }
    }

    #[tokio::test]
    async fn one_device_opened_as_sources_joins_the_session_open_on_it_alone() {
        let (id, profile) = ("f_open_one_device", "p-open-one-device");
        open(id, "one-device-first").await.unwrap();
        super::super::register_session_profile(id, profile);
        let opts = OpenSessionOptions {
            sources: Some(vec![serde_json::from_value(serde_json::json!({ "profile_id": profile })).unwrap()]),
            ..Default::default()
        };

        let joined = open_from(&DefaultSettings, None, "one-device-second", None, opts).await;
        destroy_session(id, false).await.unwrap();

        let joined = joined.unwrap();
        assert_eq!((joined.session_id.as_str(), joined.created), (id, false));
        assert_eq!(joined.registration.subscriber_count, 2);
    }

    #[tokio::test]
    async fn a_subscriber_that_opens_another_session_leaves_no_session_unwatched() {
        let (first, second) = ("f_open_moves_a", "f_open_moves_b");
        open(first, "open-moves-app").await.unwrap();
        open(second, "open-moves-app").await.unwrap();
        assert!(!session_exists(first).await, "the session it left still streams with no subscriber");
        destroy_session(second, false).await.unwrap();
    }

    #[tokio::test]
    async fn the_mcp_keeps_every_session_it_opens() {
        let sessions = ["f_open_mcp_a", "f_open_mcp_b"];
        for id in sessions {
            open(id, &crate::mcp::session::subscriber_for(id)).await.unwrap();
        }
        for id in sessions {
            assert_eq!(crate::io::subscriber_count_for_session(id), 1, "{id}");
            destroy_session(id, false).await.unwrap();
        }
    }

    #[tokio::test]
    async fn a_connect_only_open_leaves_the_session_stopped() {
        let id = "f_open_connect_only";
        let opened = open_or_join(id, "connect-only-app", None, true, false, create_test_source(id)).await.unwrap();
        assert_eq!(opened.registration.state, IOState::Stopped);
        destroy_session(id, false).await.unwrap();
    }

    fn slcan_at(bitrate: u32) -> IOProfile {
        IOProfile {
            id: "p-open-slcan".into(),
            name: "Bench SLCAN".into(),
            kind: "slcan".into(),
            connection: serde_json::from_value(serde_json::json!({ "port": "/dev/wiretap-no-such-port", "bitrate": bitrate }))
                .unwrap(),
            preferred_catalog: None,
            ephemeral: true,
        }
    }

    struct Saved(IOProfile);

    impl settings::SettingsSource for Saved {
        fn load(&self) -> Result<AppSettings, String> {
            Ok(AppSettings { io_profiles: vec![self.0.clone()], ..Default::default() })
        }

        fn saved_profiles(&self) -> crate::io::ProfileLoader {
            let saved = vec![self.0.clone()];
            Arc::new(move || Ok(saved.clone()))
        }
    }

    #[tokio::test]
    async fn a_reconfigured_source_is_built_from_its_profile_as_saved() {
        let saved = Saved(slcan_at(250_000));
        let reader = saved_profile_reader(&saved, "f_saved_reader", "p-open-slcan").unwrap();
        let sources: Vec<String> = reader.broker_configs().unwrap().into_iter().map(|c| c.profile_id).collect();
        assert_eq!(sources, ["p-open-slcan"]);
        let missing = saved_profile_reader(&saved, "f_saved_reader", "p-gone").err();
        assert_eq!(missing.as_deref(), Some("Profile 'p-gone' not found"));
    }

    fn slcan_broker(id: &str, profile: &IOProfile) -> Result<IOBroker, String> {
        let config = SourceConfig {
            profile_id: profile.id.clone(),
            profile_kind: profile.kind.clone(),
            display_name: profile.name.clone(),
            bus_mappings: super::super::profile_bus_mappings(profile),
            ..Default::default()
        };
        let saved = vec![profile.clone()];
        IOBroker::new(Arc::new(move || Ok(saved.clone())), id.into(), vec![config])
    }

    #[tokio::test]
    async fn a_refused_start_comes_back_from_the_open_and_the_session_stays() {
        crate::capture_db::use_in_memory_database();
        let id = "f_open_refused";
        let profile = slcan_at(33_333);
        let create = async {
            create_session(id.into(), Box::new(slcan_broker(id, &profile)?), None, None, None, vec![]).await;
            Ok(Made::created(true))
        };
        let opened = open_or_join(id, "open-refused-app", None, false, false, create).await.unwrap();

        let error = opened.start_error.expect("an SLCAN rate the protocol cannot name refuses the start");
        assert!(error.contains("33333") && error.contains("10000"), "{error}");
        assert!(matches!(opened.registration.state, IOState::Error(_)));
        assert!(session_exists(id).await);
        destroy_session(id, false).await.unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_modbus_open_is_refused_while_a_sweep_holds_the_endpoint() {
        use crate::io::modbus_tcp::scan_source::{register_scan, unregister_scan};
        crate::capture_db::use_in_memory_database();
        let device = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = device.local_addr().unwrap();
        let saved = Saved(IOProfile {
            id: "p-open-swept".into(),
            name: "Meter".into(),
            kind: "modbus_tcp".into(),
            connection: serde_json::from_value(serde_json::json!({ "host": "127.0.0.1", "port": endpoint.port() })).unwrap(),
            ..Default::default()
        });
        let polls = serde_json::json!([
            { "register_type": "holding", "start_register": 0, "count": 1, "interval_ms": 1000, "frame_id": 1 }
        ])
        .to_string();
        let alone = OpenSessionOptions { source_id: Some(saved.0.id.clone()), modbus_polls: Some(polls.clone()), ..Default::default() };
        let merged = OpenSessionOptions {
            sources: Some(vec![serde_json::from_value(serde_json::json!({ "profile_id": saved.0.id })).unwrap()]),
            modbus_polls: Some(polls),
            ..Default::default()
        };

        register_scan("m_open_sweep", &endpoint.to_string());
        let mut refusals = Vec::new();
        for (id, opts) in [("m_open_swept_alone", alone), ("m_open_swept_merged", merged)] {
            let opened = open_from(&saved, Some(id), "open-swept-app", None, opts).await;
            destroy_session(id, false).await.unwrap();
            refusals.push(opened.unwrap().start_error.unwrap_or_default());
        }
        unregister_scan("m_open_sweep");

        for refusal in refusals {
            assert!(refusal.contains("running as session 'm_open_sweep'"), "{refusal:?}");
        }
    }

    #[tokio::test]
    async fn an_open_on_a_retiring_session_waits_and_creates_afresh() {
        let id = "f_open_retiring";
        let gate = Arc::new(Gate::default());
        create_session(id.into(), Box::new(TestSource::new(id).slow_stop(&gate)), None, None, None, vec![]).await;
        let teardown = tokio::spawn(destroy_session(id, false));
        gate.entered().await;

        let mut reopen = tokio::spawn(async move { open(id, "open-retiring-app").await });
        assert!(tokio::time::timeout(Duration::from_millis(100), &mut reopen).await.is_err());

        gate.release();
        teardown.await.unwrap().unwrap();
        let opened = reopen.await.unwrap().unwrap();
        assert!(opened.created);
        assert_eq!(opened.registration.state, IOState::Running);
        destroy_session(id, false).await.unwrap();
    }

    fn virtual_device(id: &str) -> Saved {
        Saved(IOProfile {
            id: id.into(),
            name: id.into(),
            kind: "virtual".into(),
            connection: serde_json::from_value(serde_json::json!({ "traffic_type": "can", "signal_generator": false })).unwrap(),
            ..Default::default()
        })
    }

    async fn reopen(saved: &Saved, session_id: &str, subscriber: &str, profiles: &[&str]) -> Result<OpenedSession, IoFailure> {
        let source = |id: &&str| serde_json::from_value(serde_json::json!({ "profile_id": id })).unwrap();
        let opts = OpenSessionOptions { sources: Some(profiles.iter().map(source).collect()), ..Default::default() };
        open_from(saved, Some(session_id), subscriber, None, opts).await
    }

    fn destroys_emitted(session_id: &str) -> usize {
        let emitted = crate::io::EMITTED_LIFECYCLE.lock().unwrap();
        emitted.iter().filter(|e| e.session_id == session_id && e.event_type == crate::io::LifecycleEvent::Destroyed).count()
    }

    #[tokio::test]
    async fn a_reopen_keeps_every_subscriber_on_the_session() {
        use crate::ws::{protocol::MsgType, server::outbox};
        const CHANNEL: u8 = 224;
        crate::capture_db::use_in_memory_database();
        let id = "f_reopen_shared";
        outbox::subscribe(id, CHANNEL);
        let agent = crate::mcp::session::subscriber_for(id);
        for subscriber in ["reopen-decoder", "reopen-dashboard", &agent] {
            open(id, subscriber).await.unwrap();
        }

        let reopened = reopen(&virtual_device("p-reopen-shared"), id, "reopen-decoder", &["p-reopen-shared"]).await.unwrap();
        let attached = ["reopen-decoder", "reopen-dashboard", &agent].map(current_session_of_app);
        let destroys = destroys_emitted(id);
        let transitions: Vec<u8> = outbox::sent(CHANNEL, MsgType::SessionLifecycle).iter().map(|(_, m)| m[1]).collect();
        let capture = capture_store::get_session_frame_capture_id(id);
        destroy_session(id, false).await.unwrap();

        assert_eq!(attached, [Some(id.to_string()), Some(id.to_string()), Some(id.to_string())]);
        assert_eq!(destroys, 0, "a reopened session was announced as destroyed");
        assert_eq!(transitions, [crate::io::SessionTransition::ReturnedToLive.code()]);
        assert_eq!(reopened.registration.state, IOState::Running);
        assert_eq!(reopened.registration.subscriber_count, 3);
        assert!(!reopened.created);
        assert_eq!(reopened.bus_mappings.unwrap().into_keys().collect::<Vec<_>>(), ["p-reopen-shared"]);
        assert!(capture.is_some() && reopened.registration.capture_id == capture);
    }

    #[tokio::test]
    async fn a_reopen_leaves_nothing_of_the_old_run_but_its_catalogue() {
        crate::capture_db::use_in_memory_database();
        let id = "f_reopen_clean";
        open(id, "reopen-clean-app").await.unwrap();
        super::super::register_session_profile(id, "p-reopen-old");
        super::super::swap_session_profiles_for_capture(id, "cap-reopen-old");
        let old = capture_store::create_session_capture(id, capture_store::CaptureKind::Frames, id.into());
        crate::io::store_startup_error(id, "the old run's".into());
        crate::io::store_playback_position(id, crate::io::PlaybackPosition { timestamp_us: 1, frame_index: 1, frame_count: None });
        let catalogue = wslib_wiretap_catalogue::Catalogue::parse("[meta]\nname = \"kept\"\n").unwrap();
        crate::ws::dispatch::attach_catalog(id, Some("kept.toml".into()), catalogue);

        let reopened = reopen(&virtual_device("p-reopen-new"), id, "reopen-clean-app", &["p-reopen-new"]).await.unwrap();
        let held = super::super::get_session_profile_ids(id);
        let configs: Vec<String> = crate::io::get_session_source_configs(id).await.into_iter().map(|c| c.profile_id).collect();
        let position = crate::io::get_playback_position(id).map(|p| p.frame_index);
        let catalogue = crate::ws::dispatch::attached_catalog_path(id);
        let owner = capture_store::get_capture_metadata(&old).unwrap().owning_session_id;
        destroy_session(id, false).await.unwrap();

        assert_eq!(held, ["p-reopen-new"]);
        assert_eq!(reopened.registration.origin_profile_ids, ["p-reopen-new"]);
        assert_eq!(configs, ["p-reopen-new"]);
        assert_eq!(reopened.registration.startup_error, None);
        assert_eq!(position, None);
        assert_eq!(owner, None);
        assert_eq!(catalogue.as_deref(), Some("kept.toml"));
    }

    #[tokio::test]
    async fn a_reopen_starts_its_source_only_once_the_old_one_has_stopped() {
        crate::capture_db::use_in_memory_database();
        let id = "f_reopen_order";
        let gate = Arc::new(Gate::default());
        create_session(id.into(), Box::new(TestSource::new(id).slow_stop(&gate)), Some("reopen-order-app".into()), None, None, vec![]).await;
        start_session(id).await.unwrap();

        let saved = virtual_device("p-reopen-order");
        let reopening = tokio::spawn(async move { reopen(&saved, id, "reopen-order-app", &["p-reopen-order"]).await });
        gate.entered().await;
        assert_eq!(capture_store::get_session_frame_capture_id(id), None, "the new source started over the old one");

        gate.release();
        assert_eq!(reopening.await.unwrap().unwrap().registration.state, IOState::Running);
        destroy_session(id, false).await.unwrap();
    }

    #[tokio::test]
    async fn a_reopen_refused_before_the_swap_leaves_the_session_running() {
        let id = "f_reopen_refused";
        open(id, "reopen-refused-app").await.unwrap();
        open(id, "reopen-refused-other").await.unwrap();
        super::super::register_session_profile(id, "p-reopen-held");
        let no_bus = serde_json::json!([{ "device_bus": 0, "output_bus": 0, "enabled": false }]);
        let no_bus = serde_json::from_value(serde_json::json!({ "profile_id": "p-reopen-busless", "overrides": no_bus })).unwrap();
        let busless = OpenSessionOptions { sources: Some(vec![no_bus]), ..Default::default() };

        let missing = reopen(&virtual_device("p-reopen-here"), id, "reopen-refused-app", &["p-reopen-gone"]).await;
        let busless = open_from(&virtual_device("p-reopen-busless"), Some(id), "reopen-refused-app", None, busless).await;
        let state = crate::io::get_session_state(id).await;
        let subscribers = crate::io::subscriber_count_for_session(id);
        let held = super::super::get_session_profile_ids(id);
        destroy_session(id, false).await.unwrap();

        assert!(missing.is_err() && busless.is_err(), "{missing:?} {busless:?}");
        assert_eq!(state, Some(IOState::Running));
        assert_eq!(subscribers, 2);
        assert_eq!(held, ["p-reopen-held"]);
    }

    #[tokio::test]
    async fn a_reopen_that_cannot_start_tells_every_subscriber() {
        use crate::ws::{protocol::MsgType, server::outbox};
        const CHANNEL: u8 = 225;
        crate::capture_db::use_in_memory_database();
        let id = "f_reopen_unstarted";
        outbox::subscribe(id, CHANNEL);
        open(id, "reopen-unstarted-app").await.unwrap();
        open(id, "reopen-unstarted-other").await.unwrap();
        outbox::sent(CHANNEL, MsgType::SessionState);

        let reopened = reopen(&Saved(slcan_at(500_000)), id, "reopen-unstarted-app", &["p-open-slcan"]).await.unwrap();
        let states = outbox::sent(CHANNEL, MsgType::SessionState);
        let other = current_session_of_app("reopen-unstarted-other");
        destroy_session(id, false).await.unwrap();

        let error = reopened.start_error.expect("the caller hears why");
        assert_eq!(other.as_deref(), Some(id));
        assert_eq!(reopened.registration.state, IOState::Error(error.clone()));
        let (_, last) = states.last().expect("a state push");
        assert!(String::from_utf8_lossy(last).contains(&error), "{last:?}");
    }

    #[test]
    fn an_id_that_names_neither_a_profile_nor_a_capture_is_not_found() {
        let refused = source_of(&AppSettings::default(), "f_nothing", Some("p-nothing".into())).err();
        assert_eq!(refused.map(|r| r.kind), Some(IoErrorKind::SessionNotFound));
    }

    #[test]
    fn a_session_id_is_never_read_as_the_profile_to_open() {
        let settings = AppSettings { io_profiles: vec![slcan_at(500_000)], ..AppSettings::default() };
        let refused = source_of(&settings, "p-open-slcan", None).err();
        assert_eq!(refused.map(|r| r.kind), Some(IoErrorKind::SessionNotFound));
    }

    #[test]
    fn a_refusal_reaches_typescript_tagged_by_kind() {
        let refused = serde_json::to_value(not_found("gone")).unwrap();
        assert_eq!(refused, serde_json::json!({ "kind": "sessionNotFound", "message": "gone" }));
    }
}
