//! Claude Code adapter: reads `~/.claude/projects/**/*.jsonl` (including `subagents/`) into a
//! [`Dataset`].
//!
//! The log format is not documented and changes between versions. Reading is therefore two-stage
//! and tolerant: a weakly typed raw stage without `deny_unknown_fields`, then the normalised
//! [`Request`] and [`Compaction`]. Lines that cannot be read and entry types or usage fields
//! that are not known are counted in [`ReadStats`], never fatal. Only usage fields are read;
//! message content is skipped without being parsed.

mod cache;
pub mod instructions;
pub mod probe;
mod raw;
pub mod settings;
pub mod skills;

use agentmeter_core::model::{
    AgentLink, AgentRun, CacheMiss, Compaction, Dataset, ReadStats, Request, SessionStart,
    ToolEstimatedCost, ToolModelState, ToolSessionState,
};
use agentmeter_core::time::parse_iso_ms;
use agentmeter_core::toolcalls::{ToolData, ToolEvent, ToolKind, ToolStats, ToolStatus};
use raw::{
    RawAgentMeta, RawAgentResult, RawAttachment, RawBlock, RawCompact, RawLine, RawMessage,
    RawRunUsage, RawToolMessage, ToolContent,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Condvar, Mutex};

/// Entry types that carry no usage and are expected in the logs. Anything else is counted as
/// unknown so format drift shows up in the report.
const KNOWN_TYPES: &[&str] = &[
    "user",
    "assistant",
    "system",
    "attachment",
    "summary",
    "progress",
    "queue-operation",
    "file-history-snapshot",
    "file-history-delta",
    "custom-title",
    "ai-title",
    "last-prompt",
    "agent-name",
    "agent-color",
    "mode",
    "api-request",
    "api-request-shape",
    "api-request-blob",
    "atis-latch",
    "relocated",
    "cost-state",
];

/// Fields of `usage` that are known; the token counts are read, the rest is expected and unused.
const KNOWN_USAGE_FIELDS: &[&str] = &[
    "server_tool_use",
    "service_tier",
    "inference_geo",
    "iterations",
    "speed",
    "fallback_credit",
];

/// Configuration directories to read: `CLAUDE_CONFIG_DIR` (comma separated), else `~/.claude`.
pub fn config_dirs() -> Vec<PathBuf> {
    if let Some(value) = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|v| !v.is_empty()) {
        return value
            .to_string_lossy()
            .split(',')
            .map(|part| PathBuf::from(part.trim()))
            .collect();
    }
    std::env::var_os("HOME")
        .map(|home| vec![PathBuf::from(home).join(".claude")])
        .unwrap_or_default()
}

/// Reads the `projects/` directory of every configuration directory. Directories that do not
/// exist are skipped; the caller can tell from `stats.files`.
pub fn read(config_dirs: &[PathBuf]) -> Dataset {
    read_with_tools(config_dirs, false).0
}

/// Like [`read`]; with `tools` also the tool calls (`--tool-calls`), for which message content
/// is opened. Without it content stays unread, as in the default mode.
pub fn read_with_tools(config_dirs: &[PathBuf], tools: bool) -> (Dataset, ToolData) {
    read_with_progress(config_dirs, tools, &mut |_, _| {})
}

/// Like [`read_with_tools`]; `progress` is called with the files read so far and the number of
/// files in all, once before the first file and once after each.
pub fn read_with_progress(
    config_dirs: &[PathBuf],
    tools: bool,
    progress: &mut dyn FnMut(u64, u64),
) -> (Dataset, ToolData) {
    let (dataset, tool_data, _) = read_cached(config_dirs, tools, None, progress);
    (dataset, tool_data)
}

/// Like [`read_with_progress`], with the records of each log file kept in `cache_dir` (one
/// file per log) and taken from there while the log's length and modification time are
/// unchanged. The cache holds metadata only and is used only without `tools`; with `tools`, or
/// without a directory, every file is read. The result is the same either way.
pub fn read_cached(
    config_dirs: &[PathBuf],
    tools: bool,
    cache_dir: Option<&Path>,
    progress: &mut dyn FnMut(u64, u64),
) -> (Dataset, ToolData, CacheStats) {
    let cache = cache_dir.filter(|_| !tools).map(cache::Cache::open);
    let mut reader = Reader::default();
    let mut jobs = VecDeque::new();
    let mut plan = Vec::new();
    for dir in config_dirs {
        let projects = dir.join("projects");
        let mut files = Vec::new();
        collect_files(&projects, &mut files);
        for path in files {
            let in_subagents = path
                .strip_prefix(&projects)
                .unwrap_or(&path)
                .iter()
                .any(|c| c == "subagents");
            let (sender, receiver) = sync_channel(1);
            jobs.push_back((path.clone(), in_subagents, sender));
            plan.push((projects.clone(), path, receiver));
        }
    }
    let total = plan.len() as u64;
    let workers = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(MAX_WORKERS)
        .min(jobs.len());
    let queue = Mutex::new(Queue {
        jobs,
        started: 0,
        applied: 0,
    });
    let moved = Condvar::new();
    let mut done = 0;
    progress(done, total);
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| work_queue(&queue, &moved, tools, cache.as_ref()));
        }
        for (projects, path, receiver) in plan {
            // A worker that panicked drops its sender; the scope passes the panic on.
            if let Ok(Some(file)) = receiver.recv() {
                reader.apply(&projects, &path, file);
            }
            queue.lock().expect("queue lock").applied += 1;
            moved.notify_all();
            done += 1;
            progress(done, total);
        }
    });
    let stats = cache.map_or_else(CacheStats::default, cache::Cache::finish);
    let tool_data = reader.tool_data();
    (reader.finish(), tool_data, stats)
}

