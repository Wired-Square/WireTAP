// ui/crates/wiretap-app/src/captures.rs
//
// Tauri commands for capture management.
// Handles CSV import, capture CRUD, pagination, and multi-capture registry.
//
// NOTE: Tauri command names and their snake_case parameter names (e.g.
// `list_captures`, `capture_id`) are preserved in Stage 1 of the Buffer →
// Capture rename — they are the IPC contract and change atomically in Stage 2.
//
// Schema changes to buffers.db MUST be recorded migrations in wiretap-capture-store —
// see that crate's README. Never issue ad-hoc DDL from this file.

use tauri::{AppHandle, Emitter};

use crate::{
    blocking::off_runtime,
    capture_store::{self, CaptureMetadata, CaptureFrameInfo, TimestampedByte, TailResponse},
    io::{self, FrameMessage},
};
use wiretap_analysis::source::{FrameSelection, ProtocolFrames};

/// Result of a CSV import, including capture metadata and any sequence gap diagnostics.
#[derive(Clone, serde::Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct CsvImportResult {
    pub metadata: CaptureMetadata,
    pub sequence_gaps: Vec<io::SequenceGap>,
    /// Total number of dropped frames estimated from sequence gaps
    pub total_dropped: u64,
    /// Detected sequence wraparound points (raw sequence value at each wrap)
    pub wrap_points: Vec<u64>,
}

/// Response for paginated capture frames
#[derive(Clone, serde::Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PaginatedFramesResponse {
    pub frames: Vec<FrameMessage>,
    pub total_count: usize,
    pub offset: usize,
    pub limit: usize,
    /// 1-based original capture position (rowid) for each frame.
    /// Parallel to `frames` — `capture_indices[i]` is the position of `frames[i]`.
    pub capture_indices: Vec<usize>,
}

/// Response for paginated capture bytes
#[derive(Clone, serde::Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PaginatedBytesResponse {
    pub bytes: Vec<TimestampedByte>,
    pub total_count: usize,
    pub offset: usize,
    pub limit: usize,
    /// Indices into `bytes` where an idle-gap chunk begins; empty unless a gap was asked for.
    pub chunk_starts: Vec<usize>,
}

/// Where each chunk starts: a byte more than `gap_us` after the byte before it opens one.
fn chunk_starts(bytes: &[TimestampedByte], gap_us: Option<u64>) -> Vec<usize> {
    let Some(gap_us) = gap_us else { return Vec::new() };
    (0..bytes.len())
        .filter(|&i| i == 0 || bytes[i].timestamp_us.saturating_sub(bytes[i - 1].timestamp_us) > gap_us)
        .collect()
}

const MIN_CHUNK_GAP: std::time::Duration = std::time::Duration::from_millis(1);

/// The idle gap that ends a chunk on this line: Modbus RTU's t3.5, three and a half
/// character times, and never under a millisecond.
fn line_chunk_gap(line: Option<wslib_serial::LineSettings>) -> std::time::Duration {
    line.map_or(MIN_CHUNK_GAP, |line| (line.wire_time(7) / 2).max(MIN_CHUNK_GAP))
}

/// The Byte view's default chunk gap for a session on this profile's line.
#[tauri::command(rename_all = "snake_case")]
pub async fn get_line_chunk_gap_us(app: AppHandle, profile_id: Option<String>) -> u64 {
    let line = profile_id
        .and_then(|id| crate::settings::profile_by_id(&app, &id).ok())
        .and_then(|profile| profile.line_settings().ok());
    line_chunk_gap(line).as_micros() as u64
}

/// One character's time at `baud` with this line's framing (8N1 without one), to the
/// nearest microsecond.
fn line_byte_time_us(line: Option<wslib_serial::LineSettings>, baud: u32) -> u64 {
    let bits = line.map_or(EIGHT_N_ONE.bits_per_char(), |line| line.bits_per_char());
    (u64::from(bits) * 1_000_000 + u64::from(baud) / 2) / u64::from(baud.max(1))
}

const EIGHT_N_ONE: wslib_serial::LineSettings = wslib_serial::LineSettings {
    baud: 0,
    data_bits: 8,
    parity: wslib_serial::Parity::None,
    stop_bits: 1,
};

/// The Byte view calculator's character time at a baud the user picked, framed as this
/// profile's line is.
#[tauri::command(rename_all = "snake_case")]
pub async fn get_line_byte_time_us(app: AppHandle, profile_id: Option<String>, baud: u32) -> u64 {
    let line = profile_id
        .and_then(|id| crate::settings::profile_by_id(&app, &id).ok())
        .and_then(|profile| profile.line_settings().ok());
    line_byte_time_us(line, baud)
}

