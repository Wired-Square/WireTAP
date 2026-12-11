//! Provenance registry: which remote each local catalogue came from, and whether
//! the local copy is committed.
//!
//! Lives as `catalog-sources.json` beside `settings.json` in the app config dir.
//! Deliberately *not* in the catalogue TOML itself: that file gets committed
//! upstream, and "which fork I push to" / "what sha I last synced" is per-user,
//! per-machine state that has no business travelling with the decoder.
//!
//! ## The sync-state model
//!
//! For every tracked catalogue we store the **git blob SHA-1 of the exact bytes
//! last exchanged with the remote**. That is the same identifier GitHub returns in
//! its trees and contents responses, so one stored value answers two questions —
//! and the local one needs no network at all:
//!
//! | comparison                          | meaning                        |
//! |-------------------------------------|--------------------------------|
//! | `sha1(file) == synced_sha`          | committed, nothing to publish  |
//! | `sha1(file) != synced_sha`          | uncommitted local changes      |
//! | `remote_sha != synced_sha`          | upstream has moved             |
//! | both differ, and remote != local    | diverged, needs review         |

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use tauri::{AppHandle, Manager};

const REGISTRY_FILE: &str = "catalog-sources.json";
const SCHEMA_VERSION: u32 = 1;

/// Compute the git blob SHA-1 of some bytes: `sha1("blob {len}\0" + bytes)`.
///
/// Matches `git hash-object` exactly, which is the whole point — it lets us compare
/// a local file against a GitHub tree entry without fetching anything.
pub fn git_blob_sha(bytes: &[u8]) -> String {
    let mut hasher = Sha1::new();
    hasher.update(format!("blob {}\0", bytes.len()).as_bytes());
    hasher.update(bytes);
    wslib_bits::hex::format_bytes(&hasher.finalize(), "", wslib_bits::hex::Case::Lower)
}

/// Blob SHA of a file on disk, or `None` if it cannot be read.
pub fn git_blob_sha_of_file(path: &Path) -> Option<String> {
    std::fs::read(path).ok().map(|bytes| git_blob_sha(&bytes))
}

/// How the local file compares with the bytes last exchanged with the remote.
/// Computed from disk alone — no network.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum LocalState {
    /// No provenance entry — a purely local catalogue.
    Untracked,
    /// Byte-identical to what we last pushed or pulled.
    Committed,
    /// Edited since the last exchange.
    Modified,
    /// Tracked, but the file is gone.
    Missing,
}

/// How the remote compares. Only meaningful after an update check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RemoteState {
    Unknown,
    InSync,
    UpstreamAhead,
    Diverged,
}

/// How a local catalogue stands against its repository, as one answer.
///
/// [`LocalState`] and [`RemoteState`] are orthogonal on purpose — they are what blob
/// SHAs can prove without guessing — but every surface that lists catalogues wants a
/// single label, and the picker and the settings row must never disagree about which
/// one it is. So the collapse happens exactly once, in [`CatalogEntry::sync_status_of`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum SyncStatus {
    /// Not tracked against any repository — a purely local catalogue.
    LocalOnly,
    /// Local and remote both match the bytes last exchanged.
    InSync,
    /// Edited locally since the last exchange; the repository has not moved.
    LocalAhead,
    /// The repository has moved; the local copy has no edits of its own.
    RemoteAhead,
    /// Both sides moved. The only state that needs a decision.
    Diverged,
    /// Tracked, but the file is gone from the decoder directory.
    Missing,
    /// Tracked, but no update check has run, so the remote side is unknown.
    Unchecked,
}

/// The repository half of a subscription.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoEntry {
    /// Stable key from `CatalogSource::repo_id()`, e.g. `gh:{owner}/{repo}`.
    pub id: String,
    pub host: String,
    pub owner: String,
    pub repo: String,
    pub default_branch: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub web_url: Option<String>,
    /// The user's fork, once one exists. Set by the publish flow.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fork: Option<ForkRef>,
    /// Head commit at the last update check, **per ref**, so a check can skip
    /// listing a tree that cannot have changed.
    ///
    /// Per ref rather than per repository because a repository tracked at two refs
    /// has two heads; one shared field would be overwritten by whichever ref was
    /// checked last, and the short-circuit would then never fire for either.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub head_commits: Vec<RefHead>,
}

/// A repository the user has chosen to keep, independent of whether any
/// catalogue currently comes from it.
///
/// Deliberately *not* a flag on [`RepoEntry`]: that list is garbage-collected by
/// [`Registry::forget`] as soon as its last catalogue is forgotten, which would
/// silently drop a repository the user had explicitly saved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SavedRepo {
    /// Stable key from `CatalogSource::repo_id()` — same identity as `RepoEntry`.
    pub id: String,
    /// Canonical repository URL. Fed verbatim to `PublishRequest::repo_url`, which
    /// re-parses it, so the frontend never hands the backend a bare identity.
    pub url: String,
    pub owner: String,
    pub repo: String,
    /// Display name; falls back to `{owner}/{repo}` when unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub label: Option<String>,
    /// Ref to browse and import from. **Not** the publish branch — see
    /// `PublishRequest::branch`, which names a branch to create.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub git_ref: Option<String>,
    /// Repo-relative directory holding catalogues, e.g. `catalogs`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub directory: Option<String>,
    pub saved_at: String,
}

/// The head commit last seen on one ref.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RefHead {
    pub git_ref: String,
    pub commit: String,
}

/// A pull request worth polling, with everything needed to ask about it.
#[derive(Debug, Clone)]
pub struct OpenPull {
    pub catalog_id: String,
    pub owner: String,
    pub repo: String,
    pub number: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForkRef {
    pub owner: String,
    pub repo: String,
}

impl RepoEntry {
    /// Canonical `https://{host}/{owner}/{repo}` — the clone URL, and the base for a
    /// commit link.
    ///
    /// Shares the host normalisation with `CatalogSource::repo_url`: a repository first
    /// reached through a `raw.githubusercontent.com` URL stores that host verbatim, and
    /// `https://raw.githubusercontent.com/o/r` is not a clonable remote.
    pub fn repo_url(&self) -> String {
        let host = match self.host.as_str() {
            "raw.githubusercontent.com" => "github.com",
            other => other,
        };
        format!("https://{host}/{}/{}", self.owner, self.repo)
    }

    /// Head commit last seen on a ref, if this repository has been checked at it.
    pub fn head_for_ref(&self, git_ref: &str) -> Option<String> {
        self.head_commits
            .iter()
            .find(|h| h.git_ref == git_ref)
            .map(|h| h.commit.clone())
    }
}

/// Publish bookkeeping for one catalogue.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublishState {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr_number: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr_url: Option<String>,
    /// Whether that PR has landed. Pushed is not the same as merged, and for
    /// collaboration the difference is what people actually want to see.
    #[serde(default)]
    pub merged: bool,
}

/// One tracked catalogue.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogEntry {
    /// Derived from the subscription's natural key, so it survives a local rename
    /// and a re-import of the same remote file.
    pub id: String,
    pub repo_id: String,
    pub remote_path: String,
    pub git_ref: String,
    /// Git blob SHA-1 of the bytes last exchanged with the remote.
    pub synced_sha: String,
    /// Filename within the decoder dir. Keyed on the filename rather than an
    /// absolute path because the decoder dir is a user setting and iOS container
    /// UUIDs go stale.
    pub local_filename: String,
    pub imported_at: String,
    /// Last seen upstream sha, from an update check.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_sha: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publish: Option<PublishState>,
}

/// The stable id for a subscription: repository, path within it, and ref.
///
/// Not derived from the local filename — that changes on rename, which would both
/// break an in-flight relink and give the same subscription a new React key.
pub fn catalog_entry_id(repo_id: &str, remote_path: &str, git_ref: &str) -> String {
    let slug: String = format!("{repo_id}:{remote_path}@{git_ref}")
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    format!("cs_{slug}")
}

impl CatalogEntry {
    /// A new subscription, with its id derived rather than supplied.
    ///
    /// The one door, because that derivation is what
    /// [`Registry::upsert_catalog`]'s uniqueness rules rest on: an id spelled by hand
    /// would let two local files claim one upstream path, which is exactly the pair
    /// that makes publishing ambiguous. Callers set `synced_sha` through
    /// [`Self::mark_exchanged`] and fill `publish` if they have one.
    pub fn new(repo_id: &str, remote_path: &str, git_ref: &str, local_filename: &str) -> Self {
        Self {
            id: catalog_entry_id(repo_id, remote_path, git_ref),
            repo_id: repo_id.to_string(),
            remote_path: remote_path.to_string(),
            git_ref: git_ref.to_string(),
            synced_sha: String::new(),
            local_filename: local_filename.to_string(),
            imported_at: chrono::Utc::now().to_rfc3339(),
            remote_sha: None,
            publish: None,
        }
    }

    /// Does this entry describe the given remote file?
    pub fn matches_remote(&self, repo_id: &str, remote_path: &str, git_ref: &str) -> bool {
        self.repo_id == repo_id && self.remote_path == remote_path && self.git_ref == git_ref
    }

    /// Record that these exact bytes are what the remote holds — the one operation
    /// that moves both halves of the sync-state model at once.
    pub fn mark_exchanged(&mut self, blob_sha: String) {
        self.remote_sha = Some(blob_sha.clone());
        self.synced_sha = blob_sha;
    }

    /// Local sync state, by hashing the file on disk.
    pub fn local_state(&self, decoder_dir: &Path) -> LocalState {
        let sha = git_blob_sha_of_file(&decoder_dir.join(&self.local_filename));
        self.local_state_of(sha.as_deref())
    }

    /// Local sync state from an already-computed blob SHA. `None` means the file is
    /// not there.
    ///
    /// Split from [`Self::local_state`] so a caller that already holds the bytes —
    /// the decoder-directory scan reads every catalogue in full to pull its display
    /// name out — hashes them once instead of asking the disk again.
    ///
    /// Bytes matching `remote_sha` count as committed too — that is how accepting an
    /// upstream update reads, whichever route wrote the file (the editor's ordinary
    /// save, a copy in Finder, anything). Derived rather than promoted on write for
    /// exactly that reason, and it mirrors the "your bytes landed" rule
    /// [`Self::remote_state_of`] already applies. `synced_sha` is left alone because
    /// publish and `reconcile` both key off it.
    pub fn local_state_of(&self, local_sha: Option<&str>) -> LocalState {
        match local_sha {
            None => LocalState::Missing,
            Some(sha) if sha == self.synced_sha => LocalState::Committed,
            Some(sha) if self.remote_sha.as_deref() == Some(sha) => LocalState::Committed,
            Some(_) => LocalState::Modified,
        }
    }

