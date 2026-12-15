//! Cost per task and the comparison of named variants (experimental).
//!
//! The logs have no task boundaries, so the user marks them: a task is a label, the project it
//! ran in and a window `[start, end)` in UTC, with an optional variant, outcome and rating. The
//! file that holds them has numbers and labels only, never prompts, paths or session content.
//!
//! A task's figures are the requests of its project whose time lies in the window: an
//! attribution by window, not a link to the work. Sessions of other projects that ran in the same
//! window are named and not counted; sessions of the project that began before the window are
//! counted only with their requests inside it. Outcome and rating are what the user said.
//!
//! Variants are compared by observed medians only. Under [`MIN_GROUP`] closed tasks in a compared
//! group there is no statement; with enough tasks the differences of the medians come with a
//! hypothesis to test and the confounders the data shows, never with a significance claim or a
//! ranking.
//!
//! This module has no I/O.

use crate::daily::Tokens;
use crate::economics::{Amount, Hypothesis, KIND_RECONSTRUCTED, NotDeterminable};
use crate::model::Request;
use crate::prices::{Found, PriceBook, price, tier_of_prompt};
use crate::time::{format_day, format_iso, parse_iso_ms};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// Layout version of the task file.
pub const SCHEMA_VERSION: u64 = 1;
/// Closed tasks a variant needs before its medians are compared.
pub const MIN_GROUP: usize = 5;
/// The outcomes a task can be closed with; `unknown` when none is given.
pub const OUTCOMES: [&str; 4] = ["done", "failed", "abandoned", "unknown"];
/// Longest label; a variant follows the rules of [`valid_variant`].
pub const MAX_LABEL: usize = 80;

pub const NOTICE: &str = "Experimental. A task is a window you set: its figures are the requests \
     of its project inside that window, not a measure of the work. Outcome and rating are yours.";
pub const ATTRIBUTION: &str = "by window: every request of the task's project from its start up \
     to (not including) its end counts; sessions of other projects in the window are named and \
     not counted";
pub const TOO_FEW: &str = "too few tasks to compare (n < 5)";

/// One marked task. Times in milliseconds since the epoch, UTC; `end_ms` is `None` while it is
/// open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Task {
    pub id: String,
    pub label: String,
    pub variant: Option<String>,
    pub project: String,
    pub start_ms: i64,
    pub end_ms: Option<i64>,
    /// One of [`OUTCOMES`] once closed; `None` while open.
    pub outcome: Option<String>,
    /// 1 to 5, as the user gave it.
    pub rating: Option<u8>,
}

impl Task {
    /// The task as the file holds it: the keys of [`TASK_KEYS`], times as ISO 8601 UTC.
    pub fn to_value(&self) -> Value {
        json!({
            "id": self.id,
            "label": self.label,
            "variant": self.variant,
            "project": self.project,
            "start": format_iso(self.start_ms),
            "end": self.end_ms.map(format_iso),
            "outcome": self.outcome,
            "rating": self.rating,
        })
    }
}

/// The task file: the tasks and the number the next id gets, so an id is never given twice.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TaskFile {
    pub next_id: u64,
    pub tasks: Vec<Task>,
}

/// A label: printable text up to [`MAX_LABEL`] characters, not blank.
pub fn valid_label(label: &str) -> bool {
    !label.trim().is_empty()
        && label.chars().count() <= MAX_LABEL
        && !label.chars().any(char::is_control)
}