/// What the cache did in one read.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct CacheStats {
    /// Log files whose records came from the cache.
    pub hits: u64,
    /// Log files read and written to the cache.
    pub stored: u64,
    /// Cache files removed because their log was not read in this run.
    pub removed: u64,
}

/// Most threads that read log files at once.
const MAX_WORKERS: usize = 16;
/// Files that may be started ahead of the one being applied; what waits is records, never the
/// lines themselves.
const FILES_AHEAD: usize = 256;

/// The files not yet started, in reading order, and how far applying them is.
struct Queue {
    jobs: VecDeque<(PathBuf, bool, SyncSender<Option<FileRead>>)>,
    started: usize,
    applied: usize,
}

/// Takes files off the queue until it is empty, never more than [`FILES_AHEAD`] before the file
/// being applied.
fn work_queue(queue: &Mutex<Queue>, moved: &Condvar, tools: bool, cache: Option<&cache::Cache>) {
    loop {
        let (path, in_subagents, sender) = {
            let mut queue = queue.lock().expect("queue lock");
            while !queue.jobs.is_empty() && queue.started >= queue.applied + FILES_AHEAD {
                queue = moved.wait(queue).expect("queue lock");
            }
            let Some(job) = queue.jobs.pop_front() else {
                return;
            };
            queue.started += 1;
            job
        };
        // A send fails only when the reader has gone; the result is not needed then.
        let _ = sender.send(read_file(&path, in_subagents, tools, cache));
    }
}

/// One log file as the apply stage needs it; `None` when it cannot be opened.
fn read_file(
    path: &Path,
    in_subagents: bool,
    tools: bool,
    cache: Option<&cache::Cache>,
) -> Option<FileRead> {
    let file = File::open(path).ok()?;
    let file_stem = path
        .file_stem()
        .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
    let records = match cache {
        Some(cache) => cache.get_or_extract(path, in_subagents, file, |file| {
            extract(file, &file_stem, in_subagents, false)
        }),
        None => extract(file, &file_stem, in_subagents, tools),
    };
    // Not cached: tiny, and may change without the log changing.
    let meta = in_subagents.then(|| read_agent_meta(path));
    Some(FileRead { records, meta })
}

fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => collect_files(&path, out),
            Ok(kind) if kind.is_file() && path.extension() == Some(OsStr::new("jsonl")) => {
                out.push(path);
            }
            _ => {}
        }
    }
}

/// Sum used to pick the most complete of several copies of one response: a streaming snapshot
/// carries partial output tokens, the final line the full count.
fn token_sum(r: &Request) -> u64 {
    r.context() + r.output
}

/// A read log file: its records and, for an agent's log, the meta file beside it.
struct FileRead {
    records: Records,
    meta: Option<RawAgentMeta>,
}

/// What one log file holds for the reader, in line order, built without any state shared
/// between files. Metadata only: ids, times, models, token counts, sizes, never message
/// content. The tool calls (`--tool-calls`) are the exception and are never cached.
#[derive(Default, Serialize, Deserialize)]
struct Records {
    lines: u64,
    skipped_lines: u64,
    /// Versions in the order first seen, with their line counts.
    versions: Vec<(String, u64)>,
    unknown_types: BTreeMap<String, u64>,
    unknown_usage_fields: BTreeMap<String, u64>,
    requests_with_ttl_split: u64,
    requests_flat_cache: u64,
    compactions_without_post_tokens: u64,
    cost_state_entries: u64,
    usage_lines: u64,
    /// `parentUuid` of the first user or assistant line was empty; `None` until one was seen.
    first_message_is_root: Option<bool>,
    /// Lines carry a session id other than the file name: resume or fork copied history.
    foreign_session: bool,
    /// The first session id other than the file name: the session a resume copied from.
    parent: Option<String>,
    /// `entrypoint` and `cwd` of the first line that has them.
    entrypoint: Option<String>,
    cwd: Option<String>,
    /// Usage lines, copies of one response (message id, request id) merged into the best one at
    /// the place of the first; a copy elsewhere is merged when the file is applied.
    usages: Vec<Usage>,
    /// Copies merged in this file.
    duplicates_merged: u64,
    cache_misses: Vec<(String, String, Option<u64>)>,
    compactions: Vec<CompactionRecord>,
    /// (agent, end, duration) of finished agent runs.
    agent_runs: Vec<(Option<String>, i64, u64)>,
    cost_states: Vec<CostStateRecord>,
    #[serde(skip)]
    tool_calls: Vec<ToolEvent>,
    #[serde(skip)]
    tool_results: Vec<(String, ToolStatus, Option<u64>)>,
    /// Where each (message id, request id) stands in `usages`; only while the file is read.
    #[serde(skip)]
    usage_at: HashMap<(String, String), usize>,
}

