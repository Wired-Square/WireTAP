// ui/crates/wiretap-app/src/capture_store.rs
//
// Multi-capture registry for storing captured data.
// Metadata lives in RAM; bulk frame/byte data lives in SQLite (capture_db).
// Supports multiple named captures, each typed as either Frames or Bytes.
//
// Schema changes to buffers.db MUST be recorded migrations in wiretap-capture-store —
// see that crate's README. Never issue ad-hoc DDL from this file.

use once_cell::sync::Lazy;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::sync::{PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

use crate::capture_db;
use crate::capture_inventory::FrameInventory;
use crate::io::FrameMessage;
use wiretap_analysis::source::FrameSelection;

pub use wiretap_capture_store::{CaptureFrameInfo, CaptureKind, CaptureMetadata, TimestampedByte};

// ============================================================================
// Internal Types
// ============================================================================

/// Why a session holds a capture. A session's own capture and one it merely owns are
/// not interchangeable: ownership alone was the wrong test for "which capture is this
/// session's", because client-side framing derives its output into session-owned
/// captures. See docs/capture-flow.md § Registry state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CaptureRole {
    /// The session's own capture — the one it streams into, or replays from.
    Stream,
    /// Owned for cleanup only: a framing result the session derived but never wrote
    /// to. Never answers as "the session's capture".
    Derived,
}

/// A named capture — metadata only, data lives in SQLite.
struct NamedCapture {
    metadata: CaptureMetadata,
    /// Why the owning session holds it — written with `owning_session_id` and cleared
    /// with it, so the pair cannot drift. In memory only: `hydrate_from_db` orphans
    /// every capture, so no owner and no role survives a restart.
    owner_role: Option<CaptureRole>,
    /// In-memory set for efficient bus tracking during streaming
    seen_buses: HashSet<u8>,
    /// Each identity seen during streaming and its rollup. Populated on append only —
    /// empty for DB-hydrated captures (their live "unique" display uses a different path).
    inventory: FrameInventory,
    /// Bumped by every clear, so an insert that straddles one is not counted on top of it.
    generation: u64,
    /// Clears in flight: until they end, the old rows may still be read back.
    clearing: u32,
    /// The owning session has been told saves are failing; a successful save re-arms it.
    save_failure_reported: bool,
}

impl NamedCapture {
    fn new(metadata: CaptureMetadata, owner_role: Option<CaptureRole>, inventory: FrameInventory) -> Self {
        let mut capture = NamedCapture {
            seen_buses: metadata.buses.iter().copied().collect(),
            metadata,
            owner_role,
            inventory,
            generation: 0,
            clearing: 0,
            save_failure_reported: false,
        };
        capture.judge_uploadable();
        capture
    }

    /// The rule `apiclient::ensure_only_can` holds the upload itself to.
    fn judge_uploadable(&mut self) {
        self.metadata.uploadable =
            self.metadata.kind == CaptureKind::Frames && self.inventory.ids().all(|(protocol, _)| protocol == "can");
    }

    fn readable_as(&self, kind: CaptureKind) -> bool {
        self.metadata.kind == kind && self.clearing == 0
    }

    fn record_stored(&mut self, first_us: u64, last_us: u64, count: usize, buses: impl IntoIterator<Item = u8>) {
        if self.metadata.start_time_us.is_none() {
            self.metadata.start_time_us = Some(first_us);
        }
        self.metadata.end_time_us = Some(last_us);
        self.metadata.count += count;
        let prev_len = self.seen_buses.len();
        self.seen_buses.extend(buses);
        if self.seen_buses.len() != prev_len {
            let mut sorted: Vec<u8> = self.seen_buses.iter().copied().collect();
            sorted.sort();
            self.metadata.buses = sorted;
        }
    }

    fn record_frames(&mut self, frames: &[FrameMessage]) {
        let (Some(first), Some(last)) = (frames.first(), frames.last()) else { return };
        self.record_stored(first.timestamp_us, last.timestamp_us, frames.len(), frames.iter().map(|f| f.bus));
        for f in frames {
            self.inventory.record(f);
        }
        self.judge_uploadable();
    }

    fn record_bytes(&mut self, bytes: &[TimestampedByte]) {
        let (Some(first), Some(last)) = (bytes.first(), bytes.last()) else { return };
        self.record_stored(first.timestamp_us, last.timestamp_us, bytes.len(), bytes.iter().map(|b| b.bus));
    }

    fn begin_clear(&mut self) {
        self.metadata.count = 0;
        self.metadata.start_time_us = None;
        self.metadata.end_time_us = None;
        self.metadata.buses = Vec::new();
        self.seen_buses.clear();
        self.inventory.clear();
        self.judge_uploadable();
        self.generation += 1;
        self.clearing += 1;
    }
}

/// Capture registry holding multiple named captures
struct CaptureRegistry {
    /// All captures indexed by ID
    captures: HashMap<String, NamedCapture>,
    /// Capture IDs currently receiving streaming data
    streaming_ids: HashSet<String>,
    /// Capture IDs currently being rendered by UI panels
    active_ids: HashSet<String>,
    /// Last logged streaming state for list_captures (reduces log spam)
    last_logged_streaming_ids: Option<HashSet<String>>,
    /// Last logged capture count for list_captures
    last_logged_capture_count: usize,
}

impl Default for CaptureRegistry {
    fn default() -> Self {
        Self {
            captures: HashMap::new(),
            streaming_ids: HashSet::new(),
            active_ids: HashSet::new(),
            last_logged_streaming_ids: None,
            last_logged_capture_count: 0,
        }
    }
}

/// Global capture registry
static CAPTURE_REGISTRY: Lazy<RwLock<CaptureRegistry>> =
    Lazy::new(|| RwLock::new(CaptureRegistry::default()));

fn registry() -> RwLockReadGuard<'static, CaptureRegistry> {
    CAPTURE_REGISTRY.read().unwrap_or_else(PoisonError::into_inner)
}

fn registry_mut() -> RwLockWriteGuard<'static, CaptureRegistry> {
    CAPTURE_REGISTRY.write().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
thread_local! {
    static CAPTURE_LIST_CHANGES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Every change to the list except an append to a session's own capture, whose
/// count rides the session's frame counts.
fn capture_list_changed() {
    #[cfg(test)]
    CAPTURE_LIST_CHANGES.with(|c| c.set(c.get() + 1));
    crate::ws::dispatch::send_capture_list_changed();
}

// ============================================================================
// Public API - Capture ID Queries
// ============================================================================

/// Check if a given ID corresponds to a known capture.
pub fn is_known_capture(id: &str) -> bool {
    let registry = registry();
    registry.captures.contains_key(id)
}

/// Whether any capture is currently receiving live appends — i.e. a recording is
/// in progress. True independent of whether a UI panel is watching the session,
/// so the wake lock can stay held while an unwatched capture keeps recording.
pub fn has_streaming_captures() -> bool {
    !registry().streaming_ids.is_empty()
}

// ============================================================================
// Public API - Capture Creation & Management
// ============================================================================

/// Create a capture as `session_id`'s own — the one it streams into — and hand back
/// its ID. It becomes the live append target; use `create_session_capture_inactive`
/// for the byte capture beside a framed serial session's frames capture, which fills
/// only if the source also emits raw bytes.
pub fn create_session_capture(session_id: &str, kind: CaptureKind, name: String) -> String {
    create_capture_internal(kind, name, true, Some((session_id, CaptureRole::Stream)))
}

/// The session's own capture of `kind`, back as the live append target, or a new one
/// when it has none — so a source restarted under the same session keeps what it captured.
pub fn resume_session_capture(session_id: &str, kind: CaptureKind) -> String {
    let Some(id) = session_capture_id(session_id, kind) else {
        return create_session_capture(session_id, kind, session_id.to_string());
    };
    registry_mut().streaming_ids.insert(id.clone());
    id
}

/// As `create_session_capture`, but not the live append target.
pub fn create_session_capture_inactive(session_id: &str, kind: CaptureKind, name: String) -> String {
    create_capture_internal(kind, name, false, Some((session_id, CaptureRole::Stream)))
}

/// Create a capture derived from a session's data — a framing result. Owned by the
/// session so it is cleaned up with it, but never "the session's capture", and never
/// the live append target.
pub fn create_derived_capture(session_id: &str, kind: CaptureKind, name: String) -> String {
    create_capture_internal(kind, name, false, Some((session_id, CaptureRole::Derived)))
}

/// Create a capture owned by no session — data that arrived from outside any
/// source, such as bytes handed in over MCP. Nothing streams into it and no
/// session's lifecycle takes it away; it is deleted explicitly or not at all.
pub fn create_standalone_capture(kind: CaptureKind, name: String) -> String {
    create_capture_internal(kind, name, false, None)
}

/// Generate a random 6-character lowercase alphanumeric capture ID.
/// Retries on collision (astronomically unlikely with 36^6 ≈ 2.2 billion possibilities).
fn generate_capture_id(registry: &CaptureRegistry) -> String {
    const CHARSET: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
    loop {
        let random_state = RandomState::new();
        let mut hasher = random_state.build_hasher();
        hasher.write_u64(std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0));
        let hash = hasher.finish();
        let id: String = (0..6)
            .map(|i| {
                let idx = ((hash >> (i * 8)) & 0xFF) as usize % CHARSET.len();
                CHARSET[idx] as char
            })
            .collect();
        if !registry.captures.contains_key(&id) {
            return id;
        }
    }
}