/// A variant name: letters, digits, `-`, `_`, `.`, up to 32.
pub fn valid_variant(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 32
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

impl TaskFile {
    /// The open task of `project`, if there is one.
    pub fn open_in(&self, project: &str) -> Option<&Task> {
        self.tasks
            .iter()
            .find(|t| t.end_ms.is_none() && t.project == project)
    }

    /// A new id (`t1`, `t2`, ...), never one given before.
    pub fn take_id(&mut self) -> String {
        self.next_id = self.next_id.max(1);
        let id = format!("t{}", self.next_id);
        self.next_id += 1;
        id
    }

    /// The file as pretty JSON. Only the whitelisted keys are written.
    pub fn to_json(&self) -> String {
        let tasks: Vec<Value> = self.tasks.iter().map(Task::to_value).collect();
        let root = json!({
            "schema_version": SCHEMA_VERSION,
            "next_id": self.next_id,
            "tasks": tasks,
        });
        serde_json::to_string_pretty(&root).expect("serialisable") + "\n"
    }
}

const FILE_KEYS: [&str; 3] = ["next_id", "schema_version", "tasks"];
/// The keys a task in the file may have; anything else is refused.
pub const TASK_KEYS: [&str; 8] = [
    "end", "id", "label", "outcome", "project", "rating", "start", "variant",
];

fn keys_only(v: &Value, allowed: &[&str], place: &str) -> Result<(), String> {
    let map = v
        .as_object()
        .ok_or_else(|| format!("{place} is not an object"))?;
    match map.keys().find(|k| !allowed.contains(&k.as_str())) {
        Some(k) => Err(format!("{place} has an unknown field `{k}`")),
        None => Ok(()),
    }
}

fn opt_str(v: &Value, key: &str, place: &str) -> Result<Option<String>, String> {
    match &v[key] {
        Value::Null => Ok(None),
        Value::String(s) => Ok(Some(s.clone())),
        _ => Err(format!("{place}: `{key}` is not a text")),
    }
}

/// Reads a task file; anything outside the layout is an error, not a guess.
pub fn parse(text: &str) -> Result<TaskFile, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("not JSON: {e}"))?;
    keys_only(&v, &FILE_KEYS, "the file")?;
    if v["schema_version"].as_u64() != Some(SCHEMA_VERSION) {
        return Err(format!(
            "schema_version is not {SCHEMA_VERSION}; this version reads only that layout"
        ));
    }
    let next_id = v["next_id"].as_u64().ok_or("next_id is not a number")?;
    let mut tasks = Vec::new();
    for (i, t) in v["tasks"]
        .as_array()
        .ok_or("tasks is not a list")?
        .iter()
        .enumerate()
    {
        let place = format!("task {}", i + 1);
        keys_only(t, &TASK_KEYS, &place)?;
        let text = |key: &str| {
            opt_str(t, key, &place)?.ok_or_else(|| format!("{place}: `{key}` is missing"))
        };
        let time = |s: &str| parse_iso_ms(s).ok_or_else(|| format!("{place}: `{s}` is no time"));
        let task = Task {
            id: text("id")?,
            label: text("label")?,
            variant: opt_str(t, "variant", &place)?,
            project: text("project")?,
            start_ms: time(&text("start")?)?,
            end_ms: opt_str(t, "end", &place)?.map(|s| time(&s)).transpose()?,
            outcome: opt_str(t, "outcome", &place)?,
            rating: match &t["rating"] {
                Value::Null => None,
                r => Some(
                    r.as_u64()
                        .filter(|r| (1..=5).contains(r))
                        .ok_or_else(|| format!("{place}: rating is not 1 to 5"))?
                        as u8,
                ),
            },
        };
        if task.end_ms.is_some_and(|e| e <= task.start_ms) {
            return Err(format!("{place}: it ends before it starts"));
        }
        if let Some(o) = &task.outcome
            && !OUTCOMES.contains(&o.as_str())
        {
            return Err(format!("{place}: outcome `{o}` is not one of {OUTCOMES:?}"));
        }
        tasks.push(task);
    }
    Ok(TaskFile { next_id, tasks })
}

// ---- the report ----

/// The price book a report used.
#[derive(Debug, Serialize)]
pub struct PriceInfo {
    pub snapshot_id: Option<String>,
    pub source: String,
    pub retrieved_at: String,
    pub currency: String,
}

#[derive(Debug, Serialize)]
pub struct ModelRow {
    pub model: String,
    pub requests: u64,
}

/// A session of the task's project with requests in the window.
#[derive(Debug, Serialize)]
pub struct SessionRow {
    pub session: String,
    pub requests: u64,
    pub sub_requests: u64,
    /// The session has requests before the window: only its part inside is counted.
    pub started_before: bool,
    /// The session has requests at or after the end of the window, which are not counted.
    pub continued_after: bool,
}

/// A session of another project with requests in the window: named, not counted.
#[derive(Debug, Serialize)]
pub struct ParallelRow {
    pub project: String,
    pub session: String,
    pub requests: u64,
}

/// Usage the book has no price for.
#[derive(Debug, Serialize)]
pub struct Unpriced {
    pub model: String,
    pub requests: u64,
    pub reason: String,
}

#[derive(Debug, Serialize)]
pub struct TaskRow {
    pub id: String,
    pub label: String,
    pub variant: Option<String>,
    pub project: String,
    pub from: String,
    pub to: String,
    pub duration_ms: i64,
    pub requests: u64,
    pub main_requests: u64,
    pub sub_requests: u64,
    pub tokens: Tokens,
    pub total_tokens: u64,
    pub models: Vec<ModelRow>,
    /// `null` without a price book; with one, `eur` is `null` when nothing could be priced.
    pub cost: Option<Amount>,
    pub unpriced: Vec<Unpriced>,
    pub sessions: Vec<SessionRow>,
    pub parallel: Vec<ParallelRow>,
    pub outcome: String,
    pub rating: Option<u8>,
    /// Outcome and rating are the user's statement, not read from the logs.
    pub self_reported: bool,
}

