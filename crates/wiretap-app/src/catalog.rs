use serde::{Deserialize, Serialize};
use wslib_wiretap_catalogue::{text, DocumentError, ValidationError};

/// Open and parse a catalog TOML file using the Python CLI
#[tauri::command]
pub async fn open_catalog(path: String) -> Result<String, String> {
    // Read the file directly - we'll parse it in the frontend
    std::fs::read_to_string(&path)
        .map_err(|e| format!("Failed to read catalog file: {}", e))
}

/// Save catalog to TOML file
#[tauri::command]
pub async fn save_catalog(app: AppHandle, path: String, content: String) -> Result<(), String> {
    write_file_atomically(Path::new(&path), content.as_bytes())?;
    crate::blocking::in_place(|| crate::catalog_follow::saved(Path::new(&path)));
    refresh_catalog_cache(&app);
    Ok(())
}

/// Write raw bytes to a file path (used for PNG image export)
#[tauri::command]
pub async fn save_binary_file(path: String, data: Vec<u8>) -> Result<(), String> {
    std::fs::write(&path, data)
        .map_err(|e| format!("Failed to write file: {}", e))
}

/// Dispatch a `catalog.*` WS command to `wslib-wiretap-catalogue`.
/// This is the request/response half of the canonical-catalogue work: the
/// editor and tooling parse/validate/convert over the binary WebSocket instead
/// of duplicating the logic in TypeScript. (Live decode is a separate push
/// stream — see `ws::dispatch`.)
pub async fn dispatch_catalog_command(
    op_name: &str,
    params: serde_json::Value,
    conn_id: usize,
) -> Result<serde_json::Value, String> {
    let req = |key: &str| -> Result<String, String> {
        params
            .get(key)
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .ok_or_else(|| format!("missing '{key}' param"))
    };
    let content = || req("content");

    match op_name {
        // TOML → resolved Catalog model (CAN/Serial/Modbus; shorthands +
        // mirror/copy resolved).
        "catalog.parse" => {
            let cat = wslib_wiretap_catalogue::Catalogue::parse(&content()?).map_err(|e| Chain::new(&e).to_string())?;
            serde_json::to_value(cat).map_err(|e| Chain::new(&e).to_string())
        }
        // Params: { content, protocol, key, path }; null when there is no such frame or item.
        "catalog.frameLayout" => {
            let cat = wslib_wiretap_catalogue::Catalogue::parse(&content()?).map_err(|e| Chain::new(&e).to_string())?;
            let protocol = serde_json::from_value(params.get("protocol").cloned().unwrap_or_default())
                .map_err(|e| format!("invalid protocol: {e}"))?;
            let path: Vec<String> = serde_json::from_value(params.get("path").cloned().unwrap_or_default())
                .map_err(|e| format!("invalid path: {e}"))?;
            let layout = crate::bit_layout::bit_layout(&cat, protocol, &req("key")?, &path);
            serde_json::to_value(layout).map_err(|e| Chain::new(&e).to_string())
        }
        // The cells a field being edited is read from. Params: { reading, startBit, bitLength }.
        "catalog.fieldCells" => {
            let cells = field_reading(&params)?.cells(u32_param(&params, "startBit")?, u32_param(&params, "bitLength")?);
            Ok(serde_json::json!(cells))
        }
        // The field a drag between two cells makes. Params: { reading, from, to }.
        "catalog.fieldFromDrag" => {
            let field = field_reading(&params)?.from_drag(u32_param(&params, "from")?, u32_param(&params, "to")?);
            serde_json::to_value(field).map_err(|e| Chain::new(&e).to_string())
        }
        // A frame key → its numeric id, null for a name.
        "catalog.parseId" => Ok(serde_json::json!(wslib_wiretap_catalogue::parse::parse_id(&req("id")?))),
        // Whether the catalogue file at `path` loads, and is of a format this version knows.
        "catalog.fileState" => Ok(serde_json::json!(crate::catalog_follow::file_state(Path::new(&req("path")?)))),
        "catalog.validate" => Ok(serde_json::json!(CatalogFindings::of(&content()?))),
        // Granular, save-time form validation (single source of truth in the
        // crate). Each deserialises `params` into the matching input struct.
        "catalog.validateMeta" => {
            let input = serde_json::from_value(params).map_err(|e| Chain::new(&e).to_string())?;
            let errors = wslib_wiretap_catalogue::validate::validate_meta_fields(&input);
            Ok(serde_json::json!({ "valid": errors.is_empty(), "errors": errors }))
        }
        "catalog.validateFrame" => {
            let input = serde_json::from_value(params).map_err(|e| Chain::new(&e).to_string())?;
            let errors = wslib_wiretap_catalogue::validate::validate_frame_fields(&input);
            Ok(serde_json::json!({ "valid": errors.is_empty(), "errors": errors }))
        }
        "catalog.validateSignal" => {
            let input = serde_json::from_value(params).map_err(|e| Chain::new(&e).to_string())?;
            let errors = wslib_wiretap_catalogue::validate::validate_signal_fields(&input);
            Ok(serde_json::json!({ "valid": errors.is_empty(), "errors": errors }))
        }
        "catalog.validateChecksum" => {
            let input = serde_json::from_value(params).map_err(|e| Chain::new(&e).to_string())?;
            let errors = wslib_wiretap_catalogue::validate::validate_checksum_fields(&input);
            Ok(serde_json::json!({ "valid": errors.is_empty(), "errors": errors }))
        }
        // The catalogue report. Params: { content, format, locale? }.
        "catalog.report" => {
            let format = serde_json::from_value(params.get("format").cloned().unwrap_or_default())
                .map_err(|e| format!("invalid report format: {e}"))?;
            let locale: Option<crate::report::ReportLocale> =
                serde_json::from_value(params.get("locale").cloned().unwrap_or_default())
                    .map_err(|e| format!("invalid report locale: {e}"))?;
            let report = crate::report::catalog::render(&content()?, format, &locale.unwrap_or_default())?;
            Ok(serde_json::Value::String(report))
        }
        // DBC text → catalogue TOML.
        "catalog.import_dbc" => {
            let toml = wslib_wiretap_catalogue::dbc::convert_dbc_to_toml(&content()?).map_err(|e| Chain::new(&e).to_string())?;
            Ok(serde_json::Value::String(toml))
        }
        // Attach a catalogue to a session so its frames are decoded in Rust and
        // streamed as DecodedSignals. Params: { session_id, content, path?, subscriber? }.
        // The optional `path` is recorded as the session's authoritative decoder path and
        // surfaced back to the frontend via `ActiveSessionInfo.catalog_path`.
        "catalog.attach" => {
            let session_id = req("session_id")?;
            let path = params.get("path").and_then(|v| v.as_str()).map(str::to_string);
            let cat = wslib_wiretap_catalogue::Catalogue::parse(&content()?).map_err(|e| Chain::new(&e).to_string())?;
            let frame_count = cat.frames.len();
            // Return the resolved Catalog so the caller can feed its UI model from
            // this one parse instead of a separate catalog.parse round-trip.
            let catalog = serde_json::to_value(&cat).map_err(|e| Chain::new(&e).to_string())?;
            crate::ws::dispatch::attach_catalog(&session_id, path, cat);
            // Decode frames already delivered before this attach (e.g. a capture replay
            // that started before the catalogue bound) so they don't show "No signals".
            if let Some(subscriber) = params.get("subscriber").and_then(|v| v.as_str()).map(str::to_string) {
                crate::blocking::off_runtime(move || {
                    crate::ws::dispatch::redecode_delivered(&session_id, conn_id, &subscriber)
                })
                .await;
            }
            Ok(serde_json::json!({ "attached": true, "frames": frame_count, "catalog": catalog }))
        }
        // Detach a session's catalogue (decoded stream stops). Params: { session_id }.
        "catalog.detach" => {
            crate::ws::dispatch::detach_catalog(&req("session_id")?);
            Ok(serde_json::json!({ "attached": false }))
        }
        // Catalogue TOML → DBC text (extended | flattened mux).
        "catalog.export_dbc" => {
            let receiver = params
                .get("receiver")
                .and_then(|v| v.as_str())
                .unwrap_or("WireTAP");
            let mode = match params.get("muxMode").and_then(|v| v.as_str()) {
                Some("flattened") => wslib_wiretap_catalogue::dbc::MuxExportMode::Flattened,
                _ => wslib_wiretap_catalogue::dbc::MuxExportMode::Extended,
            };
            let dbc =
                wslib_wiretap_catalogue::dbc::render_catalogue_as_dbc_with_mode(&content()?, receiver, mode)
                    .map_err(|e| Chain::new(&e).to_string())?;
            Ok(serde_json::Value::String(dbc))
        }
        // Comment-/formatting-preserving in-place edit. Params: { content, op, ...opArgs }.
        // `op` + args deserialise into wslib_wiretap_catalogue::edit::EditOp (the stray
        // `content` key is ignored); returns the new TOML text.
        "catalog.edit" => {
            let text = content()?;
            let op: wslib_wiretap_catalogue::edit::EditOp = serde_json::from_value(params.clone())
                .map_err(|e| format!("invalid edit op: {e}"))?;
            let next = wslib_wiretap_catalogue::edit::apply_edit(&text, op).map_err(|e| Chain::new(&e).to_string())?;
            Ok(serde_json::Value::String(next))
        }
        // Params: { content, ops }. All or nothing; returns the new TOML text.
        "catalog.edits" => {
            let next = wslib_wiretap_catalogue::edit::apply_edits(&content()?, &edit_ops(&params)?)
                .map_err(|e| Chain::new(&e).to_string())?;
            Ok(serde_json::Value::String(next))
        }
        // A new catalogue from `ops` alone, refused with its findings unless it validates.
        // Params: { ops }.
        "catalog.build" => {
            let text = wslib_wiretap_catalogue::edit::apply_edits("", &edit_ops(&params)?)
                .map_err(|e| Chain::new(&e).to_string())?;
            refuse_unless_valid(&text)?;
            Ok(serde_json::Value::String(text))
        }
        // Upgrade a catalogue's text to the current schema (comment-preserving).
        // Returns { changed, toml, summary, unsupportedFormat? }. The editor loads the result as the
        // working buffer while keeping the on-disk text as the diff baseline, so a
        // silent in-memory migration surfaces as a real, saveable diff. A file of a
        // format this version doesn't know is answered as it is. Params: { content }.
        "catalog.migrate" => {
            let text = content()?;
            match wslib_wiretap_catalogue::migrate::migrate(&text) {
                Ok(m) => Ok(serde_json::json!({ "changed": m.changed, "toml": m.toml, "summary": m.summary })),
                Err(DocumentError::UnsupportedFormat(unsupported)) => Ok(serde_json::json!({
                    "changed": false,
                    "toml": text,
                    "summary": [],
                    "unsupportedFormat": unsupported,
                })),
                Err(e) => Err(Chain::new(&e).to_string()),
            }
        }
        // Catalogue TOML → Modbus poll groups (the single source of truth for the
        // catalogue → polls mapping, shared with the MCP/headless open flow). The
        // editor passes these to the Modbus reader as `modbus_polls`. Empty for a
        // non-Modbus catalogue. Params: { content }.
        "catalog.polls" => {
            let polls = crate::io::build_polls_from_catalog(&content()?)?;
            serde_json::to_value(polls).map_err(|e| Chain::new(&e).to_string())
        }
        // Line diff of the working buffer against the last-saved baseline. Drives
        // both the unsaved-changes indicator and the Text-mode diff view from one
        // Rust-computed source. Params: { current, baseline }.
        "catalog.diff" => {
            let current = req("current")?;
            let baseline = req("baseline")?;
            Ok(diff_lines_json(&baseline, &current))
        }
        _ => Err(format!("Unknown catalog op: {op_name}")),
    }
}

