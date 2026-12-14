//! The records of each log file, kept between runs: one JSON file per log, named by a hash of
//! the log's path. An entry is used only while schema, agentmeter version, path, length and
//! modification time all match; otherwise the log is read again and the entry rewritten. A
//! damaged entry is read as a miss. The cache holds metadata only (see [`super::Records`]).

use super::{CacheStats, Records};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs::{self, File, Metadata};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::UNIX_EPOCH;

/// Raised whenever the records change shape or meaning.
const SCHEMA: u32 = 1;
const VERSION: &str = env!("CARGO_PKG_VERSION");

pub(crate) struct Cache {
    dir: PathBuf,
    /// Cache files of the logs read in this run; the others are removed at the end.
    touched: Mutex<HashSet<String>>,
    hits: AtomicU64,
    stored: AtomicU64,
    temp: AtomicU64,
}

/// What a cache entry must match to be used.
#[derive(Serialize, Deserialize, PartialEq, Eq)]
struct Key {
    path: String,
    len: u64,
    mtime_s: u64,
    mtime_ns: u32,
    subagent: bool,
}

impl Key {
    fn of(path: &Path, in_subagents: bool, meta: &Metadata) -> Option<Key> {
        let mtime = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
        Some(Key {
            path: std::path::absolute(path).ok()?.to_str()?.to_owned(),
            len: meta.len(),
            mtime_s: mtime.as_secs(),
            mtime_ns: mtime.subsec_nanos(),
            subagent: in_subagents,
        })
    }
}

#[derive(Serialize)]
struct EntryOut<'a> {
    schema: u32,
    version: &'a str,
    key: &'a Key,
    records: &'a Records,
}

#[derive(Deserialize)]
struct EntryIn {
    schema: u32,
    version: String,
    key: Key,
    records: Records,
}

impl Cache {
    /// The cache in `dir`; the directory is created with the first entry written.
    pub(crate) fn open(dir: &Path) -> Cache {
        Cache {
            dir: dir.to_owned(),
            touched: Mutex::new(HashSet::new()),
            hits: AtomicU64::new(0),
            stored: AtomicU64::new(0),
            temp: AtomicU64::new(0),
        }
    }

    /// The records of the log at `path`, opened as `file`: from the cache while the entry
    /// matches, else from `extract`, then stored if the log did not change while it was read.
    pub(crate) fn get_or_extract(
        &self,
        path: &Path,
        in_subagents: bool,
        file: File,
        extract: impl FnOnce(File) -> Records,
    ) -> Records {
        let Some(key) = file
            .metadata()
            .ok()
            .and_then(|m| Key::of(path, in_subagents, &m))
        else {
            return extract(file);
        };
        let name = format!("{:016x}.json", fnv1a(key.path.as_bytes()));
        self.touched
            .lock()
            .expect("cache lock")
            .insert(name.clone());
        let entry = self.dir.join(&name);
        if let Some(records) = load(&entry, &key) {
            self.hits.fetch_add(1, Ordering::Relaxed);
            return records;
        }
        let records = extract(file);
        let after = fs::metadata(path)
            .ok()
            .and_then(|m| Key::of(path, in_subagents, &m));
        if after.as_ref() == Some(&key) && self.store(&entry, &name, &key, &records) {
            self.stored.fetch_add(1, Ordering::Relaxed);
        }
        records
    }

    /// Writes an entry through a temporary file, so a reader sees the old or the new one.
    fn store(&self, entry: &Path, name: &str, key: &Key, records: &Records) -> bool {
        let Ok(json) = serde_json::to_vec(&EntryOut {
            schema: SCHEMA,
            version: VERSION,
            key,
            records,
        }) else {
            return false;
        };
        let n = self.temp.fetch_add(1, Ordering::Relaxed);
        let temp = self
            .dir
            .join(format!("{name}.{}.{n}.tmp", std::process::id()));
        let written = fs::write(&temp, &json).is_ok()
            || (fs::create_dir_all(&self.dir).is_ok() && fs::write(&temp, &json).is_ok());
        if written && fs::rename(&temp, entry).is_ok() {
            return true;
        }
        let _ = fs::remove_file(&temp);
        false
    }

    /// Removes the entries of logs not read in this run (deleted logs) and left-over
    /// temporary files, and says what the cache did.
    pub(crate) fn finish(self) -> CacheStats {
        let touched = self.touched.into_inner().expect("cache lock");
        let mut removed = 0;
        for entry in fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            let ours = is_entry_name(name) || name.ends_with(".tmp");
            if ours && !touched.contains(name) && fs::remove_file(entry.path()).is_ok() {
                removed += u64::from(is_entry_name(name));
            }
        }
        CacheStats {
            hits: self.hits.into_inner(),
            stored: self.stored.into_inner(),
            removed,
        }
    }
}

fn load(entry: &Path, key: &Key) -> Option<Records> {
    let bytes = fs::read(entry).ok()?;
    let e: EntryIn = serde_json::from_slice(&bytes).ok()?;
    (e.schema == SCHEMA && e.version == VERSION && e.key == *key).then_some(e.records)
}

/// `<16 hex digits>.json`.
fn is_entry_name(name: &str) -> bool {
    name.strip_suffix(".json")
        .is_some_and(|h| h.len() == 16 && h.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// FNV-1a, 64 bit: stable across Rust versions, unlike the standard hasher.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, b| {
        (hash ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    })
}