/// A task that is still open: listed, not costed (its window has no end yet).
#[derive(Debug, Serialize)]
pub struct OpenRow {
    pub id: String,
    pub label: String,
    pub variant: Option<String>,
    pub project: String,
    pub from: String,
}

/// Median and range of a figure over the tasks of a group.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Spread {
    pub median: f64,
    pub min: f64,
    pub max: f64,
}

#[derive(Debug, Default, Serialize)]
pub struct Outcomes {
    pub done: u64,
    pub failed: u64,
    pub abandoned: u64,
    pub unknown: u64,
}

#[derive(Debug, Serialize)]
pub struct Group {
    pub variant: String,
    pub n: usize,
    /// EUR, kind `reconstructed`; `null` unless every task of the group has a complete price.
    pub cost_eur: Option<Spread>,
    pub cost_kind: &'static str,
    pub total_tokens: Spread,
    pub duration_ms: Spread,
    pub requests: Spread,
    pub outcomes: Outcomes,
    /// Outcome shares in percent of `n`, in the order done, failed, abandoned, unknown.
    pub outcome_pct: Outcomes,
    pub rating_median: Option<f64>,
    pub rated: usize,
    pub projects: Vec<String>,
    pub models: Vec<String>,
    pub months: Vec<String>,
}

/// An observed difference of medians: `median` of `variant` minus that of `reference`.
#[derive(Debug, Serialize)]
pub struct Difference {
    pub metric: &'static str,
    pub reference: String,
    pub variant: String,
    pub reference_median: f64,
    pub median: f64,
    pub difference: f64,
}

#[derive(Debug, Serialize)]
pub struct Comparison {
    /// Closed tasks with a variant, grouped by it.
    pub groups: Vec<Group>,
    /// Closed tasks without a variant: not grouped.
    pub without_variant: usize,
    pub min_n: usize,
    /// At least two groups and each has `min_n` tasks.
    pub comparable: bool,
    pub statement: String,
    /// Only when `comparable`.
    pub differences: Vec<Difference>,
    /// What a comparison would test, and with enough tasks what the medians suggest.
    pub hypothesis: Hypothesis,
    /// Differences between the groups other than the variant, as the data shows them.
    pub confounders: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct TasksReport {
    pub notice: &'static str,
    pub attribution: &'static str,
    /// `null` without a price book: then tokens only, never 0 as a cost.
    pub prices: Option<PriceInfo>,
    pub tasks: Vec<TaskRow>,
    pub open: Vec<OpenRow>,
    pub comparison: Comparison,
    pub not_determinable: Vec<NotDeterminable>,
}

pub struct Input<'a> {
    pub requests: &'a [Request],
    pub tasks: &'a [Task],
    pub book: Option<&'a PriceBook>,
    /// Only tasks that start at or after it.
    pub since_ms: Option<i64>,
}

/// The price of one request in EUR as far as the book prices it, and why not all of it.
fn price_request(book: &PriceBook, r: &Request) -> (Option<f64>, Option<String>) {
    let entry = match book.find(&r.model, &format_day(r.time_ms)) {
        Found::Entry(entry, _) => entry,
        Found::NoEntry => return (None, Some("no price".to_owned())),
        Found::NotValidOn => return (None, Some("no price valid on that day".to_owned())),
    };
    let Some(factor) = book.eur_factor() else {
        return (None, Some("no exchange rate to EUR".to_owned()));
    };
    let tokens = Tokens {
        requests: 1,
        fresh: r.fresh,
        cache_read: r.cache_read,
        cache_write_5m: r.cache_write_5m,
        cache_write_1h: r.cache_write_1h,
        output: r.output,
    };
    let p = price(
        entry,
        &tokens,
        tier_of_prompt(entry, r.context()),
        r.speed.as_deref(),
        r.inference_geo.as_deref(),
    );
    let mut lacks: Vec<String> = p.missing.iter().map(|m| format!("no {m} rate")).collect();
    lacks.extend(p.unmatched.iter().map(|u| format!("no modifier for {u}")));
    let reason = (!lacks.is_empty()).then(|| lacks.join(", "));
    (p.priced_any.then_some(p.native * factor), reason)
}

fn in_window(r: &Request, start: i64, end: i64) -> bool {
    start <= r.time_ms && r.time_ms < end
}