    /// Remote sync state from an already-computed blob SHA. `remote_sha` is only
    /// populated by an update check, so this reports `Unknown` until one has run.
    ///
    /// Takes the SHA rather than a directory, which is what removed a second read of a
    /// file [`Self::local_state_of`] had just hashed. The local state is derived here
    /// rather than passed in: every caller computed it from this same SHA, and a pair
    /// that could disagree is a pair that eventually will.
    pub fn remote_state_of(&self, local_sha: Option<&str>) -> RemoteState {
        let Some(remote_sha) = self.remote_sha.as_deref() else {
            return RemoteState::Unknown;
        };
        if remote_sha == self.synced_sha {
            return RemoteState::InSync;
        }
        // Upstream moved. Whether that is a clean fast-forward or a divergence
        // depends on whether we also have local edits.
        //
        // "Upstream happens to match our local bytes, so the work landed" needs no arm
        // here: `local_state_of` already answers that case with `Committed`, so it
        // returns above. A second test for it was unreachable — reaching this point
        // requires the local sha to differ from the remote one.
        if self.local_state_of(local_sha) == LocalState::Modified {
            RemoteState::Diverged
        } else {
            RemoteState::UpstreamAhead
        }
    }

    /// This catalogue's one status label, from bytes the caller already hashed.
    ///
    /// Pure — no filesystem access — so the decoder-directory scan, which already
    /// holds every file's bytes, labels a row without reading it again.
    pub fn sync_status_of(&self, local_sha: Option<&str>) -> SyncStatus {
        SyncStatus::collapse(
            self.local_state_of(local_sha),
            self.remote_state_of(local_sha),
        )
    }
}

impl SyncStatus {
    /// Collapse the two orthogonal comparisons into one label.
    ///
    /// Arm order is load-bearing. A missing file outranks everything: there is
    /// nothing to compare, and every action offered for it would fail. Divergence
    /// outranks the one-way answers because it is the only state needing a decision.
    /// And "never checked" stays distinct from "checked and genuinely in sync" —
    /// `remote_sha` is only populated by an update check, so a freshly imported
    /// catalogue would otherwise claim a clean bill of health nobody verified.
    ///
    /// Deliberately exhaustive with no `_` arm: adding a variant to either input must
    /// be a compile error here, not a silently wrong label.
    pub fn collapse(local: LocalState, remote: RemoteState) -> Self {
        match (local, remote) {
            (LocalState::Untracked, _) => Self::LocalOnly,
            (LocalState::Missing, _) => Self::Missing,
            (_, RemoteState::Diverged) => Self::Diverged,
            // The "never offer a one-click pull over local edits" rule is enforced by
            // `remote_state_of`, which already returns Diverged for that case;
            // repeating it here would be a lower-authority copy.
            (_, RemoteState::UpstreamAhead) => Self::RemoteAhead,
            (LocalState::Modified, _) => Self::LocalAhead,
            (_, RemoteState::Unknown) => Self::Unchecked,
            (_, RemoteState::InSync) => Self::InSync,
        }
    }
}

/// What the registry knows about tracked filenames, lifted out of the lock so a
/// directory scan can label its rows without holding it.
///
/// An owned snapshot rather than a borrow because `CatalogSourceRegistry::read` drops
/// its guard when the closure returns — and because the scan that consumes this reads
/// files, which has no business happening inside the registry mutex.
#[derive(Debug, Clone, Default)]
pub struct SyncIndex {
    /// Keyed by [`filename_key`], so the lookup folds case exactly as
    /// [`filename_eq`] does. Several subscriptions per file, one per repository.
    by_filename: HashMap<String, Vec<CatalogEntry>>,
}

/// One file's answer for the directory scan: the folded status, and how many
/// repositories it was folded from.
///
/// One struct rather than two lookups, so the scan spends one [`filename_key`]
/// allocation per file — the same cost-consciousness that put the hash in
/// `scan_catalogs` in the first place.
#[derive(Debug, Clone, Copy)]
pub struct FileSync {
    pub status: SyncStatus,
    /// Zero exactly when the status is `LocalOnly`.
    pub tracked_repos: usize,
}

impl SyncIndex {
    /// Status for one file, given bytes the caller already read. `None` means it could
    /// not be read at all.
    ///
    /// Hashes only when something is actually tracking the file, so a directory of
    /// purely local catalogues costs no SHA-1 at all.
    pub fn status_for(&self, filename: &str, bytes: Option<&[u8]>) -> FileSync {
        let untracked = FileSync {
            status: SyncStatus::LocalOnly,
            tracked_repos: 0,
        };
        // Nothing is tracked at all — the common case for anyone who has never used
        // the sharing feature — so skip the key allocation for every file in the
        // directory, not just the miss.
        if self.by_filename.is_empty() {
            return untracked;
        }
        let Some(entries) = self.by_filename.get(&filename_key(filename)) else {
            return untracked;
        };
        FileSync {
            status: aggregate_status(entries, bytes.map(git_blob_sha).as_deref()),
            tracked_repos: entries.len(),
        }
    }
}

/// The one status for a local file, across every repository tracking it.
///
/// Folds the two orthogonal inputs and calls [`SyncStatus::collapse`] **once**, so
/// there is still exactly one place that turns a pair of states into a label.
/// Ranking the seven labels instead would be a second model of `collapse`'s own arm
/// order, and the two would drift.
///
/// One rule, in both directions: **a known, actionable answer outranks an unknown
/// one, which outranks a known nothing-to-do.** So a repository with a real pullable
/// update is not hidden behind one that has never been checked, and an unverified
/// claim of currency is not laundered into a verified one.
///
/// The fold is the identity for a single subscription, over every input pair — which
/// is what makes it a generalisation rather than a second answer, and is pinned by a
/// test.
fn aggregate_status<'a>(
    entries: impl IntoIterator<Item = &'a CatalogEntry>,
    local_sha: Option<&str>,
) -> SyncStatus {
    let mut local = LocalState::Untracked;
    let mut remote = RemoteState::InSync;
    for entry in entries {
        local = std::cmp::max_by_key(local, entry.local_state_of(local_sha), |s| s.rank());
        remote = std::cmp::max_by_key(remote, entry.remote_state_of(local_sha), |s| s.rank());
    }
    SyncStatus::collapse(local, remote)
}

impl LocalState {
    /// Rank for the fold. `Missing` is unanimous when it happens — every subscription
    /// in a group names one file, hence one hash — so its rank is defensive rather
    /// than discriminating. `Untracked` is the identity: no entries at all folds to
    /// it, and `collapse`'s first arm answers that with `LocalOnly`.
    ///
    /// Exhaustive with no `_` arm, the same property [`SyncStatus::collapse`] has, so
    /// a new variant is a compile error rather than a silently wrong rank. Deriving
    /// `Ord` instead would give one a silently wrong rank, and `RemoteState`'s
    /// declaration order is not its rank order anyway.
    fn rank(self) -> u8 {
        match self {
            Self::Untracked => 0,
            Self::Committed => 1,
            Self::Modified => 2,
            Self::Missing => 3,
        }
    }
}

impl RemoteState {
    /// Rank for the fold. See [`aggregate_status`] for the rule; exhaustive for the
    /// same reason as [`LocalState::rank`].
    fn rank(self) -> u8 {
        match self {
            Self::InSync => 0,
            Self::Unknown => 1,
            Self::UpstreamAhead => 2,
            Self::Diverged => 3,
        }
    }
}

/// The cached GitHub identity. Whether a token exists lives in the keychain; this is
/// only what we resolved it to, so the UI can show a login without a round trip.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct GitIdentity {
    pub host: String,
    pub login: String,
    #[serde(default)]
    pub scopes: Vec<String>,
    pub validated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Registry {
    #[serde(default = "default_schema")]
    pub schema: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<GitIdentity>,
    /// Repositories the user has saved. Survives catalogue GC — see [`SavedRepo`].
    #[serde(default)]
    pub saved_repos: Vec<SavedRepo>,
    /// The one saved repository used as the default publish target. An id rather
    /// than a per-entry flag, matching `default_read_profile` in `AppSettings`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub favourite_repo_id: Option<String>,
    /// Community repositories the user added themselves. The ones that ship with
    /// WireTAP are compiled in (see `community::BUILTIN`) and never stored here,
    /// so a shipped entry can be retired without leaving a stale copy behind.
    #[serde(default)]
    pub community_repos: Vec<SavedRepo>,
    #[serde(default)]
    pub repos: Vec<RepoEntry>,
    #[serde(default)]
    pub catalogs: Vec<CatalogEntry>,
}

fn default_schema() -> u32 {
    SCHEMA_VERSION
}

impl Default for Registry {
    fn default() -> Self {
        Self {
            schema: SCHEMA_VERSION,
            identity: None,
            saved_repos: Vec::new(),
            favourite_repo_id: None,
            community_repos: Vec::new(),
            repos: Vec::new(),
            catalogs: Vec::new(),
        }
    }
}

impl Registry {
    pub fn repo(&self, repo_id: &str) -> Option<&RepoEntry> {
        self.repos.iter().find(|r| r.id == repo_id)
    }

    pub fn catalog_for_remote(
        &self,
        repo_id: &str,
        remote_path: &str,
        git_ref: &str,
    ) -> Option<&CatalogEntry> {
        self.catalogs
            .iter()
            .find(|c| c.matches_remote(repo_id, remote_path, git_ref))
    }

    /// This file's subscription to one repository.
    ///
    /// Unambiguous by the `(local_filename, repo_id)` uniqueness [`upsert_catalog`]
    /// enforces. There is deliberately no unscoped filename lookup: a file may be
    /// tracked against several repositories, so an unscoped one would return an
    /// arbitrary member, and a publish that resolved the wrong entry silently opens
    /// a rival pull request against a fresh path instead of adding a commit to the
    /// existing one.
    pub fn catalog_for(&self, filename: &str, repo_id: &str) -> Option<&CatalogEntry> {
        self.catalogs
            .iter()
            .find(|c| c.repo_id == repo_id && filename_eq(&c.local_filename, filename))
    }

    /// Every subscription of one local file, one per repository.
    pub fn catalogs_for_file<'a>(&'a self, filename: &'a str) -> impl Iterator<Item = &'a CatalogEntry> {
        self.catalogs.iter().filter(move |c| filename_eq(&c.local_filename, filename))
    }