fn field_reading(params: &serde_json::Value) -> Result<crate::bit_layout::FieldReading, String> {
    serde_json::from_value(params.get("reading").cloned().unwrap_or_default()).map_err(|e| format!("invalid reading: {e}"))
}

fn u32_param(params: &serde_json::Value, key: &str) -> Result<u32, String> {
    let value = params.get(key).and_then(serde_json::Value::as_u64).and_then(|v| u32::try_from(v).ok());
    value.ok_or_else(|| format!("missing or invalid '{key}' param"))
}

fn edit_ops(params: &serde_json::Value) -> Result<Vec<wslib_wiretap_catalogue::edit::EditOp>, String> {
    let ops = params.get("ops").cloned().ok_or("missing 'ops' param")?;
    serde_json::from_value(ops).map_err(|e| format!("invalid edit op: {e}"))
}

/// What is wrong with a catalogue, and what is no fault but may be unfinished or unintended.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct CatalogFindings {
    pub valid: bool,
    pub errors: Vec<ValidationError>,
    pub notes: Vec<ValidationError>,
}

impl CatalogFindings {
    pub fn of(content: &str) -> Self {
        let errors = wslib_wiretap_catalogue::validate::validate(content);
        let notes = wslib_wiretap_catalogue::device::notes(content);
        Self { valid: errors.is_empty(), errors, notes }
    }
}

pub(crate) fn refuse_unless_valid(text: &str) -> Result<(), String> {
    let findings = wslib_wiretap_catalogue::validate::validate(text);
    if findings.is_empty() {
        return Ok(());
    }
    let lines: Vec<String> = findings
        .iter()
        .map(|f| format!("{}: {}", f.field, f.message))
        .collect();
    Err(format!(
        "The catalogue did not validate, so it was not saved:\n{}",
        lines.join("\n")
    ))
}

/// [`text::diff_lines`] plus a `dirty` flag, as JSON for the editor.
fn diff_lines_json(baseline: &str, current: &str) -> serde_json::Value {
    serde_json::json!({
        "dirty": baseline != current,
        "lines": text::diff_lines(baseline, current),
    })
}

use tauri::{AppHandle, Manager};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use wslib_error::Chain;
use crate::catalog_share::registry::{CatalogSourceRegistry, SyncIndex, SyncStatus};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogFile {
    pub name: String,
    pub filename: String,
    pub path: String,
    /// How this catalogue stands across **every** repository tracking it, folded by
    /// `registry::aggregate_status`.
    ///
    /// Resolved here rather than joined in the frontend: the picker is mounted by
    /// five panels that otherwise never touch the sharing store, and making each of
    /// them import it to answer one question would put the whole share subtree in
    /// their bundles. The scan already reads every file, so this is a hash over bytes
    /// already in hand.
    pub sync_status: SyncStatus,
    /// How many repositories track this file — `0` exactly when `sync_status` is
    /// `LocalOnly`.
    ///
    /// The count and not the list: the per-repository rows already have a home on
    /// `TrackedCatalog`, and reproducing them here would make the directory scan
    /// resolve repository *labels*, coupling it to a table it deliberately does not
    /// know about. A summary glyph with no hint that it summarises more than one
    /// answer is the dishonest part, and a `Vec::len()` already in hand fixes that.
    pub tracked_repo_count: usize,
}

/// Backend-owned, always-warm cache of the decoder-directory catalogue list.
///
/// The list used to be re-scanned from disk on every `list_catalogs()` call,
/// and ~8 frontend consumers each fetched on their own mount across two
/// windows — so the picker showed an empty list until each async fetch
/// resolved, and the directory was re-walked (and the duplicate-name warning
/// re-logged) once per consumer. The cache is built once at startup, served
/// from memory, and kept fresh by mutation commands + a filesystem watcher.
#[derive(Default)]
pub struct CatalogCache {
    state: Mutex<CatalogCacheState>,
    /// Holds the live filesystem watcher; dropping it stops watching. Desktop
    /// only — iOS has no decoder directory to watch. Write-only (a keep-alive
    /// guard, never read back), hence the allow.
    #[cfg(not(target_os = "ios"))]
    #[allow(dead_code)]
    watcher: Mutex<Option<notify::RecommendedWatcher>>,
}

#[derive(Default)]
struct CatalogCacheState {
    /// Directory the cache was last built from. `None` until first warm; used
    /// to detect a decoder-dir change and to serve without re-resolving settings.
    dir: Option<PathBuf>,
    catalogs: Vec<CatalogFile>,
}