/// Internal helper to create a capture, with optional streaming activation and an
/// owning session. Owner and role are set as the capture is built, so it is never
/// briefly visible as unowned and the row is written to SQLite once.
fn create_capture_internal(
    kind: CaptureKind,
    name: String,
    set_streaming: bool,
    owner: Option<(&str, CaptureRole)>,
) -> String {
    let mut registry = registry_mut();

    let id = generate_capture_id(&registry);

    let created_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    let metadata = CaptureMetadata {
        id: id.clone(),
        kind,
        name: name.clone(),
        count: 0,
        start_time_us: None,
        end_time_us: None,
        created_at,
        is_streaming: false,
        owning_session_id: owner.map(|(session_id, _)| session_id.to_string()),
        persistent: false,
        buses: Vec::new(),
        uploadable: false,
    };

    let capture = NamedCapture::new(metadata.clone(), owner.map(|(_, role)| role), FrameInventory::default());
    registry.captures.insert(id.clone(), capture);

    if set_streaming {
        registry.streaming_ids.insert(id.clone());
    }

    // Drop registry lock before touching SQLite
    drop(registry);

    // Persist initial metadata to SQLite
    if let Err(e) = capture_db::wait(capture_db::save_capture_metadata(&metadata)) {
        tlog!("[CaptureStore] Failed to persist capture metadata: {}", e);
    }

    tlog!(
        "[CaptureStore] Created capture '{}' ({:?}) - '{}' [streaming={}, owner={:?}]",
        id, kind, name, set_streaming, owner
    );
    if let (CaptureKind::Frames, Some((session_id, CaptureRole::Stream))) = (kind, owner) {
        crate::ws::dispatch::follow_new_frame_capture(session_id);
    }
    capture_list_changed();

    id
}

/// List all buffers (returns metadata only, not data).
/// Sets is_streaming=true for the capture currently being streamed to.
pub fn list_captures() -> Vec<CaptureMetadata> {
    let mut registry = registry_mut();

    let current_streaming = registry.streaming_ids.clone();
    let capture_count = registry.captures.len();
    let should_log = Some(&current_streaming) != registry.last_logged_streaming_ids.as_ref()
        || capture_count != registry.last_logged_capture_count;

    if should_log {
        tlog!(
            "[CaptureStore] list_captures - streaming: {:?}, buffers: {}",
            current_streaming,
            capture_count
        );
        for b in registry.captures.values() {
            let is_streaming = current_streaming.contains(&b.metadata.id);
            tlog!(
                "[CaptureStore]   capture '{}' is_streaming: {}",
                b.metadata.id, is_streaming
            );
        }
        registry.last_logged_streaming_ids = Some(current_streaming.clone());
        registry.last_logged_capture_count = capture_count;
    }

    let result: Vec<CaptureMetadata> = registry
        .captures
        .values()
        .map(|b| {
            let mut meta = b.metadata.clone();
            meta.is_streaming = current_streaming.contains(&meta.id);
            meta
        })
        .collect();
    result
}

/// Get metadata for a specific capture.
/// Sets is_streaming=true if this capture is being streamed to.
pub fn get_capture_metadata(id: &str) -> Option<CaptureMetadata> {
    let registry = registry();
    registry.captures.get(id).map(|b| {
        let mut meta = b.metadata.clone();
        meta.is_streaming = registry.streaming_ids.contains(&meta.id);
        meta
    })
}

/// Delete a specific capture.
/// If deleting the active/streaming capture, clears those IDs.
pub fn delete_capture(id: &str) -> Result<(), String> {
    let mut registry = registry_mut();

    registry.active_ids.remove(id);
    registry.streaming_ids.remove(id);

    if registry.captures.remove(id).is_some() {
        // Drop the registry lock before touching SQLite
        drop(registry);
        match capture_db::wait(capture_db::delete_capture_data(id)) {
            // The metadata stays, so the next load lists what is left to delete again.
            Err(e) => tlog!("[CaptureStore] Failed to delete capture data from SQLite: {}", e),
            Ok(()) => {
                if let Err(e) = capture_db::wait(capture_db::delete_capture_metadata(id)) {
                    tlog!("[CaptureStore] Failed to delete capture metadata from SQLite: {}", e);
                }
            }
        }
        tlog!("[CaptureStore] Deleted capture '{}'", id);
        capture_list_changed();
        Ok(())
    } else {
        Err(format!("Capture '{}' not found", id))
    }
}

/// Clear a capture's data without deleting the capture itself.
/// Resets metadata (count, times, buses) so the session can continue
/// writing new frames into the same capture.
/// Also resets the WS frame delivery offset so new frames are sent to subscribers.
pub fn clear_capture(id: &str) -> Result<(), String> {
    let (owning_session, kind) = {
        let mut registry = registry_mut();
        let cap = registry.captures.get_mut(id).ok_or_else(|| format!("Capture '{}' not found", id))?;
        cap.begin_clear();
        (cap.metadata.owning_session_id.clone(), cap.metadata.kind)
    };

    let cleared = capture_db::wait(capture_db::delete_capture_data(id));
    if let Err(e) = &cleared {
        tlog!("[CaptureStore] Failed to clear capture data from SQLite: {}", e);
    }
    capture_db::wait(end_clear(id, kind, cleared.is_ok()));

    // Restart the WS frame delivery offset so new frames arriving into
    // this capture are delivered to subscribers from the beginning.
    if let Some(session_id) = &owning_session {
        crate::ws::dispatch::restart_frame_offset(session_id);
    }

    tlog!("[CaptureStore] Cleared capture '{}'", id);
    capture_list_changed();
    Ok(())
}

/// Lets a cleared capture be read again; one that failed part-way counts what is left.
async fn end_clear(id: &str, kind: CaptureKind, cleared: bool) {
    let left = if cleared { None } else { stored_count(id, kind).await.ok() };
    if let Some(cap) = registry_mut().captures.get_mut(id) {
        cap.clearing -= 1;
        if let Some(left) = left {
            cap.metadata.count = left;
        }
    }
}

async fn stored_count(id: &str, kind: CaptureKind) -> Result<usize, String> {
    match kind {
        CaptureKind::Frames => capture_db::get_frame_count(id).await,
        CaptureKind::Bytes => capture_db::get_bytes_paginated(id, 0, 1).await.map(|(_, total)| total),
    }
}

/// Rename a capture.
/// Updates both the in-memory registry and SQLite metadata.
pub fn rename_capture(id: &str, new_name: &str) -> Result<CaptureMetadata, String> {
    let mut registry = registry_mut();
    let cap = registry.captures.get_mut(id)
        .ok_or_else(|| format!("Capture '{}' not found", id))?;

    cap.metadata.name = new_name.to_string();
    let meta = cap.metadata.clone();

    // Drop registry lock before touching SQLite
    drop(registry);

    if let Err(e) = capture_db::wait(capture_db::update_capture_name(id, new_name)) {
        tlog!("[CaptureStore] Failed to persist capture rename: {}", e);
    }

    tlog!("[CaptureStore] Renamed capture '{}' to '{}'", id, new_name);
    capture_list_changed();
    Ok(meta)
}

/// Set a capture's persistent flag.
/// Persistent captures survive app restart when 'clear captures on start' is enabled.
pub fn set_capture_persistent(id: &str, persistent: bool) -> Result<CaptureMetadata, String> {
    let mut registry = registry_mut();
    let cap = registry.captures.get_mut(id)
        .ok_or_else(|| format!("Capture '{}' not found", id))?;

    cap.metadata.persistent = persistent;
    let meta = cap.metadata.clone();

    // Drop registry lock before touching SQLite
    drop(registry);

    if let Err(e) = capture_db::wait(capture_db::update_capture_persistent(id, persistent)) {
        tlog!("[CaptureStore] Failed to persist capture persistent flag: {}", e);
    }

    tlog!("[CaptureStore] Set capture '{}' persistent={}", id, persistent);
    capture_list_changed();
    Ok(meta)
}