/// A usage line as a [`Request`] without project and source, which the file's place gives.
#[derive(Serialize, Deserialize)]
struct Usage {
    session: String,
    message_id: String,
    request_id: String,
    time_ms: i64,
    model: String,
    sub: bool,
    fresh: u64,
    cache_read: u64,
    cache_write_5m: u64,
    cache_write_1h: u64,
    output: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    thinking: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    speed: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    inference_geo: Option<String>,
    web_search: u64,
}

impl Usage {
    /// The order of [`token_sum`] with the main conversation first: which copy is the best.
    fn rank(&self) -> (bool, u64) {
        (
            !self.sub,
            self.fresh + self.cache_read + self.cache_write_5m + self.cache_write_1h + self.output,
        )
    }
}

#[derive(Serialize, Deserialize)]
struct CompactionRecord {
    session: String,
    event_id: String,
    time_ms: i64,
    tokens_before: u64,
    tokens_after: Option<u64>,
    auto: bool,
}

/// One `cost-state` line, missing figures as zero.
#[derive(Serialize, Deserialize)]
struct CostStateRecord {
    session: String,
    unknown_model_cost: bool,
    start_ms: Option<i64>,
    /// Time of the latest line with a timestamp before it.
    written_ms: Option<i64>,
    models: Vec<(String, ModelCostRecord)>,
}

#[derive(Serialize, Deserialize)]
struct ModelCostRecord {
    /// The cost as the bits of the `f64`, so that it reads back exactly.
    cost_bits: u64,
    input: u64,
    output: u64,
    cache_read: u64,
    cache_write: u64,
    cache_write_5m: Option<u64>,
    cache_write_1h: Option<u64>,
}

/// Reads one log file into its records. `in_subagents` and `file_stem` come from the file's
/// path; nothing outside the file is looked at.
fn extract(file: File, file_stem: &str, in_subagents: bool, tools: bool) -> Records {
    let mut records = Records::default();
    // Time of the latest line with a timestamp: where a `cost-state` entry, which has none,
    // was written.
    let mut last_time_ms = None;
    let mut reader = BufReader::new(file);
    let mut buffer = Vec::new();
    loop {
        buffer.clear();
        match reader.read_until(b'\n', &mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        if buffer.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        records.lines += 1;
        let Ok(line) = serde_json::from_slice::<RawLine>(&buffer) else {
            records.skipped_lines += 1;
            continue;
        };
        if let Some(version) = line.version.as_deref() {
            match records.versions.iter_mut().find(|(v, _)| v == version) {
                Some((_, count)) => *count += 1,
                None => records.versions.push((version.to_owned(), 1)),
            }
        }
        if let Some(time) = line.timestamp.as_deref().and_then(parse_iso_ms) {
            last_time_ms = Some(time);
        }
        let session = line
            .session_id
            .clone()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| file_stem.to_owned());
        let sub = in_subagents || line.is_sidechain.unwrap_or(false);
        if !in_subagents {
            if matches!(line.kind.as_deref(), Some("user" | "assistant")) {
                records
                    .first_message_is_root
                    .get_or_insert(line.parent_uuid.is_none());
            }
            if records.entrypoint.is_none() {
                records.entrypoint = line.entrypoint.clone().filter(|e| !e.is_empty());
            }
            if records.cwd.is_none() {
                records.cwd = line.cwd.clone().filter(|c| !c.is_empty());
            }
            if line
                .session_id
                .as_deref()
                .is_some_and(|s| !s.is_empty() && s != file_stem)
            {
                records.foreign_session = true;
                if records.parent.is_none() {
                    records.parent = line.session_id.clone();
                }
            }
        }

        match line.kind.as_deref() {
            Some("assistant") => {
                if tools {
                    records.tool_uses(&line, &session, sub);
                }
                records.assistant(&line, session, sub);
            }
            Some("user") => {
                records.agent_result(&line);
                if tools {
                    records.tool_results(&line);
                }
            }
            Some("attachment") => records.run_notice(&line, tools),
            Some("system") => records.system(&line, session),
            Some("cost-state") => records.cost_state(&line, session, last_time_ms),
            Some(kind) if KNOWN_TYPES.contains(&kind) => {}
            Some(kind) => *records.unknown_types.entry(kind.to_owned()).or_default() += 1,
            None => {
                *records
                    .unknown_types
                    .entry("(none)".to_owned())
                    .or_default() += 1
            }
        }
    }
    records
}

impl Records {
    /// A `cost-state` line: the tool's own cumulative cost per model for the session.
    fn cost_state(&mut self, line: &RawLine, session: String, written_ms: Option<i64>) {
        self.cost_state_entries += 1;
        self.cost_states.push(CostStateRecord {
            session,
            unknown_model_cost: line.has_unknown_model_cost.unwrap_or(false),
            start_ms: line.start_time.as_ref().and_then(serde_json::Value::as_i64),
            written_ms,
            models: line
                .model_usage
                .iter()
                .flatten()
                .map(|(model, usage)| {
                    (
                        model.clone(),
                        ModelCostRecord {
                            cost_bits: usage.cost_usd.unwrap_or(0.0).to_bits(),
                            input: usage.input.unwrap_or(0),
                            output: usage.output.unwrap_or(0),
                            cache_read: usage.cache_read.unwrap_or(0),
                            cache_write: usage.cache_creation.unwrap_or(0),
                            cache_write_5m: usage.cache_creation_5m,
                            cache_write_1h: usage.cache_creation_1h,
                        },
                    )
                })
                .collect(),
        });
    }

