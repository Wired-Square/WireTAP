use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, Ordering};

/// Global log file handle. When `Some`, `tlog!` writes to both stderr and this file.
pub(crate) static LOG_FILE: Mutex<Option<std::fs::File>> = Mutex::new(None);

/// Path of the active log file, set when file logging is initialised.
/// Read by the MCP `tail_log` tool to surface recent diagnostics.
pub(crate) static LOG_PATH: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Return the path of the active log file, if file logging is enabled.
pub(crate) fn current_log_path() -> Option<PathBuf> {
    LOG_PATH.lock().ok().and_then(|g| g.clone())
}

/// Global log level threshold (0=Off, 1=Info, 2=Debug, 3=Verbose).
/// Controls which frontend messages pass through `log_from_frontend`.
/// Rust `tlog!` always writes regardless of level.
pub(crate) static LOG_LEVEL: AtomicU8 = AtomicU8::new(0);

/// Set the log level from a string ("off", "info", "debug", "verbose").
pub(crate) fn set_log_level(level: &str) {
    let value = match level {
        "info" => 1,
        "debug" => 2,
        "verbose" => 3,
        _ => 0, // "off" or unknown
    };
    LOG_LEVEL.store(value, Ordering::Relaxed);
}

/// Get the current log level as a u8 (0=Off, 1=Info, 2=Debug, 3=Verbose).
pub(crate) fn get_log_level() -> u8 {
    LOG_LEVEL.load(Ordering::Relaxed)
}

pub(crate) fn log_dir(report_dir: &str, documents: Option<&Path>) -> Option<PathBuf> {
    if report_dir.is_empty() {
        documents.map(|d| d.join("WireTAP").join("Reports"))
    } else {
        Some(PathBuf::from(report_dir))
    }
}

fn is_file_logging() -> bool {
    LOG_FILE.lock().is_ok_and(|file| file.is_some())
}

/// Initialise file logging to the given reports directory, keeping a log
/// already running there.
/// Creates a timestamped log file and a `WireTAP.log` symlink (Unix only).
pub(crate) fn init_file_logging(reports_dir: &Path) -> Result<(), String> {
    if is_file_logging()
        && current_log_path().is_some_and(|path| path.parent() == Some(reports_dir) && path.exists())
    {
        return Ok(());
    }

    std::fs::create_dir_all(reports_dir)
        .map_err(|e| format!("Failed to create reports dir: {}", e))?;

    let filename = chrono::Local::now()
        .format("%Y%m%d-%H%M%S-WireTAP.log")
        .to_string();
    let log_path = reports_dir.join(&filename);

    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .map_err(|e| format!("Failed to create log file: {}", e))?;

    // Update WireTAP.log symlink (Unix only — Windows symlinks require elevated privileges)
    #[cfg(unix)]
    {
        let symlink_path = reports_dir.join("WireTAP.log");
        // Remove existing symlink/file if present
        let _ = std::fs::remove_file(&symlink_path);
        if let Err(e) = std::os::unix::fs::symlink(&filename, &symlink_path) {
            eprintln!(
                "{} [logging] Failed to create WireTAP.log symlink: {}",
                chrono::Local::now().format("%H:%M:%S%.3f"),
                e
            );
        }
    }

    if let Ok(mut guard) = LOG_FILE.lock() {
        *guard = Some(file);
    }
    if let Ok(mut guard) = LOG_PATH.lock() {
        *guard = Some(log_path.clone());
    }

    // Use eprintln directly here since tlog! would try to lock LOG_FILE (which we just set)
    eprintln!(
        "{} [logging] File logging started: {}",
        chrono::Local::now().format("%H:%M:%S%.3f"),
        log_path.display()
    );

    Ok(())
}

/// Stop file logging and close the log file.
pub(crate) fn stop_file_logging() {
    if let Ok(mut guard) = LOG_FILE.lock() {
        if guard.is_some() {
            *guard = None;
            eprintln!(
                "{} [logging] File logging stopped",
                chrono::Local::now().format("%H:%M:%S%.3f")
            );
        }
    }
}