/// The figures of one closed task.
fn task_row(task: &Task, end: i64, requests: &[Request], book: Option<&PriceBook>) -> TaskRow {
    let mine: Vec<&Request> = requests
        .iter()
        .filter(|r| r.project == task.project && in_window(r, task.start_ms, end))
        .collect();
    let mut tokens = Tokens::default();
    let mut models: BTreeMap<&str, u64> = BTreeMap::new();
    let mut sessions: BTreeMap<&str, (u64, u64)> = BTreeMap::new();
    let mut unpriced: BTreeMap<(&str, String), u64> = BTreeMap::new();
    let mut eur: Option<f64> = None;
    for r in &mine {
        tokens.add(&Tokens {
            requests: 1,
            fresh: r.fresh,
            cache_read: r.cache_read,
            cache_write_5m: r.cache_write_5m,
            cache_write_1h: r.cache_write_1h,
            output: r.output,
        });
        let model = if r.model.is_empty() {
            "unknown"
        } else {
            &r.model
        };
        *models.entry(model).or_default() += 1;
        let s = sessions.entry(&r.session).or_default();
        s.0 += 1;
        s.1 += u64::from(r.sub);
        if let Some(book) = book {
            let (amount, reason) = price_request(book, r);
            if let Some(a) = amount {
                *eur.get_or_insert(0.0) += a;
            }
            if let Some(reason) = reason {
                *unpriced.entry((model, reason)).or_default() += 1;
            }
        }
    }
    let session_rows = sessions
        .into_iter()
        .map(|(session, (n, sub))| {
            let of = requests
                .iter()
                .filter(|r| r.session == session && r.project == task.project);
            let (mut before, mut after) = (false, false);
            for r in of {
                before |= r.time_ms < task.start_ms;
                after |= r.time_ms >= end;
            }
            SessionRow {
                session: session.to_owned(),
                requests: n,
                sub_requests: sub,
                started_before: before,
                continued_after: after,
            }
        })
        .collect();
    let mut parallel: BTreeMap<(&str, &str), u64> = BTreeMap::new();
    for r in requests
        .iter()
        .filter(|r| r.project != task.project && in_window(r, task.start_ms, end))
    {
        *parallel.entry((&r.project, &r.session)).or_default() += 1;
    }
    let sub = mine.iter().filter(|r| r.sub).count() as u64;
    let n = mine.len() as u64;
    TaskRow {
        id: task.id.clone(),
        label: task.label.clone(),
        variant: task.variant.clone(),
        project: task.project.clone(),
        from: format_iso(task.start_ms),
        to: format_iso(end),
        duration_ms: end - task.start_ms,
        requests: n,
        main_requests: n - sub,
        sub_requests: sub,
        total_tokens: tokens.total(),
        tokens,
        models: models
            .into_iter()
            .map(|(model, requests)| ModelRow {
                model: model.to_owned(),
                requests,
            })
            .collect(),
        cost: book.map(|_| {
            // Nothing to price is a complete zero; requests without a price never are.
            let eur = if n == 0 { Some(0.0) } else { eur };
            Amount::new(eur, !unpriced.is_empty(), KIND_RECONSTRUCTED)
        }),
        unpriced: unpriced
            .into_iter()
            .map(|((model, reason), requests)| Unpriced {
                model: model.to_owned(),
                requests,
                reason,
            })
            .collect(),
        sessions: session_rows,
        parallel: parallel
            .into_iter()
            .map(|((project, session), requests)| ParallelRow {
                project: project.to_owned(),
                session: session.to_owned(),
                requests,
            })
            .collect(),
        outcome: task.outcome.clone().unwrap_or_else(|| "unknown".to_owned()),
        rating: task.rating,
        self_reported: true,
    }
}

fn median(values: &[f64]) -> f64 {
    let mut v = values.to_vec();
    v.sort_by(f64::total_cmp);
    let mid = v.len() / 2;
    if v.len().is_multiple_of(2) {
        (v[mid - 1] + v[mid]) / 2.0
    } else {
        v[mid]
    }
}

fn spread(values: &[f64]) -> Spread {
    Spread {
        median: median(values),
        min: values.iter().copied().fold(f64::INFINITY, f64::min),
        max: values.iter().copied().fold(f64::NEG_INFINITY, f64::max),
    }
}

fn pct(part: u64, n: usize) -> u64 {
    (part as f64 * 100.0 / n as f64).round() as u64
}