/// Walk the decoder directory and build the catalogue list. Pure (no shared
/// state); the duplicate-name warning is logged here so it fires once per
/// rebuild rather than once per consumer fetch.
///
/// `index` supplies the git provenance, snapshotted by the caller so the registry
/// lock is not held across a directory walk and N file reads.
fn scan_catalogs(decoder_dir: &Path, index: &SyncIndex) -> Vec<CatalogFile> {
    let mut catalogs = Vec::new();

    let entries = match std::fs::read_dir(decoder_dir) {
        Ok(e) => e,
        Err(e) => {
            tlog!("[catalog] Failed to read decoder directory {:?}: {}", decoder_dir, e);
            return catalogs;
        }
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("toml") {
            continue;
        }
        let filename = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();
        // One read serves both the display name and the sync status: hashing bytes
        // already in memory is what keeps the status free. Raw bytes rather than
        // `read_to_string`, so a catalogue that is not valid UTF-8 still hashes
        // correctly instead of reading as a missing file.
        let bytes = std::fs::read(&path).ok();
        let name = bytes
            .as_deref()
            .and_then(|b| text::meta_name(&String::from_utf8_lossy(b)))
            .unwrap_or_else(|| filename.clone());
        let sync = index.status_for(&filename, bytes.as_deref());
        catalogs.push(CatalogFile {
            name,
            filename,
            path: path.to_string_lossy().to_string(),
            sync_status: sync.status,
            tracked_repo_count: sync.tracked_repos,
        });
    }

    catalogs.sort_by(|a, b| a.filename.cmp(&b.filename));

    // Warn (non-fatal) when two or more catalogs share a display name. Selection is keyed
    // by filename/path, so this is harmless — but it makes the picker show identical labels
    // and is worth surfacing so a future "wrong catalog" report explains itself.
    let mut filenames_by_name: std::collections::HashMap<&str, Vec<&str>> = std::collections::HashMap::new();
    for c in &catalogs {
        filenames_by_name.entry(c.name.as_str()).or_default().push(c.filename.as_str());
    }
    for (name, filenames) in &filenames_by_name {
        if filenames.len() > 1 {
            tlog!(
                "[catalog] {} decoders share the display name '{}': {:?} — they're disambiguated by filename",
                filenames.len(), name, filenames
            );
        }
    }

    catalogs
}

/// Resolve the decoder directory from settings (synchronously). Returns `None`
/// when settings can't be read or the directory doesn't exist.
fn resolve_decoder_dir(app: &AppHandle) -> Option<PathBuf> {
    decoder_dir(app).filter(|dir| dir.exists())
}

/// Rebuild the catalogue cache from the current decoder directory, store it, and
/// signal all WS clients (CatalogListChanged) to reconcile. Returns the fresh list.
pub fn refresh_catalog_cache(app: &AppHandle) -> Vec<CatalogFile> {
    let Some((dir, catalogs)) = crate::blocking::in_place(|| {
        let dir = resolve_decoder_dir(app)?;
        let catalogs = scan_catalogs(&dir, &sync_index(app));
        crate::catalog_follow::rescanned(catalogs.iter().map(|c| Path::new(&c.path)));
        Some((dir, catalogs))
    }) else {
        return Vec::new();
    };
    {
        let cache = app.state::<CatalogCache>();
        let mut st = cache.state.lock().unwrap();
        st.dir = Some(dir);
        st.catalogs = catalogs.clone();
    }
    // Signal every connected WS client; each reconciles via list_catalogs.
    crate::ws::dispatch::send_catalog_list_changed(&catalogs);
    catalogs
}

/// The provenance registry, snapshotted for the scan's join.
///
/// `try_state` rather than `state`: this runs from `start_catalog_cache` inside the
/// setup hook, and `run()` registers some state on the builder and some inside that
/// hook. Builder state does land first today, but degrading to "nothing is tracked"
/// costs nothing and does not make catalogue listing depend on that ordering.
fn sync_index(app: &AppHandle) -> SyncIndex {
    app.try_state::<CatalogSourceRegistry>()
        .map(|registry| registry.read(app, |r| r.sync_index()))
        .unwrap_or_default()
}

/// Rebuild the cache for the current decoder directory and (re)point the
/// filesystem watcher at it. Returns the fresh list.
fn rebuild_and_watch(app: &AppHandle) -> Vec<CatalogFile> {
    let list = refresh_catalog_cache(app);
    if let Err(e) = restart_watcher(app) {
        tlog!("[catalog] decoder-dir watcher error: {}", e);
    }
    list
}

/// Warm the cache and start watching the decoder directory. Call once during
/// app setup, after settings have resolved.
pub fn start_catalog_cache(app: &AppHandle) {
    let list = rebuild_and_watch(app);
    tlog!("[catalog] Cache warmed: {} decoder(s)", list.len());
}

/// React to a settings save: if the decoder directory changed, rebuild the cache
/// for the new directory and re-point the filesystem watcher.
pub fn handle_decoder_dir_change(app: &AppHandle, new_dir: &str) {
    let cache = app.state::<CatalogCache>();
    let changed = {
        let st = cache.state.lock().unwrap();
        st.dir.as_deref() != Some(Path::new(new_dir))
    };
    if changed {
        rebuild_and_watch(app);
    }
}

/// (Re)create the filesystem watcher on the current decoder directory. A burst
/// of filesystem events is debounced before a single cache rebuild + emit. The
/// previous watcher (and its debounce thread) is torn down when replaced.
#[cfg(not(target_os = "ios"))]
fn restart_watcher(app: &AppHandle) -> Result<(), String> {
    use notify::{EventKind, RecursiveMode, Watcher};
    use std::time::Duration;

    let dir = match resolve_decoder_dir(app) {
        Some(d) => d,
        None => return Ok(()),
    };

    // The watcher handler runs on notify's own thread; it only nudges the
    // debounce channel. A dedicated thread coalesces bursts and rebuilds, so a
    // multi-file edit triggers one scan, not one per event.
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        if let Ok(event) = res {
            let relevant = matches!(
                event.kind,
                EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_)
            ) && event
                .paths
                .iter()
                .any(|p| p.extension().and_then(|s| s.to_str()) == Some("toml"));
            if relevant {
                let _ = tx.send(());
            }
        }
    })
    .map_err(|e| format!("watcher init: {}", e))?;
    watcher
        .watch(&dir, RecursiveMode::NonRecursive)
        .map_err(|e| format!("watch {:?}: {}", dir, e))?;

    let app_for_thread = app.clone();
    std::thread::spawn(move || {
        // Exits when the watcher (the sole sender) is dropped on the next restart.
        while rx.recv().is_ok() {
            // Until the file goes quiet, so a slow writer's half-written one is not read.
            while rx.recv_timeout(Duration::from_millis(250)).is_ok() {}
            refresh_catalog_cache(&app_for_thread);
        }
    });

    let cache = app.state::<CatalogCache>();
    let mut slot = cache.watcher.lock().unwrap();
    *slot = Some(watcher); // dropping the old watcher stops its debounce thread
    Ok(())
}

// iOS has no filesystem watcher: the cache is warmed once at startup and
// refreshed only via the explicit mutation/settings paths (which call
// refresh_catalog_cache directly), never from out-of-band file changes.
#[cfg(target_os = "ios")]
fn restart_watcher(_app: &AppHandle) -> Result<(), String> {
    Ok(())
}

/// List available catalog decoders. Served from the warm, backend-owned cache so
/// the first frontend call returns a populated list immediately. Falls back to a
/// one-off scan only if the cache was never built (shouldn't happen post-setup).
#[tauri::command]
pub async fn list_catalogs(app: AppHandle) -> Result<Vec<CatalogFile>, String> {
    Ok(cached_catalogs(&app))
}

pub fn cached_catalogs(app: &AppHandle) -> Vec<CatalogFile> {
    {
        let cache = app.state::<CatalogCache>();
        let st = cache.state.lock().unwrap();
        if st.dir.is_some() {
            return st.catalogs.clone();
        }
    }
    refresh_catalog_cache(app)
}

/// The catalogue a caller named, by filename, display name or bare filename
/// without its `.toml`.
pub fn find_catalog(catalogs: &[CatalogFile], name: &str) -> Result<CatalogFile, String> {
    catalog_named(catalogs, name)
        .cloned()
        .ok_or_else(|| format!("Catalog '{name}' not found — use list_catalogs"))
}

fn catalog_named<'a>(catalogs: &'a [CatalogFile], name: &str) -> Option<&'a CatalogFile> {
    let want = name.trim();
    let with_suffix = format!("{want}.toml");
    catalogs
        .iter()
        .find(|c| c.filename == want || c.name == want || c.filename == with_suffix)
}