/// Hydrate the in-memory capture registry from persisted SQLite metadata.
/// Called on startup when `clear_captures_on_start` is false.
/// Verifies that data actually exists in SQLite for each metadata entry.
pub fn hydrate_from_db() {
    let metadata_rows = match capture_db::wait(capture_db::load_all_capture_metadata()) {
        Ok(rows) => rows,
        Err(e) => {
            tlog!("[CaptureStore] Failed to load capture metadata from DB: {}", e);
            return;
        }
    };

    if metadata_rows.is_empty() {
        tlog!("[CaptureStore] No persisted capture metadata to hydrate");
        return;
    }

    let mut registry = registry_mut();
    let mut hydrated = 0u32;

    for meta in metadata_rows {
        let count = match capture_db::wait(stored_count(&meta.id, meta.kind)) {
            Err(e) => {
                tlog!("[CaptureStore] Skipping capture '{}' this run — its count failed: {}", meta.id, e);
                continue;
            }
            Ok(0) => {
                tlog!("[CaptureStore] Skipping metadata for '{}' — no data in SQLite", meta.id);
                let _ = capture_db::wait(capture_db::delete_capture_metadata(&meta.id));
                continue;
            }
            Ok(count) => count,
        };
        let inventory = match meta.kind {
            CaptureKind::Bytes => FrameInventory::default(),
            CaptureKind::Frames => match capture_db::wait(capture_db::get_frame_info(&meta.id)) {
                Ok(rows) => FrameInventory::from_stored(rows),
                Err(e) => {
                    tlog!("[CaptureStore] Skipping capture '{}' this run — its frame ids failed: {}", meta.id, e);
                    continue;
                }
            },
        };

        // Auto-orphan captures whose owning session no longer exists.
        // On app restart, sessions are gone from memory but the DB still
        // records them as owners — without this, the capture is stranded
        // (not in any session's list, not in list_orphaned_captures).
        let had_stale_owner = meta.owning_session_id.is_some();

        // Backfill buses from DB if not already populated
        let mut buses = meta.buses.clone();
        if buses.is_empty() {
            if let Ok(db_buses) = capture_db::wait(capture_db::get_distinct_buses(&meta.id, meta.kind)) {
                buses = db_buses;
            }
        }

        if had_stale_owner {
            tlog!(
                "[CaptureStore] Auto-orphaning capture '{}' (stale owning_session_id={:?} from previous run)",
                meta.id, meta.owning_session_id
            );
        }

        tlog!(
            "[CaptureStore] Hydrating capture '{}' ({:?}, '{}', {} items, buses: {:?})",
            meta.id, meta.kind, meta.name, count, buses
        );

        let capture = NamedCapture::new(
            CaptureMetadata {
                count,
                is_streaming: false,
                owning_session_id: None, // always orphan on startup
                buses: buses.clone(),
                ..meta
            },
            None, // no owner, so no role
            inventory,
        );

        // Persist if we changed anything (backfilled buses or orphaned)
        if !buses.is_empty() || had_stale_owner {
            let _ = capture_db::wait(capture_db::save_capture_metadata(&capture.metadata));
        }

        registry.captures.insert(capture.metadata.id.clone(), capture);
        hydrated += 1;
    }

    tlog!("[CaptureStore] Hydrated {} capture(s) from SQLite", hydrated);
}

// ============================================================================
// Public API - Session Ownership
// ============================================================================

/// Assign an existing capture to a session — it is only reachable through this session
/// until orphaned. `role` says whether it is the session's own (a replay source binding
/// the capture it plays back) or merely derived from it; the role is required precisely
/// so the choice cannot be made by omission.
pub fn set_capture_owner(
    capture_id: &str,
    session_id: &str,
    role: CaptureRole,
) -> Result<(), String> {
    let meta = {
        let mut registry = registry_mut();
        if let Some(cap) = registry.captures.get_mut(capture_id) {
            cap.metadata.owning_session_id = Some(session_id.to_string());
            cap.owner_role = Some(role);
            tlog!(
                "[CaptureStore] Assigned capture '{}' to session '{}' as {:?}",
                capture_id, session_id, role
            );
            Some(cap.metadata.clone())
        } else {
            None
        }
    };

    match meta {
        Some(m) => {
            if let Err(e) = capture_db::wait(capture_db::save_capture_metadata(&m)) {
                tlog!("[CaptureStore] Failed to persist capture owner: {}", e);
            }
            capture_list_changed();
            Ok(())
        }
        None => Err(format!("Capture '{}' not found", capture_id)),
    }
}

/// Info about an orphaned capture for event emission
#[derive(Clone, Debug, Serialize)]
pub struct OrphanedCaptureInfo {
    pub capture_id: String,
    pub name: String,
    pub kind: CaptureKind,
    pub count: usize,
}

/// Orphan all buffers owned by a specific session.
/// Called when a session is destroyed or restarted.
/// Returns list of orphaned capture info for event emission.
pub fn orphan_captures_for_session(session_id: &str) -> Vec<OrphanedCaptureInfo> {
    let (orphaned, metas_to_persist) = {
        let mut registry = registry_mut();
        let mut orphaned = Vec::new();
        let mut metas = Vec::new();

        for cap in registry.captures.values_mut() {
            if cap.metadata.owning_session_id.as_deref() == Some(session_id) {
                cap.metadata.owning_session_id = None;
                cap.owner_role = None;
                orphaned.push(OrphanedCaptureInfo {
                    capture_id: cap.metadata.id.clone(),
                    name: cap.metadata.name.clone(),
                    kind: cap.metadata.kind,
                    count: cap.metadata.count,
                });
                metas.push(cap.metadata.clone());
            }
        }

        (orphaned, metas)
    };

    // Persist ownership changes outside the registry lock
    for meta in &metas_to_persist {
        if let Err(e) = capture_db::wait(capture_db::save_capture_metadata(meta)) {
            tlog!("[CaptureStore] Failed to persist orphan for '{}': {}", meta.id, e);
        }
    }

    if !orphaned.is_empty() {
        tlog!(
            "[CaptureStore] Orphaned {} capture(s) for session '{}': {:?}",
            orphaned.len(),
            session_id,
            orphaned.iter().map(|o| &o.capture_id).collect::<Vec<_>>()
        );
        capture_list_changed();
    }

    orphaned
}

/// Next unique "{base}_{n}" capture name — n is the highest existing such suffix + 1.
/// Gives each per-app "Leave session" snapshot a distinct, sortable name.
pub fn next_indexed_name(base: &str) -> String {
    let prefix = format!("{}_", base);
    let max_n = registry()
        .captures
        .values()
        .filter_map(|b| b.metadata.name.strip_prefix(prefix.as_str()))
        .filter_map(|suffix| suffix.parse::<u32>().ok())
        .max()
        .unwrap_or(0);
    format!("{}_{}", base, max_n + 1)
}

/// Whether this capture is `session_id`'s own — owned by it *and* held as a stream
/// target rather than as a derived result. Ownership alone is the wrong test: a raw
/// serial session owns the Frames capture client-side framing derived from its bytes,
/// but never streamed a frame into it. See docs/capture-flow.md § Registry state.
fn is_session_stream(capture: &NamedCapture, session_id: &str) -> bool {
    capture.metadata.owning_session_id.as_deref() == Some(session_id)
        && capture.owner_role == Some(CaptureRole::Stream)
}

/// Whether `capture_id` is a capture derived from `session_id`'s data rather than the
/// session's own. Framing may clear and refill one of these; doing that to the
/// session's own capture would destroy what it is still recording.
pub fn is_derived_capture(capture_id: &str, session_id: &str) -> bool {
    registry().captures.get(capture_id).is_some_and(|c| {
        c.metadata.owning_session_id.as_deref() == Some(session_id)
            && c.owner_role == Some(CaptureRole::Derived)
    })
}

/// The capture of `kind` that `session_id` streams into, if one exists. A session has
/// at most one of each kind, so this identifies it uniquely.
fn session_capture_id(session_id: &str, kind: CaptureKind) -> Option<String> {
    registry()
        .captures
        .values()
        .find(|b| is_session_stream(b, session_id) && b.metadata.kind == kind)
        .map(|b| b.metadata.id.clone())
}

/// Whether any capture names this session as its owner, as an import's does.
pub fn is_session_owner(session_id: &str) -> bool {
    let registry = registry();
    registry
        .captures
        .values()
        .any(|c| c.metadata.owning_session_id.as_deref() == Some(session_id))
}

/// Get the frame capture ID for a session, if one exists.
pub fn get_session_frame_capture_id(session_id: &str) -> Option<String> {
    session_capture_id(session_id, CaptureKind::Frames)
}

/// Get the byte capture ID for a session, if one exists.
pub fn get_session_bytes_capture_id(session_id: &str) -> Option<String> {
    session_capture_id(session_id, CaptureKind::Bytes)
}