    pub fn catalog_by_id(&self, id: &str) -> Option<&CatalogEntry> {
        self.catalogs.iter().find(|c| c.id == id)
    }

    pub fn catalog_by_id_mut(&mut self, id: &str) -> Option<&mut CatalogEntry> {
        self.catalogs.iter_mut().find(|c| c.id == id)
    }

    fn repo_mut(&mut self, repo_id: &str) -> Option<&mut RepoEntry> {
        self.repos.iter_mut().find(|r| r.id == repo_id)
    }

    /// Mutate one entry by id, reporting whether it was found.
    pub fn update_catalog_by_id(&mut self, id: &str, f: impl FnOnce(&mut CatalogEntry)) -> bool {
        self.catalog_by_id_mut(id).map(f).is_some()
    }

    /// Record the fork of an upstream, so later publishes reuse it rather than
    /// re-probing (which guesses the wrong name when GitHub suffixed it `-1`).
    pub fn set_fork(&mut self, repo_id: &str, fork: ForkRef) {
        if let Some(repo) = self.repo_mut(repo_id) {
            repo.fork = Some(fork);
        }
    }

    /// Insert or replace the repository entry, preserving fork and check state the
    /// caller did not supply.
    pub fn upsert_repo(&mut self, mut entry: RepoEntry) {
        if let Some(existing) = self.repos.iter().position(|r| r.id == entry.id) {
            let previous = &self.repos[existing];
            entry.fork = entry.fork.or_else(|| previous.fork.clone());
            if entry.head_commits.is_empty() {
                entry.head_commits = previous.head_commits.clone();
            }
            self.repos[existing] = entry;
        } else {
            self.repos.push(entry);
        }
    }

    /// Pull requests still worth polling — open, with a number, and resolvable to a
    /// repository. Merged ones are skipped: once landed the answer cannot change, and
    /// re-polling them spends a request per click.
    pub fn open_pulls(&self, repo_id: Option<&str>, catalog_id: Option<&str>) -> Vec<OpenPull> {
        self.catalogs
            .iter()
            .filter(|c| repo_id.is_none_or(|id| id == c.repo_id))
            .filter(|c| catalog_id.is_none_or(|id| id == c.id))
            .filter_map(|c| {
                let publish = c.publish.as_ref()?;
                let number = publish.pr_number?;
                let repo = self.repo(&c.repo_id)?;
                (!publish.merged).then(|| OpenPull {
                    catalog_id: c.id.clone(),
                    owner: repo.owner.clone(),
                    repo: repo.repo.clone(),
                    number,
                })
            })
            .collect()
    }

    /// Record the upstream sha for a catalogue. Returns whether it moved, so a batch
    /// write can tell whether anything is worth persisting.
    pub fn set_remote_sha(&mut self, catalog_id: &str, sha: &str) -> bool {
        let Some(entry) = self.catalog_by_id_mut(catalog_id) else {
            return false;
        };
        if entry.remote_sha.as_deref() == Some(sha) {
            return false;
        }
        entry.remote_sha = Some(sha.to_string());
        true
    }

    /// Record the head commit seen on a ref. Returns whether it moved.
    pub fn set_head_for_ref(&mut self, repo_id: &str, git_ref: &str, commit: &str) -> bool {
        let Some(repo) = self.repo_mut(repo_id) else {
            return false;
        };
        match repo.head_commits.iter_mut().find(|h| h.git_ref == git_ref) {
            Some(head) if head.commit == commit => return false,
            Some(head) => head.commit = commit.to_string(),
            None => repo.head_commits.push(RefHead {
                git_ref: git_ref.to_string(),
                commit: commit.to_string(),
            }),
        }
        true
    }

    /// Insert or replace a subscription, and the only place the two uniqueness rules
    /// are enforced.
    ///
    /// * **One subscription per (file, repository)** — the key that used to be the
    ///   filename alone. Widening it is what lets one decoder be tracked against a
    ///   fork and its upstream at once, each with its own `synced_sha`.
    /// * **One local file per remote subscription** — `id` is derived from
    ///   repository, path and ref, so two local files claiming one upstream path
    ///   would make publishing ambiguous. `duplicate_catalog` avoids creating that
    ///   pair; this makes it unrepresentable.
    ///
    /// Both are dropped in one pass, and removing two entries is correct: each was a
    /// claim the new entry supersedes.
    pub fn upsert_catalog(&mut self, entry: CatalogEntry) {
        self.catalogs.retain(|c| {
            c.id != entry.id
                && !(c.repo_id == entry.repo_id
                    && filename_eq(&c.local_filename, &entry.local_filename))
        });
        self.catalogs.push(entry);
    }

    /// Save a repository, or update the one already held under the same id.
    ///
    /// The first save becomes the favourite: a one-entry list with nothing
    /// starred would leave the publish dropdown with no default for no reason.
    pub fn save_repo(&mut self, entry: SavedRepo) {
        // An empty list can only be an insert, so the star is settled before the
        // upsert rather than reported back out of it.
        if self.saved_repos.is_empty() {
            self.favourite_repo_id = Some(entry.id.clone());
        }
        upsert_by_id(&mut self.saved_repos, entry);
    }

    /// Drop a saved repository. Returns whether anything was removed.
    ///
    /// Clears the favourite when it was the one removed — otherwise the publish
    /// dropdown defaults to an id that is no longer in the list.
    pub fn forget_saved_repo(&mut self, repo_id: &str) -> bool {
        let removed = remove_by_id(&mut self.saved_repos, repo_id);
        if removed && self.favourite_repo_id.as_deref() == Some(repo_id) {
            self.favourite_repo_id = None;
        }
        removed
    }

    /// Add a community repository, or update the one already held under the same id.
    ///
    /// Unlike [`Registry::save_repo`] there is no favourite to seed: community
    /// repositories are an import source, never a publish target.
    pub fn save_community_repo(&mut self, entry: SavedRepo) {
        upsert_by_id(&mut self.community_repos, entry);
    }

    /// Drop a community repository. Returns whether anything was removed.
    pub fn forget_community_repo(&mut self, repo_id: &str) -> bool {
        remove_by_id(&mut self.community_repos, repo_id)
    }

    /// Star one saved repository, or clear the star with `None`. Reports whether it
    /// took: an id that is not in the list is refused, so the caller can say so
    /// rather than leave the UI showing a star that silently reverts.
    pub fn set_favourite_repo(&mut self, repo_id: Option<String>) -> bool {
        let known = repo_id
            .as_deref()
            .is_none_or(|id| self.saved_repos.iter().any(|r| r.id == id));
        if known {
            self.favourite_repo_id = repo_id;
        }
        known
    }

    /// Drop **every** repository's subscription to a filename. Returns whether
    /// anything was removed.
    ///
    /// Plural on purpose: the caller is an in-app delete, and a subscription to a
    /// file that no longer exists is dead whichever repository holds it.
    pub fn forget_filename(&mut self, filename: &str) -> bool {
        self.forget(|c| filename_eq(&c.local_filename, filename))
    }

    /// Drop a catalogue entry by id. Returns whether anything was removed.
    pub fn forget_id(&mut self, id: &str) -> bool {
        self.forget(|c| c.id == id)
    }

    fn forget(&mut self, matches: impl Fn(&CatalogEntry) -> bool) -> bool {
        let before = self.catalogs.len();
        self.catalogs.retain(|c| !matches(c));
        let removed = self.catalogs.len() != before;
        if removed {
            // Keep only repositories some catalogue still references.
            let referenced: HashSet<&str> =
                self.catalogs.iter().map(|c| c.repo_id.as_str()).collect();
            self.repos.retain(|r| referenced.contains(r.id.as_str()));
        }
        removed
    }

    /// Point a filename's subscriptions at a new name, following an in-app rename.
    ///
    /// Moves **all** of them. Moving only the first would leave every other
    /// repository's subscription naming a file that no longer exists, reporting
    /// `Missing` for ever — and nothing would ever fix it, because the in-app hook
    /// is the only layer that can follow a rename of a modified file.
    pub fn rename_filename(&mut self, old: &str, new: &str) -> bool {
        // If the destination already had subscriptions, the rename overwrote that
        // file, so they are dropped.
        self.catalogs
            .retain(|c| !filename_eq(&c.local_filename, new) || filename_eq(&c.local_filename, old));
        let mut moved = false;
        for entry in self
            .catalogs
            .iter_mut()
            .filter(|c| filename_eq(&c.local_filename, old))
        {
            entry.local_filename = new.to_string();
            moved = true;
        }
        moved
    }

    /// Reconcile against the decoder directory, following renames made outside the
    /// app. Returns whether anything changed (so the caller can skip a disk write).
    ///
    /// A missing file is matched by content against the other catalogues in the
    /// directory. Hashing is lazy: in the normal case, where every tracked file is
    /// present, nothing is read beyond the directory listing.
    ///
    /// This complements — and does not duplicate — the in-app rename hook. The hook
    /// covers a rename of a *modified* file, which content matching cannot, because
    /// `synced_sha` describes the last-exchanged bytes rather than what is on disk.
    ///
    /// Matching is per **filename group**, not per entry. A file tracked against two
    /// repositories has two subscriptions whose `synced_sha` values legitimately
    /// differ — push to one, edit, push to the other — so a per-entry loop would
    /// relink only the one that happens to match the disk and orphan its sibling.
    /// The group relinks as a unit, on any of its shas.
    #[cfg(test)]
    pub fn reconcile(&mut self, decoder_dir: &Path) -> bool {
        let present = list_toml_filenames(decoder_dir);
        let shas = blob_shas(decoder_dir, &self.unclaimed_when_missing(&present));
        self.relink(&present, &shas)
    }

    /// One grouping answers which filenames are missing, which are claimed (so not
    /// rename candidates), and what shas a group will accept. Keyed through `filename_key`, which owns the case fold — a second
    /// spelling of it here would drift the moment it learns anything.
    fn shas_by_filename_key(&self) -> HashMap<String, HashSet<&str>> {
        let mut by_key: HashMap<String, HashSet<&str>> = HashMap::new();
        for c in &self.catalogs {
            by_key
                .entry(filename_key(&c.local_filename))
                .or_default()
                .insert(c.synced_sha.as_str());
        }
        by_key
    }