    fn assistant(&mut self, line: &RawLine, session: String, sub: bool) {
        let Some(message) = line
            .message
            .and_then(|raw| serde_json::from_str::<RawMessage>(raw.get()).ok())
        else {
            self.skipped_lines += 1;
            return;
        };
        let Some(usage) = message.usage else {
            return;
        };
        let Some(time_ms) = line.timestamp.as_deref().and_then(parse_iso_ms) else {
            self.skipped_lines += 1;
            return;
        };
        self.usage_lines += 1;
        if let (Some(id), Some(miss)) = (
            message.id.as_deref().filter(|id| !id.is_empty()),
            message
                .diagnostics
                .and_then(|d| d.cache_miss_reason)
                .and_then(|m| {
                    Some((
                        m.kind.filter(|k| !k.is_empty())?,
                        m.cache_missed_input_tokens,
                    ))
                }),
        ) {
            self.cache_misses.push((id.to_owned(), miss.0, miss.1));
        }
        for field in usage.rest.keys() {
            if !KNOWN_USAGE_FIELDS.contains(&field.as_str()) {
                *self.unknown_usage_fields.entry(field.clone()).or_default() += 1;
            }
        }

        // The nested object splits cache writes by lifetime. Claude Code before 2.1.152
        // filled only the flat total, later versions may fill only the nested object.
        let nested = usage
            .cache_creation
            .map(|c| (c.five_minutes.unwrap_or(0), c.one_hour.unwrap_or(0)));
        let flat = usage.cache_creation_input_tokens.unwrap_or(0);
        let split = nested.is_some_and(|(five, hour)| five + hour > 0);
        let (write_5m, write_1h) = match nested {
            Some((five, hour)) if split => (five, hour),
            _ => (flat, 0),
        };
        let fresh = usage.input_tokens.unwrap_or(0);
        let cache_read = usage.cache_read_input_tokens.unwrap_or(0);
        let output = usage.output_tokens.unwrap_or(0);
        // Placeholder lines without any usage (synthetic messages) are not requests.
        if fresh + cache_read + write_5m + write_1h + output == 0 {
            return;
        }
        if split {
            self.requests_with_ttl_split += 1;
        } else {
            self.requests_flat_cache += 1;
        }
        let usage = Usage {
            session,
            message_id: message.id.unwrap_or_default(),
            request_id: line.request_id.clone().unwrap_or_default(),
            time_ms,
            model: message.model.unwrap_or_default(),
            sub,
            fresh,
            cache_read,
            cache_write_5m: write_5m,
            cache_write_1h: write_1h,
            output,
            thinking: usage.output_tokens_details.and_then(|d| d.thinking_tokens),
            speed: usage.speed.filter(|s| !s.is_empty()),
            inference_geo: usage.inference_geo.filter(|g| !g.is_empty()),
            web_search: usage
                .server_tool_use
                .and_then(|t| t.web_search_requests)
                .unwrap_or(0),
        };
        if usage.message_id.is_empty() {
            self.usages.push(usage);
            return;
        }
        // The same choice as across files: the main conversation wins over a sub-agent copy,
        // then the larger total, else the first.
        let key = (usage.message_id.clone(), usage.request_id.clone());
        match self.usage_at.get(&key) {
            Some(&at) => {
                self.duplicates_merged += 1;
                if usage.rank() > self.usages[at].rank() {
                    self.usages[at] = usage;
                }
            }
            None => {
                self.usage_at.insert(key, self.usages.len());
                self.usages.push(usage);
            }
        }
    }

    /// `tool_use` blocks of an assistant line, in order; source, project and sequence number
    /// are set when the file is applied.
    fn tool_uses(&mut self, line: &RawLine, session: &str, sub: bool) {
        let (Some(raw), Some(time_ms)) = (
            line.message,
            line.timestamp.as_deref().and_then(parse_iso_ms),
        ) else {
            return;
        };
        let Ok(RawToolMessage {
            content: ToolContent::Blocks(blocks),
        }) = serde_json::from_str::<RawToolMessage>(raw.get())
        else {
            return;
        };
        for block in blocks {
            if block.kind.as_deref() != Some("tool_use") {
                continue;
            }
            let (Some(id), Some(name)) = (block.id.clone(), block.name.clone()) else {
                continue;
            };
            self.tool_calls.push(tool_event(
                &block, id, name, session, "", 0, sub, 0, time_ms,
            ));
        }
    }

    /// The result of an agent that ran in the foreground: its id and the figures of the run.
    fn agent_result(&mut self, line: &RawLine) {
        let Some(raw) = line
            .tool_use_result
            .filter(|r| r.get().contains("\"totalDurationMs\""))
        else {
            return;
        };
        let Ok(RawAgentResult {
            agent_id: Some(id),
            total_duration_ms: Some(duration_ms),
        }) = serde_json::from_str::<RawAgentResult>(raw.get())
        else {
            return;
        };
        let Some(end_ms) = line.timestamp.as_deref().and_then(parse_iso_ms) else {
            return;
        };
        self.agent_runs
            .push((Some(agent_name(&id)), end_ms, duration_ms));
    }