/// The session's own capture and its kind, frames first. A session that streams both
/// (framed serial with raw bytes alongside) is a frames session; one that streams only
/// bytes reports bytes, which is what tells a joining app it is looking at a serial
/// link rather than a CAN one.
pub fn get_session_capture(session_id: &str) -> Option<(String, CaptureKind)> {
    let registry = registry();
    let mut bytes = None;
    for capture in registry.captures.values() {
        if !is_session_stream(capture, session_id) {
            continue;
        }
        match capture.metadata.kind {
            CaptureKind::Frames => return Some((capture.metadata.id.clone(), CaptureKind::Frames)),
            CaptureKind::Bytes => bytes = Some(capture.metadata.id.clone()),
        }
    }
    bytes.map(|id| (id, CaptureKind::Bytes))
}

/// Append frames to this session's frame capture.
/// Resolves the capture by finding the capture owned by session_id with
/// capture kind == Frames. No-op if session has no frame capture.
pub async fn append_frames_to_session(session_id: &str, new_frames: Vec<FrameMessage>) {
    if new_frames.is_empty() { return; }
    crate::io_test::tap_test_frames(session_id, &new_frames);
    crate::uds::tap::hand_over(session_id, &new_frames);
    store_session_frames(session_id, new_frames).await;
}

async fn store_session_frames(session_id: &str, new_frames: Vec<FrameMessage>) {
    let capture_id = get_session_frame_capture_id(session_id);
    if let Some(id) = capture_id {
        append_frames_to_capture(&id, new_frames).await;
    } else {
        tlog!("[CaptureStore] WARN: append_frames_to_session('{}') — no frame capture found for session (dropped {} frames)", session_id, new_frames.len());
    }
}

/// Append raw bytes to this session's byte capture.
/// Resolves the capture by finding the capture owned by session_id with
/// capture kind == Bytes. No-op if session has no byte capture.
pub async fn append_raw_bytes_to_session(session_id: &str, new_bytes: Vec<TimestampedByte>) {
    if new_bytes.is_empty() { return; }
    if let Some(id) = get_session_bytes_capture_id(session_id) {
        append_raw_bytes_to_capture(&id, new_bytes).await;
    }
}

/// Appends to a session's frame capture in the order frames are handed over, batching
/// what queues meanwhile, for a sync caller that must not wait on the database.
///
/// Test Pattern frames reach their taps on hand-over, so a run's replies never wait
/// behind a slow insert.
pub struct SessionAppender {
    session_id: String,
    frames: tokio::sync::mpsc::UnboundedSender<Vec<FrameMessage>>,
    task: tokio::task::JoinHandle<()>,
}

impl SessionAppender {
    /// `stored` runs after each append with `true`, and with `false` each
    /// `IDLE_TICK` nothing arrives.
    pub fn spawn(session_id: String, mut stored: impl FnMut(&str, bool) + Send + 'static) -> Self {
        const IDLE_TICK: std::time::Duration = std::time::Duration::from_millis(100);
        let (frames, mut queued) = tokio::sync::mpsc::unbounded_channel::<Vec<FrameMessage>>();
        let task = tokio::spawn({
            let session_id = session_id.clone();
            async move {
                loop {
                    match tokio::time::timeout(IDLE_TICK, queued.recv()).await {
                        Ok(Some(mut batch)) => {
                            while let Ok(more) = queued.try_recv() {
                                batch.extend(more);
                            }
                            store_session_frames(&session_id, batch).await;
                            stored(&session_id, true);
                        }
                        Ok(None) => break,
                        Err(_) => stored(&session_id, false),
                    }
                }
            }
        });
        Self { session_id, frames, task }
    }

    pub fn append(&self, frames: Vec<FrameMessage>) {
        if frames.is_empty() {
            return;
        }
        crate::io_test::tap_test_frames(&self.session_id, &frames);
        crate::uds::tap::hand_over(&self.session_id, &frames);
        let _ = self.frames.send(frames);
    }

    /// Returns once everything handed over is stored.
    pub async fn finish(self) {
        drop(self.frames);
        let _ = self.task.await;
    }
}

/// Finalize all streaming captures owned by this session.
/// Removes them from streaming_ids, persists final metadata.
pub fn finalize_session_captures(session_id: &str) -> Vec<CaptureMetadata> {
    let mut registry = registry_mut();

    let owned: Vec<String> = {
        let streaming = &registry.streaming_ids;
        registry.captures.values()
            .filter(|b| b.metadata.owning_session_id.as_deref() == Some(session_id)
                     && streaming.contains(&b.metadata.id))
            .map(|b| b.metadata.id.clone())
            .collect()
    };

    let mut finalized = Vec::new();
    for id in &owned {
        registry.streaming_ids.remove(id);
        if let Some(cap) = registry.captures.get(id) {
            let meta = cap.metadata.clone();
            tlog!("[CaptureStore] Finalized capture '{}' with {} items", id, meta.count);
            finalized.push(meta);
        }
    }

    drop(registry);

    for meta in &finalized {
        if let Err(e) = capture_db::wait(capture_db::save_capture_metadata(meta)) {
            tlog!("[CaptureStore] Failed to persist finalized capture metadata: {}", e);
        }
    }
    if !finalized.is_empty() {
        capture_list_changed();
    }

    finalized
}

/// Mark a capture as being rendered by a UI panel.
pub fn mark_capture_active(capture_id: &str) -> Result<(), String> {
    let mut registry = registry_mut();
    if registry.captures.contains_key(capture_id) {
        registry.active_ids.insert(capture_id.to_string());
        tlog!("[CaptureStore] Marked capture active: {}", capture_id);
        Ok(())
    } else {
        Err(format!("Capture '{}' not found", capture_id))
    }
}

/// List only orphaned buffers (no owning session).
/// These are available for standalone selection.
pub fn list_orphaned_captures() -> Vec<CaptureMetadata> {
    let registry = registry();

    registry
        .captures
        .values()
        .filter(|b| b.metadata.owning_session_id.is_none())
        .map(|b| {
            let mut meta = b.metadata.clone();
            meta.is_streaming = registry.streaming_ids.contains(&meta.id);
            meta
        })
        .collect()
}

/// Create a copy of a capture for an app that is detaching.
/// The copy is orphaned (no owning session) and available for standalone use.
/// Returns the new capture ID.
pub fn copy_capture(source_capture_id: &str, new_name: String) -> Result<String, String> {
    let (source_metadata, inventory, id) = {
        let registry = registry();
        let source = registry
            .captures
            .get(source_capture_id)
            .ok_or_else(|| format!("Capture '{}' not found", source_capture_id))?;
        (source.metadata.clone(), source.inventory.clone(), generate_capture_id(&registry))
    };

    // Listed only once the copy is whole; a crash part-way leaves rows with no
    // metadata, which the next sweep removes.
    let count = match capture_db::wait(capture_db::copy_capture_data(source_capture_id, &id)) {
        Ok(count) => count,
        Err(e) => {
            if let Err(e) = capture_db::wait(capture_db::delete_capture_data(&id)) {
                tlog!("[CaptureStore] Failed to remove a failed copy's rows: {}", e);
            }
            return Err(e);
        }
    };

    let created_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let metadata = CaptureMetadata {
        id: id.clone(),
        kind: source_metadata.kind,
        name: new_name.clone(),
        count,
        start_time_us: source_metadata.start_time_us,
        end_time_us: source_metadata.end_time_us,
        created_at,
        is_streaming: false,
        owning_session_id: None,
        persistent: false,
        buses: source_metadata.buses,
        uploadable: false,
    };
    if let Err(e) = capture_db::wait(capture_db::save_capture_metadata(&metadata)) {
        tlog!("[CaptureStore] Failed to persist copied capture metadata: {}", e);
    }
    // A snapshot belongs to nobody — it is handed to a detaching app to review.
    registry_mut().captures.insert(id.clone(), NamedCapture::new(metadata, None, inventory));

    tlog!(
        "[CaptureStore] Copied capture '{}' -> '{}' ('{}', {} items)",
        source_capture_id, id, new_name, count
    );
    capture_list_changed();

    Ok(id)
}

// ============================================================================
// Public API - Data Access (Frame Captures)
// ============================================================================

/// Append frames to a specific capture by ID.
/// Silently returns if capture doesn't exist or is not a frame capture.
/// Only used by framing.rs which is desktop-only.
#[cfg(not(target_os = "ios"))]
pub async fn append_frames_to_capture(capture_id: &str, new_frames: Vec<FrameMessage>) {
    if new_frames.is_empty() {
        return;
    }
    let Some(target) = append_target(capture_id, CaptureKind::Frames) else { return };
    let stored = capture_db::insert_frames(capture_id, &new_frames).await;
    target.record(stored, new_frames.len(), "frames", |cap| cap.record_frames(&new_frames));
}