async fn bytes_page(capture_id: &str, offset: usize, limit: usize, chunk_gap_us: Option<u64>) -> Result<PaginatedBytesResponse, String> {
    let (bytes, total_count) = capture_store::get_capture_bytes_paginated(capture_id, offset, limit).await?;
    Ok(PaginatedBytesResponse {
        chunk_starts: chunk_starts(&bytes, chunk_gap_us),
        bytes,
        total_count,
        offset,
        limit,
    })
}

// ============================================================================
// CSV Import Commands
// ============================================================================

#[derive(Clone, serde::Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct CandumpImportResult {
    pub metadata: CaptureMetadata,
    pub skipped: Vec<io::SkippedLine>,
    pub skipped_count: usize,
}

/// Whether every file is a candump log, for the dedicated import.
#[tauri::command(rename_all = "snake_case")]
pub async fn detect_candump(file_paths: Vec<String>) -> Result<bool, String> {
    for path in &file_paths {
        if !io::is_candump_file(path)? {
            return Ok(false);
        }
    }
    Ok(!file_paths.is_empty())
}

/// Import candump logs into one session-owned capture, merged in time order.
#[tauri::command(rename_all = "snake_case")]
pub async fn import_candump(session_id: String, file_paths: Vec<String>) -> Result<CandumpImportResult, String> {
    off_runtime(move || import_candump_files(&session_id, &file_paths)).await
}

fn import_candump_files(session_id: &str, file_paths: &[String]) -> Result<CandumpImportResult, String> {
    let import = io::parse_candump_files(file_paths)?;
    let name = match file_paths {
        [path] => extract_filename(path),
        paths => build_batch_name(paths),
    };
    capture_store::create_session_capture(session_id, capture_store::CaptureKind::Frames, name);
    crate::capture_db::wait(capture_store::append_frames_to_session(session_id, import.frames));
    let metadata = capture_store::finalize_session_captures(session_id)
        .into_iter()
        .next()
        .ok_or_else(|| "Failed to store frames in capture".to_string())?;
    Ok(CandumpImportResult {
        metadata,
        skipped: import.skipped,
        skipped_count: import.skipped_count,
    })
}

/// Preview a data file: read first N rows, detect delimiter/headers, suggest column mappings
#[tauri::command(rename_all = "snake_case")]
pub async fn preview_csv(
    file_path: String,
    max_rows: Option<usize>,
    delimiter: Option<io::Delimiter>,
) -> Result<io::CsvPreview, String> {
    let max = max_rows.unwrap_or(20);
    off_runtime(move || io::preview_csv_file(&file_path, max, delimiter)).await
}

#[tauri::command(rename_all = "snake_case")]
pub fn preview_csv_timestamps(
    cells: Vec<String>,
    timestamp_unit: io::TimestampUnit,
    negate_timestamps: bool,
) -> io::CsvTimestampPreview {
    io::preview_timestamps(&cells, timestamp_unit, negate_timestamps)
}

/// Import a data file with user-provided column mappings
#[allow(clippy::too_many_arguments)]
#[tauri::command(rename_all = "snake_case")]
pub async fn import_csv_with_mapping(
    session_id: String,
    file_path: String,
    mappings: Vec<io::CsvColumnMapping>,
    skip_first_row: bool,
    timestamp_unit: io::TimestampUnit,
    negate_timestamps: bool,
    delimiter: io::Delimiter,
    protocol: Option<io::Protocol>,
) -> Result<CsvImportResult, String> {
    off_runtime(move || {
        let layout = CsvLayout {
            mappings: &mappings,
            timestamp_unit,
            negate_timestamps,
            delimiter,
            protocol: protocol.unwrap_or_default(),
        };
        import_csv_file(&session_id, &file_path, skip_first_row, &layout)
    })
    .await
}

fn import_csv_file(session_id: &str, file_path: &str, skip_first_row: bool, layout: &CsvLayout) -> Result<CsvImportResult, String> {
    import_csv_batch(session_id, &[file_path.to_owned()], &[skip_first_row], layout, |_| {})
}

/// Import multiple data files with shared column mappings into a single capture.
/// Files are parsed sequentially and concatenated in order.
#[allow(clippy::too_many_arguments)]
#[tauri::command(rename_all = "snake_case")]
pub async fn import_csv_batch_with_mapping(
    app_handle: AppHandle,
    session_id: String,
    file_paths: Vec<String>,
    mappings: Vec<io::CsvColumnMapping>,
    skip_first_row_per_file: Vec<bool>,
    timestamp_unit: io::TimestampUnit,
    negate_timestamps: bool,
    delimiter: io::Delimiter,
    protocol: Option<io::Protocol>,
) -> Result<CsvImportResult, String> {
    off_runtime(move || {
        let layout = CsvLayout {
            mappings: &mappings,
            timestamp_unit,
            negate_timestamps,
            delimiter,
            protocol: protocol.unwrap_or_default(),
        };
        import_csv_batch(&session_id, &file_paths, &skip_first_row_per_file, &layout, |progress| {
            let _ = app_handle.emit("csv-import-progress", progress);
        })
    })
    .await
}