    /// The notice that a background agent finished. Its figures are structured; the agent's id
    /// stands only in the notice text, which is searched for it when tool calls are read and
    /// otherwise left unopened.
    fn run_notice(&mut self, line: &RawLine, tools: bool) {
        let Some(raw) = line.attachment else {
            return;
        };
        let Ok(a) = serde_json::from_str::<RawAttachment>(raw.get()) else {
            return;
        };
        if a.kind.as_deref() != Some("queued_command")
            || a.command_mode.as_deref() != Some("task-notification")
        {
            return;
        }
        let Some(RawRunUsage {
            duration_ms: Some(duration_ms),
        }) = a.usage
        else {
            return;
        };
        let Some(end_ms) = line
            .timestamp
            .as_deref()
            .or(a.timestamp.as_deref())
            .and_then(parse_iso_ms)
        else {
            return;
        };
        let agent = a
            .prompt
            .filter(|_| tools)
            .and_then(|p| task_id(p.get()))
            .map(agent_name);
        self.agent_runs.push((agent, end_ms, duration_ms));
    }

    /// `tool_result` blocks of a user line: status and size only.
    fn tool_results(&mut self, line: &RawLine) {
        let Some(raw) = line.message else {
            return;
        };
        let Ok(RawToolMessage {
            content: ToolContent::Blocks(blocks),
        }) = serde_json::from_str::<RawToolMessage>(raw.get())
        else {
            return;
        };
        for block in blocks {
            if block.kind.as_deref() != Some("tool_result") {
                continue;
            }
            let Some(id) = block.tool_use_id.clone() else {
                continue;
            };
            let status = match block.is_error {
                Some(true) => ToolStatus::Error,
                Some(false) => ToolStatus::Ok,
                None => ToolStatus::Unknown,
            };
            let bytes = block.content.as_ref().map(raw::ResultContent::text_bytes);
            self.tool_results.push((id, status, bytes));
        }
    }

    fn system(&mut self, line: &RawLine, session: String) {
        let Some(raw) = line.compact_metadata else {
            return;
        };
        let Ok(meta) = serde_json::from_str::<RawCompact>(raw.get()) else {
            self.skipped_lines += 1;
            return;
        };
        let (Some(before), Some(time_ms)) = (
            meta.pre_tokens,
            line.timestamp.as_deref().and_then(parse_iso_ms),
        ) else {
            self.skipped_lines += 1;
            return;
        };
        self.compactions_without_post_tokens += u64::from(meta.post_tokens.is_none());
        self.compactions.push(CompactionRecord {
            session,
            event_id: line.uuid.clone().unwrap_or_default(),
            time_ms,
            tokens_before: before,
            tokens_after: meta.post_tokens,
            auto: meta.trigger.as_deref() != Some("manual"),
        });
    }
}

struct Entry {
    request: Request,
    message_id: String,
}

#[derive(Default)]
struct Reader {
    stats: ReadStats,
    /// Best copy per (message id, request id).
    by_key: HashMap<(String, String), Entry>,
    /// Requests without a message id cannot be matched.
    keyless: Vec<Request>,
    compactions: Vec<Compaction>,
    files: Vec<String>,
    session_starts: Vec<SessionStart>,
    agent_links: Vec<AgentLink>,
    /// The parent agent an agent's meta file names, by the agent's log file index.
    meta_parents: HashMap<usize, String>,
    /// Reasons the log gives for cache misses, by message id.
    cache_misses: BTreeMap<String, CacheMiss>,
    /// Finished agent runs by (agent, end, duration): a resumed session copies the records.
    agent_runs: HashSet<(Option<String>, i64, u64)>,
    source: usize,
    calls: HashMap<String, ToolEvent>,
    results: HashMap<String, (ToolStatus, Option<u64>)>,
    tool_seq: u64,
    tool_duplicates: u64,
    /// `cost-state` per session: the totals are cumulative, so the largest cost per model is the
    /// last state. Never summed over entries.
    cost_states: BTreeMap<String, CostState>,
}

#[derive(Default)]
struct CostState {
    by_model: BTreeMap<String, ToolModelState>,
    unknown_model_cost: bool,
    start_ms: Option<i64>,
    end_ms: Option<i64>,
}