/// Clear a frame capture and refill it with new frames.
/// Used during live framing to reuse the same capture ID instead of creating new ones.
/// Silently returns if capture doesn't exist or is not a frame capture.
/// Only used by framing.rs which is desktop-only.
#[cfg(not(target_os = "ios"))]
pub async fn clear_and_refill_capture(capture_id: &str, new_frames: Vec<FrameMessage>) {
    match registry_mut().captures.get_mut(capture_id) {
        Some(cap) if cap.metadata.kind == CaptureKind::Frames => cap.begin_clear(),
        _ => return,
    }
    let refilled = capture_db::clear_and_refill(capture_id, &new_frames).await;
    match &refilled {
        Ok(()) => {
            if let Some(cap) = registry_mut().captures.get_mut(capture_id) {
                cap.record_frames(&new_frames);
            }
            tlog!(
                "[CaptureStore] Refilled capture '{}' with {} frames",
                capture_id, new_frames.len()
            );
        }
        Err(e) => tlog!("[CaptureStore] Failed to clear and refill capture '{}': {}", capture_id, e),
    }
    end_clear(capture_id, CaptureKind::Frames, refilled.is_ok()).await;
}

/// The capture an append is for, as it was before the insert.
struct AppendTarget<'a> {
    id: &'a str,
    generation: u64,
    owner: Option<String>,
}

fn append_target(id: &str, kind: CaptureKind) -> Option<AppendTarget<'_>> {
    let registry = registry();
    let cap = registry.captures.get(id).filter(|cap| cap.metadata.kind == kind)?;
    Some(AppendTarget { id, generation: cap.generation, owner: cap.metadata.owning_session_id.clone() })
}

impl AppendTarget<'_> {
    fn first_failure(&self) -> bool {
        registry_mut()
            .captures
            .get_mut(self.id)
            .is_some_and(|cap| !std::mem::replace(&mut cap.save_failure_reported, true))
    }

    /// Counts what the insert stored, unless a clear began meanwhile; the first failure
    /// since the last success is the owning session's error.
    fn record(self, stored: Result<(), String>, len: usize, what: &str, count: impl FnOnce(&mut NamedCapture)) {
        if let Err(e) = stored {
            tlog!("[CaptureStore] Failed to insert {} {} to capture '{}': {}", len, what, self.id, e);
            if let Some(session_id) = self.owner.as_deref().filter(|_| self.first_failure()) {
                crate::io::emit_session_error(session_id, format!("Capture saves failing: {e} ({len} {what} not saved)"));
            }
            return;
        }
        if let Some(cap) = registry_mut().captures.get_mut(self.id) {
            cap.save_failure_reported = false;
            if cap.generation == self.generation {
                count(cap);
            }
        }
        if self.owner.is_none() {
            capture_list_changed();
        }
    }
}

/// Get frames from a specific capture.
/// Returns None if capture doesn't exist or is not a frame capture.
pub async fn get_capture_frames(id: &str) -> Result<Option<Vec<FrameMessage>>, String> {
    if !is_frame_capture(id) {
        return Ok(None);
    }
    capture_db::get_all_frames(id).await.map(Some)
}

/// The newest frame per identity in a frame capture. See `capture_db::get_latest_frames`.
pub async fn get_capture_latest_frames(id: &str) -> Result<Option<Vec<FrameMessage>>, String> {
    if !is_frame_capture(id) {
        return Ok(None);
    }
    capture_db::get_latest_frames(id).await.map(Some)
}

fn is_frame_capture(id: &str) -> bool {
    registry().captures.get(id).is_some_and(|b| b.readable_as(CaptureKind::Frames))
}

/// Get a page of frames from a specific capture.
/// Returns (frames, buffer_indices, total_count).
pub async fn get_capture_frames_paginated(
    id: &str,
    offset: usize,
    limit: usize,
) -> Result<(Vec<FrameMessage>, Vec<usize>, usize), String> {
    let total = {
        let registry = registry();
        match registry.captures.get(id) {
            Some(b) if b.readable_as(CaptureKind::Frames) => b.metadata.count,
            _ => return Ok((Vec::new(), Vec::new(), 0)),
        }
    };

    if offset >= total {
        return Ok((Vec::new(), Vec::new(), total));
    }

    let (frames, rowids) = capture_db::get_frames_paginated(id, offset, limit).await?;
    Ok((frames, rowids.into_iter().map(|r| r as usize).collect(), total))
}

/// Get a page of frames filtered by selected IDs.
/// Returns (frames, buffer_indices, total_filtered_count).
pub async fn get_capture_frames_paginated_filtered(
    id: &str,
    offset: usize,
    limit: usize,
    selection: &FrameSelection,
) -> Result<(Vec<FrameMessage>, Vec<usize>, usize), String> {
    if !is_frame_capture(id) {
        return Ok((Vec::new(), Vec::new(), 0));
    }

    if selection.is_empty() {
        return get_capture_frames_paginated(id, offset, limit).await;
    }

    let (frames, rowids, total) = capture_db::get_frames_paginated_filtered(id, offset, limit, selection).await?;
    Ok((frames, rowids.into_iter().map(|r| r as usize).collect(), total))
}

/// Response from tail fetch operation
#[derive(Clone, Debug, serde::Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct TailResponse {
    pub frames: Vec<FrameMessage>,
    /// 1-based original capture position (rowid) for each frame, parallel to `frames`.
    pub capture_indices: Vec<usize>,
    pub total_filtered_count: usize,
    pub capture_end_time_us: Option<u64>,
}

impl TailResponse {
    fn empty() -> Self {
        TailResponse {
            frames: Vec::new(),
            capture_indices: Vec::new(),
            total_filtered_count: 0,
            capture_end_time_us: None,
        }
    }
}

/// Get the most recent N frames from a capture, optionally filtered by frame IDs.
/// Returns the frames in chronological order (oldest first) for display.
pub async fn get_capture_frames_tail(id: &str, limit: usize, selection: &FrameSelection) -> Result<TailResponse, String> {
    // The registry tracks the count, the end time and the distinct frame ids for every
    // capture. The live view refetches this on each frame-count signal, so answering from
    // RAM keeps a COUNT(*) and a MAX() scan of the whole capture off that path.
    let (total, end_time_us, covers_everything) = {
        let registry = registry();
        match registry.captures.get(id) {
            Some(b) if b.readable_as(CaptureKind::Frames) => {
                // Discovery auto-selects every id it discovers, so the common case is a
                // selection that excludes nothing. Recognising that takes the cheap path
                // instead of filtering by every id in the capture.
                let covers = selection.covers(b.inventory.ids());
                (b.metadata.count, b.metadata.end_time_us, covers)
            }
            _ => return Ok(TailResponse::empty()),
        }
    };

    let (frames, rowids, total_filtered_count) = if selection.is_empty() || covers_everything {
        capture_db::get_frames_tail_rows(id, limit).await.map(|(frames, rowids)| (frames, rowids, total))?
    } else {
        capture_db::get_frames_tail_filtered(id, limit, selection).await?
    };
    Ok(TailResponse {
        frames,
        capture_indices: rowids.into_iter().map(|r| r as usize).collect(),
        total_filtered_count,
        capture_end_time_us: end_time_us,
    })
}

/// Get unique frame IDs and their metadata from a capture.
pub async fn get_capture_frame_info(id: &str) -> Result<Vec<CaptureFrameInfo>, String> {
    if !is_frame_capture(id) {
        return Ok(Vec::new());
    }
    capture_db::get_frame_info(id).await
}

/// Find the offset for a given timestamp in a capture.
pub async fn find_capture_offset_for_timestamp(
    id: &str,
    target_time_us: u64,
    selection: &FrameSelection,
) -> Result<usize, String> {
    if !is_frame_capture(id) {
        return Ok(0);
    }
    capture_db::find_offset_for_timestamp(id, target_time_us, selection).await
}

// ============================================================================
// Public API - Data Access (Byte Captures)
// ============================================================================

/// Append raw bytes to a specific capture by ID.
/// Silently returns if capture doesn't exist or is not a byte capture.
pub async fn append_raw_bytes_to_capture(capture_id: &str, new_bytes: Vec<TimestampedByte>) {
    if new_bytes.is_empty() {
        return;
    }
    let Some(target) = append_target(capture_id, CaptureKind::Bytes) else { return };
    let stored = capture_db::insert_bytes(capture_id, &new_bytes).await;
    target.record(stored, new_bytes.len(), "bytes", |cap| cap.record_bytes(&new_bytes));
}

/// Get raw bytes from a specific capture.
/// Returns None if capture doesn't exist or is not a byte capture.
pub async fn get_capture_bytes(id: &str) -> Result<Option<Vec<TimestampedByte>>, String> {
    if !is_byte_capture(id) {
        return Ok(None);
    }
    capture_db::get_all_bytes(id).await.map(Some)
}

/// Whether `id` names a capture that holds bytes. Byte queries return empty rather
/// than erroring for a frames capture, so every one of them checks first.
fn is_byte_capture(id: &str) -> bool {
    registry().captures.get(id).is_some_and(|b| b.readable_as(CaptureKind::Bytes))
}