/// How every file of a batch is read.
pub struct CsvLayout<'a> {
    pub mappings: &'a [io::CsvColumnMapping],
    pub timestamp_unit: io::TimestampUnit,
    pub negate_timestamps: bool,
    pub delimiter: io::Delimiter,
    pub protocol: io::Protocol,
}

/// The file of a batch about to be parsed.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct CsvImportProgress {
    pub file_index: usize,
    pub total_files: usize,
    pub filename: String,
}

/// Import `file_paths` into one capture owned by `session_id`, in order.
/// A file's header flag falls back to false when `skip_first_row_per_file` is shorter.
pub fn import_csv_batch(
    session_id: &str,
    file_paths: &[String],
    skip_first_row_per_file: &[bool],
    layout: &CsvLayout,
    progress: impl Fn(CsvImportProgress),
) -> Result<CsvImportResult, String> {
    if file_paths.is_empty() {
        return Err("No files provided".to_string());
    }

    // Build display name from filenames
    let name = if file_paths.len() == 1 {
        extract_filename(&file_paths[0])
    } else {
        build_batch_name(file_paths)
    };

    // Create a single capture for all files, owned by the session
    let capture_id = capture_store::create_session_capture(session_id, capture_store::CaptureKind::Frames, name);
    let abandon = |e: String| {
        let _ = capture_store::delete_capture(&capture_id);
        Err(e)
    };

    let total_files = file_paths.len();
    let mut total_frames: usize = 0;
    let mut all_sequence_gaps: Vec<io::SequenceGap> = Vec::new();
    let mut prev_file_last_seq: Option<u64> = None;
    let mut prev_file_name: Option<String> = None;

    for (i, file_path) in file_paths.iter().enumerate() {
        let fname = extract_filename(file_path);

        progress(CsvImportProgress { file_index: i, total_files, filename: fname.clone() });

        let skip_row = skip_first_row_per_file.get(i).copied().unwrap_or(false);

        let result = match io::parse_csv_with_mapping(
            file_path, layout.mappings, skip_row, layout.timestamp_unit, layout.negate_timestamps,
            layout.delimiter, layout.protocol,
        ) {
            Ok(result) => result,
            Err(e) => return abandon(e),
        };

        total_frames += result.frames.len();

        // Detect inter-file sequence gap (between previous file's last seq and this file's first)
        if let (Some(prev_last), Some(cur_first)) = (prev_file_last_seq, result.first_seq) {
            let gap = inter_file_gap(prev_last, cur_first);
            if gap > 0 {
                all_sequence_gaps.push(io::SequenceGap {
                    line: 1,
                    from_seq: prev_last,
                    to_seq: cur_first,
                    dropped: gap,
                    filename: Some(format!(
                        "{} → {}",
                        prev_file_name.as_deref().unwrap_or("?"),
                        fname
                    )),
                });
            }
        }

        // Tag intra-file gaps with the filename
        for mut gap in result.sequence_gaps {
            gap.filename = Some(fname.clone());
            all_sequence_gaps.push(gap);
        }

        if result.last_seq.is_some() {
            prev_file_last_seq = result.last_seq;
            prev_file_name = Some(fname);
        }

        crate::capture_db::wait(capture_store::append_frames_to_session(session_id, result.frames));
    }

    if total_frames == 0 {
        return abandon("No valid frames found in any of the selected files".to_string());
    }

    tlog!(
        "[Captures] Batch imported {} files ({} frames) into capture '{}'",
        total_files, total_frames, capture_id
    );

    let total_dropped = all_sequence_gaps.iter().map(|g| g.dropped).sum();
    let wrap_points = detect_wrap_points(&all_sequence_gaps);

    let finalized = capture_store::finalize_session_captures(session_id);
    let metadata = finalized.into_iter().next()
        .ok_or_else(|| "Failed to finalise capture".to_string())?;

    Ok(CsvImportResult {
        metadata,
        sequence_gaps: all_sequence_gaps,
        total_dropped,
        wrap_points,
    })
}

fn inter_file_gap(prev_last: u64, cur_first: u64) -> u64 {
    match cur_first.cmp(&prev_last) {
        std::cmp::Ordering::Greater => cur_first - prev_last - 1,
        std::cmp::Ordering::Less => cur_first,
        std::cmp::Ordering::Equal => 0,
    }
}