impl Reader {
    /// Applies one file's records in reading order: everything that depends on other files.
    fn apply(&mut self, projects: &Path, path: &Path, file: FileRead) {
        let FileRead { records, meta } = file;
        self.stats.files += 1;
        let source = self.source;
        self.source += 1;

        let relative = path.strip_prefix(projects).unwrap_or(path);
        // The project is the directory under `projects/`, never the working directory in the
        // lines: sub-agents and worktrees run in directories of their own.
        let project = relative
            .iter()
            .next()
            .filter(|_| relative.components().count() > 1)
            .map_or_else(
                || "unknown".to_owned(),
                |c| project_name(&c.to_string_lossy()),
            );
        self.files.push(relative.to_string_lossy().into_owned());
        let file_stem = path
            .file_stem()
            .map_or_else(String::new, |s| s.to_string_lossy().into_owned());

        self.stats.lines += records.lines;
        self.stats.skipped_lines += records.skipped_lines;
        for (version, count) in &records.versions {
            // Seen again, a version changes nothing but the placeholder count.
            let placeholders = self.stats.placeholder_version_entries;
            self.stats.note_version(version);
            if self.stats.placeholder_version_entries != placeholders {
                self.stats.placeholder_version_entries += count - 1;
            }
        }
        for (kind, count) in records.unknown_types {
            *self.stats.unknown_types.entry(kind).or_default() += count;
        }
        for (field, count) in records.unknown_usage_fields {
            *self.stats.unknown_usage_fields.entry(field).or_default() += count;
        }
        self.stats.requests_with_ttl_split += records.requests_with_ttl_split;
        self.stats.requests_flat_cache += records.requests_flat_cache;
        self.stats.compactions_without_post_tokens += records.compactions_without_post_tokens;
        self.stats.cost_state_entries += records.cost_state_entries;
        for (id, reason, missed_tokens) in records.cache_misses {
            self.cache_misses.entry(id).or_insert(CacheMiss {
                reason,
                missed_tokens,
            });
        }
        self.stats.duplicates_merged += records.duplicates_merged;
        for usage in records.usages {
            self.usage(usage, &project, source);
        }
        self.agent_runs.extend(records.agent_runs);
        for c in records.compactions {
            self.compactions.push(Compaction {
                session: c.session,
                project: project.clone(),
                source,
                event_id: c.event_id,
                time_ms: c.time_ms,
                tokens_before: c.tokens_before,
                tokens_after: c.tokens_after,
                auto: Some(c.auto),
            });
        }
        for state in records.cost_states {
            self.cost_state(state);
        }
        for mut event in records.tool_calls {
            self.tool_seq += 1;
            event.seq = self.tool_seq;
            event.source = source;
            event.project.clone_from(&project);
            match self.calls.get(&event.call_id) {
                Some(known) => {
                    self.tool_duplicates += 1;
                    if known.sub && !event.sub {
                        self.calls.insert(event.call_id.clone(), event);
                    }
                }
                None => {
                    self.calls.insert(event.call_id.clone(), event);
                }
            }
        }
        for (id, status, bytes) in records.tool_results {
            self.results.entry(id).or_insert((status, bytes));
        }

        self.stats.files_without_usage += u64::from(records.usage_lines == 0);
        if let Some(meta) = meta {
            // `<project>/<session>/subagents/<agent>.jsonl`: the session folder names the parent.
            let parts: Vec<_> = relative.iter().collect();
            let parent = parts
                .iter()
                .position(|c| *c == "subagents")
                .filter(|at| *at >= 2)
                .map(|at| parts[at - 1].to_string_lossy().into_owned());
            if let Some(id) = meta.parent_agent_id.filter(|id| !id.is_empty()) {
                self.meta_parents.insert(source, agent_name(&id));
            }
            self.agent_links.push(AgentLink {
                source,
                agent: file_stem,
                basis: parent.as_ref().map(|_| "session_folder"),
                parent,
                agent_type: meta.agent_type.filter(|t| !t.is_empty()),
                spawn_depth: meta.spawn_depth,
                requested_model: meta
                    .model
                    .and_then(|m| m.as_str().map(str::to_owned))
                    .filter(|m| !m.is_empty()),
            });
        } else {
            let reason = if records.foreign_session {
                Some("inherited-history")
            } else if records.first_message_is_root != Some(true) {
                Some("no-log-start")
            } else {
                None
            };
            self.session_starts.push(SessionStart {
                session: file_stem,
                source,
                clean: reason.is_none(),
                reason,
                entrypoint: records.entrypoint,
                cwd: records.cwd,
                parent: records.parent,
            });
        }
    }