/// Get a page of bytes from a specific capture.
/// Returns (bytes, total_count).
pub async fn get_capture_bytes_paginated(id: &str, offset: usize, limit: usize) -> Result<(Vec<TimestampedByte>, usize), String> {
    if !is_byte_capture(id) {
        return Ok((Vec::new(), 0));
    }
    capture_db::get_bytes_paginated(id, offset, limit).await
}

/// Get the last `limit` bytes from a specific capture, oldest first.
/// The caller takes the total from `get_capture_count`, which is O(1).
pub async fn get_capture_bytes_tail(id: &str, limit: usize) -> Result<Vec<TimestampedByte>, String> {
    if !is_byte_capture(id) {
        return Ok(Vec::new());
    }
    capture_db::get_bytes_tail_rows(id, limit).await
}

/// Find the byte offset for a given timestamp in a specific byte capture.
pub async fn find_capture_bytes_offset_for_timestamp_by_id(capture_id: &str, target_time_us: u64) -> Result<usize, String> {
    if !is_byte_capture(capture_id) {
        return Ok(0);
    }
    capture_db::find_bytes_offset_for_timestamp(capture_id, target_time_us).await
}

// ============================================================================
// Public API - Utility Functions
// ============================================================================

/// Check if any capture has data.
pub fn has_any_data() -> bool {
    let registry = registry();
    registry.captures.values().any(|b| b.metadata.count > 0)
}

/// Get the count for a specific capture.
pub fn get_capture_count(id: &str) -> usize {
    let registry = registry();
    registry.captures.get(id).map(|b| b.metadata.count).unwrap_or(0)
}

/// Distinct (protocol, frame_id) count in this capture. O(1).
pub fn get_capture_unique_count(id: &str) -> usize {
    let registry = registry();
    registry
        .captures
        .get(id)
        .map(|b| b.inventory.len())
        .unwrap_or(0)
}

/// The capture's inventory rows that changed since the last take, or all of them.
pub fn take_frame_inventory(id: &str, everything: bool) -> Vec<CaptureFrameInfo> {
    let mut registry = registry_mut();
    registry
        .captures
        .get_mut(id)
        .map(|b| b.inventory.take_unsent(everything))
        .unwrap_or_default()
}

/// Get the kind of a specific capture.
pub fn get_capture_kind(id: &str) -> Option<CaptureKind> {
    let registry = registry();
    registry.captures.get(id).map(|b| b.metadata.kind)
}