/// The sequence values at which a recorded gap stepped back, each once.
fn detect_wrap_points(gaps: &[io::SequenceGap]) -> Vec<u64> {
    let mut wraps = Vec::new();
    for gap in gaps {
        if gap.to_seq < gap.from_seq && !wraps.contains(&gap.from_seq) {
            wraps.push(gap.from_seq);
        }
    }
    wraps
}

/// Extract filename from a full path
fn extract_filename(path: &str) -> String {
    std::path::Path::new(path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("unknown")
        .to_string()
}

/// Build a display name for a batch of files.
/// Tries to find a common prefix; falls back to "N files merged".
fn build_batch_name(paths: &[String]) -> String {
    let filenames: Vec<String> = paths.iter().map(|p| extract_filename(p)).collect();

    // Find longest common prefix among filenames
    if let Some(first) = filenames.first() {
        let prefix_len = first
            .char_indices()
            .take_while(|&(i, c)| filenames.iter().all(|f| f.get(i..i + c.len_utf8()) == Some(&first[i..i + c.len_utf8()])))
            .map(|(i, c)| i + c.len_utf8())
            .last()
            .unwrap_or(0);

        let prefix = &first[..prefix_len];
        let is_digit = |c: char| c.is_ascii_digit();
        let splits_a_number =
            prefix.ends_with(is_digit) && filenames.iter().any(|f| f[prefix_len..].starts_with(is_digit));
        let whole = if splits_a_number { prefix.trim_end_matches(is_digit) } else { prefix };
        let trimmed = whole.trim_end_matches(['_', '-', '.']);
        if prefix_len > 3 && !trimmed.is_empty() {
            return format!("{} ({} files)", trimmed, paths.len());
        }
    }

    format!("{} files merged", paths.len())
}

// ============================================================================
// Capture Query Commands
// ============================================================================

/// Get the current capture metadata (if any data is loaded)
#[tauri::command(rename_all = "snake_case")]
pub async fn get_capture_metadata(capture_id: String) -> Result<Option<CaptureMetadata>, String> {
    Ok(capture_store::get_capture_metadata(&capture_id))
}

/// Get all frames from a capture
#[tauri::command(rename_all = "snake_case")]
pub async fn get_capture_frames(capture_id: String) -> Result<Vec<FrameMessage>, String> {
    all_frames(capture_id).await
}

async fn all_frames(capture_id: String) -> Result<Vec<FrameMessage>, String> {
    capture_store::get_capture_frames(&capture_id)
        .await?
        .ok_or_else(|| format!("Capture '{}' not found or is not a frame capture", capture_id))
}

/// Get a page of frames from a capture (for large datasets)
#[tauri::command(rename_all = "snake_case")]
pub async fn get_capture_frames_paginated(
    capture_id: String,
    offset: usize,
    limit: usize,
) -> Result<PaginatedFramesResponse, String> {
    let (frames, capture_indices, total_count) = capture_store::get_capture_frames_paginated(&capture_id, offset, limit).await?;
    Ok(PaginatedFramesResponse {
        frames,
        total_count,
        offset,
        limit,
        capture_indices,
    })
}

/// Get a page of frames from a capture, filtered by selected frames
#[tauri::command(rename_all = "snake_case")]
pub async fn get_capture_frames_paginated_filtered(
    capture_id: String,
    offset: usize,
    limit: usize,
    selection: Vec<ProtocolFrames>,
) -> Result<PaginatedFramesResponse, String> {
    let selection = FrameSelection::from_groups(selection);
    let (frames, capture_indices, total_count) = capture_store::get_capture_frames_paginated_filtered(&capture_id, offset, limit, &selection).await?;
    Ok(PaginatedFramesResponse {
        frames,
        total_count,
        offset,
        limit,
        capture_indices,
    })
}

/// Get the most recent N frames from a capture, optionally filtered by selected frames.
/// Used for "tail mode" during streaming.
#[tauri::command(rename_all = "snake_case")]
pub async fn get_capture_frames_tail(
    capture_id: String,
    limit: usize,
    selection: Vec<ProtocolFrames>,
) -> Result<TailResponse, String> {
    let selection = FrameSelection::from_groups(selection);
    capture_store::get_capture_frames_tail(&capture_id, limit, &selection).await
}

/// Get unique frame IDs and their metadata from a capture
#[tauri::command(rename_all = "snake_case")]
pub async fn get_capture_frame_info(capture_id: String) -> Result<Vec<CaptureFrameInfo>, String> {
    capture_store::get_capture_frame_info(&capture_id).await
}

/// Find the offset in the filtered capture for a given timestamp
#[tauri::command(rename_all = "snake_case")]
pub async fn find_capture_offset_for_timestamp(
    capture_id: String,
    timestamp_us: u64,
    selection: Vec<ProtocolFrames>,
) -> Result<usize, String> {
    let selection = FrameSelection::from_groups(selection);
    capture_store::find_capture_offset_for_timestamp(&capture_id, timestamp_us, &selection).await
}

// ============================================================================
// Multi-Capture Registry Commands
// ============================================================================

/// List all captures in the registry
#[tauri::command(rename_all = "snake_case")]
pub async fn list_captures() -> Result<Vec<CaptureMetadata>, String> {
    Ok(capture_store::list_captures())
}

/// Delete a specific capture by ID
#[tauri::command(rename_all = "snake_case")]
pub async fn delete_capture(capture_id: String) -> Result<(), String> {
    capture_store::delete_capture(&capture_id)
}

/// Clear a capture's data without deleting the capture.
/// The session keeps its reference and can continue writing new frames.
#[tauri::command(rename_all = "snake_case")]
pub async fn clear_capture(capture_id: String) -> Result<(), String> {
    capture_store::clear_capture(&capture_id)
}

/// Get metadata for a specific capture by ID
#[tauri::command(rename_all = "snake_case")]
pub async fn get_capture_metadata_by_id(capture_id: String) -> Result<Option<CaptureMetadata>, String> {
    Ok(capture_store::get_capture_metadata(&capture_id))
}

/// Get frames from a specific capture by ID
#[tauri::command(rename_all = "snake_case")]
pub async fn get_capture_frames_by_id(capture_id: String) -> Result<Vec<FrameMessage>, String> {
    all_frames(capture_id).await
}

/// Get the newest frame per identity from a specific capture by ID
#[tauri::command(rename_all = "snake_case")]
pub async fn get_capture_latest_frames(capture_id: String) -> Result<Vec<FrameMessage>, String> {
    capture_store::get_capture_latest_frames(&capture_id)
        .await?
        .ok_or_else(|| format!("Capture '{}' not found or is not a frame capture", capture_id))
}

/// Get raw bytes from a specific capture by ID
#[tauri::command(rename_all = "snake_case")]
pub async fn get_capture_bytes_by_id(capture_id: String) -> Result<Vec<TimestampedByte>, String> {
    capture_store::get_capture_bytes(&capture_id)
        .await?
        .ok_or_else(|| format!("Capture '{}' not found or is not a byte capture", capture_id))
}

/// Mark a capture as active (being rendered by a UI panel)
#[tauri::command(rename_all = "snake_case")]
pub async fn set_active_capture(capture_id: String) -> Result<(), String> {
    capture_store::mark_capture_active(&capture_id)
}

/// Get a page of frames from a specific capture by ID
#[tauri::command(rename_all = "snake_case")]
pub async fn get_capture_frames_paginated_by_id(
    capture_id: String,
    offset: usize,
    limit: usize,
) -> Result<PaginatedFramesResponse, String> {
    let (frames, capture_indices, total_count) = capture_store::get_capture_frames_paginated(&capture_id, offset, limit).await?;
    Ok(PaginatedFramesResponse {
        frames,
        total_count,
        offset,
        limit,
        capture_indices,
    })
}

// ============================================================================
// Byte Capture Commands (Serial Discovery)
// ============================================================================

/// Get a page of bytes from a capture (for serial discovery)
#[tauri::command(rename_all = "snake_case")]
pub async fn get_capture_bytes_paginated(
    capture_id: String,
    offset: usize,
    limit: usize,
    chunk_gap_us: Option<u64>,
) -> Result<PaginatedBytesResponse, String> {
    bytes_page(&capture_id, offset, limit, chunk_gap_us).await
}

/// Get the total byte count from a capture
#[tauri::command(rename_all = "snake_case")]
pub async fn get_capture_bytes_count(capture_id: String) -> Result<usize, String> {
    Ok(capture_store::get_capture_count(&capture_id))
}

/// Get bytes from a specific capture by ID with pagination
#[tauri::command(rename_all = "snake_case")]
pub async fn get_capture_bytes_paginated_by_id(
    capture_id: String,
    offset: usize,
    limit: usize,
) -> Result<PaginatedBytesResponse, String> {
    bytes_page(&capture_id, offset, limit, None).await
}

/// Find the byte offset at or after the given timestamp in a byte capture.
/// Uses binary search for O(log n) performance.
#[tauri::command(rename_all = "snake_case")]
pub async fn find_capture_bytes_offset_for_timestamp(
    capture_id: String,
    target_time_us: u64,
) -> Result<usize, String> {
    capture_store::find_capture_bytes_offset_for_timestamp_by_id(&capture_id, target_time_us).await
}

/// Search a specific capture for frames matching a query string.
/// Returns 0-based offsets in the filtered result set.
/// `query` should have whitespace stripped before calling.
#[tauri::command(rename_all = "snake_case")]
pub async fn search_capture_frames(
    capture_id: String,
    query: String,
    search_id: bool,
    search_data: bool,
    selection: Vec<ProtocolFrames>,
) -> Result<Vec<usize>, String> {
    let selection = FrameSelection::from_groups(selection);
    crate::capture_db::search_frames(&capture_id, &query, search_id, search_data, &selection).await
}

/// Response for tail-mode byte capture queries
#[derive(Clone, serde::Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct BytesTailResponse {
    pub bytes: Vec<TimestampedByte>,
    pub total_count: usize,
    /// Indices into `bytes` where an idle-gap chunk begins; empty unless a gap was asked for.
    pub chunk_starts: Vec<usize>,
}