    /// A `cost-state` entry: cumulative, so the largest value of each field is the last state.
    fn cost_state(&mut self, record: CostStateRecord) {
        let state = self.cost_states.entry(record.session).or_default();
        state.unknown_model_cost |= record.unknown_model_cost;
        // Each process restarts the counter; the latest entry holds the latest process's figures.
        if let Some(start) = record.start_ms {
            state.start_ms = Some(state.start_ms.map_or(start, |s| s.max(start)));
        }
        if let Some(written) = record.written_ms {
            state.end_ms = Some(state.end_ms.map_or(written, |e| e.max(written)));
        }
        for (model, usage) in record.models {
            let at = state.by_model.entry(model).or_default();
            at.cost_usd = at.cost_usd.max(f64::from_bits(usage.cost_bits));
            at.input = at.input.max(usage.input);
            at.output = at.output.max(usage.output);
            at.cache_read = at.cache_read.max(usage.cache_read);
            at.cache_write = at.cache_write.max(usage.cache_write);
            let max = |old: Option<u64>, new: Option<u64>| match (old, new) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (a, b) => a.or(b),
            };
            at.cache_write_5m = max(at.cache_write_5m, usage.cache_write_5m);
            at.cache_write_1h = max(at.cache_write_1h, usage.cache_write_1h);
        }
    }

    /// A usage line: streaming snapshots and copies of one response are merged into the best.
    fn usage(&mut self, usage: Usage, project: &str, source: usize) {
        let request = Request {
            session: usage.session,
            project: project.to_owned(),
            source,
            message_id: usage.message_id,
            time_ms: usage.time_ms,
            model: usage.model,
            sub: usage.sub,
            fresh: usage.fresh,
            cache_read: usage.cache_read,
            cache_write_5m: usage.cache_write_5m,
            cache_write_1h: usage.cache_write_1h,
            output: usage.output,
            window: None,
            thinking: usage.thinking,
            speed: usage.speed,
            inference_geo: usage.inference_geo,
            web_search: usage.web_search,
        };
        if request.message_id.is_empty() {
            self.keyless.push(request);
            return;
        }
        let key = (request.message_id.clone(), usage.request_id);
        match self.by_key.get_mut(&key) {
            Some(known) => {
                self.stats.duplicates_merged += 1;
                // The main conversation wins over a sub-agent copy, then the larger total.
                let better = (!request.sub, token_sum(&request))
                    > (!known.request.sub, token_sum(&known.request));
                if better {
                    known.request = request;
                }
            }
            None => {
                let message_id = request.message_id.clone();
                self.by_key.insert(
                    key,
                    Entry {
                        request,
                        message_id,
                    },
                );
            }
        }
    }

    /// Joins calls and results; a result whose call is not in the logs is counted, not used.
    fn tool_data(&self) -> ToolData {
        let mut stats = ToolStats {
            duplicates_merged: self.tool_duplicates,
            ..ToolStats::default()
        };
        let mut events: Vec<ToolEvent> = self.calls.values().cloned().collect();
        for e in &mut events {
            if let Some((status, bytes)) = self.results.get(&e.call_id) {
                e.status = *status;
                e.output_bytes = *bytes;
                e.has_result = true;
            }
            *stats.tools.entry(e.tool.clone()).or_default() += 1;
        }
        stats.results_without_call = self
            .results
            .keys()
            .filter(|id| !self.calls.contains_key(*id))
            .count() as u64;
        stats.calls = events.len() as u64;
        stats.calls_without_result = events.iter().filter(|e| !e.has_result).count() as u64;
        events.sort_by_key(|e| (e.time_ms, e.source, e.seq));
        ToolData {
            events,
            stats,
            has_targets: true,
            has_status: true,
            has_sizes: true,
        }
    }

    fn finish(mut self) -> Dataset {
        // A sub-agent line that repeats a message of the main conversation (same message id,
        // another request id) is a replay of the parent history, not a request of its own.
        let main_ids: HashSet<&str> = self
            .by_key
            .values()
            .filter(|e| !e.request.sub)
            .map(|e| e.message_id.as_str())
            .collect();
        let replays: Vec<(String, String)> = self
            .by_key
            .iter()
            .filter(|(_, e)| e.request.sub && main_ids.contains(e.message_id.as_str()))
            .map(|(key, _)| key.clone())
            .collect();
        self.stats.replays_dropped = replays.len() as u64;
        for key in &replays {
            self.by_key.remove(key);
        }

        let mut requests: Vec<Request> = self.by_key.into_values().map(|e| e.request).collect();
        requests.extend(self.keyless);
        requests.sort_by(|a, b| {
            (a.time_ms, &a.session, a.source, a.output)
                .cmp(&(b.time_ms, &b.session, b.source, b.output))
        });

        // The same boundary can appear in the files of a session and its sub-agents.
        let mut compactions = self.compactions;
        compactions.sort_by(|a, b| {
            (a.time_ms, &a.session, a.tokens_before).cmp(&(b.time_ms, &b.session, b.tokens_before))
        });
        compactions.dedup_by(|a, b| {
            a.time_ms == b.time_ms && a.session == b.session && a.tokens_before == b.tokens_before
        });

        self.stats.cache_write_measured = !requests.is_empty();
        self.stats.requests_without_model =
            requests.iter().filter(|r| r.model.is_empty()).count() as u64;
        // An agent started by another agent names it in its meta file: that is the closer parent
        // than the session folder. Used only when the named agent's log was read, so a chain
        // never ends at an id that is no session.
        let known: HashSet<String> = self.agent_links.iter().map(|l| l.agent.clone()).collect();
        for link in &mut self.agent_links {
            if let Some(parent) = self.meta_parents.remove(&link.source)
                && known.contains(&parent)
            {
                link.parent = Some(parent);
                link.basis = Some("agent_meta");
            }
        }
        for r in &requests {
            if let Some(speed) = &r.speed {
                *self.stats.request_speeds.entry(speed.clone()).or_default() += 1;
            }
            if let Some(geo) = &r.inference_geo {
                *self
                    .stats
                    .request_inference_geos
                    .entry(geo.clone())
                    .or_default() += 1;
            }
            self.stats.web_search_requests += r.web_search;
        }
        self.stats.cost_state_sessions = self.cost_states.len() as u64;
        self.stats.cost_state_sessions_unknown_model_cost = self
            .cost_states
            .values()
            .filter(|c| c.unknown_model_cost)
            .count() as u64;
        if !self.cost_states.is_empty() {
            let mut by_model: BTreeMap<String, f64> = BTreeMap::new();
            for state in self.cost_states.values() {
                for (model, at) in &state.by_model {
                    *by_model.entry(model.clone()).or_default() += at.cost_usd;
                }
            }
            self.stats.tool_estimated_cost = Some(ToolEstimatedCost {
                label: ToolEstimatedCost::LABEL,
                usd: by_model.values().sum(),
                by_model,
            });
        }
        let kept: HashSet<&str> = requests.iter().map(|r| r.message_id.as_str()).collect();
        self.cache_misses.retain(|id, _| kept.contains(id.as_str()));
        for miss in self.cache_misses.values() {
            *self
                .stats
                .cache_miss_reasons
                .entry(miss.reason.clone())
                .or_default() += 1;
        }
        let mut agent_runs = Vec::new();
        let mut agent_runs_unlinked = 0;
        for (agent, end_ms, duration_ms) in self.agent_runs {
            match agent {
                Some(agent) => agent_runs.push(AgentRun {
                    agent,
                    end_ms,
                    duration_ms,
                }),
                None => agent_runs_unlinked += 1,
            }
        }
        agent_runs.sort_by(|a, b| (a.end_ms, &a.agent).cmp(&(b.end_ms, &b.agent)));
        let tool_states = self
            .cost_states
            .iter()
            .map(|(session, state)| ToolSessionState {
                session: session.clone(),
                models: state.by_model.clone(),
                unknown_model_cost: state.unknown_model_cost,
                start_ms: state.start_ms,
                end_ms: state.end_ms,
            })
            .collect();
        Dataset {
            requests,
            compactions,
            files: self.files,
            session_starts: self.session_starts,
            agent_links: self.agent_links,
            agent_runs,
            agent_runs_unlinked,
            cache_misses: self.cache_misses,
            rate_limits: Vec::new(),
            tool_states,
            stats: self.stats,
        }
    }
}