fn group(variant: &str, rows: &[&TaskRow]) -> Group {
    let of = |f: &dyn Fn(&TaskRow) -> f64| rows.iter().map(|r| f(r)).collect::<Vec<f64>>();
    let costs: Option<Vec<f64>> = rows
        .iter()
        .map(|r| {
            r.cost
                .as_ref()
                .filter(|c| c.completeness == "exact")
                .and_then(|c| c.eur)
        })
        .collect();
    let mut outcomes = Outcomes::default();
    for r in rows {
        match r.outcome.as_str() {
            "done" => outcomes.done += 1,
            "failed" => outcomes.failed += 1,
            "abandoned" => outcomes.abandoned += 1,
            _ => outcomes.unknown += 1,
        }
    }
    let n = rows.len();
    let ratings: Vec<f64> = rows
        .iter()
        .filter_map(|r| r.rating.map(f64::from))
        .collect();
    let set = |f: &dyn Fn(&TaskRow) -> Vec<String>| -> Vec<String> {
        rows.iter()
            .flat_map(|r| f(r))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    };
    Group {
        variant: variant.to_owned(),
        n,
        cost_eur: costs.map(|c| spread(&c)),
        cost_kind: KIND_RECONSTRUCTED,
        total_tokens: spread(&of(&|r| r.total_tokens as f64)),
        duration_ms: spread(&of(&|r| r.duration_ms as f64)),
        requests: spread(&of(&|r| r.requests as f64)),
        outcome_pct: Outcomes {
            done: pct(outcomes.done, n),
            failed: pct(outcomes.failed, n),
            abandoned: pct(outcomes.abandoned, n),
            unknown: pct(outcomes.unknown, n),
        },
        outcomes,
        rating_median: (!ratings.is_empty()).then(|| median(&ratings)),
        rated: ratings.len(),
        projects: set(&|r| vec![r.project.clone()]),
        models: set(&|r| r.models.iter().map(|m| m.model.clone()).collect()),
        months: set(&|r| vec![r.from[..7].to_owned()]),
    }
}

fn comparison(rows: &[TaskRow]) -> Comparison {
    let mut by_variant: BTreeMap<&str, Vec<&TaskRow>> = BTreeMap::new();
    for r in rows {
        if let Some(v) = &r.variant {
            by_variant.entry(v).or_default().push(r);
        }
    }
    let groups: Vec<Group> = by_variant.iter().map(|(v, rows)| group(v, rows)).collect();
    let without_variant = rows.iter().filter(|r| r.variant.is_none()).count();
    let enough = groups.iter().all(|g| g.n >= MIN_GROUP);
    let comparable = groups.len() >= 2 && enough;
    let statement = match groups.len() {
        0 => "no closed task has a variant; nothing to compare".to_owned(),
        1 => format!(
            "one variant only (`{}`, n = {}); nothing to compare",
            groups[0].variant, groups[0].n
        ),
        _ if !enough => TOO_FEW.to_owned(),
        _ => format!(
            "observed differences of medians against `{}`; not a significance test and no \
             ranking",
            groups[0].variant
        ),
    };
    let mut differences = Vec::new();
    if comparable {
        let reference = &groups[0];
        for g in &groups[1..] {
            let mut add = |metric: &'static str, a: Option<f64>, b: Option<f64>| {
                if let (Some(a), Some(b)) = (a, b) {
                    differences.push(Difference {
                        metric,
                        reference: reference.variant.clone(),
                        variant: g.variant.clone(),
                        reference_median: a,
                        median: b,
                        difference: b - a,
                    });
                }
            };
            add(
                "cost_eur",
                reference.cost_eur.map(|s| s.median),
                g.cost_eur.map(|s| s.median),
            );
            add(
                "total_tokens",
                Some(reference.total_tokens.median),
                Some(g.total_tokens.median),
            );
            add(
                "duration_ms",
                Some(reference.duration_ms.median),
                Some(g.duration_ms.median),
            );
            add(
                "requests",
                Some(reference.requests.median),
                Some(g.requests.median),
            );
            add("rating", reference.rating_median, g.rating_median);
        }
    }
    let mut confounders = Vec::new();
    if groups.len() >= 2 {
        let differ =
            |f: &dyn Fn(&Group) -> &Vec<String>| groups.windows(2).any(|w| f(&w[0]) != f(&w[1]));
        let list = |f: &dyn Fn(&Group) -> &Vec<String>| {
            groups
                .iter()
                .map(|g| format!("{}: {}", g.variant, f(g).join(", ")))
                .collect::<Vec<_>>()
                .join("; ")
        };
        if differ(&|g| &g.projects) {
            confounders.push(format!("different projects ({})", list(&|g| &g.projects)));
        }
        if differ(&|g| &g.models) {
            confounders.push(format!("different models ({})", list(&|g| &g.models)));
        }
        if differ(&|g| &g.months) {
            confounders.push(format!("different months ({})", list(&|g| &g.months)));
        }
    }
    let metric = if groups.iter().all(|g| g.cost_eur.is_some()) {
        "cost"
    } else {
        "tokens"
    };
    let hypothesis = if comparable {
        Hypothesis {
            statement: format!(
                "The differences of the median {metric} per task between the variants come from \
                 the variant, not from which tasks were marked or the confounders named."
            ),
            test: "Mark further tasks of comparable work for each variant, alternating between \
                   them, in the same project and with the same model, and compare the medians \
                   again."
                .to_owned(),
            falsified_if: "With the new tasks the difference of the medians changes sign, or \
                           each median falls inside the range of the other group."
                .to_owned(),
        }
    } else {
        Hypothesis {
            statement: format!(
                "The variants differ in {metric} per task (not tested: a comparison needs at \
                 least two variants with {MIN_GROUP} closed tasks each)."
            ),
            test: format!(
                "Mark closed tasks of comparable work until each variant has at least \
                 {MIN_GROUP}, then compare the medians."
            ),
            falsified_if: "With enough tasks the medians lie inside each other's range.".to_owned(),
        }
    };
    Comparison {
        groups,
        without_variant,
        min_n: MIN_GROUP,
        comparable,
        statement,
        differences,
        hypothesis,
        confounders,
    }
}