/// Get the most recent bytes from a capture (tail view for serial discovery).
///
/// The live view calls this on every byte-count signal, so it must not scan the
/// capture: the rows come from a `ORDER BY rowid DESC LIMIT n` tail and the total
/// from the registry's O(1) counter.
#[tauri::command(rename_all = "snake_case")]
pub async fn get_capture_bytes_tail(
    capture_id: String,
    tail_size: usize,
    chunk_gap_us: Option<u64>,
) -> Result<BytesTailResponse, String> {
    let bytes = capture_store::get_capture_bytes_tail(&capture_id, tail_size).await?;
    Ok(BytesTailResponse {
        chunk_starts: chunk_starts(&bytes, chunk_gap_us),
        bytes,
        total_count: capture_store::get_capture_count(&capture_id),
    })
}

// ============================================================================
// Session-Aware Capture Commands
// ============================================================================

/// Rename a capture.
#[tauri::command(rename_all = "snake_case")]
pub async fn rename_capture(capture_id: String, new_name: String) -> Result<CaptureMetadata, String> {
    capture_store::rename_capture(&capture_id, &new_name)
}

/// Set a capture's persistent flag.
/// Persistent captures survive app restart when 'clear captures on start' is enabled.
#[tauri::command(rename_all = "snake_case")]
pub async fn set_capture_persistent(capture_id: String, persistent: bool) -> Result<CaptureMetadata, String> {
    capture_store::set_capture_persistent(&capture_id, persistent)
}