/// Timestamped logging macro.
/// Prepends `HH:MM:SS.mmm` local time to every message written to stderr.
/// Also writes to the log file when file logging is enabled.
macro_rules! tlog {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        let msg = format!("{} {}", chrono::Local::now().format("%H:%M:%S%.3f"), format_args!($($arg)*));
        eprintln!("{}", msg);
        if let Ok(mut guard) = $crate::logging::LOG_FILE.lock() {
            if let Some(ref mut f) = *guard {
                let _ = writeln!(f, "{}", msg);
            }
        }
    }};
}

/// Move a running log to the reports directory the settings now name.
pub(crate) fn follow_report_dir(report_dir: &str, documents: Option<&Path>) {
    if !is_file_logging() {
        return;
    }
    if let Some(Err(e)) = log_dir(report_dir, documents).map(|dir| init_file_logging(&dir)) {
        tlog!("[logging] The log stays where it is: {}", e);
    }
}

pub(crate) mod commands {
    use tauri::{AppHandle, Manager};

    /// Write a frontend log message to the backend log file.
    /// The message is filtered by the current log level threshold.
    #[tauri::command]
    pub fn log_from_frontend(level: String, message: String) {
        let msg_level: u8 = match level.as_str() {
            "info" => 1,
            "debug" => 2,
            "verbose" => 3,
            _ => 1,
        };
        if msg_level <= super::get_log_level() {
            tlog!("[frontend:{}] {}", level, message);
        }
    }

    /// Set the log level and start/stop file logging accordingly.
    #[tauri::command]
    pub async fn set_log_level(app: AppHandle, level: String) -> Result<(), String> {
        super::set_log_level(&level);
        if level != "off" {
            let settings = crate::settings::load_settings_sync(&app)?;
            let documents = app.path().document_dir().ok();
            let reports_dir = super::log_dir(&settings.report_dir, documents.as_deref())
                .ok_or("Failed to get documents dir")?;
            super::init_file_logging(&reports_dir)?;
        } else {
            super::stop_file_logging();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static RUNNING_LOG: Mutex<()> = Mutex::new(());

    fn log_files(dir: &Path) -> Vec<PathBuf> {
        std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .map(|entry| entry.unwrap().path())
            .filter(|path| !path.is_symlink())
            .collect()
    }

    fn with_log_dirs(name: &str, test: impl FnOnce(&Path, &Path)) {
        let _one_at_a_time = RUNNING_LOG.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let root = std::env::temp_dir().join(format!("wiretap-logging-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| test(&root.join("old"), &root.join("new"))));
        stop_file_logging();
        *LOG_PATH.lock().unwrap() = None;
        let _ = std::fs::remove_dir_all(&root);
        if let Err(panic) = outcome {
            std::panic::resume_unwind(panic);
        }
    }

    #[test]
    fn starting_a_log_already_running_in_the_directory_keeps_its_file() {
        with_log_dirs("restart", |dir, _| {
            init_file_logging(dir).unwrap();
            // File names carry whole seconds.
            std::thread::sleep(std::time::Duration::from_millis(1100));
            init_file_logging(dir).unwrap();
            assert_eq!(log_files(dir).len(), 1);
        });
    }

    #[test]
    fn a_running_log_follows_the_report_dir_and_a_stopped_one_stays_stopped() {
        with_log_dirs("follow", |old, new| {
            follow_report_dir(&new.to_string_lossy(), None);
            assert!(log_files(new).is_empty(), "no log was running");

            init_file_logging(old).unwrap();
            follow_report_dir(&new.to_string_lossy(), None);
            assert_eq!(current_log_path().unwrap().parent(), Some(new));
            tlog!("written after the move");
            let moved = std::fs::read_to_string(&log_files(new)[0]).unwrap();
            assert!(moved.contains("written after the move"));
        });
    }

    #[test]
    fn the_log_goes_to_the_report_dir_and_to_documents_only_when_it_is_empty() {
        let temp = std::env::temp_dir().join(format!("wiretap-logging-{}", std::process::id()));
        let report_dir = temp.join("walk").join("Reports");
        let documents = temp.join("Documents");

        assert_eq!(
            log_dir(&report_dir.to_string_lossy(), Some(&documents)),
            Some(report_dir)
        );
        assert_eq!(
            log_dir("", Some(&documents)),
            Some(documents.join("WireTAP").join("Reports"))
        );
        assert_eq!(log_dir("", None), None);
    }
}
