//! `--budget` and `--save-daily`: the only places that read `agentmeter.toml` and read or write
//! the daily files. A daily file is written only by `--save-daily`; `--budget` only reads it.

use crate::cli::Options;
use crate::{Source, captures, prices};
use agentmeter_core::actuals::{self, ActualsReport, Loaded, PlanContext};
use agentmeter_core::budget::{self, BudgetReport, Config, Input};
use agentmeter_core::daily::{self, Days};
use agentmeter_core::economics::{self, EconomicsReport};
use agentmeter_core::prices::PriceBook;
use agentmeter_core::scenario::{self, ScenarioReport};
use std::path::PathBuf;
use std::process::ExitCode;

/// What `--budget` needs before the logs are read: the table and the month.
pub struct Setup {
    /// The budgets; the prices are in `book`.
    pub config: Config,
    pub book: PriceBook,
    /// The snapshots of `--scenario-prices`, in the order given.
    pub alternatives: Vec<PriceBook>,
    pub month: (i64, i64),
}

pub fn config_places() -> Vec<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
    let mut places = vec![PathBuf::from("agentmeter.toml")];
    if let Some(d) = var("XDG_CONFIG_HOME") {
        places.push(PathBuf::from(d).join("agentmeter/agentmeter.toml"));
    } else if let Some(h) = var("HOME") {
        places.push(PathBuf::from(h).join(".config/agentmeter/agentmeter.toml"));
    }
    places
}