/// The filename a new catalogue named `name` is first offered under.
#[tauri::command]
pub fn new_catalog_filename(name: String, hex_ids: bool) -> String {
    text::suggested_filename(&name, hex_ids)
}

/// Replace `path` whole or not at all: the decoder directory's watcher would
/// otherwise rescan a torn catalogue and list it under its filename.
pub fn write_file_atomically(path: &Path, bytes: &[u8]) -> Result<(), String> {
    wslib_file_atomic::replace_readable(path, bytes)
        .map_err(|e| format!("Failed to write {}: {e}", path.display()))
}

/// First unused `name-N.toml` beside `name.toml`, for a non-destructive save.
pub fn next_free_catalog_filename(dir: &Path, desired: &str) -> String {
    text::next_free_filename(desired, |c| dir.join(c).exists()).unwrap_or_else(|| {
        let stem = desired.strip_suffix(".toml").unwrap_or(desired);
        format!("{stem}-{}.toml", chrono::Utc::now().timestamp())
    })
}

/// The configured decoder directory, whether or not it exists yet.
pub fn decoder_dir(app: &AppHandle) -> Option<PathBuf> {
    crate::settings::load_settings_sync(app)
        .ok()
        .map(|s| PathBuf::from(s.decoder_dir))
}

/// Land an outside catalogue in the decoder directory, returning its new path.
///
/// The frontend picks the file (and converts DBC to TOML on the way), but naming
/// stays here with the other writers: one sanitiser and one non-destructive
/// collision rule cover every path into that directory, resolved against the
/// directory itself rather than a list the frontend happens to be holding.
///
/// Deliberately unvalidated, unlike the git import — a file the user picked
/// themselves is often a broken catalogue on its way to the editor to be fixed.
#[tauri::command]
pub async fn import_catalog(
    app: AppHandle,
    filename: String,
    content: String,
) -> Result<String, String> {
    let dir = decoder_dir(&app).ok_or_else(|| "No decoder directory is set".to_string())?;
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("Failed to create {}: {e}", dir.display()))?;

    let desired = text::sanitise_filename(&filename).map_err(|e| Chain::new(&e).to_string())?;
    let free = if dir.join(&desired).exists() {
        next_free_catalog_filename(&dir, &desired)
    } else {
        desired
    };

    let path = dir.join(free);
    write_file_atomically(&path, content.as_bytes())?;
    refresh_catalog_cache(&app);
    Ok(path.to_string_lossy().into_owned())
}

fn with_catalogue_name(content: &str, new_name: &str) -> Result<String, String> {
    wslib_wiretap_catalogue::edit::apply_edit(
        content,
        wslib_wiretap_catalogue::edit::EditOp::SetTable {
            path: vec!["meta".into()],
            value: serde_json::Map::from_iter([("name".into(), new_name.into())]),
            managed_keys: Vec::new(),
            replace_contents: false,
            sort_parent_numeric: false,
            skip_if_exists: false,
            error_if_exists: false,
        },
    )
    .map_err(|e| Chain::new(&e).to_string())
}

#[cfg(unix)]
fn is_same_file(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (std::fs::metadata(a), std::fs::metadata(b)) {
        (Ok(a), Ok(b)) => (a.dev(), a.ino()) == (b.dev(), b.ino()),
        _ => false,
    }
}

#[cfg(not(unix))]
fn is_same_file(a: &Path, b: &Path) -> bool {
    a.parent() == b.parent()
        && a.file_name().map(|n| n.to_string_lossy().to_lowercase())
            == b.file_name().map(|n| n.to_string_lossy().to_lowercase())
}

/// The destination is the user's choice, so a taken name is an error rather
/// than a quiet `next_free_catalog_filename`.
fn refuse_existing(dest: &Path, filename: &str) -> Result<(), String> {
    if dest.exists() {
        return Err(format!("A catalogue file named '{filename}' already exists"));
    }
    Ok(())
}

fn duplicate_catalogue_file(source: &Path, new_filename: &str, new_name: &str) -> Result<(), String> {
    let parent_dir = source.parent()
        .ok_or_else(|| "Invalid source path".to_string())?;
    let new_filename = text::sanitise_filename(new_filename).map_err(|e| Chain::new(&e).to_string())?;
    let dest = parent_dir.join(&new_filename);
    refuse_existing(&dest, &new_filename)?;

    let content = std::fs::read_to_string(source)
        .map_err(|e| format!("Failed to read source catalog: {}", e))?;
    write_file_atomically(&dest, with_catalogue_name(&content, new_name)?.as_bytes())
}

/// Duplicate a catalog file
#[tauri::command]
pub async fn duplicate_catalog(
    app: AppHandle,
    source_path: String,
    new_filename: String,
    new_name: String,
) -> Result<(), String> {
    duplicate_catalogue_file(Path::new(&source_path), &new_filename, &new_name)?;
    refresh_catalog_cache(&app);
    Ok(())
}

/// Returns the sanitised new filename.
fn rename_catalogue_file(old_path: &Path, new_filename: &str, new_name: &str) -> Result<String, String> {
    let parent_dir = old_path.parent()
        .ok_or_else(|| "Invalid path".to_string())?;
    let new_filename = text::sanitise_filename(new_filename).map_err(|e| Chain::new(&e).to_string())?;
    let new_path = parent_dir.join(&new_filename);
    if !is_same_file(old_path, &new_path) {
        refuse_existing(&new_path, &new_filename)?;
    }

    let content = std::fs::read_to_string(old_path)
        .map_err(|e| format!("Failed to read catalog: {}", e))?;
    write_file_atomically(old_path, with_catalogue_name(&content, new_name)?.as_bytes())?;
    // A rename, not write-new-then-delete-old: on a case-insensitive filesystem
    // a case-only change makes both paths the same file.
    if old_path != new_path {
        std::fs::rename(old_path, &new_path)
            .map_err(|e| format!("Failed to rename catalog: {}", e))?;
    }
    Ok(new_filename)
}

/// Rename/edit a catalog file
#[tauri::command]
pub async fn rename_catalog(
    app: AppHandle,
    old_path: String,
    new_filename: String,
    new_name: String,
) -> Result<(), String> {
    let old_path_buf = PathBuf::from(&old_path);
    let new_filename = rename_catalogue_file(&old_path_buf, &new_filename, &new_name)?;

    // Carry any git provenance across to the new filename, so a rename doesn't
    // silently detach the catalogue from the repository it came from.
    if let Some(old_name) = old_path_buf.file_name().and_then(|n| n.to_str()) {
        crate::catalog_share::registry::on_catalog_renamed(&app, old_name, &new_filename);
    }

    refresh_catalog_cache(&app);
    Ok(())
}