fn not_determinable() -> Vec<NotDeterminable> {
    vec![
        NotDeterminable {
            topic: "task boundaries",
            reason: "set by you; the logs mark no task, so work outside the window or in \
                     another tool is not in the figures"
                .to_owned(),
        },
        NotDeterminable {
            topic: "quality of the result",
            reason: "not in the logs; no lines of code, commits or productivity score are read"
                .to_owned(),
        },
        NotDeterminable {
            topic: "outcome and rating",
            reason: "self-reported, as you stated them".to_owned(),
        },
    ]
}

/// The report of the closed and open tasks over `requests` (one source).
pub fn report(input: &Input) -> TasksReport {
    let chosen = input
        .tasks
        .iter()
        .filter(|t| input.since_ms.is_none_or(|s| t.start_ms >= s));
    let mut tasks = Vec::new();
    let mut open = Vec::new();
    for t in chosen {
        match t.end_ms {
            Some(end) => tasks.push(task_row(t, end, input.requests, input.book)),
            None => open.push(OpenRow {
                id: t.id.clone(),
                label: t.label.clone(),
                variant: t.variant.clone(),
                project: t.project.clone(),
                from: format_iso(t.start_ms),
            }),
        }
    }
    tasks.sort_by(|a, b| (&a.from, &a.id).cmp(&(&b.from, &b.id)));
    TasksReport {
        notice: NOTICE,
        attribution: ATTRIBUTION,
        prices: input.book.map(|b| PriceInfo {
            snapshot_id: b.snapshot_id.clone(),
            source: b.source.clone(),
            retrieved_at: b.retrieved_at.clone(),
            currency: b.currency.clone(),
        }),
        comparison: comparison(&tasks),
        tasks,
        open,
        not_determinable: not_determinable(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prices::{Entry, Rates};
    use crate::time::{HOUR_MS, MINUTE_MS};

    const T0: i64 = 1_796_000_000_000;

    fn req(project: &str, session: &str, minute: i64, model: &str, sub: bool) -> Request {
        Request {
            session: session.to_owned(),
            project: project.to_owned(),
            source: 0,
            message_id: String::new(),
            time_ms: T0 + minute * MINUTE_MS,
            model: model.to_owned(),
            sub,
            fresh: 100,
            cache_read: 1_000,
            cache_write_5m: 200,
            cache_write_1h: 50,
            output: 30,
            window: None,
            thinking: None,
            speed: None,
            inference_geo: None,
            web_search: 0,
        }
    }

    fn task(id: &str, project: &str, from: i64, to: Option<i64>, variant: Option<&str>) -> Task {
        Task {
            id: id.to_owned(),
            label: format!("task {id}"),
            variant: variant.map(str::to_owned),
            project: project.to_owned(),
            start_ms: T0 + from * MINUTE_MS,
            end_ms: to.map(|m| T0 + m * MINUTE_MS),
            outcome: to.map(|_| "done".to_owned()),
            rating: None,
        }
    }

    fn book() -> PriceBook {
        let entry = Entry {
            model: "m-a".to_owned(),
            origin: "manual".to_owned(),
            quality: "listed".to_owned(),
            source: None,
            retrieved_at: "2026-12-01".to_owned(),
            valid_from: None,
            valid_to: None,
            rates: Rates {
                input: Some(2.0),
                output: Some(10.0),
                cache_read: Some(0.2),
                cache_write_5m: Some(2.5),
                cache_write_1h: Some(4.0),
            },
            cache_factors: Default::default(),
            tiers: Vec::new(),
            modifiers: Vec::new(),
        };
        PriceBook {
            snapshot_id: Some("abc".to_owned()),
            sha256: None,
            retrieved_at: "2026-12-01".to_owned(),
            source: "test".to_owned(),
            currency: "EUR".to_owned(),
            fx: None,
            entries: vec![entry],
        }
    }

    fn run(requests: &[Request], tasks: &[Task], book: Option<&PriceBook>) -> TasksReport {
        report(&Input {
            requests,
            tasks,
            book,
            since_ms: None,
        })
    }

    #[test]
    fn a_task_counts_the_requests_of_its_project_inside_the_window() {
        let requests = vec![
            req("p", "s1", -5, "m-a", false), // before: not counted
            req("p", "s1", 0, "m-a", false),  // at start: counted
            req("p", "s1", 10, "m-a", true),  // sub-agent: counted
            req("q", "s9", 15, "m-a", false), // other project: parallel
            req("p", "s2", 20, "m-a", false),
            req("p", "s2", 60, "m-a", false), // at end: not counted
        ];
        let r = run(&requests, &[task("t1", "p", 0, Some(60), None)], None);
        let t = &r.tasks[0];
        assert_eq!((t.requests, t.main_requests, t.sub_requests), (3, 2, 1));
        assert_eq!(t.duration_ms, HOUR_MS);
        let s1 = t.sessions.iter().find(|s| s.session == "s1").unwrap();
        assert!(s1.started_before && !s1.continued_after);
        assert_eq!(s1.sub_requests, 1);
        let s2 = t.sessions.iter().find(|s| s.session == "s2").unwrap();
        assert!(!s2.started_before && s2.continued_after);
        assert_eq!(t.parallel.len(), 1);
        assert_eq!(
            (t.parallel[0].project.as_str(), t.parallel[0].requests),
            ("q", 1)
        );
        assert!(t.self_reported && t.outcome == "done");
    }

    #[test]
    fn the_task_figures_are_exactly_the_sum_of_the_requests_in_the_window() {
        let mut requests = Vec::new();
        for m in 0..50 {
            let mut r = req("p", "s", m * 3, "m-a", m % 4 == 0);
            r.fresh += m as u64;
            r.output += 7 * m as u64;
            requests.push(r);
        }
        let b = book();
        let r = run(&requests, &[task("t1", "p", 17, Some(101), None)], Some(&b));
        let t = &r.tasks[0];
        let window: Vec<&Request> = requests
            .iter()
            .filter(|r| (T0 + 17 * MINUTE_MS..T0 + 101 * MINUTE_MS).contains(&r.time_ms))
            .collect();
        assert_eq!(t.requests, window.len() as u64);
        assert_eq!(t.tokens.fresh, window.iter().map(|r| r.fresh).sum::<u64>());
        assert_eq!(
            t.tokens.output,
            window.iter().map(|r| r.output).sum::<u64>()
        );
        assert_eq!(
            t.total_tokens,
            window.iter().map(|r| r.context() + r.output).sum::<u64>()
        );
        let by_hand: f64 = window
            .iter()
            .map(|r| {
                (r.fresh as f64 * 2.0
                    + r.output as f64 * 10.0
                    + r.cache_read as f64 * 0.2
                    + r.cache_write_5m as f64 * 2.5
                    + r.cache_write_1h as f64 * 4.0)
                    / 1e6
            })
            .sum();
        let cost = t.cost.as_ref().unwrap();
        assert_eq!(cost.completeness, "exact");
        assert_eq!(cost.kind, "reconstructed");
        assert!((cost.eur.unwrap() - by_hand).abs() < 1e-8);
    }

    #[test]
    fn a_missing_price_is_never_zero() {
        let requests = vec![
            req("p", "s", 1, "m-a", false),
            req("p", "s", 2, "m-x", false),
        ];
        let b = book();
        let r = run(&requests, &[task("t1", "p", 0, Some(10), None)], Some(&b));
        let cost = r.tasks[0].cost.as_ref().unwrap();
        assert_eq!(cost.completeness, "lower_bound");
        assert_eq!(r.tasks[0].unpriced[0].model, "m-x");
        // Only unpriced requests: unknown, not 0.
        let r = run(
            &[req("p", "s", 1, "m-x", false)],
            &[task("t1", "p", 0, Some(10), None)],
            Some(&b),
        );
        let cost = r.tasks[0].cost.as_ref().unwrap();
        assert_eq!((cost.eur, cost.completeness), (None, "unknown"));
        // No book: no cost at all, the tokens still there.
        let r = run(
            &[req("p", "s", 1, "m-a", false)],
            &[task("t1", "p", 0, Some(10), None)],
            None,
        );
        assert!(r.tasks[0].cost.is_none() && r.prices.is_none());
        assert!(r.tasks[0].total_tokens > 0);
    }

    #[test]
    fn open_tasks_are_listed_not_costed_and_since_filters_by_start() {
        let requests = vec![req("p", "s", 1, "m-a", false)];
        let tasks = vec![
            task("t1", "p", 0, Some(10), None),
            task("t2", "p", 20, None, Some("a")),
        ];
        let r = run(&requests, &tasks, None);
        assert_eq!(r.tasks.len(), 1);
        assert_eq!(r.open[0].id, "t2");
        let r = report(&Input {
            requests: &requests,
            tasks: &tasks,
            book: None,
            since_ms: Some(T0 + 15 * MINUTE_MS),
        });
        assert!(r.tasks.is_empty() && r.open.len() == 1);
    }

    fn variant_tasks(n_a: usize, n_b: usize) -> (Vec<Request>, Vec<Task>) {
        let mut requests = Vec::new();
        let mut tasks = Vec::new();
        for i in 0..(n_a + n_b) {
            let start = i as i64 * 100;
            let variant = if i < n_a { "a" } else { "b" };
            let extra = if i < n_a { 1 } else { 3 };
            for k in 0..extra {
                requests.push(req("p", &format!("s{i}"), start + k, "m-a", false));
            }
            let mut t = task(
                &format!("t{i}"),
                "p",
                start,
                Some(start + 30),
                Some(variant),
            );
            t.rating = Some(if i < n_a { 3 } else { 4 });
            tasks.push(t);
        }
        tasks.push(task("t-none", "p", 9_000, Some(9_010), None));
        (requests, tasks)
    }

    #[test]
    fn under_five_tasks_a_group_gets_no_statement() {
        let (requests, tasks) = variant_tasks(5, 4);
        let b = book();
        let r = run(&requests, &tasks, Some(&b));
        let c = &r.comparison;
        assert_eq!(c.groups.len(), 2);
        assert_eq!((c.groups[0].n, c.groups[1].n), (5, 4));
        assert_eq!(c.without_variant, 1);
        assert!(!c.comparable);
        assert_eq!(c.statement, TOO_FEW);
        assert!(c.differences.is_empty());
        // The figures are still shown, and the hypothesis says what is not tested.
        assert_eq!(c.groups[1].requests.median, 3.0);
        assert!(c.hypothesis.statement.contains("not tested"));
    }

    #[test]
    fn with_five_per_group_only_differences_of_medians_are_given() {
        let (requests, tasks) = variant_tasks(5, 6);
        let b = book();
        let r = run(&requests, &tasks, Some(&b));
        let c = &r.comparison;
        assert!(c.comparable);
        let d = c
            .differences
            .iter()
            .find(|d| d.metric == "requests")
            .unwrap();
        assert_eq!((d.reference.as_str(), d.variant.as_str()), ("a", "b"));
        assert_eq!(d.difference, 2.0);
        let rating = c.differences.iter().find(|d| d.metric == "rating").unwrap();
        assert_eq!(rating.difference, 1.0);
        assert!(c.differences.iter().any(|d| d.metric == "cost_eur"));
        assert!(!c.statement.contains("better"));
        assert!(c.statement.contains("not a significance test"));
        assert_eq!(c.groups[0].outcome_pct.done, 100);
        // Same project, model and month: no confounder.
        assert!(c.confounders.is_empty(), "{:?}", c.confounders);
    }

    #[test]
    fn confounders_name_other_projects_models_and_months() {
        let (mut requests, mut tasks) = variant_tasks(5, 5);
        for t in tasks
            .iter_mut()
            .filter(|t| t.variant.as_deref() == Some("b"))
        {
            t.project = "q".to_owned();
            t.start_ms += 40 * crate::time::DAY_MS;
            t.end_ms = t.end_ms.map(|e| e + 40 * crate::time::DAY_MS);
        }
        for t in tasks.iter().filter(|t| t.variant.as_deref() == Some("b")) {
            let mut r = req("q", "sq", 0, "m-b", false);
            r.time_ms = t.start_ms + 1;
            requests.push(r);
        }
        let r = run(&requests, &tasks, None);
        let c = &r.comparison;
        let all = c.confounders.join(" | ");
        assert!(all.contains("different projects"), "{all}");
        assert!(all.contains("different models"), "{all}");
        assert!(all.contains("different months"), "{all}");
        // Without prices the groups have tokens, no cost.
        assert!(c.groups.iter().all(|g| g.cost_eur.is_none()));
    }

    #[test]
    fn the_file_round_trips_and_refuses_unknown_fields() {
        let mut file = TaskFile::default();
        let id = file.take_id();
        file.tasks.push(Task {
            id,
            label: "fix the parser".to_owned(),
            variant: Some("plan-first".to_owned()),
            project: "p".to_owned(),
            start_ms: T0,
            end_ms: Some(T0 + HOUR_MS),
            outcome: Some("done".to_owned()),
            rating: Some(4),
        });
        let text = file.to_json();
        assert_eq!(parse(&text).unwrap(), file);
        assert_eq!(file.clone().take_id(), "t2");
        let extra = text.replace("\"label\"", "\"prompt\": \"x\", \"label\"");
        assert!(parse(&extra).unwrap_err().contains("unknown field"));
        assert!(parse(&text.replace("\"schema_version\": 1", "\"schema_version\": 2")).is_err());
        assert!(valid_label("fix the parser") && !valid_label(" ") && !valid_label("a\nb"));
        assert!(valid_variant("plan-first") && !valid_variant("a b"));
    }
}
