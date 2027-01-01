// Copyright 2026 Wired Square Pty Ltd
//
// A saved catalogue file reaches every session and every window using it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use once_cell::sync::Lazy;
use serde::Serialize;
use wslib_error::Chain;
use wslib_wiretap_catalogue::{Catalogue, UnsupportedFormat};

use crate::io::{build_polls_from_catalog, PollGroup};
use crate::ws::dispatch::{replace_catalog, send_catalog_changed};

struct Known {
    contents: Arc<[u8]>,
    /// The last contents that parsed.
    good: Arc<[u8]>,
}

/// Each catalogue file as last read. A deleted one stays, so that putting it back
/// unchanged is no change.
static KNOWN: Lazy<Mutex<HashMap<PathBuf, Known>>> = Lazy::new(|| Mutex::new(HashMap::new()));

#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct CatalogChanged {
    pub path: String,
    pub state: CatalogFileState,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CatalogFileState {
    /// Why the contents will not load. Every session and app keeps the last good ones.
    pub error: Option<String>,
    /// They load, but what is decoded from them may be wrong.
    pub unsupported_format: Option<UnsupportedFormat>,
}

impl CatalogFileState {
    fn of(parsed: Result<Arc<Catalogue>, String>) -> Self {
        match parsed {
            Ok(catalogue) => Self { unsupported_format: catalogue.meta.unsupported_format, ..Self::default() },
            Err(error) => Self { error: Some(error), ..Self::default() },
        }
    }
}

/// The app wrote this file, so a first sight of it is a change too.
pub fn saved(path: &Path) {
    follow(path, true, send_catalog_changed);
}

/// The decoder directory was listed again.
pub fn rescanned<'a>(paths: impl Iterator<Item = &'a Path>) {
    for path in paths {
        follow(path, false, send_catalog_changed);
    }
}

/// Nothing to say of a file that is gone.
pub fn file_state(path: &Path) -> CatalogFileState {
    std::fs::read(path).map(|contents| CatalogFileState::of(parse(&contents))).unwrap_or_default()
}

/// The Modbus reads the file's last good contents ask for.
pub fn polls(path: &Path) -> Vec<PollGroup> {
    let good = KNOWN.lock().unwrap_or_else(PoisonError::into_inner).get(path).map(|known| known.good.clone());
    let polls = good.and_then(|good| build_polls_from_catalog(std::str::from_utf8(&good).ok()?).ok());
    polls.unwrap_or_default()
}

/// Read under the lock and told under it, so that two callers racing over one save
/// cannot put the older contents back.
fn follow(path: &Path, saved: bool, tell: impl FnOnce(&CatalogChanged)) {
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    let Ok(contents) = std::fs::read(path) else { return };
    let contents: Arc<[u8]> = contents.into();
    let mut good = contents.clone();
    let last = known.get(path);
    let changed = last.map_or(saved, |last| last.contents != contents);
    if changed {
        let parsed = parse(&contents);
        match (&parsed, last) {
            (Ok(catalogue), _) => replace_catalog(path, catalogue),
            (Err(_), Some(last)) => good = last.good.clone(),
            (Err(_), None) => {}
        }
        tell(&CatalogChanged { path: path.to_string_lossy().into_owned(), state: CatalogFileState::of(parsed) });
    }
    known.insert(path.to_path_buf(), Known { contents, good });
}