#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::capture_db::wait;
    use wiretap_analysis::source::ProtocolFrames;

    fn groups(entries: &[(&str, &[u32])]) -> Vec<ProtocolFrames> {
        entries.iter().map(|(protocol, ids)| ProtocolFrames::ids(*protocol, ids.to_vec())).collect()
    }

    /// A capture with no owning session — what MCP ingest creates — is owned by
    /// nothing, so no session's lifecycle can take it away. (The byte round-trip
    /// itself is `capture_db`'s; the store holds only metadata.)
    #[test]
    fn a_standalone_capture_is_owned_by_no_session() {
        let id = create_standalone_capture(CaptureKind::Bytes, "ingest test".to_string());
        assert_eq!(get_capture_kind(&id), Some(CaptureKind::Bytes));
        let listed = list_captures();
        let entry = listed.iter().find(|c| c.id == id).expect("capture is listed");
        assert!(entry.owning_session_id.is_none());
        assert!(!entry.is_streaming, "nothing streams into an ingested capture");
    }

    #[test]
    fn only_a_frame_capture_of_nothing_but_can_is_uploadable() {
        let _db = crate::capture_db::use_own_database();
        let uploadable = |id: &str| list_captures().into_iter().find(|c| c.id == id).unwrap().uploadable;
        let frame = |protocol: &str| FrameMessage { protocol: protocol.into(), timestamp_us: 1, ..Default::default() };

        let id = create_standalone_capture(CaptureKind::Frames, "mixed".to_string());
        wait(append_frames_to_capture(&id, vec![frame("can")]));
        assert!(uploadable(&id));

        wait(append_frames_to_capture(&id, vec![frame("modbus")]));
        assert!(!uploadable(&id), "a Modbus frame in it");
        assert!(!uploadable(&copy_capture(&id, "copy".to_string()).unwrap()), "nor its copy");

        registry_mut().captures.remove(&id);
        hydrate_from_db();
        assert!(!uploadable(&id), "nor after a restart");

        clear_capture(&id).unwrap();
        wait(append_frames_to_capture(&id, vec![frame("can")]));
        assert!(uploadable(&id), "cleared of the Modbus frame");

        let bytes = create_standalone_capture(CaptureKind::Bytes, "bytes".to_string());
        assert!(!uploadable(&bytes));
    }

    #[test]
    fn a_copy_keeps_the_frame_ids_its_source_saw() {
        let _db = crate::capture_db::use_own_database();
        let source = create_standalone_capture(CaptureKind::Frames, "copied".to_string());
        let frame = |frame_id| FrameMessage {
            protocol: "can".into(),
            timestamp_us: 1,
            frame_id,
            bus: 0,
            dlc: 0,
            bytes: Vec::new(),
            is_extended: false,
            is_fd: false,
            source_address: None,
            incomplete: None,
            direction: None,
            ..Default::default()
        };
        wait(append_frames_to_capture(&source, vec![frame(0x100), frame(0x101), frame(0x100)]));

        let copy = copy_capture(&source, "copy".to_string()).unwrap();
        assert_eq!(get_capture_unique_count(&copy), 2);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn every_change_to_the_list_is_pushed_but_a_session_append() {
        let _db = crate::capture_db::use_own_store(crate::capture_db::scratch_store().await);
        let pushed = || CAPTURE_LIST_CHANGES.with(std::cell::Cell::get);
        let pushes = |change: &mut dyn FnMut()| {
            let before = pushed();
            change();
            pushed() - before
        };
        let frame = FrameMessage {
            protocol: "can".into(),
            timestamp_us: 1,
            frame_id: 0x100,
            bus: 0,
            dlc: 0,
            bytes: Vec::new(),
            is_extended: false,
            is_fd: false,
            source_address: None,
            incomplete: None,
            direction: None,
            ..Default::default()
        };
        let session = "f_capture_list_pushes";

        let mut id = String::new();
        assert_eq!(pushes(&mut || id = create_standalone_capture(CaptureKind::Frames, "pushed".into())), 1);
        assert_eq!(pushes(&mut || { rename_capture(&id, "renamed").unwrap(); }), 1);
        assert_eq!(pushes(&mut || { set_capture_persistent(&id, true).unwrap(); }), 1);
        let before = pushed();
        append_frames_to_capture(&id, vec![frame.clone()]).await;
        assert_eq!(pushed() - before, 1);
        let mut copy = String::new();
        assert_eq!(pushes(&mut || copy = copy_capture(&id, "copy".into()).unwrap()), 1);
        assert_eq!(pushes(&mut || clear_capture(&id).unwrap()), 1);

        let mut streamed = String::new();
        assert_eq!(pushes(&mut || streamed = create_session_capture(session, CaptureKind::Frames, "s".into())), 1);
        let before = pushed();
        append_frames_to_session(session, vec![frame.clone()]).await;
        assert_eq!(pushed() - before, 0);
        assert_eq!(pushes(&mut || { finalize_session_captures(session); }), 1);
        assert_eq!(pushes(&mut || { orphan_captures_for_session(session); }), 1);
        assert_eq!(pushes(&mut || set_capture_owner(&streamed, session, CaptureRole::Stream).unwrap()), 1);

        for capture in [id, copy, streamed] {
            assert_eq!(pushes(&mut || delete_capture(&capture).unwrap()), 1);
        }
    }

    /// A raw serial session streams bytes, and client-side framing derives a Frames
    /// capture that it assigns to the same session. Picking by ownership finds that
    /// derived capture and the session gets replayed as frames instead of suspended,
    /// which is what dropped Discovery out of its serial view on stop.
    #[test]
    fn a_derived_frame_capture_is_not_the_session_stream_target() {
        let session = "test_session_streaming_only";
        let streamed = create_session_capture(session, CaptureKind::Bytes, "raw serial".into());
        let derived = create_derived_capture(session, CaptureKind::Frames, "Framed from raw".into());

        assert_eq!(get_session_frame_capture_id(session), None);
        assert_eq!(get_session_capture(session), Some((streamed, CaptureKind::Bytes)));
        // ...and framing may refill that one, having not been told it is the session's.
        assert!(is_derived_capture(&derived, session));
    }

    /// The role outlives the streaming set, so the answer does not change under the
    /// caller when a session stops — which is what forced `stop_and_switch_to_capture`
    /// to read the capture before `stop()` and made the ordering load-bearing.
    #[test]
    fn stopping_does_not_change_the_session_capture() {
        let session = "test_session_finalise";
        let streamed = create_session_capture(session, CaptureKind::Frames, "can".into());
        assert_eq!(get_session_frame_capture_id(session), Some(streamed.clone()));

        finalize_session_captures(session);

        assert_eq!(get_session_frame_capture_id(session), Some(streamed));
    }

    #[test]
    fn a_restarted_source_streams_on_into_the_capture_it_had() {
        let session = "test_session_resume";
        let first = resume_session_capture(session, CaptureKind::Frames);
        finalize_session_captures(session);

        let again = resume_session_capture(session, CaptureKind::Frames);

        assert_eq!(again, first);
        assert!(get_capture_metadata(&first).is_some_and(|m| m.is_streaming));
        delete_capture(&first).unwrap();
    }

    /// A replay session adopts an orphaned capture it did not create. Owning it is not
    /// enough — without the Stream role it would still answer None and WS dispatch
    /// would send nothing.
    #[test]
    fn an_adopted_capture_becomes_the_session_capture() {
        let recorder = "test_session_recorder";
        let replay = "test_session_adopt";
        let existing = create_session_capture(recorder, CaptureKind::Frames, "recording".into());
        orphan_captures_for_session(recorder);
        assert_eq!(get_session_frame_capture_id(replay), None);

        set_capture_owner(&existing, replay, CaptureRole::Stream).unwrap();

        assert_eq!(get_session_frame_capture_id(replay), Some(existing));
    }

    /// Orphaning clears the role with the owner, so a capture re-owned as a derived
    /// result cannot inherit a stale claim from the session that streamed it.
    #[test]
    fn orphaning_releases_the_role_with_the_owner() {
        let first = "test_session_first";
        let second = "test_session_second";
        let capture = create_session_capture(first, CaptureKind::Frames, "can".into());
        orphan_captures_for_session(first);

        set_capture_owner(&capture, second, CaptureRole::Derived).unwrap();

        assert_eq!(get_session_frame_capture_id(second), None);
        assert!(is_derived_capture(&capture, second));
    }

    #[test]
    fn a_panic_holding_the_registry_leaves_it_usable() {
        let _db = crate::capture_db::use_own_database();
        let poisoner = std::thread::spawn(|| {
            let _held = registry_mut();
            panic!("poisoning the capture registry");
        });
        assert!(poisoner.join().is_err());
        assert!(CAPTURE_REGISTRY.is_poisoned());

        let id = create_standalone_capture(CaptureKind::Frames, "after a poisoning".into());
        assert!(is_known_capture(&id));
        assert!(list_captures().iter().any(|c| c.id == id));
        assert_eq!(delete_capture(&id), Ok(()));
    }

    fn failing_database() -> crate::capture_db::OwnStore {
        let bare = wait(wslib_db_sqlite::Database::open_in_memory(&[])).unwrap();
        crate::capture_db::use_own_store(wiretap_capture_store::Store::from_database(bare))
    }

    /// A failed insert counts nothing, and a failed query is an error, not an empty page.
    #[test]
    fn a_failed_frame_query_is_an_error() {
        let _db = failing_database();
        let id = create_standalone_capture(CaptureKind::Frames, "failing frames".into());
        let frame = FrameMessage { protocol: "can".into(), frame_id: 0x100, timestamp_us: 1, ..Default::default() };
        let frames = vec![frame.clone(), frame.clone(), frame];
        wait(append_frames_to_capture(&id, frames.clone()));
        let everything = FrameSelection::from_groups(Vec::new());
        let one = FrameSelection::from_groups(groups(&[("can", &[0x100])]));

        assert_eq!(get_capture_count(&id), 0);
        registry_mut().captures.get_mut(&id).unwrap().record_frames(&frames);
        assert!(wait(get_capture_frames_paginated(&id, 0, 10)).is_err());
        assert!(wait(get_capture_frames_paginated_filtered(&id, 0, 10, &one)).is_err());
        assert!(wait(get_capture_frames_tail(&id, 10, &everything)).is_err());
        assert!(wait(get_capture_frame_info(&id)).is_err());
        assert!(wait(find_capture_offset_for_timestamp(&id, 1, &one)).is_err());
        assert!(wait(get_capture_frames(&id)).is_err());
        assert!(wait(get_capture_latest_frames(&id)).is_err());
    }

    #[test]
    fn a_failed_byte_query_is_an_error() {
        let _db = failing_database();
        let id = create_standalone_capture(CaptureKind::Bytes, "failing bytes".into());
        let bytes = vec![TimestampedByte { byte: 0xAA, timestamp_us: 1, bus: 0 }];
        wait(append_raw_bytes_to_capture(&id, bytes.clone()));

        assert_eq!(get_capture_count(&id), 0);
        registry_mut().captures.get_mut(&id).unwrap().record_bytes(&bytes);
        assert!(wait(get_capture_bytes_paginated(&id, 0, 10)).is_err());
        assert!(wait(get_capture_bytes_tail(&id, 10)).is_err());
        assert!(wait(find_capture_bytes_offset_for_timestamp_by_id(&id, 1)).is_err());
        assert!(wait(get_capture_bytes(&id)).is_err());
    }

    /// A capture that is not there, or holds the other kind, is still an empty answer.
    #[test]
    fn a_query_of_no_such_capture_answers_empty() {
        let _db = failing_database();
        let one = FrameSelection::from_groups(groups(&[("can", &[0x100])]));
        assert!(matches!(wait(get_capture_frames_paginated("absent", 0, 10)), Ok((f, _, 0)) if f.is_empty()));
        assert!(matches!(wait(get_capture_frames_paginated_filtered("absent", 0, 10, &one)), Ok((f, _, 0)) if f.is_empty()));
        assert_eq!(wait(get_capture_frame_info("absent")), Ok(Vec::new()));
        assert_eq!(wait(find_capture_offset_for_timestamp("absent", 1, &one)), Ok(0));
        assert!(matches!(wait(get_capture_frames("absent")), Ok(None)));
        assert!(matches!(wait(get_capture_bytes("absent")), Ok(None)));
        assert!(matches!(wait(get_capture_bytes_tail("absent", 10)), Ok(b) if b.is_empty()));
    }

    fn hydrate_one_metadata_row(id: &str, then: &str, metadata_kept: bool) {
        let _db = crate::capture_db::use_own_database();
        let sql = format!(
            "INSERT INTO capture_metadata (capture_id, capture_kind, name, count, created_at)
             VALUES ('{id}', 'frames', 'kept', 3, 0);
             {then}"
        );
        let store = crate::capture_db::current();
        wait(sqlx::raw_sql(&sql).execute(store.database().pool())).unwrap();
        hydrate_from_db();
        assert!(get_capture_metadata(id).is_none());
        let remaining = wait(crate::capture_db::load_all_capture_metadata()).unwrap();
        assert_eq!(remaining.iter().any(|m| m.id == id), metadata_kept);
    }

    #[test]
    fn a_failed_count_at_load_keeps_the_capture_metadata() {
        hydrate_one_metadata_row("hydrate_count_fails", "DROP TABLE frames;", true);
    }

    #[test]
    fn a_capture_with_no_frames_at_load_is_cleaned() {
        hydrate_one_metadata_row("hydrate_count_zero", "", false);
    }

    /// Framed serial streams both kinds; frames is the session's identity, and the
    /// byte capture beside it must not be reported as the thing a joiner renders.
    #[test]
    fn frames_win_over_bytes_for_a_session_that_streams_both() {
        let session = "test_session_both";
        let frames = create_session_capture(session, CaptureKind::Frames, "framed".into());
        let bytes = create_session_capture_inactive(session, CaptureKind::Bytes, "raw".into());

        assert_eq!(get_session_capture(session), Some((frames, CaptureKind::Frames)));
        assert_eq!(get_session_bytes_capture_id(session), Some(bytes));
    }

    fn frames(timestamps: std::ops::Range<u64>) -> Vec<FrameMessage> {
        timestamps
            .map(|timestamp_us| FrameMessage { protocol: "can".into(), frame_id: 0x100, timestamp_us, ..Default::default() })
            .collect()
    }

    async fn execute(store: &wiretap_capture_store::Store, sql: &str) {
        sqlx::raw_sql(sql).execute(store.database().pool()).await.unwrap();
    }

    /// Another writer holding the lock, with the store's writer giving up on it in 20 ms
    /// rather than SQLite's 5 s.
    pub(crate) async fn hold_write_lock(store: &wiretap_capture_store::Store) -> sqlx::SqliteConnection {
        use sqlx::{ConnectOptions, Executor};
        store.database().writer().execute("PRAGMA busy_timeout = 20").await.unwrap();
        let path: String = sqlx::query_scalar("SELECT file FROM pragma_database_list WHERE name = 'main'")
            .fetch_one(store.database().pool())
            .await
            .unwrap();
        let mut lock = sqlx::sqlite::SqliteConnectOptions::new().filename(path).connect().await.unwrap();
        lock.execute("BEGIN IMMEDIATE").await.unwrap();
        lock
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_append_refused_by_a_passing_lock_is_retried_and_counted() {
        let store = crate::capture_db::scratch_store().await;
        let _db = crate::capture_db::use_own_store(store.clone());
        let id = create_standalone_capture(CaptureKind::Frames, "retried".into());
        let mut lock = hold_write_lock(&store).await;
        let released = tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(150)).await;
            sqlx::Executor::execute(&mut lock, "COMMIT").await.unwrap();
        });

        append_frames_to_capture(&id, frames(0..3)).await;
        released.await.unwrap();

        assert_eq!(get_capture_count(&id), 3);
        assert_eq!(capture_db::get_frame_count(&id).await, Ok(3));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_append_refused_past_its_retries_counts_nothing_and_tells_the_session() {
        let store = crate::capture_db::scratch_store().await;
        let _db = crate::capture_db::use_own_store(store.clone());
        let session = "f_append_refused";
        let id = create_session_capture(session, CaptureKind::Frames, "refused".into());
        let lock = hold_write_lock(&store).await;

        append_frames_to_capture(&id, frames(0..3)).await;
        drop(lock);

        assert_eq!(get_capture_count(&id), 0);
        assert_eq!(capture_db::get_frame_count(&id).await, Ok(0));
        let error = crate::io::post_session::get_error(session).expect("the session is told");
        assert!(error.contains("3 frames not saved"), "{error}");
    }

    fn session_errors(session: &str) -> usize {
        use crate::io::session_log::{read, SessionLogEvent};
        read(None, None)
            .iter()
            .filter(|e| e.session_id.as_deref() == Some(session) && matches!(e.event, SessionLogEvent::Error { .. }))
            .count()
    }

    fn bytes(timestamps: std::ops::Range<u64>) -> Vec<TimestampedByte> {
        timestamps.map(|timestamp_us| TimestampedByte { byte: 0xAA, timestamp_us, bus: 0 }).collect()
    }

    #[test]
    fn repeated_refused_appends_tell_the_session_once() {
        let _db = failing_database();
        let session = "b_append_refused_repeatedly";
        let id = create_session_capture(session, CaptureKind::Bytes, "refused".into());

        for _ in 0..3 {
            wait(append_raw_bytes_to_capture(&id, bytes(0..2)));
        }

        assert_eq!(session_errors(session), 1);
    }

    #[test]
    fn a_saved_append_lets_the_next_refusal_tell_the_session_again() {
        let session = "f_append_refused_after_a_save";
        let failing = failing_database();
        let id = create_session_capture(session, CaptureKind::Frames, "refused".into());
        wait(append_frames_to_capture(&id, frames(0..2)));
        wait(append_frames_to_capture(&id, frames(2..4)));
        drop(failing);

        let working = crate::capture_db::use_own_database();
        wait(append_frames_to_capture(&id, frames(4..6)));
        assert_eq!(get_capture_count(&id), 2);
        drop(working);

        let _failing = failing_database();
        wait(append_frames_to_capture(&id, frames(6..8)));
        assert_eq!(session_errors(session), 2);
    }

    /// Five windows of rows, so a whole-capture operation commits part-way at least four times.
    const WINDOWED: u64 = 25_000;

    async fn windowed_capture(name: &str) -> (wiretap_capture_store::Store, crate::capture_db::OwnStore, String) {
        let store = crate::capture_db::scratch_store().await;
        let db = crate::capture_db::use_own_store(store.clone());
        let id = create_standalone_capture(CaptureKind::Frames, name.into());
        append_frames_to_capture(&id, frames(0..WINDOWED)).await;
        (store, db, id)
    }

    /// Reads the capture's tail from when `op`, on another thread, has zeroed its count
    /// until it returns; every frame read back must be one `op` left, at or after `kept_from_us`.
    async fn tail_while(store: &wiretap_capture_store::Store, id: &str, kept_from_us: u64, op: impl FnOnce() + Send + 'static) {
        let lent = store.clone();
        let running = std::thread::spawn(move || {
            let _db = crate::capture_db::use_own_store(lent);
            op();
        });
        while get_capture_count(id) != 0 && !running.is_finished() {
            std::thread::yield_now();
        }
        let everything = FrameSelection::from_groups(Vec::new());
        while !running.is_finished() {
            let tail = get_capture_frames_tail(id, 50, &everything).await.unwrap();
            assert!(tail.frames.iter().all(|f| f.timestamp_us >= kept_from_us), "an old row was read back");
            assert!(tail.total_filtered_count <= capture_db::get_frame_count(id).await.unwrap());
        }
        running.join().unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_capture_being_cleared_never_reads_back_its_old_rows() {
        let (store, _db, id) = windowed_capture("cleared").await;
        let cleared = id.clone();
        tail_while(&store, &id, WINDOWED, move || clear_capture(&cleared).unwrap()).await;
        assert_eq!(get_capture_count(&id), 0);
        assert_eq!(capture_db::get_frame_count(&id).await, Ok(0));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_capture_being_refilled_never_reads_back_its_old_rows() {
        let (store, _db, id) = windowed_capture("refilled").await;
        let refilled = id.clone();
        tail_while(&store, &id, WINDOWED, move || {
            wait(clear_and_refill_capture(&refilled, frames(WINDOWED..2 * WINDOWED)));
        })
        .await;
        assert_eq!(get_capture_count(&id), WINDOWED as usize);
        assert_eq!(capture_db::get_frame_count(&id).await, Ok(WINDOWED as usize));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_failed_clear_counts_the_rows_it_left() {
        let (store, _db, id) = windowed_capture("clear fails").await;
        execute(&store, "CREATE TRIGGER interrupt BEFORE DELETE ON frames WHEN OLD.timestamp_us >= 6000 BEGIN SELECT RAISE(ABORT, 'interrupted'); END").await;

        clear_capture(&id).unwrap();

        let left = capture_db::get_frame_count(&id).await.unwrap();
        assert!(left > 0 && left < WINDOWED as usize);
        assert_eq!(get_capture_count(&id), left);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_copy_that_fails_part_way_is_never_listed_and_leaves_no_rows() {
        let (store, _db, source) = windowed_capture("copied").await;
        execute(
            &store,
            &format!("CREATE TRIGGER interrupt BEFORE INSERT ON frames WHEN NEW.capture_id != '{source}' AND NEW.timestamp_us >= 6000 BEGIN SELECT RAISE(ABORT, 'interrupted'); END"),
        )
        .await;
        assert!(copy_capture(&source, "failed copy".into()).is_err());

        assert!(list_captures().iter().all(|c| c.name != "failed copy"));
        let saved = capture_db::load_all_capture_metadata().await.unwrap();
        assert_eq!(saved.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), [source.as_str()]);
        let strays: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM frames WHERE capture_id != ?1")
            .bind(&source)
            .fetch_one(store.database().pool())
            .await
            .unwrap();
        assert_eq!(strays, 0);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_copy_counts_the_rows_it_copied() {
        let (_store, _db, source) = windowed_capture("copied whole").await;
        let copy = copy_capture(&source, "copy".into()).unwrap();
        assert_eq!(get_capture_count(&copy), WINDOWED as usize);
        assert_eq!(capture_db::get_frame_count(&copy).await, Ok(WINDOWED as usize));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_delete_cut_short_loads_again_with_only_the_rows_left() {
        let (store, _db, id) = windowed_capture("deleted").await;
        execute(&store, "CREATE TRIGGER interrupt BEFORE DELETE ON frames WHEN OLD.timestamp_us >= 6000 BEGIN SELECT RAISE(ABORT, 'interrupted'); END").await;

        delete_capture(&id).unwrap();
        assert!(!is_known_capture(&id));
        hydrate_from_db();

        let left = capture_db::get_frame_count(&id).await.unwrap();
        assert!(left > 0 && left < WINDOWED as usize);
        assert_eq!(get_capture_count(&id), left);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_hydrated_capture_tail_honours_the_selection() {
        let _db = crate::capture_db::use_own_store(crate::capture_db::scratch_store().await);
        let id = create_standalone_capture(CaptureKind::Frames, "hydrated".into());
        let mut stored = frames(0..4);
        stored[1].frame_id = 0x200;
        stored[3].frame_id = 0x200;
        append_frames_to_capture(&id, stored).await;
        registry_mut().captures.remove(&id);
        hydrate_from_db();

        let selection = FrameSelection::from_groups(groups(&[("can", &[0x100])]));
        let tail = get_capture_frames_tail(&id, 10, &selection).await.unwrap();
        assert_eq!(tail.frames.iter().map(|f| f.frame_id).collect::<Vec<_>>(), [0x100, 0x100]);
        assert_eq!(tail.total_filtered_count, 2);
        assert_eq!(get_capture_unique_count(&id), 2);
    }
}