/// Delete a catalog file
#[tauri::command]
pub async fn delete_catalog(app: AppHandle, path: String) -> Result<(), String> {
    std::fs::remove_file(&path)
        .map_err(|e| format!("Failed to delete catalog: {}", e))?;

    if let Some(name) = PathBuf::from(&path).file_name().and_then(|n| n.to_str()) {
        crate::catalog_share::registry::on_catalog_deleted(&app, name);
    }

    refresh_catalog_cache(&app);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog_share::registry::{git_blob_sha, Registry};

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "wiretap-catalog-{tag}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    fn write(dir: &Path, name: &str, body: &str) {
        std::fs::write(dir.join(name), body).expect("write catalogue");
    }

    #[test]
    fn the_cache_is_managed_before_setup_starts_a_server_that_reads_it() {
        assert!(
            include_str!("lib.rs").contains(".manage(catalog::CatalogCache::default())"),
            "the app builder must manage the catalogue cache, so the MCP and WS servers boot_desktop starts never find it missing"
        );
    }

    #[test]
    fn renaming_a_catalogue_leaves_its_signal_names_alone() {
        let catalogue = "[[frame.can.0x100.signals]]\nname = \"Voltage\"\nstart_bit = 0\nbit_length = 16\n\n[meta]\nname = \"Pack\"\nversion = 1\n";

        let renamed = with_catalogue_name(catalogue, "Pack copy").expect("rename");

        assert_eq!(text::meta_name(&renamed).as_deref(), Some("Pack copy"));
        assert!(renamed.contains("name = \"Voltage\""), "signal renamed:\n{renamed}");
    }

    #[test]
    fn duplicating_onto_an_existing_file_name_is_refused() {
        let dir = temp_dir("dup-collision");
        write(&dir, "pack.toml", "[meta]\nname = \"Pack\"\n");
        write(&dir, "other.toml", "[meta]\nname = \"Other\"\n");

        let err = duplicate_catalogue_file(&dir.join("pack.toml"), "other", "Pack copy")
            .expect_err("an existing file must not be overwritten");

        assert!(err.contains("other.toml"), "error should name the file: {err}");
        let other = std::fs::read_to_string(dir.join("other.toml")).unwrap();
        assert_eq!(text::meta_name(&other).as_deref(), Some("Other"));
    }

    #[test]
    fn renaming_onto_another_existing_file_name_is_refused() {
        let dir = temp_dir("rename-collision");
        write(&dir, "pack.toml", "[meta]\nname = \"Pack\"\n");
        write(&dir, "other.toml", "[meta]\nname = \"Other\"\n");

        let err = rename_catalogue_file(&dir.join("pack.toml"), "other.toml", "Pack")
            .expect_err("an existing file must not be overwritten");

        assert!(err.contains("other.toml"), "error should name the file: {err}");
        assert!(dir.join("pack.toml").exists());
        let other = std::fs::read_to_string(dir.join("other.toml")).unwrap();
        assert_eq!(text::meta_name(&other).as_deref(), Some("Other"));
    }

    #[test]
    fn renaming_only_the_display_name_keeps_the_file() {
        let dir = temp_dir("rename-in-place");
        write(&dir, "pack.toml", "[meta]\nname = \"Pack\"\n");

        rename_catalogue_file(&dir.join("pack.toml"), "pack.toml", "Battery").expect("rename");

        let body = std::fs::read_to_string(dir.join("pack.toml")).unwrap();
        assert_eq!(text::meta_name(&body).as_deref(), Some("Battery"));
    }

    #[test]
    fn renaming_only_the_case_of_the_file_name_keeps_the_file() {
        let dir = temp_dir("rename-case");
        write(&dir, "pack.toml", "[meta]\nname = \"Pack\"\n");

        rename_catalogue_file(&dir.join("pack.toml"), "Pack.toml", "Pack").expect("rename");

        let names: Vec<_> = std::fs::read_dir(&dir).unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(names, ["Pack.toml"]);
    }

    #[test]
    fn a_catalogue_is_found_by_filename_display_name_or_bare_name() {
        let catalogs = [CatalogFile {
            name: "Sungrow SHx".into(),
            filename: "sungrow_shx.toml".into(),
            path: "/decoders/sungrow_shx.toml".into(),
            sync_status: SyncStatus::LocalOnly,
            tracked_repo_count: 0,
        }];
        for spelling in [
            "sungrow_shx.toml",
            "Sungrow SHx",
            "sungrow_shx",
            " sungrow_shx ",
        ] {
            assert!(catalog_named(&catalogs, spelling).is_some(), "{spelling:?}");
        }
        assert!(catalog_named(&catalogs, "sungrow").is_none());
    }

    /// The scan labels each row from the registry as it walks, using the bytes it read
    /// for the display name. Testable at all only because `scan_catalogs` takes a
    /// snapshot rather than an `AppHandle`.
    #[test]
    fn scan_labels_tracked_and_untracked_catalogues() {
        let dir = temp_dir("scan-labels");
        let tracked_body = "[meta]\nname = \"Tracked\"\n";
        write(&dir, "tracked.toml", tracked_body);
        write(&dir, "local.toml", "[meta]\nname = \"Local\"\n");
        write(&dir, "edited.toml", "[meta]\nname = \"Edited\"\n");

        let mut registry = Registry::default();
        // Byte-identical to what was last exchanged, but no check has run.
        registry
            .catalogs
            .push(tracked_entry("tracked.toml", &git_blob_sha(tracked_body.as_bytes())));
        // Tracked against bytes that are not what is on disk.
        registry
            .catalogs
            .push(tracked_entry("edited.toml", "some-other-sha"));

        let found = scan_catalogs(&dir, &registry.sync_index());
        let status = |name: &str| {
            found
                .iter()
                .find(|c| c.filename == name)
                .unwrap_or_else(|| panic!("{name} missing from the scan"))
                .sync_status
        };

        assert_eq!(status("tracked.toml"), SyncStatus::Unchecked);
        assert_eq!(status("local.toml"), SyncStatus::LocalOnly);
        assert_eq!(status("edited.toml"), SyncStatus::LocalAhead);

        // The display name still comes from [meta], and the sort is still by filename.
        assert_eq!(
            found.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
            ["Edited", "Local", "Tracked"]
        );

        std::fs::remove_dir_all(&dir).ok();
    }

    /// A tracked catalogue whose file has gone reads as missing — but it only appears
    /// at all if something else in the directory is there, since the scan walks files.
    #[test]
    fn a_tracked_file_that_is_gone_never_reaches_the_scan() {
        let dir = temp_dir("scan-missing");
        write(&dir, "present.toml", "[meta]\nname = \"Present\"\n");

        let mut registry = Registry::default();
        registry.catalogs.push(tracked_entry("gone.toml", "aaa"));

        let found = scan_catalogs(&dir, &registry.sync_index());
        assert_eq!(found.len(), 1, "the scan lists files, not registry entries");
        assert_eq!(found[0].filename, "present.toml");
        // `missing` is therefore the settings list's answer, not the picker's — the
        // picker cannot show a row for a file it never walked.
        assert_eq!(
            registry.sync_index().status_for("gone.toml", None).status,
            SyncStatus::Missing
        );

        std::fs::remove_dir_all(&dir).ok();
    }

    fn tracked_entry(filename: &str, sha: &str) -> crate::catalog_share::registry::CatalogEntry {
        let remote_path = format!("catalogs/{filename}");
        crate::catalog_share::registry::CatalogEntry {
            id: crate::catalog_share::registry::catalog_entry_id(
                "gh:owner/repo",
                &remote_path,
                "main",
            ),
            repo_id: "gh:owner/repo".to_string(),
            remote_path,
            git_ref: "main".to_string(),
            synced_sha: sha.to_string(),
            local_filename: filename.to_string(),
            imported_at: "2026-08-02T00:00:00Z".to_string(),
            remote_sha: None,
            publish: None,
        }
    }
    const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../frontend/wiretap-ui/src/tests/fixtures");

    fn fixture(name: &str) -> String {
        std::fs::read_to_string(format!("{FIXTURES}/{name}")).expect("fixture")
    }

    fn display_hints_fixture(extension: &str) -> String {
        fixture(&format!("display-hints.{extension}"))
    }

    fn command(op: &str, params: serde_json::Value) -> serde_json::Value {
        tauri::async_runtime::block_on(dispatch_catalog_command(op, params, 0)).expect(op)
    }

    fn assert_serves(toml: &str, served_json: &str) {
        let served = command("catalog.parse", serde_json::json!({ "content": fixture(toml) }));
        if std::env::var_os("WRITE_ADAPTER_FIXTURES").is_some() {
            let pretty = serde_json::to_string_pretty(&served).unwrap() + "\n";
            std::fs::write(format!("{FIXTURES}/{served_json}"), pretty).unwrap();
        }
        let golden: serde_json::Value = serde_json::from_str(&fixture(served_json)).expect("golden json");
        assert_eq!(served, golden, "{toml}");
    }

    #[test]
    fn catalog_parse_serves_the_dashboard_display_hints_fixture() {
        assert_serves("display-hints.toml", "display-hints.catalog.json");
    }

    #[test]
    fn catalog_parse_serves_the_catalogue_model_fixture() {
        assert_serves("catalog-model.toml", "catalog-model.catalog.json");
    }

    /// The adapters' goldens read these served models, one per protocol.
    #[test]
    fn catalog_parse_serves_the_adapter_fixtures() {
        for (toml, served_json) in [
            ("sbrxxx.toml", "catalog/sbrxxx.catalog.json"),
            ("catalog/modbus.toml", "catalog/modbus.catalog.json"),
            ("catalog/serial.toml", "catalog/serial.catalog.json"),
            ("catalog/uds.toml", "catalog/uds.catalog.json"),
            ("catalog/uds-pack.toml", "catalog/uds-pack.catalog.json"),
        ] {
            assert_serves(toml, served_json);
        }
    }

    /// Which keys the crate reads as mux cases.
    #[test]
    fn mux_case_keys_match_the_rule_table() {
        let table: serde_json::Value = serde_json::from_str(&fixture("catalog/muxCaseKeys.json")).expect("table");
        for row in table["keys"].as_array().expect("keys") {
            let key = row["key"].as_str().expect("key");
            let toml = format!("[frame.can.0x100.mux.{}]\nnotes = \"case\"\n", serde_json::to_string(key).unwrap());
            let served = command("catalog.parse", serde_json::json!({ "content": toml }));
            let is_case = served["frames"][0]["mux"]["cases"].get(key).is_some();
            assert_eq!(is_case, row["rust"].as_bool().expect("rust"), "{key:?}");
        }
    }

    #[test]
    fn a_signal_format_the_crate_cannot_name_serialises_as_other() {
        assert_eq!(serde_json::to_value(wslib_wiretap_catalogue::SignalFormat::Other).unwrap(), "other");
    }

    #[test]
    fn editing_a_signal_keeps_its_display_hint() {
        let edited = command(
            "catalog.edits",
            serde_json::json!({
                "content": display_hints_fixture("toml"),
                "ops": [{
                    "op": "UpsertSignal",
                    "owner_path": ["frame", "can", "0x100", "mux", "1"],
                    "index": 0,
                    "signal": {
                        "name": "Boost",
                        "start_bit": 56,
                        "bit_length": 8,
                        "unit": "kPa",
                        "display": { "widget": "rotary", "start_angle": -90, "end_angle": 90 },
                    },
                }],
            }),
        );
        let parsed = command("catalog.parse", serde_json::json!({ "content": edited }));
        let boost = &parsed["frames"][0]["mux"]["cases"]["1"]["signals"][0];
        assert_eq!(boost["unit"], "kPa");
        assert_eq!(
            boost["display"],
            serde_json::json!({ "widget": "rotary", "start_angle": -90, "end_angle": 90 })
        );
    }

    /// The TypeScript parse this replaced refused `0X10` and read ids past `u32`.
    #[test]
    fn catalog_parse_id_reads_a_key_as_the_catalogue_does() {
        for (key, id) in [
            ("0x7FF", Some(0x7FF)),
            ("0x800", Some(0x800)),
            ("0x1FFFFFFF", Some(0x1FFF_FFFF)),
            ("2047", Some(2047)),
            (" 256 ", Some(256)),
            ("0X10", Some(0x10)),
            ("4294967295", Some(u32::MAX)),
            ("4294967296", None),
            ("0x100000000", None),
            ("-1", None),
            ("status", None),
            ("", None),
            ("0x", None),
            ("1e3", None),
        ] {
            let parsed = command("catalog.parseId", serde_json::json!({ "id": key }));
            assert_eq!(parsed, serde_json::json!(id), "{key:?}");
        }
    }

    fn try_command(op: &str, params: serde_json::Value) -> Result<serde_json::Value, String> {
        tauri::async_runtime::block_on(dispatch_catalog_command(op, params, 0))
    }

    #[test]
    fn catalog_edits_applies_its_ops_in_order() {
        let edited = command(
            "catalog.edits",
            serde_json::json!({
                "content": "[meta]\nname = \"d\"\nversion = 1\n",
                "ops": [
                    { "op": "SetFrame", "protocol": "can", "key": "0x100", "frame": { "length": 8 } },
                    {
                        "op": "UpsertSignal",
                        "owner_path": ["frame", "can", "0x100"],
                        "signal": { "name": "rpm", "start_bit": 0, "bit_length": 16 },
                    },
                ],
            }),
        );
        let parsed = command("catalog.parse", serde_json::json!({ "content": edited }));
        assert_eq!(parsed["frames"][0]["signals"][0]["name"], "rpm");
    }

    #[test]
    fn a_file_this_version_cannot_upgrade_is_answered_as_it_is_and_says_why() {
        for (format, kind) in [("99", "tooNew"), ("\"one\"", "unreadable")] {
            let content = format!("[meta]\nname = \"d\"\nversion = 1\nformat = {format}\n");
            let migrated = command("catalog.migrate", serde_json::json!({ "content": content }));
            assert_eq!(migrated["toml"], content);
            assert_eq!(migrated["changed"], false);
            assert_eq!(migrated["unsupportedFormat"]["kind"], kind);
        }
        assert!(try_command("catalog.migrate", serde_json::json!({ "content": "[meta" })).is_err());
    }

    #[test]
    fn a_note_on_a_device_is_no_fault() {
        let content = "[meta]\nname = \"d\"\nversion = 1\n[node.Inverter.device]\nkind = \"inverter\"\nprotocol = \"modbus\"\nbatery = 1\n\
            [frame.modbus.5000]\nregister_number = 5000\nlength = 1\n";
        let found = command("catalog.validate", serde_json::json!({ "content": content }));
        assert_eq!(found["errors"], serde_json::json!([]));
        assert_eq!(found["valid"], true);
        assert_eq!(found["notes"][0]["field"], "node.Inverter.device.batery");
    }

    #[test]
    fn a_node_moves_to_another_address_with_its_registers_even_as_it_is_renamed() {
        let rename = serde_json::json!({ "op": "RenameKey", "parentPath": ["node"], "old": "Slave 1", "new": "Inverter" });
        let moved = serde_json::json!({ "op": "SetNodeAddress", "node": "Inverter", "address": 3 });
        let content = "[meta]\nname = \"d\"\nversion = 1\n[node.\"Slave 1\"]\ndevice_address = 1\n\
            [frame.modbus.5000]\nregister_number = 5000\nnode_address = 1\nlength = 1\n";
        let edited = command("catalog.edits", serde_json::json!({ "content": content, "ops": [rename, moved] }));
        let parsed = command("catalog.parse", serde_json::json!({ "content": edited }));
        assert_eq!(parsed["frames"][0]["modbusNode"], "Inverter");
        assert_eq!(parsed["frames"][0]["modbusDeviceAddress"], 3);
    }

    fn layout(protocol: &str, key: &str, path: &[&str]) -> serde_json::Value {
        command(
            "catalog.frameLayout",
            serde_json::json!({ "content": fixture("sbrxxx.toml"), "protocol": protocol, "key": key, "path": path }),
        )
    }

    #[test]
    fn a_frame_layout_flags_the_item_its_path_addresses() {
        let selector = layout("can", "0x70F", &["mux"]);
        let edited: Vec<_> = selector["ranges"].as_array().unwrap().iter().filter(|r| r["edited"] == true).collect();
        assert_eq!(edited.len(), 1);
        assert_eq!(edited[0]["kind"], "selector");
        assert_eq!(selector["byteLength"], 8);
        assert!(layout("can", "0x70F", &["signals", "99"]).is_null());
        assert!(layout("modbus", "0x70F", &[]).is_null());
    }

    #[test]
    fn a_big_endian_nibble_lights_the_high_cells_the_decoder_reads() {
        let content = "[meta]\nname = \"d\"\nversion = 1\n[meta.can]\ndefault_byte_order = \"big\"\n\
            [frame.can.0x100]\nlength = 1\n[[frame.can.0x100.signals]]\nname = \"n\"\nstart_bit = 0\nbit_length = 4\n";
        let catalogue = wslib_wiretap_catalogue::Catalogue::parse(content).unwrap();
        let decoded = wslib_wiretap_catalogue::decode::decode_frame(&catalogue, &catalogue.frames[0], &[0xA5]);
        assert_eq!(decoded.signals[0].value, f64::from(0xA));

        let params = serde_json::json!({ "content": content, "protocol": "can", "key": "0x100", "path": ["signals", "0"] });
        assert_eq!(command("catalog.frameLayout", params)["ranges"][0]["cells"], serde_json::json!([4, 5, 6, 7]));
    }

    #[test]
    fn a_drag_over_a_big_endian_high_nibble_starts_at_bit_zero() {
        let reading = serde_json::json!({
            "byteLength": 1,
            "order": { "bank": "registers", "endianness": "little", "wordOrder": null },
            "byteOrder": "big",
            "format": "number",
        });
        let field = command("catalog.fieldFromDrag", serde_json::json!({ "reading": reading, "from": 4, "to": 7 }));
        assert_eq!(field, serde_json::json!({ "startBit": 0, "bitLength": 4, "cells": [4, 5, 6, 7] }));
        let cells = command("catalog.fieldCells", serde_json::json!({ "reading": reading, "startBit": 0, "bitLength": 4 }));
        assert_eq!(cells, field["cells"]);
    }

    /// `authoring.json`'s unchanged-save cases, applied to the catalogues they were
    /// read from: each must parse back to the model it started as. A stated value
    /// equal to what the frame inherits is dropped, so only the inheritance flags differ.
    #[test]
    fn the_editors_frame_saves_change_nothing_they_were_not_asked_to() {
        let golden: serde_json::Value = serde_json::from_str(&fixture("catalog/authoring.json")).expect("golden");
        let saves = |prefix: &str| -> Vec<serde_json::Value> {
            let case = golden["cases"].as_array().unwrap().iter().find(|c| c["name"].as_str().unwrap().starts_with(prefix)).expect(prefix);
            case["expected"].as_array().unwrap().iter().flat_map(|save| save["ops"].as_array().unwrap().clone()).collect()
        };
        for (toml, prefix) in [
            ("sbrxxx.toml", "Saving every sbrxxx frame"),
            ("catalog/modbus.toml", "Saving every Modbus frame"),
            ("catalog/serial.toml", "Saving every serial frame"),
        ] {
            let original = fixture(toml);
            let saved = command("catalog.edits", serde_json::json!({ "content": original, "ops": saves(prefix) }));
            let without_flags = |mut model: serde_json::Value| {
                model["frames"].as_array_mut().unwrap().iter_mut().for_each(|f| {
                    f.as_object_mut().unwrap().remove("inheritedFields");
                });
                model
            };
            assert_eq!(without_flags(parsed(saved)), without_flags(parsed(original.into())), "{toml}");
        }
    }

    #[test]
    fn catalog_build_refuses_a_catalogue_that_does_not_validate() {
        let refused = try_command(
            "catalog.build",
            serde_json::json!({
                "ops": [
                    { "op": "SetMeta", "meta": { "name": "d", "version": 1 } },
                    { "op": "SetFrame", "protocol": "can", "key": "0x100", "frame": { "length": 8 } },
                    { "op": "SetTable", "path": ["frame", "can", "0x100", "mux"], "value": { "start_bit": 0, "bit_length": 8 } },
                ],
            }),
        )
        .expect_err("an unnamed mux is refused");
        assert!(refused.contains("frame.can.0x100.mux"), "{refused}");
    }

    const DISCOVERY_EXPORTS: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../frontend/wiretap-ui/src/tests/fixtures/discovery-export"
    );

    fn discovery_export(file: &str) -> String {
        std::fs::read_to_string(format!("{DISCOVERY_EXPORTS}/{file}")).expect("fixture")
    }

    fn parsed(toml: serde_json::Value) -> serde_json::Value {
        command("catalog.parse", serde_json::json!({ "content": toml }))
    }

    fn built_export(name: &str) -> serde_json::Value {
        let ops: serde_json::Value =
            serde_json::from_str(&discovery_export(&format!("{name}.ops.json"))).expect("ops");
        parsed(command("catalog.build", serde_json::json!({ "ops": ops })))
    }

    /// What the TypeScript writers never wrote: mux names, which `validate` requires, and
    /// signal confidence, which they wrote as a comment. Signals are compared by position.
    fn without_new_keys(value: &mut serde_json::Value) {
        match value {
            serde_json::Value::Object(map) => {
                map.remove("confidence");
                if let Some(mux) = map.get_mut("mux").and_then(|m| m.as_object_mut()) {
                    mux.remove("name");
                }
                if let Some(signals) = map.get_mut("signals").and_then(|s| s.as_array_mut()) {
                    signals.sort_by_key(|s| s["startBit"].as_u64());
                }
                map.values_mut().for_each(without_new_keys);
            }
            serde_json::Value::Array(items) => items.iter_mut().for_each(without_new_keys),
            _ => {}
        }
    }

    #[test]
    fn each_discovery_export_builds_the_catalogue_its_typescript_writer_did() {
        for name in ["plain-can", "modbus"] {
            let mut ours = built_export(name);
            let golden = discovery_export(&format!("{name}.golden.toml"));
            let mut theirs = parsed(golden.into());
            without_new_keys(&mut ours);
            without_new_keys(&mut theirs);
            assert_eq!(ours, theirs, "{name}");
        }
    }

    fn legacy_serial_checksum(big_endian: Option<bool>, byte_length: u32) -> String {
        let key = big_endian.map_or(String::new(), |b| format!("big_endian = {b}\n"));
        format!(
            "[meta]\nname = \"d\"\nversion = 1\n\n[meta.serial]\nencoding = \"slip\"\n\n[meta.serial.checksum]\nalgorithm = \"crc16_modbus\"\nstart_byte = -2\nbyte_length = {byte_length}\n{key}"
        )
    }

    #[test]
    fn a_legacy_serial_checksum_is_served_with_its_byte_order() {
        for (big_endian, served) in [(Some(true), serde_json::json!("big")), (Some(false), "little".into()), (None, "little".into())] {
            let parsed = command("catalog.parse", serde_json::json!({ "content": legacy_serial_checksum(big_endian, 2) }));
            assert_eq!(parsed["serial"]["checksum"]["endianness"], served, "{big_endian:?}");
        }
    }

    #[test]
    fn saving_a_legacy_serial_checksum_writes_endianness_and_keeps_its_parameters() {
        let edited = command(
            "catalog.edits",
            serde_json::json!({
                "content": legacy_serial_checksum(Some(true), 2),
                "ops": [{
                    "op": "SetSerialConfig",
                    "config": {
                        "encoding": "slip",
                        "checksum": {
                            "name": "Frame CRC", "algorithm": "crc_custom", "start_byte": -2, "byte_length": 2,
                            "endianness": "big", "polynomial": 4129, "init": 65535, "notes": ["one of two pairs"],
                        },
                    },
                }],
            }),
        );
        let text = edited.as_str().unwrap();
        assert!(text.contains("endianness = \"big\""), "{text}");
        assert!(!text.contains("big_endian"), "{text}");
        let checksum = &command("catalog.parse", serde_json::json!({ "content": text }))["serial"]["checksum"];
        assert_eq!((&checksum["name"], &checksum["polynomial"], &checksum["notes"]), (&"Frame CRC".into(), &4129.into(), &serde_json::json!(["one of two pairs"])));
    }

    fn finding_fields(toml: &str) -> Vec<String> {
        let result = command("catalog.validate", serde_json::json!({ "content": toml }));
        result["errors"].as_array().unwrap().iter().map(|e| e["field"].as_str().unwrap().to_string()).collect()
    }

    #[test]
    fn a_malformed_checksum_is_a_finding_at_its_path() {
        let frame = legacy_serial_checksum(None, 2)
            + "\n[frame.serial.0x10]\nlength = 8\n\n[[frame.serial.0x10.checksum]]\nalgorithm = \"xor\"\nstart_byte = 300\ncalc_end_byte = -1\n\n[[frame.serial.0x10.checksum]]\nalgorithm = \"crc_custom\"\nstart_byte = -2\nbyte_length = 2\n";
        let mut fields = finding_fields(&frame);
        fields.dedup();
        assert_eq!(fields, ["frame.serial.0x10.checksum[0].start_byte", "frame.serial.0x10.checksum[1].polynomial"]);
        let serial = legacy_serial_checksum(None, 2).replace("crc16_modbus", "crc99");
        assert_eq!(finding_fields(&serial), ["meta.serial.checksum.algorithm"]);
    }

    fn set_meta_version(original: &str) -> serde_json::Value {
        command(
            "catalog.edits",
            serde_json::json!({
                "content": original,
                "ops": [{ "op": "SetMeta", "meta": { "name": "pack", "version": 2 } }],
            }),
        )
    }

    const META_WITH_COMMENTS: &str = "# Pack catalogue\n[meta]\n# Bumped on every release\nversion = 1 # keep in step\nname = \"pack\"\n\n[frame.can.\"0x100\"]\nlength = 8\n";

    #[test]
    fn saving_metadata_keeps_the_comments_around_the_value_it_sets() {
        assert_eq!(
            set_meta_version(META_WITH_COMMENTS),
            META_WITH_COMMENTS.replace("version = 1 #", "version = 2 #")
        );
    }

    #[test]
    fn saving_metadata_keeps_a_crlf_file_crlf() {
        let original = META_WITH_COMMENTS.replace('\n', "\r\n");
        assert_eq!(set_meta_version(&original), original.replace("version = 1 #", "version = 2 #"));
    }

    /// Every op a golden case sent, in order, wherever its result holds them.
    fn ops_in(value: &serde_json::Value) -> Vec<serde_json::Value> {
        match value {
            serde_json::Value::Object(map) if map.contains_key("op") => vec![value.clone()],
            serde_json::Value::Object(map) => map.values().flat_map(ops_in).collect(),
            serde_json::Value::Array(items) => items.iter().flat_map(ops_in).collect(),
            _ => Vec::new(),
        }
    }

    /// `udsAuthoring.json`'s case named from `prefix`: its fixture parsed before, and after its ops.
    fn uds_authored(prefix: &str) -> (serde_json::Value, serde_json::Value) {
        let golden: serde_json::Value = serde_json::from_str(&fixture("catalog/udsAuthoring.json")).expect("golden");
        let case = golden["cases"].as_array().unwrap().iter().find(|c| c["name"].as_str().unwrap().starts_with(prefix)).expect(prefix);
        let original = fixture(case["input"]["fixture"].as_str().unwrap());
        let edited = command("catalog.edits", serde_json::json!({ "content": original, "ops": ops_in(&case["expected"]) }));
        (parsed(original.into()), parsed(edited))
    }

    fn uds_frame<'a>(model: &'a serde_json::Value, key: &str) -> &'a serde_json::Value {
        model["frames"].as_array().unwrap().iter().find(|f| f["protocol"] == "uds" && f["key"] == key).unwrap_or(&serde_json::Value::Null)
    }

    fn tunnel_of(model: &serde_json::Value, key: &str) -> serde_json::Value {
        let frame = model["frames"].as_array().unwrap().iter().find(|f| f["protocol"] == "can" && f["key"] == key).expect(key);
        frame["tunnel"].clone()
    }

    #[test]
    fn the_editors_uds_frame_saves_land_as_the_form_said() {
        let without_flags = |mut model: serde_json::Value| {
            model["frames"].as_array_mut().unwrap().iter_mut().for_each(|f| {
                f.as_object_mut().unwrap().remove("inheritedFields");
            });
            model
        };
        let (before, after) = uds_authored("Saving every UDS frame unchanged");
        assert_eq!(without_flags(after), without_flags(before));

        let (_, after) = uds_authored("Adding a UDS frame");
        let soc = uds_frame(&after, "soc");
        assert_eq!(
            (&soc["udsRequest"], &soc["udsNode"], &soc["name"], &soc["udsSessions"], &soc["udsSecurity"], &soc["length"], &soc["notes"]),
            (&serde_json::json!([0x22, 1, 1]), &serde_json::json!("BMS"), &serde_json::json!("State of charge"), &serde_json::json!([3]), &serde_json::json!(1), &serde_json::json!(1), &serde_json::json!(["Percent"])),
        );

        let (_, after) = uds_authored("Renaming a UDS frame");
        assert!(uds_frame(&after, "cell_block_7").is_null());
        let moved = uds_frame(&after, "cell_block_8");
        assert_eq!((&moved["udsRequest"], moved.get("udsNode")), (&serde_json::json!([0x22, 4, 8]), None));
        assert_eq!(moved["signals"][0]["name"], "CellMillivolts");

        let (_, after) = uds_authored("A signal added to a UDS frame");
        let names: Vec<_> = uds_frame(&after, "pack_voltage")["signals"].as_array().unwrap().iter().map(|s| s["name"].clone()).collect();
        assert_eq!(names, ["PackVoltage", "PackCurrent"]);
    }

    #[test]
    fn the_editors_tunnel_edits_land_as_the_form_said() {
        let (_, after) = uds_authored("Editing an ISO-TP tunnel");
        assert_eq!(
            tunnel_of(&after, "0x7E0"),
            serde_json::json!({ "protocol": "isoTp", "peer": 0x7E8, "addressing": "extended", "address": 0xF1, "functional": 0x7DF, "notes": ["Gateway"] }),
        );

        let (_, after) = uds_authored("Adding a tunnel to a frame without one");
        assert_eq!(
            tunnel_of(&after, "0x100"),
            serde_json::json!({ "protocol": "modbusRtu", "deviceAddress": 3, "vendorFunctions": [0x41, 0x42], "allowBroadcast": true }),
        );

        let (_, after) = uds_authored("Removing a tunnel");
        assert!(tunnel_of(&after, "0x7E0").is_null());

        let (before, after) = uds_authored("An id the catalogue cannot read");
        assert_eq!(after, before);
    }

    #[test]
    fn the_editors_uds_table_edits_land_as_the_form_said() {
        let (_, after) = uds_authored("The UDS defaults");
        assert_eq!((&after["uds"]["defaultByteOrder"], &after["uds"]["dtcFormat"]), (&serde_json::json!("little"), &serde_json::json!("j2012")));
        assert_eq!(after["effectiveDefaults"]["udsByteOrder"], "little");

        let (_, after) = uds_authored("UDS table entries");
        let tables = &after["uds"]["tables"];
        assert_eq!(tables["sessions"]["2"]["name"], "Programming");
        assert_eq!(tables["services"]["186"], serde_json::json!({ "name": "Vendor log read", "safety": "destructive", "notes": ["Erases the log"] }));
        assert!(tables.get("nrcs").is_none(), "{tables}");
        let bms = after["nodes"].as_array().unwrap().iter().find(|n| n["name"] == "BMS").unwrap();
        assert_eq!(bms["uds"]["securityLevels"], serde_json::json!({ "3": { "name": "Workshop" } }));
    }

    /// `signalSaves.json`: what the signal dialog validated is valid, and what it sent applies.
    #[test]
    fn the_signal_dialogs_saves_validate_and_apply() {
        let golden: serde_json::Value = serde_json::from_str(&fixture("catalog/signalSaves.json")).expect("golden");
        for case in golden["cases"].as_array().unwrap() {
            let name = case["name"].as_str().unwrap();
            for input in case["expected"]["validated"].as_array().unwrap() {
                let verdict = command("catalog.validateSignal", input.clone());
                assert_eq!(verdict["errors"], serde_json::json!([]), "{name}");
            }
            let original = fixture(case["input"]["fixture"].as_str().unwrap());
            let edited = command("catalog.edits", serde_json::json!({ "content": original, "ops": case["expected"]["ops"] }));
            let signal = case["expected"]["ops"][0]["signal"]["name"].as_str().unwrap();
            assert!(edited.as_str().unwrap().contains(&format!("name = \"{signal}\"")), "{name}: {edited}");
            parsed(edited);
        }
    }

    #[test]
    fn the_checksum_dialogs_fields_validate() {
        let golden: serde_json::Value = serde_json::from_str(&fixture("catalog/authoring.json")).expect("golden");
        let case = golden["cases"].as_array().unwrap().iter().find(|c| c["name"] == "Checksum: endianness only past one byte").unwrap();
        for input in case["input"].as_array().unwrap() {
            assert_eq!(command("catalog.validateChecksum", input.clone())["errors"], serde_json::json!([]), "{input}");
        }
        let unplaced = serde_json::json!({ "name": "CRC", "algorithm": "crc8", "byteLength": 1, "calcStartByte": 0, "calcEndByte": 7 });
        assert_ne!(command("catalog.validateChecksum", unplaced)["errors"], serde_json::json!([]));
    }

    const INLINE_UDS_FRAME: &str = "[meta]\nname = \"u\"\nversion = 1\n\n[node.BMS]\n\n[frame.uds]\nvin = { node = \"BMS\", request = \"22 F1 90\", length = 17, vendor_key = \"kept\", signals = [{ name = \"VIN\", start_bit = 0, bit_length = 136 }] }\n";

    #[test]
    fn saving_an_inline_uds_frame_keeps_its_other_keys_and_signals() {
        let saved = command(
            "catalog.edits",
            serde_json::json!({
                "content": INLINE_UDS_FRAME,
                "ops": [{ "op": "SetFrame", "protocol": "uds", "key": "vin", "frame": { "node": "BMS", "request": "22 F1 90", "length": 17 } }],
            }),
        );
        let saved = saved.as_str().unwrap();
        assert!(saved.contains("vendor_key = \"kept\""), "{saved}");
        assert_eq!(parsed(saved.into())["frames"][0]["signals"][0]["name"], "VIN", "{saved}");
    }
}