/// List only orphaned captures (no owning session).
/// These are captures available for standalone selection in the IO picker.
/// Includes CSV imports and captures from destroyed sessions.
#[tauri::command(rename_all = "snake_case")]
pub async fn list_orphaned_captures() -> Vec<CaptureMetadata> {
    capture_store::list_orphaned_captures()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gap_between_files_counts_the_sequence_numbers_skipped() {
        assert_eq!(inter_file_gap(10, 11), 0);
        assert_eq!(inter_file_gap(10, 15), 4);
        assert_eq!(inter_file_gap(10, 10), 0);
    }

    #[test]
    fn a_wrap_between_files_counts_only_the_numbers_after_zero() {
        assert_eq!(inter_file_gap(1000, 0), 0);
        assert_eq!(inter_file_gap(1000, 5), 5);
        assert_eq!(inter_file_gap(65_535, 3), 3);
    }

    #[test]
    fn any_step_back_between_files_is_a_wrap() {
        assert_eq!(inter_file_gap(1000, 999), 999);
        assert_eq!(inter_file_gap(1000, 600), 600);
        assert_eq!(inter_file_gap(1000, 499), 499);
    }

    fn gap(from_seq: u64, to_seq: u64) -> io::SequenceGap {
        io::SequenceGap { line: 1, from_seq, to_seq, dropped: 0, filename: None }
    }

    #[test]
    fn a_wrap_point_is_any_jump_back_listed_once() {
        let gaps = [gap(10, 15), gap(1000, 3), gap(1000, 400), gap(600, 599), gap(255, 2)];
        assert_eq!(detect_wrap_points(&gaps), vec![1000, 600, 255]);
        assert!(detect_wrap_points(&[gap(0, 0)]).is_empty());
    }

    #[test]
    fn a_batch_is_named_for_the_common_prefix_of_its_filenames() {
        let paths = |names: &[&str]| names.iter().map(|n| format!("/data/{n}")).collect::<Vec<_>>();
        assert_eq!(build_batch_name(&paths(&["run_01.csv", "run_02.csv"])), "run (2 files)");
        assert_eq!(build_batch_name(&paths(&["2026-01-05.csv", "2026-01-06.csv"])), "2026-01 (2 files)");
        assert_eq!(build_batch_name(&paths(&["test1.csv", "test1b.csv"])), "test1 (2 files)");
        assert_eq!(build_batch_name(&paths(&["12341.csv", "12342.csv"])), "2 files merged");
        assert_eq!(build_batch_name(&paths(&["log-a.csv", "log-b.csv"])), "log (2 files)");
        assert_eq!(build_batch_name(&paths(&["abcd1.csv", "xyz.csv"])), "2 files merged");
        assert_eq!(build_batch_name(&paths(&["only.csv"])), "only.csv (1 files)");
        assert_eq!(build_batch_name(&[]), "0 files merged");
    }

    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct ChunkCase {
        name: String,
        gap_us: u64,
        timestamps: Vec<u64>,
        expected_starts: Vec<usize>,
    }

    #[test]
    fn chunk_starts_match_the_byte_view_golden() {
        let fixture = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../frontend/wiretap-ui/src/tests/fixtures/analysis/byteChunks.json"
        );
        let cases: Vec<ChunkCase> =
            serde_json::from_str(&std::fs::read_to_string(fixture).expect("fixture")).expect("cases");
        for case in cases {
            let bytes: Vec<TimestampedByte> = case
                .timestamps
                .iter()
                .map(|&timestamp_us| TimestampedByte { byte: 0, timestamp_us, bus: 0 })
                .collect();
            assert_eq!(chunk_starts(&bytes, Some(case.gap_us)), case.expected_starts, "{}", case.name);
        }
    }

    #[test]
    fn no_gap_means_no_chunks() {
        let bytes = [TimestampedByte { byte: 0, timestamp_us: 0, bus: 0 }];
        assert!(chunk_starts(&bytes, None).is_empty());
    }

    fn csv_batch(name: &str, files: &[(&str, &str)]) -> Vec<String> {
        let dir = std::env::temp_dir().join(format!("wiretap-csv-batch-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        files
            .iter()
            .map(|(file, body)| {
                let path = dir.join(file);
                std::fs::write(&path, body).unwrap();
                path.to_string_lossy().into_owned()
            })
            .collect()
    }

    fn layout(mappings: &[io::CsvColumnMapping]) -> CsvLayout<'_> {
        CsvLayout {
            mappings,
            timestamp_unit: io::TimestampUnit::Microseconds,
            negate_timestamps: false,
            delimiter: io::Delimiter::Comma,
            protocol: io::Protocol::Can,
        }
    }

    fn sequenced() -> Vec<io::CsvColumnMapping> {
        let roles = ["timestamp", "sequence", "frame_id", "data_bytes"];
        let mappings = roles.iter().enumerate().map(|(i, role)| serde_json::json!({ "column_index": i, "role": role }));
        serde_json::from_value(mappings.collect()).expect("mappings")
    }

    #[test]
    fn a_batch_lands_in_one_capture_with_its_gaps_named_by_file() {
        let _db = crate::capture_db::use_own_database();
        let mappings = sequenced();
        let paths = csv_batch(
            "gaps",
            &[
                ("run_a.csv", "100,1,123,01\n200,2,123,02\n300,4,123,03\n"),
                ("run_b.csv", "ts,seq,id,data\n400,7,123,04\n500,8,123,05\n"),
            ],
        );
        let seen = std::cell::RefCell::new(Vec::new());

        let result = import_csv_batch("f_csv_batch_gaps", &paths, &[false, true], &layout(&mappings), |p| seen.borrow_mut().push(p))
            .expect("imported");

        let progress = |file_index, filename: &str| CsvImportProgress { file_index, total_files: 2, filename: filename.into() };
        assert_eq!(*seen.borrow(), [progress(0, "run_a.csv"), progress(1, "run_b.csv")]);
        assert_eq!(result.metadata.count, 5);
        assert_eq!(result.metadata.name, "run (2 files)");
        let gaps: Vec<_> = result.sequence_gaps.iter().map(|g| (g.from_seq, g.to_seq, g.dropped, g.filename.clone())).collect();
        assert_eq!(
            gaps,
            [(2, 4, 1, Some("run_a.csv".into())), (4, 7, 2, Some("run_a.csv → run_b.csv".into()))]
        );
        assert_eq!(result.total_dropped, 3);
        assert!(result.wrap_points.is_empty());
    }

    #[test]
    fn a_missing_header_flag_reads_the_first_row_as_data() {
        let _db = crate::capture_db::use_own_database();
        let mappings = sequenced();
        let paths = csv_batch("flags", &[("one.csv", "100,1,123,01\n"), ("two.csv", "200,2,123,02\n")]);
        let result = import_csv_batch("f_csv_batch_flags", &paths, &[], &layout(&mappings), |_| {}).expect("imported");
        assert_eq!(result.metadata.count, 2);
    }

    #[test]
    fn a_parse_error_leaves_no_empty_capture() {
        let _db = crate::capture_db::use_own_database();
        let mappings = sequenced();
        let mut paths = csv_batch("unreadable", &[("unreadable_a.csv", "100,1,123,01\n")]);
        paths.push(paths[0].replace("unreadable_a.csv", "unreadable_b.csv"));
        let name = build_batch_name(&paths);

        assert!(import_csv_batch("f_csv_batch_unreadable", &paths, &[], &layout(&mappings), |_| {}).is_err());
        assert!(!capture_store::list_captures().iter().any(|c| c.name == name), "a capture named '{name}' was left behind");
    }

    #[test]
    fn a_single_file_imports_as_a_batch_of_one() {
        let _db = crate::capture_db::use_own_database();
        let mappings = sequenced();
        let paths = csv_batch("single", &[("single.csv", "100,1,123,01\n200,3,123,02\n"), ("single-empty.csv", "")]);

        let result = import_csv_file("f_csv_single", &paths[0], false, &layout(&mappings)).expect("imported");
        let gaps: Vec<_> = result.sequence_gaps.iter().map(|g| g.filename.clone()).collect();
        assert_eq!(gaps, [Some("single.csv".to_string())]);

        let as_batch = import_csv_batch("f_csv_single_batch", &paths[1..], &[false], &layout(&mappings), |_| {}).err();
        assert_eq!(import_csv_file("f_csv_single_empty", &paths[1], false, &layout(&mappings)).err(), as_batch);
    }

    #[test]
    fn a_batch_with_no_frames_leaves_no_capture() {
        let _db = crate::capture_db::use_own_database();
        let mappings = sequenced();
        let paths = csv_batch("empty", &[("csv-batch-empty.csv", "")]);
        assert_eq!(
            import_csv_batch("f_csv_batch_empty", &paths, &[false], &layout(&mappings), |_| {}).err(),
            Some("No valid frames found in any of the selected files".into())
        );
        assert!(!capture_store::list_captures().iter().any(|c| c.name == "csv-batch-empty.csv"));

        let called = std::cell::Cell::new(false);
        assert_eq!(
            import_csv_batch("f_csv_batch_none", &[], &[], &layout(&mappings), |_| called.set(true)).err(),
            Some("No files provided".into())
        );
        assert!(!called.get());
    }
}