    /// The present files `relink` would match by content: none while every tracked
    /// file is present, so hashing is lazy.
    pub fn unclaimed_when_missing(&self, present: &[String]) -> Vec<String> {
        let by_key = self.shas_by_filename_key();
        if by_key.keys().all(|key| present.iter().any(|n| filename_eq(n, key))) {
            return Vec::new();
        }
        present
            .iter()
            .filter(|name| !by_key.contains_key(&filename_key(name)))
            .cloned()
            .collect()
    }

    /// The second half of a reconcile: `present` lists the decoder directory and
    /// `shas` hashes what `unclaimed_when_missing` named.
    pub fn relink(&mut self, present: &[String], shas: &HashMap<String, String>) -> bool {
        let is_present = |name: &str| present.iter().any(|n| filename_eq(n, name));
        let by_key = self.shas_by_filename_key();
        let missing: Vec<(&String, &HashSet<&str>)> = by_key
            .iter()
            .filter(|(key, _)| !is_present(key))
            .collect();
        if missing.is_empty() {
            return false;
        }

        let unclaimed: Vec<(String, String)> = present
            .iter()
            .filter(|name| !by_key.contains_key(&filename_key(name)))
            .filter_map(|name| shas.get(name).map(|sha| (name.clone(), sha.clone())))
            .collect();

        // Resolve every group first, then apply — because the second ambiguity guard
        // below can only be checked once all the intents are known.
        let mut intents: Vec<(String, String)> = Vec::new();
        for (key, shas) in missing {
            let mut matches = unclaimed.iter().filter(|(_, sha)| shas.contains(sha.as_str()));
            // Exactly one file for this group, or we would be guessing.
            if let (Some((name, _)), None) = (matches.next(), matches.next()) {
                intents.push((key.clone(), name.clone()));
            }
        }
        // …and exactly one group per file, for the same reason. Without this, two
        // missing groups both matching one file would each take it, leaving two
        // subscriptions to one repository for one filename — the pair
        // `upsert_catalog` exists to prevent, after which `catalog_for` is ambiguous
        // again. It also makes the outcome independent of `self.catalogs` ordering.
        let mut wanted_by: HashMap<String, usize> = HashMap::new();
        for (_, name) in &intents {
            *wanted_by.entry(name.clone()).or_default() += 1;
        }
        intents.retain(|(_, name)| wanted_by[name] == 1);

        for (key, name) in &intents {
            for entry in self
                .catalogs
                .iter_mut()
                .filter(|c| filename_key(&c.local_filename) == *key)
            {
                tlog!(
                    "[catalog_share] relinked {} → {} by content hash ({})",
                    entry.local_filename,
                    name,
                    entry.repo_id
                );
                entry.local_filename = name.clone();
            }
        }
        !intents.is_empty()
    }

    /// Snapshot the tracked subscriptions for labelling a directory scan.
    pub fn sync_index(&self) -> SyncIndex {
        let mut by_filename: HashMap<String, Vec<CatalogEntry>> = HashMap::new();
        for entry in &self.catalogs {
            by_filename
                .entry(filename_key(&entry.local_filename))
                .or_default()
                .push(entry.clone());
        }
        SyncIndex { by_filename }
    }
}

/// Filenames compare case-insensitively — macOS is case-insensitive, so
/// `Catalog.toml` and `catalog.toml` are the same file there.
fn filename_eq(a: &str, b: &str) -> bool {
    filename_key(a) == filename_key(b)
}

/// The same rule as [`filename_eq`], as a map key.
///
/// One owner, two shapes: a lookup that precomputes the key must not encode the
/// fold a second time, or the two drift the moment this learns anything — Unicode
/// folding, or the NFC/NFD normalisation macOS actually needs for an accented
/// filename. A drifted key reverts a badge to `localOnly`, which reads as a
/// perfectly plausible local file rather than as a fault.
fn filename_key(s: &str) -> String {
    s.to_ascii_lowercase()
}

/// Add a repository to a curated list, or update the one already under its id.
///
/// Named for the mechanism rather than the list, so it does not read as a second
/// [`Registry::upsert_repo`] — that one owns the provenance `repos`. One owner for
/// both curated lists, because the rule that `saved_at` survives an edit — an edit
/// is not a re-add — is the sort of thing that drifts when written twice.
fn upsert_by_id(list: &mut Vec<SavedRepo>, mut entry: SavedRepo) {
    match list.iter_mut().find(|r| r.id == entry.id) {
        Some(existing) => {
            entry.saved_at = existing.saved_at.clone();
            *existing = entry;
        }
        None => list.push(entry),
    }
}

/// Drop a repository from a curated list. Returns whether anything was removed.
fn remove_by_id(list: &mut Vec<SavedRepo>, repo_id: &str) -> bool {
    let before = list.len();
    list.retain(|r| r.id != repo_id);
    list.len() != before
}

/// Names of every `*.toml` at the top level of the decoder dir. Names only: the
/// common reconcile path needs no file contents.
fn list_toml_filenames(decoder_dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(decoder_dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let is_toml = path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("toml"));
            is_toml
                .then(|| path.file_name()?.to_str().map(str::to_string))
                .flatten()
        })
        .collect()
}

fn blob_shas(decoder_dir: &Path, filenames: &[String]) -> HashMap<String, String> {
    filenames
        .iter()
        .filter_map(|name| git_blob_sha_of_file(&decoder_dir.join(name)).map(|sha| (name.clone(), sha)))
        .collect()
}

// ── Managed state ────────────────────────────────────────────────────────────

/// Tauri-managed registry, mirroring the shape of `CatalogCache` in `catalog.rs`.
/// The file is read and written outside `inner`, so a slow disk never holds up a reader.
#[derive(Default)]
pub struct CatalogSourceRegistry {
    inner: Mutex<Option<Registry>>,
    edits: AtomicU64,
    /// The newest edit on disk, held across the write so an older snapshot never
    /// lands after a newer one.
    written: Mutex<u64>,
}

type RegistryPath<'a> = &'a dyn Fn() -> Result<PathBuf, String>;

impl CatalogSourceRegistry {
    /// Read the registry, loading from disk on first use.
    pub fn read<T>(&self, app: &AppHandle, f: impl FnOnce(&Registry) -> T) -> T {
        self.with_loaded(&|| registry_path(app), |r| f(r))
    }

    /// Mutate the registry and persist it unconditionally.
    pub fn write<T>(&self, app: &AppHandle, f: impl FnOnce(&mut Registry) -> T) -> T {
        self.mutate(app, |r| (f(r), true)).0
    }

    /// Mutate the registry, persisting only when the closure reports a change.
    ///
    /// Used by read-mostly paths like `reconcile`, which would otherwise rewrite
    /// `catalog-sources.json` on every invocation to record nothing.
    pub fn write_if(&self, app: &AppHandle, f: impl FnOnce(&mut Registry) -> bool) -> bool {
        let (changed, _) = self.mutate(app, |r| {
            let changed = f(r);
            (changed, changed)
        });
        changed
    }

    /// Mutate and persist, reporting a write failure to the caller.
    ///
    /// For state the *user* typed and expects to keep — the saved repositories.
    /// Provenance can be swallowed on failure because it is re-derived on the next
    /// browse; a curated list cannot, or the UI reports a repository saved when
    /// nothing reached disk and it is gone at the next restart.
    /// The closure reports whether it changed anything, so a refused mutation does
    /// not rewrite the file to record nothing — same rule as [`Self::write_if`].
    pub fn write_checked<T>(
        &self,
        app: &AppHandle,
        f: impl FnOnce(&mut Registry) -> (T, bool),
    ) -> Result<T, String> {
        let (result, saved) = self.update(&|| registry_path(app), f);
        saved.unwrap_or(Ok(())).map(|()| result)
    }

    /// A reconcile with the directory listed and hashed outside the lock.
    pub fn reconcile(&self, app: &AppHandle, decoder_dir: &Path) -> bool {
        let present = list_toml_filenames(decoder_dir);
        let shas = blob_shas(decoder_dir, &self.read(app, |r| r.unclaimed_when_missing(&present)));
        self.write_if(app, |r| r.relink(&present, &shas))
    }

    fn mutate<T>(&self, app: &AppHandle, f: impl FnOnce(&mut Registry) -> (T, bool)) -> (T, bool) {
        let (result, saved) = self.update(&|| registry_path(app), f);
        if let Some(Err(e)) = &saved {
            // Provenance is advisory; a failed write must not fail the command.
            tlog!("[catalog_share] failed to persist registry: {}", e);
        }
        (result, saved.is_some())
    }

    fn with_loaded<T>(&self, path: RegistryPath, f: impl FnOnce(&mut Registry) -> T) -> T {
        if self.lock().is_none() {
            let loaded = load(path);
            self.lock().get_or_insert(loaded);
        }
        f(self.lock().get_or_insert_with(Registry::default))
    }

    /// Apply `f`, then write the registry if it reports a change. `None` when nothing was written.
    fn update<T>(
        &self,
        path: RegistryPath,
        f: impl FnOnce(&mut Registry) -> (T, bool),
    ) -> (T, Option<Result<(), String>>) {
        let (result, snapshot) = self.with_loaded(path, |r| {
            let (result, changed) = f(r);
            let edit = || self.edits.fetch_add(1, Ordering::Relaxed) + 1;
            (result, changed.then(|| (edit(), serde_json::to_string_pretty(r))))
        });
        (result, snapshot.map(|(edit, json)| self.persist(path, edit, json)))
    }

    fn persist(&self, path: RegistryPath, edit: u64, json: serde_json::Result<String>) -> Result<(), String> {
        let mut written = self.written.lock().unwrap_or_else(|e| e.into_inner());
        if *written > edit {
            return Ok(());
        }
        let json = json.map_err(|e| format!("Failed to serialise registry: {e}"))?;
        crate::catalog::write_file_atomically(&path()?, json.as_bytes())?;
        *written = edit;
        Ok(())
    }

    fn lock(&self) -> MutexGuard<'_, Option<Registry>> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }
}

fn registry_path(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_config_dir()
        .map_err(|e| format!("Failed to get app config dir: {e}"))?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("Failed to create app config dir: {e}"))?;
    Ok(dir.join(REGISTRY_FILE))
}

fn load(path: RegistryPath) -> Registry {
    let Ok(path) = path() else {
        return Registry::default();
    };
    if !path.exists() {
        return Registry::default();
    }
    match std::fs::read_to_string(&path).map(|c| serde_json::from_str::<Registry>(&c)) {
        Ok(Ok(registry)) => registry,
        Ok(Err(e)) => {
            // A corrupt registry must not block the app: provenance is advisory.
            tlog!(
                "[catalog_share] registry at {:?} is unreadable ({}); starting fresh",
                path,
                e
            );
            Registry::default()
        }
        Err(e) => {
            tlog!("[catalog_share] could not read registry: {}", e);
            Registry::default()
        }
    }
}