/// The type, spawn depth, parent and requested model of an agent from the `.meta.json` beside its log; empty when
/// the file is missing or unreadable.
fn read_agent_meta(log: &Path) -> RawAgentMeta {
    let none = RawAgentMeta {
        agent_type: None,
        spawn_depth: None,
        parent_agent_id: None,
        model: None,
    };
    File::open(log.with_extension("meta.json"))
        .ok()
        .and_then(|f| serde_json::from_reader(BufReader::new(f)).ok())
        .unwrap_or(none)
}

/// The name of an agent's log file for the id the log gives in a result or notice.
fn agent_name(id: &str) -> String {
    if id.starts_with("agent-") {
        id.to_owned()
    } else {
        format!("agent-{id}")
    }
}

/// The id between `<task-id>` and `</task-id>` in a notice; nothing else of the text is kept.
fn task_id(text: &str) -> Option<&str> {
    let (_, rest) = text.split_once("<task-id>")?;
    let (id, _) = rest.split_once("</task-id>")?;
    (!id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
    .then_some(id)
}

/// The project name Claude Code's logs give a working directory: the directory name it stores
/// the logs under (every character that is not an ASCII letter or digit becomes `-`), read as
/// the log reader reads that name.
pub fn project_for_dir(dir: &str) -> String {
    let encoded: String = dir
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    project_name(&encoded)
}

/// Display name of a project directory such as `-Users-me-GitHub-demo-app`. The encoded path is
/// ambiguous where the name itself holds a hyphen, so this stays simple: a worktree directory
/// (`<project>--claude-worktrees-<name>`) folds into its parent project, then everything up to
/// `-GitHub-` is dropped, otherwise only the leading hyphen.
fn project_name(directory: &str) -> String {
    let parent = directory
        .split_once("--claude-worktrees-")
        .map_or(directory, |(before, _)| before);
    let name = parent
        .split_once("-GitHub-")
        .map_or_else(|| parent.trim_start_matches('-'), |(_, rest)| rest);
    if name.is_empty() { "unknown" } else { name }.to_owned()
}

/// One call as a [`ToolEvent`]. File tools keep their path (and line range for reads); every
/// other call keeps only a hash of what makes it identical. The command text is not kept.
#[allow(clippy::too_many_arguments)]
fn tool_event(
    block: &RawBlock,
    call_id: String,
    tool: String,
    session: &str,
    project: &str,
    source: usize,
    sub: bool,
    seq: u64,
    time_ms: i64,
) -> ToolEvent {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let input = block.input.as_ref();
    let text = |key: &str| input.and_then(|i| i.get(key)).and_then(|v| v.as_str());
    let number = |key: &str| {
        input
            .and_then(|i| i.get(key))
            .and_then(serde_json::Value::as_u64)
    };
    let (kind, target, range, hashed) = match tool.as_str() {
        "Read" => {
            let range = match (number("offset"), number("limit")) {
                (None, None) => None,
                (offset, limit) => Some((offset.unwrap_or(0), limit.unwrap_or(u64::MAX))),
            };
            (
                ToolKind::Read,
                text("file_path").map(str::to_owned),
                range,
                None,
            )
        }
        "Edit" | "Write" | "MultiEdit" => (
            ToolKind::Write,
            text("file_path").map(str::to_owned),
            None,
            None,
        ),
        "NotebookEdit" => (
            ToolKind::Write,
            text("notebook_path").map(str::to_owned),
            None,
            None,
        ),
        // The skill name is kept as the target; the arguments only go into the fingerprint.
        "Skill" => (
            ToolKind::Other,
            text("skill").map(str::to_owned),
            None,
            input.map(|i| serde_json::Value::Object(i.clone()).to_string()),
        ),
        "Bash" => (
            ToolKind::Command,
            None,
            None,
            text("command").map(str::to_owned),
        ),
        _ => (
            ToolKind::Other,
            None,
            None,
            input.map(|i| serde_json::Value::Object(i.clone()).to_string()),
        ),
    };
    let fingerprint = hashed.map(|h| {
        let mut hasher = DefaultHasher::new();
        h.trim().hash(&mut hasher);
        hasher.finish()
    });
    ToolEvent {
        source,
        session: session.to_owned(),
        project: project.to_owned(),
        sub,
        seq,
        time_ms,
        call_id,
        tool,
        kind,
        target,
        range,
        fingerprint,
        status: ToolStatus::Unknown,
        output_bytes: None,
        has_result: false,
    }
}