#[cfg(test)]
mod line_chunk_gap_tests {
    use super::*;
    use wslib_serial::LineSettings;

    fn eight_n_one(baud: u32) -> LineSettings {
        LineSettings::parse(baud, None, None, None).unwrap()
    }

    #[test]
    fn a_slow_line_chunks_after_a_few_character_times_not_one_byte() {
        let line = eight_n_one(9600);
        let gap = line_chunk_gap(Some(line));
        assert!(gap > line.wire_time(3), "{gap:?}");
    }

    #[test]
    fn a_fast_or_unknown_line_chunks_after_a_millisecond() {
        assert_eq!(line_chunk_gap(Some(eight_n_one(921_600))).as_micros(), 1000);
        assert_eq!(line_chunk_gap(None).as_micros(), 1000);
    }

    /// The retired TypeScript calculator's 8N1 answers, taken before it was deleted.
    const TS_8N1_BYTE_TIMES_US: [(u32, u64); 12] = [
        (300, 33333), (1200, 8333), (2400, 4167), (4800, 2083), (9600, 1042), (19200, 521),
        (38400, 260), (57600, 174), (115200, 87), (230400, 43), (460800, 22), (921600, 11),
    ];

    #[test]
    fn an_8n1_line_takes_ten_bit_times_a_character() {
        for (baud, us) in TS_8N1_BYTE_TIMES_US {
            assert_eq!(
                line_byte_time_us(Some(eight_n_one(19200)), baud),
                us,
                "{baud} baud"
            );
            assert_eq!(line_byte_time_us(None, baud), us, "{baud} baud, no line");
        }
    }

    #[test]
    fn parity_and_stop_bits_lengthen_a_character() {
        let line = |parity, stop_bits| {
            LineSettings::parse(19200, None, Some(stop_bits), Some(parity)).unwrap()
        };
        assert_eq!(line_byte_time_us(Some(line("even", 1)), 9600), 1146);
        assert_eq!(line_byte_time_us(Some(line("none", 2)), 9600), 1146);
        assert_eq!(line_byte_time_us(Some(line("odd", 2)), 9600), 1250);
    }
}