pub fn setup(options: &Options, now_ms: i64) -> Result<Setup, String> {
    // With a snapshot the price table of the file is not needed: a file that has one is still
    // checked, one that has none is not an error, and no file at all means no budgets.
    let snapshot = prices::active().snapshot_id.is_some();
    let found = match &options.config {
        Some(file) => Some(PathBuf::from(file)),
        None => config_places().into_iter().find(|p| p.is_file()),
    };
    let config = match (found, snapshot) {
        (Some(path), _) => {
            let text = std::fs::read_to_string(&path)
                .map_err(|e| format!("could not read {}: {e}", path.display()))?;
            budget::parse_config_with(&text, !snapshot)
                .map_err(|e| format!("{}: {e}", path.display()))?
        }
        (None, true) => budget::parse_config_with("", false)?,
        (None, false) => {
            let looked: Vec<String> = config_places()
                .iter()
                .map(|p| p.display().to_string())
                .collect();
            return Err(format!(
                "no agentmeter.toml found (looked in {}); the price table is yours to write, see docs/reference/budget.md, or give a snapshot with --prices",
                looked.join(", ")
            ));
        }
    };
    let book = if snapshot {
        prices::active().clone()
    } else {
        config.price_book()
    };
    let current = budget::month_of(now_ms);
    let month = options.month.unwrap_or(current);
    if month > current {
        return Err(format!("{:04}-{:02} is in the future", month.0, month.1));
    }
    let alternatives = options
        .scenario_prices
        .iter()
        .map(|spec| {
            prices::load(spec)
                .map(|s| s.book())
                .map_err(|e| format!("--scenario-prices: {e}"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Setup {
        config,
        book,
        alternatives,
        month,
    })
}

fn daily_path(tool: &str) -> Option<PathBuf> {
    captures::data_dir().map(|d| d.join("daily").join(format!("{tool}.json")))
}

fn read_daily(path: &std::path::Path, tool: &str) -> Result<Days, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    daily::parse(&text, tool).map(|f| f.days)
}

/// The budget report of one source; the daily file, if there is one, fills the days the logs lack.
pub fn analyse(source: &Source, setup: &Setup, now_ms: i64) -> BudgetReport {
    let path = daily_path(source.tool).filter(|p| p.is_file());
    let (stored, problem) = match path.as_deref().map(|p| read_daily(p, source.tool)) {
        Some(Ok(days)) => (Some(days), None),
        Some(Err(e)) => (None, Some(e)),
        None => (None, None),
    };
    budget::report(&Input {
        tool: source.tool,
        requests: &source.dataset.requests,
        config: &setup.config,
        book: &setup.book,
        year: setup.month.0,
        month: setup.month.1,
        now_ms,
        stored: stored.as_ref(),
        stored_file: path.map(|p| p.display().to_string()),
        stored_problem: problem,
    })
}

/// The economics report of one source. The report refuses its own output when it breaks a
/// promise (components that do not add up, a break-even without range, assumptions or the quota
/// sentence): that is an error, not a figure.
pub fn economics(
    source: &Source,
    setup: &Setup,
    options: &Options,
    now_ms: i64,
) -> Result<EconomicsReport, String> {
    let levels: &[u32] = if options.cache_hit.is_empty() {
        &economics::DEFAULT_HIT_LEVELS
    } else {
        &options.cache_hit
    };
    let report = economics::report(&economics::Input {
        tool: source.tool,
        dataset: &source.dataset,
        config: &setup.config,
        book: &setup.book,
        year: setup.month.0,
        month: setup.month.1,
        now_ms,
        hit_levels: levels,
    });
    report.check()?;
    Ok(report)
}

/// The scenario report of one source; it refuses its own output when it breaks a promise.
pub fn scenario(
    source: &Source,
    setup: &Setup,
    options: &Options,
    now_ms: i64,
) -> Result<ScenarioReport, String> {
    let report = scenario::report(&scenario::Input {
        dataset: &source.dataset,
        book: &setup.book,
        alternatives: &setup.alternatives,
        models: &options.scenario_model,
        token_factor: options.token_factor.unwrap_or(1.0),
        hit_levels: &options.cache_hit,
        year: setup.month.0,
        month: setup.month.1,
        now_ms,
    });
    report.check()?;
    Ok(report)
}

/// Reads the files of `--actuals`; they are only read, and a file that is not usable names why.
pub fn load_actuals(options: &Options) -> Result<Vec<Loaded>, String> {
    options
        .actuals
        .iter()
        .map(|file| {
            let bytes = std::fs::read(file).map_err(|e| format!("could not read {file}: {e}"))?;
            actuals::parse(file, &bytes)
        })
        .collect()
}

/// The `--actuals` report: the paid amounts of the files against the reconstruction of the same
/// models from the logs of every source, with the plan figures of `--economics` beside them. It
/// refuses its own output when it breaks a promise.
pub fn actuals(
    sources: &[Source],
    setup: &Setup,
    files: &[Loaded],
    options: &Options,
    now_ms: i64,
) -> Result<ActualsReport, String> {
    let requests: Vec<&agentmeter_core::model::Request> = sources
        .iter()
        .flat_map(|s| s.dataset.requests.iter())
        .collect();
    let mut report = actuals::report(&actuals::Input {
        files,
        requests: &requests,
        logs_read: sources.iter().map(|s| s.tool.to_owned()).collect(),
        book: &setup.book,
        month: options.month,
        now_ms,
    })?;
    let months: std::collections::BTreeSet<&str> =
        report.rows.iter().map(|r| r.month.as_str()).collect();
    let mut context = Vec::new();
    for month in months {
        let (year, number) = agentmeter_core::budget::parse_month(month).expect("a month of a row");
        for s in sources {
            let e = economics::report(&economics::Input {
                tool: s.tool,
                dataset: &s.dataset,
                config: &setup.config,
                book: &setup.book,
                year,
                month: number,
                now_ms,
                hit_levels: &[],
            });
            context.push(PlanContext {
                month: month.to_owned(),
                tool: s.tool.to_owned(),
                available: e.plans.available,
                reason: e.plans.reason,
                meaning: actuals::PLAN_MEANING,
                declared: e.plans.declared,
                on_plan_days: e.plans.on_plan_days,
                outside_plan_days: e.plans.outside_plan_days,
            });
        }
    }
    report.plan_context = context;
    report.check()?;
    Ok(report)
}

/// `--save-daily`: merges the days of every source into its daily file.
pub fn save_daily(sources: &[Source], now_ms: i64, json: bool) -> ExitCode {
    let fail = |message: String| {
        eprintln!("agentmeter: {message}");
        ExitCode::FAILURE
    };
    let mut rows = Vec::new();
    for source in sources {
        let fresh = daily::aggregate(&source.dataset.requests);
        if fresh.is_empty() {
            rows.push(
                serde_json::json!({"tool": source.tool, "written": false, "reason": "no requests"}),
            );
            continue;
        }
        let Some(path) = daily_path(source.tool) else {
            return fail("no place for the daily files: set AGENTMETER_DATA_DIR".to_owned());
        };
        // A damaged file is not overwritten: it may hold days the logs no longer have.
        let mut stored = if path.is_file() {
            match read_daily(&path, source.tool) {
                Ok(days) => days,
                Err(e) => {
                    return fail(format!(
                        "{} is not usable ({e}); fix or delete it first",
                        path.display()
                    ));
                }
            }
        } else {
            Days::new()
        };
        let merged = daily::merge(&mut stored, &fresh);
        let days = stored.len();
        let text = daily::file(source.tool, stored, now_ms).to_json();
        let written = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| {
                let temp = path.with_extension("json.tmp");
                std::fs::write(&temp, text).and_then(|()| std::fs::rename(&temp, &path))
            });
        if let Err(e) = written {
            return fail(format!("could not write {}: {e}", path.display()));
        }
        rows.push(serde_json::json!({
            "tool": source.tool, "written": true, "file": path.display().to_string(),
            "days_added": merged.added, "days_updated": merged.updated,
            "days_kept": merged.kept, "days_stored": days,
        }));
    }
    if json {
        println!(
            "{}",
            serde_json::json!({"schema_version": 1, "daily": rows})
        );
    } else {
        for row in &rows {
            if row["written"] == true {
                println!(
                    "daily file {}: {} days added, {} updated, {} kept as stored, {} in all, in {}",
                    row["tool"].as_str().unwrap_or(""),
                    row["days_added"],
                    row["days_updated"],
                    row["days_kept"],
                    row["days_stored"],
                    row["file"].as_str().unwrap_or("")
                );
            } else {
                println!(
                    "daily file {}: no requests, nothing written",
                    row["tool"].as_str().unwrap_or("")
                );
            }
        }
    }
    ExitCode::SUCCESS
}