fn parse(contents: &[u8]) -> Result<Arc<Catalogue>, String> {
    let text = std::str::from_utf8(contents).map_err(|e| Chain::new(&e).to_string())?;
    Catalogue::parse(text).map(Arc::new).map_err(|e| Chain::new(&e).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ws::dispatch::{attach_catalog, attached_catalog, detach_catalog};

    const VOLTS: &str = "[meta]\nname = \"m\"\n\n[frame.can.0x100]\nlength = 8\n\n[[frame.can.0x100.signals]]\nname = \"Volts\"\nstart_bit = 0\nbit_length = 8\n";
    const BROKEN: &str = "[meta\nname = ";

    fn amps() -> String {
        VOLTS.replace("Volts", "Amps")
    }

    /// A catalogue file the decoder directory's first scan has already seen.
    struct Seen(PathBuf);

    impl Drop for Seen {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).ok();
        }
    }

    impl Seen {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("wiretap-follow-{tag}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let seen = Self(dir);
            seen.write(VOLTS);
            assert_eq!(seen.rescan(), None, "a first scan is no change");
            seen
        }

        fn path(&self) -> PathBuf {
            self.0.join("m.toml")
        }

        fn write(&self, text: &str) {
            std::fs::write(self.path(), text).unwrap();
        }

        fn told(&self, saved: bool) -> Option<Option<String>> {
            let mut told = None;
            follow(&self.path(), saved, |changed| {
                assert_eq!(Path::new(&changed.path), self.path());
                told = Some(changed.state.error.clone());
            });
            told
        }

        fn rescan(&self) -> Option<Option<String>> {
            self.told(false)
        }

        fn attach(&self, session: &str) {
            let path = self.path().to_string_lossy().into_owned();
            attach_catalog(session, Some(path), Catalogue::parse(VOLTS).unwrap());
        }
    }

    fn signal_of(session: &str) -> String {
        attached_catalog(session).unwrap().frames[0].signals[0].name.clone().unwrap()
    }

    #[test]
    fn a_changed_file_replaces_the_decoder_of_every_session_on_it() {
        let file = Seen::new("every-session");
        let other = Seen::new("every-session-other");
        file.attach("follow_a");
        file.attach("follow_b");
        other.attach("follow_other");
        let untouched = attached_catalog("follow_other").unwrap();

        file.write(&amps());
        assert_eq!(file.rescan(), Some(None));

        assert_eq!([signal_of("follow_a"), signal_of("follow_b")], ["Amps", "Amps"]);
        assert!(Arc::ptr_eq(&untouched, &attached_catalog("follow_other").unwrap()));
        ["follow_a", "follow_b", "follow_other"].into_iter().for_each(detach_catalog);
    }

    #[test]
    fn the_same_contents_reload_nothing() {
        let file = Seen::new("same");
        file.attach("follow_same");
        let before = attached_catalog("follow_same").unwrap();
        file.write(VOLTS);
        assert_eq!(file.rescan(), None);
        assert_eq!(file.told(true), None);
        assert!(Arc::ptr_eq(&before, &attached_catalog("follow_same").unwrap()));
        detach_catalog("follow_same");
    }

    #[test]
    fn one_save_seen_by_the_save_and_the_watcher_is_told_once() {
        let file = Seen::new("once");
        file.write(&amps());
        assert_eq!(file.told(true), Some(None));
        assert_eq!(file.rescan(), None);
    }

    #[test]
    fn a_broken_file_keeps_the_last_good_catalogue_until_a_good_save() {
        let file = Seen::new("broken");
        file.attach("follow_broken");

        file.write(BROKEN);
        let reason = Catalogue::parse(BROKEN).map_err(|e| Chain::new(&e).to_string()).unwrap_err();
        assert_eq!(file.rescan(), Some(Some(reason.clone())));
        assert_eq!(file_state(&file.path()).error, Some(reason));
        assert_eq!(signal_of("follow_broken"), "Volts");
        assert_eq!(file.rescan(), None, "the same broken file is told once");

        file.write(&amps());
        assert_eq!(file.rescan(), Some(None));
        assert_eq!(file_state(&file.path()), CatalogFileState::default());
        assert_eq!(signal_of("follow_broken"), "Amps");
        detach_catalog("follow_broken");
    }

    #[test]
    fn a_file_for_a_newer_wiretap_loads_and_is_marked() {
        let file = Seen::new("newer");
        file.attach("follow_newer");
        file.write(&amps().replace("[meta]", "[meta]\nformat = 99"));

        let mut told = None;
        follow(&file.path(), false, |changed| told = Some(changed.state.clone()));
        let state = told.unwrap();
        assert!(matches!(state.unsupported_format, Some(UnsupportedFormat::TooNew { format: 99, .. })), "{state:?}");
        assert_eq!(state.error, None);
        assert_eq!(file_state(&file.path()), state);
        assert_eq!(signal_of("follow_newer"), "Amps");
        detach_catalog("follow_newer");
    }

    #[test]
    fn a_deleted_file_keeps_its_last_good_decoder_and_is_no_error() {
        let file = Seen::new("deleted");
        file.attach("follow_deleted");
        std::fs::remove_file(file.path()).unwrap();
        assert_eq!(file.rescan(), None);
        assert_eq!(file_state(&file.path()), CatalogFileState::default());
        assert_eq!(signal_of("follow_deleted"), "Volts");

        file.write(VOLTS);
        assert_eq!(file.rescan(), None, "put back as it was");
        detach_catalog("follow_deleted");
    }

    #[test]
    fn a_file_outside_the_decoder_directory_is_followed_from_its_first_save() {
        let file = Seen::new("outside");
        KNOWN.lock().unwrap().remove(&file.path());
        file.attach("follow_outside");
        file.write(&amps());
        assert_eq!(file.told(true), Some(None));
        assert_eq!(signal_of("follow_outside"), "Amps");
        detach_catalog("follow_outside");
    }

    #[test]
    fn a_files_reads_are_its_last_good_ones() {
        let reads = |register: u16| format!("[meta]\nname = \"m\"\n\n[frame.modbus.r]\nregister_number = {register}\nlength = 1\n");
        let starts = |file: &Seen| polls(&file.path()).iter().map(|p| p.frame_id).collect::<Vec<_>>();
        let file = Seen::new("reads");
        assert_eq!(starts(&file), [0; 0]);

        for (text, expected) in [(reads(10), 10), (BROKEN.to_string(), 10), ("[still".to_string(), 10), (reads(20), 20)] {
            file.write(&text);
            file.rescan();
            assert_eq!(starts(&file), [expected]);
        }
    }
}