// ── Lifecycle hooks, called from catalog.rs ──────────────────────────────────

/// Follow an in-app rename so provenance is not lost.
pub fn on_catalog_renamed(app: &AppHandle, old_filename: &str, new_filename: &str) {
    app.state::<CatalogSourceRegistry>()
        .write_if(app, |r| r.rename_filename(old_filename, new_filename));
}

/// Drop provenance for a deleted catalogue.
///
/// Note the asymmetry with an out-of-app delete, which leaves the entry in place
/// for `reconcile` to report as missing: an in-app delete is explicit intent, so it
/// forgets the subscription outright.
pub fn on_catalog_deleted(app: &AppHandle, filename: &str) {
    app.state::<CatalogSourceRegistry>()
        .write_if(app, |r| r.forget_filename(filename));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(filename: &str, sha: &str) -> CatalogEntry {
        let remote_path = format!("catalogs/{filename}");
        CatalogEntry {
            id: catalog_entry_id("gh:owner/repo", &remote_path, "main"),
            repo_id: "gh:owner/repo".to_string(),
            remote_path,
            git_ref: "main".to_string(),
            synced_sha: sha.to_string(),
            local_filename: filename.to_string(),
            imported_at: "2026-07-30T00:00:00Z".to_string(),
            remote_sha: None,
            publish: None,
        }
    }

    /// The same catalogue tracked against a second repository — the shape the whole
    /// multi-subscription model exists for.
    fn entry_in(repo_id: &str, filename: &str, sha: &str) -> CatalogEntry {
        let remote_path = format!("catalogs/{filename}");
        CatalogEntry {
            id: catalog_entry_id(repo_id, &remote_path, "main"),
            repo_id: repo_id.to_string(),
            remote_path,
            git_ref: "main".to_string(),
            synced_sha: sha.to_string(),
            local_filename: filename.to_string(),
            imported_at: "2026-07-30T00:00:00Z".to_string(),
            remote_sha: None,
            publish: None,
        }
    }

    fn repo() -> RepoEntry {
        RepoEntry {
            id: "gh:owner/repo".to_string(),
            host: "github.com".to_string(),
            owner: "owner".to_string(),
            repo: "repo".to_string(),
            default_branch: "main".to_string(),
            web_url: None,
            fork: None,
            head_commits: Vec::new(),
        }
    }

    /// A saved repo whose id is `gh:{owner}/{repo}`, mirroring `repo_id()`.
    fn saved(id: &str) -> SavedRepo {
        let (owner, repo) = id.trim_start_matches("gh:").split_once('/').expect("owner/repo");
        SavedRepo {
            id: id.to_string(),
            url: format!("https://github.com/{owner}/{repo}"),
            owner: owner.to_string(),
            repo: repo.to_string(),
            label: None,
            git_ref: None,
            directory: None,
            saved_at: "2026-01-01T00:00:00Z".to_string(),
        }
    }

    impl Registry {
        /// Test-only lookup; production code reaches entries via `catalog_for_remote`
        /// or by iterating `catalogs`.
        fn by_filename(&self, filename: &str) -> Option<&CatalogEntry> {
            self.catalogs
                .iter()
                .find(|c| filename_eq(&c.local_filename, filename))
        }

        fn state_of(&self, decoder_dir: &Path, filename: &str) -> LocalState {
            self.by_filename(filename)
                .map(|e| e.local_state(decoder_dir))
                .unwrap_or(LocalState::Untracked)
        }
    }

    /// Scratch dir per test, since several write real files.
    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "wiretap-registry-{tag}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    /// The load-bearing property: our hash must equal `git hash-object`.
    /// Values verified with `printf '%s' "<content>" | git hash-object --stdin`.
    #[test]
    fn a_raw_host_normalises_to_a_clonable_remote() {
        // A repository first reached through a raw.githubusercontent.com URL keeps
        // that host; cloning it verbatim would fail with nothing useful to say.
        let entry = RepoEntry {
            id: "gh:o/r".into(),
            host: "raw.githubusercontent.com".into(),
            owner: "o".into(),
            repo: "r".into(),
            default_branch: "main".into(),
            web_url: None,
            fork: None,
            head_commits: Vec::new(),
        };
        assert_eq!(entry.repo_url(), "https://github.com/o/r");
    }

    #[test]
    fn blob_sha_matches_git_hash_object() {
        assert_eq!(
            git_blob_sha(b""),
            "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391"
        );
        assert_eq!(
            git_blob_sha(b"hello"),
            "b6fc4c620b67d95f953a5c1c1230aaab5db5a1b0"
        );
        assert_eq!(
            git_blob_sha(b"hello\n"),
            "ce013625030ba8dba906f756967f9e9ca394464a"
        );
    }

    /// Byte-exactness matters: line-ending or trailing-newline drift is a real diff
    /// on GitHub, so it must be a real difference here too.
    #[test]
    fn blob_sha_is_sensitive_to_line_endings_and_trailing_newline() {
        let lf = git_blob_sha(b"[meta]\nname = \"X\"\n");
        let crlf = git_blob_sha(b"[meta]\r\nname = \"X\"\r\n");
        let no_trailing = git_blob_sha(b"[meta]\nname = \"X\"");
        assert_ne!(lf, crlf);
        assert_ne!(lf, no_trailing);
    }

    /// The id must not move when the local file is renamed, and must be identical
    /// for a re-import of the same remote file.
    #[test]
    fn entry_id_is_derived_from_the_subscription_not_the_filename() {
        let a = catalog_entry_id("gh:owner/repo", "catalogs/x.toml", "main");
        assert_eq!(a, catalog_entry_id("gh:owner/repo", "catalogs/x.toml", "main"));
        assert_ne!(a, catalog_entry_id("gh:owner/repo", "catalogs/x.toml", "dev"));
        assert_ne!(a, catalog_entry_id("gh:other/repo", "catalogs/x.toml", "main"));
        assert!(a.starts_with("cs_"));
        assert!(
            a.chars().all(|c| c == '_' || c.is_ascii_alphanumeric()),
            "id must be safe to use as a key: {a}"
        );
    }

    #[test]
    fn round_trips_through_json() {
        let mut registry = Registry::default();
        registry.upsert_repo(repo());
        registry.upsert_catalog(entry("x.toml", "abc"));
        registry.save_repo(saved("gh:owner/repo"));
        registry.save_community_repo(saved("gh:someone/shared"));

        let json = serde_json::to_string(&registry).expect("serialises");
        let parsed: Registry = serde_json::from_str(&json).expect("deserialises");

        assert_eq!(parsed.schema, SCHEMA_VERSION);
        assert_eq!(parsed.catalogs.len(), 1);
        assert_eq!(parsed.catalogs[0].synced_sha, "abc");
        assert_eq!(parsed.repos.len(), 1);
        assert_eq!(parsed.saved_repos, vec![saved("gh:owner/repo")]);
        assert_eq!(parsed.favourite_repo_id.as_deref(), Some("gh:owner/repo"));
        assert_eq!(parsed.community_repos, vec![saved("gh:someone/shared")]);
    }

    #[test]
    fn empty_json_object_loads_as_default() {
        let parsed: Registry = serde_json::from_str("{}").expect("tolerates a bare object");
        assert_eq!(parsed.schema, SCHEMA_VERSION);
        assert!(parsed.catalogs.is_empty());
        assert!(parsed.saved_repos.is_empty());
        assert!(parsed.favourite_repo_id.is_none());
        assert!(
            parsed.community_repos.is_empty(),
            "a registry written before community repos existed must still load"
        );
    }

    #[test]
    fn rename_moves_the_entry() {
        let mut registry = Registry::default();
        registry.upsert_catalog(entry("old.toml", "abc"));
        assert!(registry.rename_filename("old.toml", "new.toml"));
        assert!(registry.by_filename("old.toml").is_none());
        assert_eq!(
            registry.by_filename("new.toml").unwrap().synced_sha,
            "abc"
        );
    }

    #[test]
    fn rename_onto_an_existing_name_replaces_it() {
        let mut registry = Registry::default();
        registry.upsert_catalog(entry("a.toml", "aaa"));
        registry.upsert_catalog(entry("b.toml", "bbb"));
        assert!(registry.rename_filename("a.toml", "b.toml"));
        assert_eq!(registry.catalogs.len(), 1);
        assert_eq!(
            registry.by_filename("b.toml").unwrap().synced_sha,
            "aaa"
        );
    }

    #[test]
    fn rename_moves_every_repositorys_subscription() {
        let mut registry = Registry::default();
        registry.upsert_catalog(entry_in("gh:owner/repo", "old.toml", "abc"));
        registry.upsert_catalog(entry_in("gh:other/fork", "old.toml", "def"));
        assert!(registry.rename_filename("old.toml", "new.toml"));
        // Moving only the first would leave the other naming a file that is gone,
        // reporting `Missing` for ever with nothing able to fix it.
        assert_eq!(registry.catalogs.len(), 2);
        assert!(registry
            .catalogs
            .iter()
            .all(|c| c.local_filename == "new.toml"));
    }

    #[test]
    fn filenames_compare_case_insensitively() {
        let mut registry = Registry::default();
        registry.upsert_catalog(entry("Catalog.toml", "abc"));
        assert!(registry.by_filename("catalog.toml").is_some());
        // An upsert of the other casing replaces rather than duplicates.
        registry.upsert_catalog(entry("catalog.toml", "def"));
        assert_eq!(registry.catalogs.len(), 1);
    }

    /// The relaxation the whole change turns on: one decoder, two repositories, each
    /// with its own last-exchanged bytes.
    #[test]
    fn one_catalogue_can_be_tracked_against_two_repositories() {
        let mut registry = Registry::default();
        registry.upsert_catalog(entry_in("gh:owner/repo", "x.toml", "aaa"));
        registry.upsert_catalog(entry_in("gh:other/fork", "x.toml", "bbb"));

        assert_eq!(registry.catalogs.len(), 2);
        assert_eq!(
            registry.catalog_for("x.toml", "gh:owner/repo").unwrap().synced_sha,
            "aaa"
        );
        assert_eq!(
            registry.catalog_for("x.toml", "gh:other/fork").unwrap().synced_sha,
            "bbb"
        );
        assert!(registry.catalog_for("x.toml", "gh:nobody/nope").is_none());
    }

    /// …but only once each. A second push to the same repository moves the same
    /// subscription rather than accumulating one per target path.
    #[test]
    fn a_second_publish_to_the_same_repository_replaces_rather_than_duplicates() {
        let mut registry = Registry::default();
        registry.upsert_catalog(entry_in("gh:owner/repo", "x.toml", "aaa"));

        let mut moved = entry_in("gh:owner/repo", "x.toml", "bbb");
        moved.remote_path = "decoders/x.toml".to_string();
        moved.id = catalog_entry_id("gh:owner/repo", &moved.remote_path, "main");
        registry.upsert_catalog(moved);

        assert_eq!(registry.catalogs.len(), 1);
        let entry = registry.catalog_for("x.toml", "gh:owner/repo").unwrap();
        assert_eq!(entry.remote_path, "decoders/x.toml");
        assert_eq!(entry.synced_sha, "bbb");
    }

    /// The other half of the key. Two local files claiming one upstream path would
    /// make publishing ambiguous, which is why `duplicate_catalog` copies no
    /// provenance — this makes the pair unrepresentable rather than merely avoided.
    #[test]
    fn two_local_files_cannot_claim_one_remote_path() {
        let mut registry = Registry::default();
        registry.upsert_catalog(entry("x.toml", "aaa"));

        let mut copy = entry("x-2.toml", "aaa");
        copy.remote_path = "catalogs/x.toml".to_string();
        copy.id = catalog_entry_id("gh:owner/repo", &copy.remote_path, "main");
        registry.upsert_catalog(copy);

        assert_eq!(registry.catalogs.len(), 1);
        assert_eq!(registry.catalogs[0].local_filename, "x-2.toml");
    }

    #[test]
    fn forgetting_a_filename_forgets_every_repositorys_subscription() {
        let mut registry = Registry::default();
        registry.upsert_catalog(entry_in("gh:owner/repo", "x.toml", "aaa"));
        registry.upsert_catalog(entry_in("gh:other/fork", "x.toml", "bbb"));
        // An in-app delete removed the file, and a subscription to a file that is gone
        // is dead whichever repository holds it.
        assert!(registry.forget_filename("x.toml"));
        assert!(registry.catalogs.is_empty());
    }

    #[test]
    fn forgetting_one_subscription_keeps_the_others_and_their_repository() {
        let mut registry = Registry::default();
        registry.upsert_repo(repo());
        let kept = entry_in("gh:owner/repo", "x.toml", "aaa");
        let dropped = entry_in("gh:other/fork", "x.toml", "bbb");
        let dropped_id = dropped.id.clone();
        registry.upsert_catalog(kept);
        registry.upsert_catalog(dropped);

        assert!(registry.forget_id(&dropped_id));
        assert_eq!(registry.catalogs.len(), 1);
        assert_eq!(
            registry.repos.len(),
            1,
            "the surviving subscription still references its repository"
        );
    }

    #[test]
    fn delete_drops_entry_and_unreferenced_repo() {
        let mut registry = Registry::default();
        registry.upsert_repo(repo());
        registry.upsert_catalog(entry("x.toml", "abc"));
        assert!(registry.forget_filename("x.toml"));
        assert!(registry.catalogs.is_empty());
        assert!(
            registry.repos.is_empty(),
            "repo should be pruned with its last catalogue"
        );
        assert!(!registry.forget_filename("x.toml"), "second delete is a no-op");
    }

    #[test]
    fn delete_keeps_repo_while_another_catalogue_references_it() {
        let mut registry = Registry::default();
        registry.upsert_repo(repo());
        registry.upsert_catalog(entry("x.toml", "abc"));
        registry.upsert_catalog(entry("y.toml", "def"));
        registry.forget_filename("x.toml");
        assert_eq!(registry.repos.len(), 1);
    }

    #[test]
    fn upsert_repo_preserves_fork_and_check_state() {
        let mut registry = Registry::default();
        let mut first = repo();
        first.fork = Some(ForkRef {
            owner: "me".into(),
            repo: "repo".into(),
        });
        first.head_commits = vec![RefHead {
            git_ref: "main".into(),
            commit: "head1".into(),
        }];
        registry.upsert_repo(first);

        // A later browse knows nothing about the fork; it must not clear it.
        registry.upsert_repo(repo());
        let stored = registry.repo("gh:owner/repo").expect("still present");
        assert_eq!(stored.fork.as_ref().unwrap().owner, "me");
        assert_eq!(stored.head_for_ref("main").as_deref(), Some("head1"));
    }

    /// Two refs of one repository must not share a head record, or whichever was
    /// checked last overwrites the other and neither ever short-circuits.
    #[test]
    fn head_commits_are_tracked_per_ref() {
        let mut registry = Registry::default();
        registry.upsert_repo(repo());

        assert!(registry.set_head_for_ref("gh:owner/repo", "main", "h1"));
        assert!(registry.set_head_for_ref("gh:owner/repo", "dev", "h2"));
        let stored = registry.repo("gh:owner/repo").expect("present");
        assert_eq!(stored.head_for_ref("main").as_deref(), Some("h1"));
        assert_eq!(stored.head_for_ref("dev").as_deref(), Some("h2"));
        assert_eq!(stored.head_for_ref("nope"), None);

        // Recording the same commit again is not a change, so it must not trigger a
        // registry write.
        assert!(!registry.set_head_for_ref("gh:owner/repo", "main", "h1"));
        assert!(registry.set_head_for_ref("gh:owner/repo", "main", "h3"));
        assert_eq!(
            registry
                .repo("gh:owner/repo")
                .unwrap()
                .head_for_ref("main")
                .as_deref(),
            Some("h3")
        );
        // Updating one ref leaves the other alone.
        assert_eq!(
            registry
                .repo("gh:owner/repo")
                .unwrap()
                .head_for_ref("dev")
                .as_deref(),
            Some("h2")
        );
    }

    #[test]
    fn set_head_for_an_unknown_repo_is_a_noop() {
        let mut registry = Registry::default();
        assert!(!registry.set_head_for_ref("gh:nope/nope", "main", "h1"));
    }

    /// A saved repository is the user saying "keep this", so it must outlive the
    /// catalogues that happen to come from it. `forget` prunes `repos`; if saved
    /// repositories lived there too, forgetting the last catalogue would silently
    /// delete the publish target.
    #[test]
    fn a_saved_repo_survives_forgetting_its_last_catalogue() {
        let mut registry = Registry::default();
        registry.upsert_repo(repo());
        registry.upsert_catalog(entry("x.toml", "abc"));
        registry.save_repo(saved("gh:owner/repo"));

        assert!(registry.forget_filename("x.toml"));

        assert!(registry.repos.is_empty(), "repo entry is GC'd, as before");
        assert_eq!(registry.saved_repos.len(), 1, "the saved repo is not");
    }

    #[test]
    fn the_first_saved_repo_becomes_the_favourite() {
        let mut registry = Registry::default();
        registry.save_repo(saved("gh:a/one"));
        assert_eq!(registry.favourite_repo_id.as_deref(), Some("gh:a/one"));

        // A later save must not steal the star.
        registry.save_repo(saved("gh:b/two"));
        assert_eq!(registry.favourite_repo_id.as_deref(), Some("gh:a/one"));
    }

    #[test]
    fn saving_the_same_id_updates_in_place_and_keeps_saved_at() {
        let mut registry = Registry::default();
        registry.save_repo(saved("gh:owner/repo"));

        let mut edited = saved("gh:owner/repo");
        edited.label = Some("Shared decoders".into());
        edited.saved_at = "2030-01-01T00:00:00Z".into();
        registry.save_repo(edited);

        assert_eq!(registry.saved_repos.len(), 1);
        let stored = &registry.saved_repos[0];
        assert_eq!(stored.label.as_deref(), Some("Shared decoders"));
        assert_eq!(stored.saved_at, "2026-01-01T00:00:00Z", "an edit is not a re-add");
    }

    /// Without this the publish dropdown defaults to an id that is no longer in
    /// the list — the same rule `removeProfile` applies to `defaultReadProfile`.
    #[test]
    fn forgetting_the_favourite_clears_the_star() {
        let mut registry = Registry::default();
        registry.save_repo(saved("gh:a/one"));
        registry.save_repo(saved("gh:b/two"));
        registry.set_favourite_repo(Some("gh:b/two".into()));

        assert!(registry.forget_saved_repo("gh:b/two"));
        assert!(registry.favourite_repo_id.is_none());

        // Forgetting a non-favourite leaves the star alone.
        registry.set_favourite_repo(Some("gh:a/one".into()));
        registry.save_repo(saved("gh:c/three"));
        assert!(registry.forget_saved_repo("gh:c/three"));
        assert_eq!(registry.favourite_repo_id.as_deref(), Some("gh:a/one"));
    }

    /// Community repositories are an import source, so they must not disturb the
    /// publish target — the whole reason the two lists are separate.
    #[test]
    fn community_repos_are_a_separate_list_with_no_favourite() {
        let mut registry = Registry::default();
        registry.save_community_repo(saved("gh:someone/shared"));
        assert!(registry.saved_repos.is_empty());
        assert!(registry.favourite_repo_id.is_none());

        let mut edited = saved("gh:someone/shared");
        edited.label = Some("Someone's decoders".into());
        edited.saved_at = "2030-01-01T00:00:00Z".into();
        registry.save_community_repo(edited);
        assert_eq!(registry.community_repos.len(), 1, "same id updates in place");
        assert_eq!(
            registry.community_repos[0].saved_at, "2026-01-01T00:00:00Z",
            "an edit is not a re-add"
        );

        assert!(registry.forget_community_repo("gh:someone/shared"));
        assert!(!registry.forget_community_repo("gh:someone/shared"));
        assert!(registry.community_repos.is_empty());
    }

    #[test]
    fn favouriting_an_unknown_id_is_ignored() {
        let mut registry = Registry::default();
        registry.save_repo(saved("gh:a/one"));
        registry.set_favourite_repo(Some("gh:nope/nope".into()));
        assert_eq!(
            registry.favourite_repo_id.as_deref(),
            Some("gh:a/one"),
            "an id not in the list must not become the default"
        );

        registry.set_favourite_repo(None);
        assert!(registry.favourite_repo_id.is_none(), "None clears it");
    }

    #[test]
    fn matches_remote_requires_all_three_parts() {
        let e = entry("x.toml", "abc");
        assert!(e.matches_remote("gh:owner/repo", "catalogs/x.toml", "main"));
        assert!(!e.matches_remote("gh:other/repo", "catalogs/x.toml", "main"));
        assert!(!e.matches_remote("gh:owner/repo", "catalogs/y.toml", "main"));
        assert!(!e.matches_remote("gh:owner/repo", "catalogs/x.toml", "dev"));
    }

    #[test]
    fn local_state_reflects_the_file_on_disk() {
        let dir = temp_dir("local-state");
        let content = b"[meta]\nname = \"X\"\n";
        let sha = git_blob_sha(content);
        std::fs::write(dir.join("x.toml"), content).expect("write");

        let mut registry = Registry::default();
        registry.upsert_catalog(entry("x.toml", &sha));
        assert_eq!(registry.state_of(&dir, "x.toml"), LocalState::Committed);

        std::fs::write(dir.join("x.toml"), b"[meta]\nname = \"Y\"\n").expect("write");
        assert_eq!(registry.state_of(&dir, "x.toml"), LocalState::Modified);

        std::fs::remove_file(dir.join("x.toml")).expect("remove");
        assert_eq!(registry.state_of(&dir, "x.toml"), LocalState::Missing);

        assert_eq!(
            registry.state_of(&dir, "untracked.toml"),
            LocalState::Untracked
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn remote_state_is_unknown_until_a_check_has_run() {
        let e = entry("x.toml", "aaa");
        assert_eq!(
            e.remote_state_of(None),
            RemoteState::Unknown
        );
    }

    #[test]
    fn remote_state_distinguishes_upstream_ahead_from_diverged() {
        let mut e = entry("x.toml", "aaa");
        e.remote_sha = Some("aaa".into());
        assert_eq!(
            e.remote_state_of(None),
            RemoteState::InSync
        );

        e.remote_sha = Some("bbb".into());
        assert_eq!(
            e.remote_state_of(None),
            RemoteState::UpstreamAhead
        );
        assert_eq!(
            e.remote_state_of(Some("local-edit")),
            RemoteState::Diverged
        );
    }

    /// The seven-way collapse, including every precedence pair that makes the order
    /// load-bearing. Ported from the TypeScript this replaced, which was the only
    /// thing keeping the picker's icon and the settings badge telling one story.
    #[test]
    fn sync_status_collapses_the_two_states_exactly_once() {
        use LocalState as L;
        use RemoteState as R;
        let cases = [
            // An untracked file is local only, whatever the remote column says.
            ((L::Untracked, R::Unknown), SyncStatus::LocalOnly),
            ((L::Untracked, R::InSync), SyncStatus::LocalOnly),
            // A missing file outranks everything: nothing to compare, and every
            // action offered for it would fail.
            ((L::Missing, R::Diverged), SyncStatus::Missing),
            ((L::Missing, R::UpstreamAhead), SyncStatus::Missing),
            ((L::Missing, R::InSync), SyncStatus::Missing),
            // Divergence outranks a one-way move — it is the only state needing a
            // decision, so it must not read as a safe push.
            ((L::Modified, R::Diverged), SyncStatus::Diverged),
            ((L::Committed, R::UpstreamAhead), SyncStatus::RemoteAhead),
            ((L::Modified, R::UpstreamAhead), SyncStatus::RemoteAhead),
            // Local edits with nothing known upstream is a push, not "not checked".
            ((L::Modified, R::Unknown), SyncStatus::LocalAhead),
            ((L::Modified, R::InSync), SyncStatus::LocalAhead),
            // Clean but never checked is not the same as checked and clean.
            ((L::Committed, R::Unknown), SyncStatus::Unchecked),
            ((L::Committed, R::InSync), SyncStatus::InSync),
        ];
        for ((local, remote), want) in cases {
            assert_eq!(
                SyncStatus::collapse(local, remote),
                want,
                "collapse({local:?}, {remote:?})"
            );
        }
    }

    /// The wire strings, which are the only thing pinning this enum to the union the
    /// frontend renders icons from. Same spirit as the `git hash-object` parity test:
    /// a rename here would silently un-badge every row.
    #[test]
    fn sync_status_serialises_as_the_ui_union() {
        let pairs = [
            (SyncStatus::LocalOnly, "\"localOnly\""),
            (SyncStatus::InSync, "\"inSync\""),
            (SyncStatus::LocalAhead, "\"localAhead\""),
            (SyncStatus::RemoteAhead, "\"remoteAhead\""),
            (SyncStatus::Diverged, "\"diverged\""),
            (SyncStatus::Missing, "\"missing\""),
            (SyncStatus::Unchecked, "\"unchecked\""),
        ];
        for (status, want) in pairs {
            assert_eq!(serde_json::to_string(&status).unwrap(), want);
        }
    }

    /// The purity the whole scan design rests on: given the bytes, the answer must not
    /// depend on the file being there. `scan_catalogs` hands over bytes it already
    /// read, and re-reading per row is the cost this avoids.
    #[test]
    fn sync_status_reads_nothing_from_disk() {
        let mut e = entry("nowhere-near-a-real-file.toml", "aaa");
        assert_eq!(e.sync_status_of(Some("aaa")), SyncStatus::Unchecked);
        assert_eq!(e.sync_status_of(Some("bbb")), SyncStatus::LocalAhead);
        assert_eq!(e.sync_status_of(None), SyncStatus::Missing);

        e.remote_sha = Some("aaa".into());
        assert_eq!(e.sync_status_of(Some("aaa")), SyncStatus::InSync);
    }

    /// An untracked filename has no provenance, so it is local only — and the lookup
    /// must fold case, or a catalogue saved as `Sbrxxx.toml` silently loses its badge.
    #[test]
    fn the_sync_index_matches_filenames_case_insensitively() {
        let mut r = Registry::default();
        r.catalogs.push(entry("Catalog.toml", "aaa"));
        let index = r.sync_index();

        let found = index.status_for("catalog.toml", Some(b"anything"));
        assert_eq!(found.status, SyncStatus::LocalAhead);
        assert_eq!(found.tracked_repos, 1);

        let miss = index.status_for("other.toml", Some(b"anything"));
        assert_eq!(miss.status, SyncStatus::LocalOnly);
        assert_eq!(miss.tracked_repos, 0);
    }

    /// The fold must be a **generalisation** of the single-subscription answer, not a
    /// second one. Over every reachable combination of the three shas the model has —
    /// last-exchanged, last-seen-upstream, and what is on disk — one subscription
    /// aggregated must equal that subscription asked directly.
    ///
    /// Exhaustive by construction rather than by taste: the interesting cases are all
    /// about which shas coincide, so three values plus "absent" covers every distinct
    /// relationship between them.
    #[test]
    fn the_aggregate_is_the_single_subscription_over_every_combination() {
        let shas = ["aaa", "bbb", "ccc"];
        let optional = [None, Some("aaa"), Some("bbb"), Some("ccc")];
        for synced in shas {
            for remote in optional {
                for local in optional {
                    let mut e = entry("x.toml", synced);
                    e.remote_sha = remote.map(str::to_string);
                    assert_eq!(
                        aggregate_status([&e], local),
                        e.sync_status_of(local),
                        "synced={synced} remote={remote:?} local={local:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn no_subscriptions_at_all_is_local_only() {
        assert_eq!(aggregate_status([], Some("aaa")), SyncStatus::LocalOnly);
    }

    /// In sync with one repository, unpushed against another. There *is* something to
    /// push, so hiding it behind the repository that happens to be current would make
    /// the picker's glyph a lie.
    #[test]
    fn the_aggregate_reports_local_changes_when_any_repository_lacks_them() {
        let mut current = entry_in("gh:owner/repo", "x.toml", "aaa");
        current.remote_sha = Some("aaa".into());
        let mut behind = entry_in("gh:other/fork", "x.toml", "bbb");
        behind.remote_sha = Some("bbb".into());

        assert_eq!(current.sync_status_of(Some("aaa")), SyncStatus::InSync);
        assert_eq!(behind.sync_status_of(Some("aaa")), SyncStatus::LocalAhead);
        assert_eq!(
            aggregate_status([&current, &behind], Some("aaa")),
            SyncStatus::LocalAhead
        );
    }

    /// Both halves of the ranking rule: a real pullable update is not hidden behind a
    /// repository nobody has checked, and an unverified claim of currency is not
    /// laundered into a verified one by a repository that *has* been checked.
    #[test]
    fn the_aggregate_prefers_a_known_answer_to_an_unknown_one() {
        let mut moved = entry_in("gh:owner/repo", "x.toml", "aaa");
        moved.remote_sha = Some("zzz".into());
        let mut current = entry_in("gh:other/fork", "x.toml", "aaa");
        current.remote_sha = Some("aaa".into());
        // Never checked, so `remote_sha` is absent.
        let unchecked = entry_in("gh:third/copy", "x.toml", "aaa");

        assert_eq!(
            aggregate_status([&moved, &unchecked], Some("aaa")),
            SyncStatus::RemoteAhead
        );
        assert_eq!(
            aggregate_status([&current, &unchecked], Some("aaa")),
            SyncStatus::Unchecked
        );
    }

    #[test]
    fn the_aggregate_reports_diverged_when_any_repository_has() {
        let mut diverged = entry_in("gh:owner/repo", "x.toml", "aaa");
        diverged.remote_sha = Some("zzz".into());
        let mut current = entry_in("gh:other/fork", "x.toml", "bbb");
        current.remote_sha = Some("bbb".into());

        // Local is `bbb`: committed to the fork, and differing from what upstream last
        // took while upstream has moved on.
        assert_eq!(diverged.sync_status_of(Some("bbb")), SyncStatus::Diverged);
        assert_eq!(
            aggregate_status([&current, &diverged], Some("bbb")),
            SyncStatus::Diverged
        );
    }

    /// Unanimous by construction — every subscription in a group names one file, hence
    /// one hash — but it must outrank everything, because with nothing on disk every
    /// other label would be fiction.
    #[test]
    fn a_missing_file_is_missing_for_every_repository() {
        let a = entry_in("gh:owner/repo", "x.toml", "aaa");
        let mut b = entry_in("gh:other/fork", "x.toml", "bbb");
        b.remote_sha = Some("zzz".into());
        assert_eq!(aggregate_status([&a, &b], None), SyncStatus::Missing);
    }

    /// Accepting an upstream update writes the remote bytes through the ordinary save
    /// path, which knows nothing about provenance. Reading those bytes as committed is
    /// therefore derived, not promoted on write — so it holds however the file got
    /// there (the editor, a copy in Finder, anything).
    #[test]
    fn bytes_matching_the_remote_read_as_committed() {
        let dir = temp_dir("derive-committed");
        let remote = b"[meta]\nname = \"Upstream\"\n";

        let mut registry = Registry::default();
        let mut e = entry("x.toml", "old-local");
        e.remote_sha = Some(git_blob_sha(remote));
        registry.upsert_catalog(e);

        std::fs::write(dir.join("x.toml"), remote).expect("write");
        assert_eq!(registry.state_of(&dir, "x.toml"), LocalState::Committed);

        // `synced_sha` is deliberately untouched: publish and `reconcile` both key
        // off it, so the promotion is a read-time view, not a mutation.
        assert_eq!(
            registry.by_filename("x.toml").unwrap().synced_sha,
            "old-local"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Bytes matching neither the synced nor the remote sha are the user's own work.
    #[test]
    fn bytes_matching_neither_read_as_modified() {
        let dir = temp_dir("derive-modified");
        let mut registry = Registry::default();
        let mut e = entry("x.toml", git_blob_sha(b"synced").as_str());
        e.remote_sha = Some(git_blob_sha(b"upstream"));
        registry.upsert_catalog(e);

        std::fs::write(dir.join("x.toml"), b"my own edit").expect("write");
        assert_eq!(registry.state_of(&dir, "x.toml"), LocalState::Modified);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A merged PR shows up as upstream matching our local bytes exactly: the local
    /// side reads as committed — the work landed — even though `synced_sha` is stale.
    /// The remote side still reports a move, because pulling would refresh that stale
    /// record; it just would not change a byte.
    #[test]
    fn upstream_matching_local_bytes_reads_as_landed() {
        let local_sha = git_blob_sha(b"[meta]\nname = \"X\"\n");
        let mut e = entry("x.toml", "old-synced");
        e.remote_sha = Some(local_sha.clone());

        assert_eq!(e.local_state_of(Some(&local_sha)), LocalState::Committed);
        assert_eq!(e.remote_state_of(Some(&local_sha)), RemoteState::UpstreamAhead);
        // Not `Diverged`: there is nothing of ours left unsent.
        assert_eq!(e.sync_status_of(Some(&local_sha)), SyncStatus::RemoteAhead);
    }

    /// `list_catalog_sources` refreshes the catalogue cache when `reconcile` reports a
    /// change, and that refresh broadcasts an event the frontend answers by calling
    /// `list_catalog_sources` again. Termination rests entirely on reconcile being a
    /// fixed point after one application — so assert it, rather than leaving the
    /// argument in a comment beside a cross-process loop.
    #[test]
    fn reconcile_is_a_fixed_point() {
        let dir = temp_dir("fixed-point");
        let content = b"[meta]\nname = \"X\"\n";
        std::fs::write(dir.join("renamed.toml"), content).expect("write");

        let mut r = Registry::default();
        r.upsert_catalog(entry("original.toml", &git_blob_sha(content)));

        assert!(r.reconcile(&dir), "the rename is followed by content hash");
        assert_eq!(r.catalogs[0].local_filename, "renamed.toml");
        assert!(
            !r.reconcile(&dir),
            "a second pass must report no change, or the IPC refresh loops forever"
        );

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_change_is_written_for_the_next_load_and_no_change_writes_nothing() {
        let file = temp_dir("registry-update").join(REGISTRY_FILE);
        let path = || Ok(file.clone());
        let state = CatalogSourceRegistry::default();

        let (_, saved) = state.update(&path, |r| (r.upsert_catalog(entry("a.toml", "sha")), true));
        assert_eq!(saved, Some(Ok(())));
        assert_eq!(CatalogSourceRegistry::default().with_loaded(&path, |r| r.catalogs.len()), 1);

        std::fs::remove_file(&file).unwrap();
        assert_eq!(state.update(&path, |_| ((), false)).1, None);
        assert!(!file.exists());
        std::fs::remove_dir_all(file.parent().unwrap()).ok();
    }

    #[test]
    fn an_older_snapshot_never_overwrites_a_newer_one() {
        let file = temp_dir("registry-order").join(REGISTRY_FILE);
        let path = || Ok(file.clone());
        let state = CatalogSourceRegistry::default();

        state.persist(&path, 2, Ok("newer".into())).unwrap();
        state.persist(&path, 1, Ok("older".into())).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "newer");
        std::fs::remove_dir_all(file.parent().unwrap()).ok();
    }

    #[test]
    fn reconcile_is_a_noop_when_every_file_is_present() {
        let dir = temp_dir("noop");
        let content = b"[meta]\nname = \"X\"\n";
        std::fs::write(dir.join("x.toml"), content).expect("write");

        let mut registry = Registry::default();
        registry.upsert_catalog(entry("x.toml", &git_blob_sha(content)));
        assert!(
            !registry.reconcile(&dir),
            "nothing missing, so nothing to persist"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn reconcile_relinks_an_out_of_app_rename_by_content() {
        let dir = temp_dir("relink");
        let content = b"[meta]\nname = \"X\"\n";
        let sha = git_blob_sha(content);
        // Registry says x.toml; on disk it has been renamed to renamed.toml.
        std::fs::write(dir.join("renamed.toml"), content).expect("write");

        let mut registry = Registry::default();
        registry.upsert_catalog(entry("x.toml", &sha));
        assert!(registry.reconcile(&dir));
        assert_eq!(registry.catalogs[0].local_filename, "renamed.toml");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Regression: a mixed-case filename must still relink. An earlier version
    /// indexed both the real and lowercased names, so one file looked like two
    /// candidates and the entry was never relinked.
    #[test]
    fn reconcile_relinks_a_mixed_case_filename() {
        let dir = temp_dir("mixedcase");
        let content = b"[meta]\nname = \"X\"\n";
        let sha = git_blob_sha(content);
        std::fs::write(dir.join("Renamed.TOML"), content).expect("write");

        let mut registry = Registry::default();
        registry.upsert_catalog(entry("x.toml", &sha));
        assert!(registry.reconcile(&dir), "should relink, not give up");
        assert_eq!(registry.catalogs[0].local_filename, "Renamed.TOML");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn reconcile_leaves_the_entry_when_content_is_ambiguous() {
        let dir = temp_dir("ambiguous");
        let content = b"[meta]\nname = \"X\"\n";
        let sha = git_blob_sha(content);
        // Two identical files — ambiguous, so we must not guess.
        std::fs::write(dir.join("one.toml"), content).expect("write");
        std::fs::write(dir.join("two.toml"), content).expect("write");

        let mut registry = Registry::default();
        registry.upsert_catalog(entry("gone.toml", &sha));
        assert!(!registry.reconcile(&dir), "no confident match, no change");
        assert_eq!(registry.catalogs[0].local_filename, "gone.toml");
        assert_eq!(registry.state_of(&dir, "gone.toml"), LocalState::Missing);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Matching is per filename *group*, and the group relinks as a unit.
    ///
    /// The two subscriptions hold different `synced_sha`s — legitimately: pushed to
    /// one, edited, pushed to the other — so only one of them can match the disk. A
    /// per-entry loop relinked that one and orphaned its sibling as permanently
    /// missing.
    #[test]
    fn reconcile_relinks_every_repositorys_subscription() {
        let dir = temp_dir("relink-group");
        let content = b"[meta]\nname = \"X\"\n";
        std::fs::write(dir.join("renamed.toml"), content).expect("write");

        let mut registry = Registry::default();
        registry.upsert_catalog(entry_in("gh:owner/repo", "x.toml", &git_blob_sha(content)));
        registry.upsert_catalog(entry_in("gh:other/fork", "x.toml", "stale-from-an-older-push"));

        assert!(registry.reconcile(&dir));
        assert_eq!(registry.catalogs.len(), 2);
        assert!(registry
            .catalogs
            .iter()
            .all(|c| c.local_filename == "renamed.toml"));
        assert!(
            !registry.reconcile(&dir),
            "a second pass must report no change, or the IPC refresh loops forever"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    /// The second ambiguity guard: one candidate file wanted by two missing groups.
    ///
    /// Without it both would take it, leaving two subscriptions to one repository for
    /// one filename — the pair `upsert_catalog` exists to prevent, after which
    /// `catalog_for` is ambiguous again. It also makes the outcome independent of the
    /// order `catalogs` happens to be in.
    #[test]
    fn reconcile_relinks_nothing_when_two_missing_groups_want_one_file() {
        let dir = temp_dir("contested");
        let content = b"[meta]\nname = \"X\"\n";
        let sha = git_blob_sha(content);
        std::fs::write(dir.join("survivor.toml"), content).expect("write");

        let mut registry = Registry::default();
        registry.upsert_catalog(entry_in("gh:owner/repo", "gone-a.toml", &sha));
        registry.upsert_catalog(entry_in("gh:owner/repo", "gone-b.toml", &sha));

        assert!(!registry.reconcile(&dir), "no confident match, no change");
        assert_eq!(registry.catalogs.len(), 2);
        assert!(registry
            .catalogs
            .iter()
            .all(|c| c.local_filename.starts_with("gone-")));
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A file already claimed by another tracked entry is not a rename candidate.
    #[test]
    fn reconcile_does_not_steal_a_claimed_file() {
        let dir = temp_dir("claimed");
        let content = b"[meta]\nname = \"X\"\n";
        let sha = git_blob_sha(content);
        std::fs::write(dir.join("kept.toml"), content).expect("write");

        let mut registry = Registry::default();
        registry.upsert_catalog(entry("kept.toml", &sha));
        registry.upsert_catalog(entry("gone.toml", &sha));
        assert!(!registry.reconcile(&dir));
        assert_eq!(registry.by_filename("kept.toml").unwrap().synced_sha, sha);
        assert!(registry.by_filename("gone.toml").is_some());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn lists_only_top_level_toml_names() {
        let dir = temp_dir("listing");
        std::fs::write(dir.join("a.toml"), b"x").expect("write");
        std::fs::write(dir.join("B.TOML"), b"x").expect("write");
        std::fs::write(dir.join("c.dbc"), b"x").expect("write");
        std::fs::write(dir.join("report.html"), b"x").expect("write");
        std::fs::create_dir_all(dir.join("dashboards")).expect("subdir");

        let mut names = list_toml_filenames(&dir);
        names.sort();
        assert_eq!(names, vec!["B.TOML", "a.toml"]);
        std::fs::remove_dir_all(&dir).ok();
    }
}
