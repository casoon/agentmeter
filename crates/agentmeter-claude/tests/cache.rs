//! The read cache: a read without it, with an empty cache, with a full one and with a partly
//! stale or damaged one gives the same result.

use agentmeter_claude::{CacheStats, read_cached, read_with_tools};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

const FIXTURES: &[&str] = &[
    "epoch-current",
    "epoch-agent-meta",
    "epoch-streaming",
    "epoch-nested-cache",
    "epoch-resumed",
    "cost-state",
];

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap().flatten() {
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// Copies of the fixtures as configuration directories, and an empty cache directory.
fn setup(name: &str) -> (PathBuf, Vec<PathBuf>, PathBuf) {
    let root = std::env::temp_dir().join(format!("agentmeter-cache-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    let dirs: Vec<PathBuf> = FIXTURES
        .iter()
        .map(|f| {
            let dir = root.join("logs").join(f);
            copy_dir(&fixtures.join(f).join("projects"), &dir.join("projects"));
            dir
        })
        .collect();
    let cache = root.join("cache");
    (root, dirs, cache)
}

/// The whole read as text, to compare two reads.
fn read_text(dirs: &[PathBuf], cache: Option<&Path>) -> (String, CacheStats) {
    let (dataset, tools, stats) = read_cached(dirs, false, cache, &mut |_, _| {});
    (format!("{dataset:?}\n{tools:?}"), stats)
}

fn cache_files(cache: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = fs::read_dir(cache)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .collect();
    files.sort();
    files
}

fn log_files(dirs: &[PathBuf]) -> usize {
    fn count(dir: &Path) -> usize {
        fs::read_dir(dir).map_or(0, |entries| {
            entries
                .flatten()
                .map(|e| {
                    let path = e.path();
                    if path.is_dir() {
                        count(&path)
                    } else {
                        usize::from(path.extension().is_some_and(|x| x == "jsonl"))
                    }
                })
                .sum()
        })
    }
    dirs.iter().map(|d| count(&d.join("projects"))).sum()
}

#[test]
fn cold_and_warm_cache_give_the_fresh_result() {
    let (root, dirs, cache) = setup("warm");
    let files = log_files(&dirs) as u64;
    assert!(files >= 10, "{files}");

    let (fresh, none) = read_text(&dirs, None);
    assert_eq!(none, CacheStats::default());
    assert!(!cache.exists(), "without a cache dir nothing is written");

    let (cold, stats) = read_text(&dirs, Some(&cache));
    assert_eq!(cold, fresh);
    assert_eq!(
        stats,
        CacheStats {
            hits: 0,
            stored: files,
            removed: 0
        }
    );
    assert_eq!(cache_files(&cache).len() as u64, files);

    let (warm, stats) = read_text(&dirs, Some(&cache));
    assert_eq!(warm, fresh);
    assert_eq!(
        stats,
        CacheStats {
            hits: files,
            stored: 0,
            removed: 0
        }
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn a_changed_log_alone_is_read_again() {
    let (root, dirs, cache) = setup("changed");
    let files = log_files(&dirs) as u64;
    read_text(&dirs, Some(&cache));
    let before: Vec<(PathBuf, Vec<u8>)> = cache_files(&cache)
        .into_iter()
        .map(|p| {
            let bytes = fs::read(&p).unwrap();
            (p, bytes)
        })
        .collect();

    let log = dirs[0].join("projects/demo-app/sess-main.jsonl");
    let mut file = fs::OpenOptions::new().append(true).open(&log).unwrap();
    writeln!(
        file,
        r#"{{"type":"assistant","timestamp":"2026-10-28T13:00:00.000Z","sessionId":"sess-main","requestId":"req_new","message":{{"id":"msg_new","model":"claude-x","usage":{{"input_tokens":7,"output_tokens":3}}}}}}"#
    )
    .unwrap();
    drop(file);

    let (fresh, _) = read_text(&dirs, None);
    let (cached, stats) = read_text(&dirs, Some(&cache));
    assert_eq!(cached, fresh);
    assert!(fresh.contains("msg_new"));
    assert_eq!(
        stats,
        CacheStats {
            hits: files - 1,
            stored: 1,
            removed: 0
        }
    );
    let changed: Vec<&PathBuf> = before
        .iter()
        .filter(|(p, bytes)| fs::read(p).unwrap() != *bytes)
        .map(|(p, _)| p)
        .collect();
    assert_eq!(
        changed.len(),
        1,
        "only the entry of the changed log is rewritten"
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn a_damaged_entry_is_ignored_and_replaced() {
    let (root, dirs, cache) = setup("damaged");
    let files = log_files(&dirs) as u64;
    let (fresh, _) = read_text(&dirs, None);
    read_text(&dirs, Some(&cache));
    let entries = cache_files(&cache);
    fs::write(&entries[0], b"{\"schema\":1,\"records\":[").unwrap();
    fs::write(&entries[1], b"").unwrap();

    let (cached, stats) = read_text(&dirs, Some(&cache));
    assert_eq!(cached, fresh);
    assert_eq!((stats.hits, stats.stored), (files - 2, 2));
    let (_, stats) = read_text(&dirs, Some(&cache));
    assert_eq!(stats.hits, files);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn entries_of_deleted_logs_are_removed() {
    let (root, dirs, cache) = setup("deleted");
    let files = log_files(&dirs) as u64;
    read_text(&dirs, Some(&cache));
    fs::remove_file(dirs[0].join("projects/demo-app/sess-main.jsonl")).unwrap();
    fs::write(cache.join("unrelated.txt"), b"x").unwrap();

    let (fresh, _) = read_text(&dirs, None);
    let (cached, stats) = read_text(&dirs, Some(&cache));
    assert_eq!(cached, fresh);
    assert_eq!(
        stats,
        CacheStats {
            hits: files - 1,
            stored: 0,
            removed: 1
        }
    );
    // Files that are not entries stay.
    assert_eq!(cache_files(&cache).len() as u64, files);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn tool_calls_never_use_the_cache() {
    let (root, dirs, cache) = setup("tools");
    let (dataset, tools, stats) = read_cached(&dirs, true, Some(&cache), &mut |_, _| {});
    assert_eq!(stats, CacheStats::default());
    assert!(!cache.exists());
    let (fresh_dataset, fresh_tools) = read_with_tools(&dirs, true);
    assert_eq!(
        format!("{dataset:?}\n{tools:?}"),
        format!("{fresh_dataset:?}\n{fresh_tools:?}")
    );
    let _ = fs::remove_dir_all(root);
}
