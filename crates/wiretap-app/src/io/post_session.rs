// Copyright 2026 Wired Square Pty Ltd
//
// crates/wiretap-app/src/io/post_session.rs

use std::collections::HashMap;
use std::sync::RwLock;
use std::time::{Duration, Instant};

use once_cell::sync::Lazy;
use serde::Serialize;

use crate::capture_store::CaptureKind;
use crate::ws::protocol::STREAM_END_REASONS;

/// How long post-session data survives after storage
const TTL: Duration = Duration::from_secs(10);

/// Stream-ended info, persisted after session destruction for late-arriving fetches.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct StreamEndedInfo {
    pub reason: StreamEndReason,
    pub capture_available: bool,
    pub capture_id: Option<String>,
    pub capture_kind: Option<CaptureKind>,
    pub count: usize,
    pub time_range: Option<(u64, u64)>,
}

/// Why a session's stream ended; the discriminant is its byte on the wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(test, derive(ts_rs::TS))]
#[repr(u8)]
pub enum StreamEndReason {
    Complete,
    Disconnected,
    Error,
    Stopped,
    Paused,
}

impl StreamEndReason {
    pub fn code(self) -> u8 {
        self as u8
    }

    pub fn as_str(self) -> &'static str {
        STREAM_END_REASONS[usize::from(self.code())]
    }
}

struct Entry {
    stream_ended: Option<StreamEndedInfo>,
    error: Option<String>,
    orphaned_capture_ids: Vec<String>,
    stored_at: Instant,
}

static CACHE: Lazy<RwLock<HashMap<String, Entry>>> =
    Lazy::new(|| RwLock::new(HashMap::new()));

fn get_or_create_entry<'a>(
    cache: &'a mut HashMap<String, Entry>,
    session_id: &str,
) -> &'a mut Entry {
    cache
        .entry(session_id.to_string())
        .or_insert_with(|| Entry {
            stream_ended: None,
            error: None,
            orphaned_capture_ids: Vec::new(),
            stored_at: Instant::now(),
        })
}

pub fn store_stream_ended(session_id: &str, info: StreamEndedInfo) {
    if let Ok(mut cache) = CACHE.write() {
        let entry = get_or_create_entry(&mut cache, session_id);
        entry.stream_ended = Some(info);
        entry.stored_at = Instant::now();
    }
}

pub fn store_error(session_id: &str, error: String) {
    if let Ok(mut cache) = CACHE.write() {
        let entry = get_or_create_entry(&mut cache, session_id);
        entry.error = Some(error);
        entry.stored_at = Instant::now();
    }
}

pub fn restart_expiry(session_id: &str) {
    if let Ok(mut cache) = CACHE.write() {
        if let Some(entry) = cache.get_mut(session_id) {
            entry.stored_at = Instant::now();
        }
    }
}

pub fn get_stream_ended(session_id: &str) -> Option<StreamEndedInfo> {
    CACHE
        .read()
        .ok()
        .and_then(|c| {
            c.get(session_id)
                .filter(|e| e.stored_at.elapsed() < TTL)
                .and_then(|e| e.stream_ended.clone())
        })
}

pub fn get_error(session_id: &str) -> Option<String> {
    CACHE
        .read()
        .ok()
        .and_then(|c| {
            c.get(session_id)
                .filter(|e| e.stored_at.elapsed() < TTL)
                .and_then(|e| e.error.clone())
        })
}

pub fn store_orphaned_capture_ids(session_id: &str, ids: Vec<String>) {
    if let Ok(mut cache) = CACHE.write() {
        let entry = get_or_create_entry(&mut cache, session_id);
        entry.orphaned_capture_ids = ids;
        entry.stored_at = Instant::now();
    }
}

pub fn get_orphaned_capture_ids(session_id: &str) -> Vec<String> {
    CACHE
        .read()
        .ok()
        .and_then(|c| {
            c.get(session_id)
                .filter(|e| e.stored_at.elapsed() < TTL)
                .map(|e| e.orphaned_capture_ids.clone())
        })
        .unwrap_or_default()
}

/// Remove expired entries. Call periodically (e.g., on session destroy).
pub fn sweep_expired() {
    if let Ok(mut cache) = CACHE.write() {
        cache.retain(|_, entry| entry.stored_at.elapsed() < TTL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn store_and_retrieve_stream_ended() {
        let sid = "ps_test_stream";
        store_stream_ended(
            sid,
            StreamEndedInfo {
                reason: StreamEndReason::Complete,
                capture_available: true,
                capture_id: Some("buf1".into()),
                capture_kind: Some(CaptureKind::Frames),
                count: 42,
                time_range: Some((1000, 2000)),
            },
        );
        let info = get_stream_ended(sid).unwrap();
        assert_eq!(info.reason, StreamEndReason::Complete);
        assert_eq!(info.count, 42);
    }

    #[test]
    fn every_stream_end_reason_serialises_as_its_wire_name() {
        use StreamEndReason::*;
        let all = [Complete, Disconnected, Error, Stopped, Paused];
        assert_eq!(all.len(), STREAM_END_REASONS.len());
        for (code, reason) in all.into_iter().enumerate() {
            assert_eq!(usize::from(reason.code()), code);
            assert_eq!(serde_json::to_value(reason).unwrap(), reason.as_str());
        }
    }

    #[test]
    fn store_and_retrieve_error() {
        let sid = "ps_test_err";
        store_error(sid, "broke".into());
        assert_eq!(get_error(sid), Some("broke".into()));
    }

    #[test]
    fn restarting_the_expiry_keeps_orphaned_capture_ids_readable() {
        let sid = "ps_test_expiry";
        store_orphaned_capture_ids(sid, vec!["buf1".into()]);
        CACHE.write().unwrap().get_mut(sid).unwrap().stored_at -= TTL;
        assert!(get_orphaned_capture_ids(sid).is_empty());

        restart_expiry(sid);
        assert_eq!(get_orphaned_capture_ids(sid), ["buf1"]);
    }

    #[test]
    fn missing_session_returns_none() {
        assert!(get_stream_ended("nonexistent_ps").is_none());
        assert!(get_error("nonexistent_ps").is_none());
    }
}
