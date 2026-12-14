//! Budget: the month's usage priced with the user's own price table, as an estimate.
//!
//! Three things are kept apart and never added: what the user says they pay or set as a limit
//! (`agentmeter.toml`, [`Declared`]), the cost the logs' tokens would have at the prices of the
//! table ([`Estimate`], either a reconstructed API price or a list-price equivalent, depending on
//! what the user declared), and nothing else: subscription quotas and invoices are not stored
//! locally, so they are never reported. A price that is missing is never read as 0: the figure
//! becomes a lower bound or stays unknown.
//!
//! This module has no I/O. The price table is the user's; nothing is bundled, so nothing can go
//! quietly out of date: every price carries its own source and date, and old ones are flagged.

use crate::daily::{Days, Tokens, aggregate, day_requests};
use crate::minitoml::{self, Table, Value};
use crate::model::Request;
use crate::time::{DAY_MS, format_day, parse_date_ms};
use serde::Serialize;
use std::collections::BTreeMap;

/// A price older than this is flagged. Uncalibrated; list prices change without notice.
pub const PRICE_STALE_DAYS: i64 = 90;
/// Days of the month that must have passed before a projection is made. Uncalibrated.
pub const MIN_PROJECTION_DAYS: f64 = 3.0;

pub const ESTIMATE_NOTICE: &str = "Estimate: the tokens in the local logs times the prices of your table. \
     Not a bill and not a quota; no network was used.";
const API_MEANING: &str = "What the same tokens would cost at the API prices of your table, \
     cache reads and writes as the API bills them. An invoice may differ (discounts, batch or \
     priority tiers, requests the logs do not hold).";
const LIST_MEANING: &str = "What the same tokens would cost at the list prices of your table. \
     Not what you pay and not what you owe; a subscription is billed by its own price and limits.";
const PLAN_MEANING: &str = "What you pay for the subscription, as you state it in agentmeter.toml; \
     not read from any log or bill.";
const API_BUDGET_MEANING: &str = "The monthly API budget you set in agentmeter.toml: a limit, \
     not a figure from any bill.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BudgetKind {
    /// A subscription: the price is what the user pays.
    Plan,
    /// API usage: the figure is the user's own limit.
    Api,
}

#[derive(Debug, Clone)]
pub struct Budget {
    pub kind: BudgetKind,
    pub monthly_eur: f64,
}

#[derive(Debug, Clone)]
pub struct PriceEntry {
    /// The model name, or a name ending in `*` that matches every model starting with it.
    pub model: String,
    /// EUR per million tokens.
    pub input: f64,
    pub output: f64,
    pub cache_read: Option<f64>,
    pub cache_write_5m: Option<f64>,
    pub cache_write_1h: Option<f64>,
    pub as_of: String,
    pub source: String,
}

#[derive(Debug, Clone, Default)]
struct Factors {
    cache_read: Option<f64>,
    cache_write_5m: Option<f64>,
    cache_write_1h: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct Config {
    pub as_of: String,
    pub source: String,
    factors: Factors,
    pub prices: Vec<PriceEntry>,
    /// Budget by tool name (`claude`, `codex`).
    pub budgets: BTreeMap<String, Budget>,
}

fn check_keys(table: &Table, allowed: &[&str], place: &str) -> Result<(), String> {
    match table.keys().find(|k| !allowed.contains(&k.as_str())) {
        Some(k) => Err(format!(
            "{place}: unknown key `{k}` (known: {})",
            allowed.join(", ")
        )),
        None => Ok(()),
    }
}

fn text(table: &Table, key: &str, place: &str) -> Result<Option<String>, String> {
    match table.get(key) {
        None => Ok(None),
        Some(Value::Str(s)) if !s.trim().is_empty() => Ok(Some(s.trim().to_owned())),
        Some(_) => Err(format!("{place}: `{key}` must be a non-empty text")),
    }
}

fn date(table: &Table, key: &str, place: &str) -> Result<Option<String>, String> {
    match text(table, key, place)? {
        Some(d) if parse_date_ms(&d).is_some() => Ok(Some(d)),
        Some(d) => Err(format!(
            "{place}: `{key}` = `{d}` is not a date like 2026-12-01"
        )),
        None => Ok(None),
    }
}

fn number(table: &Table, key: &str, place: &str) -> Result<Option<f64>, String> {
    match table.get(key) {
        None => Ok(None),
        Some(Value::Num(n)) if *n >= 0.0 => Ok(Some(*n)),
        Some(_) => Err(format!("{place}: `{key}` must be a number, 0 or more")),
    }
}

fn required<T>(value: Option<T>, key: &str, place: &str) -> Result<T, String> {
    value.ok_or_else(|| format!("{place}: `{key}` is required"))
}

/// Reads `agentmeter.toml`. Unknown tables and keys are errors: a typo must not silently turn a
/// price or a budget off.
pub fn parse_config(input: &str) -> Result<Config, String> {
    let doc = minitoml::parse(input)?;
    if let Some(k) = doc.root.keys().next() {
        return Err(format!("`{k}` is outside a table"));
    }
    for name in doc.tables.keys() {
        let known = name == "prices" || matches!(name.as_str(), "budget.claude" | "budget.codex");
        if !known {
            return Err(format!(
                "unknown table [{name}] (known: [prices], [[prices.model]], [budget.claude], [budget.codex])"
            ));
        }
    }
    if let Some(name) = doc.arrays.keys().find(|n| *n != "prices.model") {
        return Err(format!(
            "unknown table [[{name}]] (known: [[prices.model]])"
        ));
    }
    let prices = doc
        .tables
        .get("prices")
        .ok_or("[prices] is required: it names where the prices come from and from when")?;
    check_keys(
        prices,
        &[
            "as_of",
            "source",
            "cache_read_factor",
            "cache_write_5m_factor",
            "cache_write_1h_factor",
        ],
        "[prices]",
    )?;
    let as_of = required(date(prices, "as_of", "[prices]")?, "as_of", "[prices]")?;
    let source = required(text(prices, "source", "[prices]")?, "source", "[prices]")?;
    let factors = Factors {
        cache_read: number(prices, "cache_read_factor", "[prices]")?,
        cache_write_5m: number(prices, "cache_write_5m_factor", "[prices]")?,
        cache_write_1h: number(prices, "cache_write_1h_factor", "[prices]")?,
    };
    let mut entries = Vec::new();
    for table in doc.arrays.get("prices.model").into_iter().flatten() {
        let model = text(table, "model", "[[prices.model]]")?
            .ok_or("[[prices.model]]: `model` is required")?;
        let place = format!("[[prices.model]] {model}");
        check_keys(
            table,
            &[
                "model",
                "input",
                "output",
                "cache_read",
                "cache_write_5m",
                "cache_write_1h",
                "as_of",
                "source",
            ],
            &place,
        )?;
        entries.push(PriceEntry {
            input: required(number(table, "input", &place)?, "input", &place)?,
            output: required(number(table, "output", &place)?, "output", &place)?,
            cache_read: number(table, "cache_read", &place)?,
            cache_write_5m: number(table, "cache_write_5m", &place)?,
            cache_write_1h: number(table, "cache_write_1h", &place)?,
            as_of: date(table, "as_of", &place)?.unwrap_or_else(|| as_of.clone()),
            source: text(table, "source", &place)?.unwrap_or_else(|| source.clone()),
            model,
        });
    }
    let mut budgets = BTreeMap::new();
    for tool in ["claude", "codex"] {
        let name = format!("budget.{tool}");
        let Some(table) = doc.tables.get(&name) else {
            continue;
        };
        let place = format!("[{name}]");
        check_keys(table, &["monthly_api_eur", "monthly_plan_eur"], &place)?;
        let api = number(table, "monthly_api_eur", &place)?;
        let plan = number(table, "monthly_plan_eur", &place)?;
        let (kind, monthly_eur) = match (api, plan) {
            (Some(v), None) => (BudgetKind::Api, v),
            (None, Some(v)) => (BudgetKind::Plan, v),
            (Some(_), Some(_)) => {
                return Err(format!(
                    "{place}: give `monthly_api_eur` or `monthly_plan_eur`, not both"
                ));
            }
            (None, None) => {
                return Err(format!(
                    "{place}: give `monthly_api_eur` or `monthly_plan_eur`"
                ));
            }
        };
        if monthly_eur <= 0.0 {
            return Err(format!("{place}: the amount must be above 0"));
        }
        budgets.insert(tool.to_owned(), Budget { kind, monthly_eur });
    }
    Ok(Config {
        as_of,
        source,
        factors,
        prices: entries,
        budgets,
    })
}

impl Config {
    /// The entry for `model`: an exact name first, else the longest `prefix*` that matches.
    pub fn price_for(&self, model: &str) -> Option<&PriceEntry> {
        self.prices.iter().find(|e| e.model == model).or_else(|| {
            self.prices
                .iter()
                .filter(|e| {
                    e.model
                        .strip_suffix('*')
                        .is_some_and(|p| model.starts_with(p))
                })
                .max_by_key(|e| e.model.len())
        })
    }

    /// Cost of `tokens` at `entry`, and the token kinds that have tokens but no price.
    fn cost(&self, entry: &PriceEntry, tokens: &Tokens) -> (f64, Vec<&'static str>) {
        let f = &self.factors;
        let from_factor = |factor: Option<f64>| factor.map(|x| x * entry.input);
        let parts = [
            ("input", tokens.fresh, Some(entry.input)),
            ("output", tokens.output, Some(entry.output)),
            (
                "cache read",
                tokens.cache_read,
                entry.cache_read.or(from_factor(f.cache_read)),
            ),
            (
                "cache write 5m",
                tokens.cache_write_5m,
                entry.cache_write_5m.or(from_factor(f.cache_write_5m)),
            ),
            (
                "cache write 1h",
                tokens.cache_write_1h,
                entry.cache_write_1h.or(from_factor(f.cache_write_1h)),
            ),
        ];
        let mut eur = 0.0;
        let mut missing = Vec::new();
        for (name, count, price) in parts {
            if count == 0 {
                continue;
            }
            match price {
                Some(p) => eur += count as f64 * p / 1_000_000.0,
                None => missing.push(name),
            }
        }
        (eur, missing)
    }
}

fn round4(v: f64) -> f64 {
    (v * 10_000.0).round() / 10_000.0
}

/// `YYYY-MM` into year and month.
pub fn parse_month(text: &str) -> Option<(i64, i64)> {
    let (y, m) = text.split_once('-')?;
    let (year, month) = (y.parse::<i64>().ok()?, m.parse::<i64>().ok()?);
    (y.len() == 4 && m.len() == 2 && (1..=12).contains(&month)).then_some((year, month))
}

/// The month `now_ms` falls into.
pub fn month_of(now_ms: i64) -> (i64, i64) {
    parse_month(&format_day(now_ms)[..7]).expect("format_day makes YYYY-MM-DD")
}

fn month_start_ms(year: i64, month: i64) -> i64 {
    parse_date_ms(&format!("{year:04}-{month:02}-01")).expect("a valid month")
}

pub struct Input<'a> {
    pub tool: &'a str,
    pub requests: &'a [Request],
    pub config: &'a Config,
    pub year: i64,
    pub month: i64,
    pub now_ms: i64,
    /// Stored daily aggregates of this tool, if a file was read.
    pub stored: Option<&'a Days>,
    pub stored_file: Option<String>,
    /// Why the stored file could not be used.
    pub stored_problem: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Declared {
    pub kind: BudgetKind,
    pub monthly_eur: f64,
    pub meaning: &'static str,
}

#[derive(Debug, Serialize)]
pub struct Unpriced {
    pub model: String,
    pub requests: u64,
    /// `no price` (no entry matches), or the token kinds the entry has no price for.
    pub reason: String,
}

#[derive(Debug, Serialize)]
pub struct Estimate {
    /// `api_reconstructed` when the budget is an API budget, else `list_price_equivalent`.
    pub kind: &'static str,
    pub meaning: &'static str,
    pub currency: &'static str,
    /// The priced part of the usage; `null` when nothing could be priced. Never 0 for "unknown".
    pub eur: Option<f64>,
    /// Some usage has no price: `eur` is at least this much.
    pub lower_bound: bool,
    pub unpriced: Vec<Unpriced>,
}

#[derive(Debug, Serialize)]
pub struct PriceRef {
    pub entry: String,
    pub as_of: String,
    pub source: String,
    pub age_days: i64,
}

#[derive(Debug, Serialize)]
pub struct ModelRow {
    pub model: String,
    pub tokens: Tokens,
    pub total_tokens: u64,
    pub price: Option<PriceRef>,
    pub eur: Option<f64>,
}

#[derive(Debug, Serialize)]
pub struct Prices {
    pub as_of: String,
    pub source: String,
    pub age_days: i64,
    pub stale_after_days: i64,
    /// The table or a price used for this month is older than `stale_after_days` or dated in the
    /// future.
    pub stale: bool,
}

#[derive(Debug, Serialize)]
pub struct Coverage {
    pub days_elapsed: u64,
    pub days_with_data: u64,
    pub days_from_logs: u64,
    pub days_from_daily_file: u64,
    /// Elapsed days with no data from either source; a pause and deleted logs look the same.
    pub days_without_data: u64,
    pub daily_file: Option<String>,
    pub daily_file_problem: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Rate {
    pub eur_per_day: Option<f64>,
    pub tokens_per_day: f64,
}

#[derive(Debug, Serialize)]
pub struct Projection {
    pub available: bool,
    /// Why not, when it is not.
    pub reason: Option<String>,
    pub basis: &'static str,
    pub eur: Option<f64>,
    pub tokens: Option<u64>,
}

#[derive(Debug, Serialize)]
pub struct Against {
    /// The estimate as a share of the declared amount: of the API budget, or (plan) of the price.
    pub estimate_pct: Option<f64>,
    pub projection_pct: Option<f64>,
}

#[derive(Debug, Serialize)]
pub struct BudgetReport {
    pub month: String,
    /// `in_progress` or `complete`.
    pub state: &'static str,
    pub days_in_month: u64,
    pub notice: &'static str,
    pub declared: Option<Declared>,
    pub estimate: Estimate,
    pub against_declared: Option<Against>,
    pub tokens: Tokens,
    pub total_tokens: u64,
    pub rate: Rate,
    pub projection: Projection,
    pub prices: Prices,
    pub coverage: Coverage,
    pub models: Vec<ModelRow>,
}

const PROJECTION_BASIS: &str = "month to date divided by the days passed, times the days of the month: \
     assumes the rest of the month looks like the days so far";

pub fn report(input: &Input) -> BudgetReport {
    let config = input.config;
    let start = month_start_ms(input.year, input.month);
    let (ny, nm) = if input.month == 12 {
        (input.year + 1, 1)
    } else {
        (input.year, input.month + 1)
    };
    let end = month_start_ms(ny, nm);
    let days_in_month = ((end - start) / DAY_MS) as u64;
    let upto = input.now_ms.min(end);
    let in_progress = input.now_ms < end;
    let elapsed_ms = (upto - start).max(0);
    let elapsed_days = elapsed_ms as f64 / DAY_MS as f64;

    // Per day the version with more requests wins, as when the daily file is written.
    let logs = aggregate(
        input
            .requests
            .iter()
            .filter(|r| r.time_ms >= start && r.time_ms < end),
    );
    let empty = Days::new();
    let stored = input.stored.unwrap_or(&empty);
    let mut chosen: Vec<&BTreeMap<String, Tokens>> = Vec::new();
    let (mut from_logs, mut from_file, mut without) = (0u64, 0u64, 0u64);
    let elapsed_whole = (elapsed_ms + DAY_MS - 1) / DAY_MS;
    for i in 0..elapsed_whole {
        let day = format_day(start + i * DAY_MS);
        match (logs.get(&day), stored.get(&day)) {
            (Some(l), Some(s)) if day_requests(s) > day_requests(l) => {
                chosen.push(s);
                from_file += 1;
            }
            (Some(l), _) => {
                chosen.push(l);
                from_logs += 1;
            }
            (None, Some(s)) => {
                chosen.push(s);
                from_file += 1;
            }
            (None, None) => without += 1,
        }
    }

    let mut by_model: BTreeMap<&str, Tokens> = BTreeMap::new();
    for day in &chosen {
        for (model, t) in *day {
            by_model.entry(model).or_default().add(t);
        }
    }
    let mut totals = Tokens::default();
    let mut rows = Vec::new();
    let mut unpriced = Vec::new();
    let (mut eur_sum, mut priced_any, mut stale) = (0.0, false, false);
    let age = |as_of: &str| (input.now_ms - parse_date_ms(as_of).unwrap_or(0)).div_euclid(DAY_MS);
    for (model, t) in by_model {
        totals.add(&t);
        let entry = config.price_for(model);
        let (eur, missing) = entry.map_or((None, Vec::new()), |e| {
            let (eur, missing) = config.cost(e, &t);
            (Some(eur), missing)
        });
        let label = if model.is_empty() {
            "(no model name)"
        } else {
            model
        };
        match (entry, &missing) {
            (None, _) => unpriced.push(Unpriced {
                model: label.to_owned(),
                requests: t.requests,
                reason: "no price".to_owned(),
            }),
            (Some(_), m) if !m.is_empty() => unpriced.push(Unpriced {
                model: label.to_owned(),
                requests: t.requests,
                reason: format!("no price for {}", m.join(", ")),
            }),
            _ => {}
        }
        // An entry that prices only part of the tokens still counts what it prices; tokens
        // without any price never count as 0 euros.
        if let Some(e) = eur {
            eur_sum += e;
            priced_any = true;
        }
        let price = entry.map(|e| {
            let age_days = age(&e.as_of);
            stale |= !(0..=PRICE_STALE_DAYS).contains(&age_days);
            PriceRef {
                entry: e.model.clone(),
                as_of: e.as_of.clone(),
                source: e.source.clone(),
                age_days,
            }
        });
        rows.push(ModelRow {
            model: label.to_owned(),
            total_tokens: t.total(),
            tokens: t,
            price,
            eur: eur.map(round4),
        });
    }
    rows.sort_by(|a, b| {
        b.total_tokens
            .cmp(&a.total_tokens)
            .then(a.model.cmp(&b.model))
    });
    let table_age = age(&config.as_of);
    stale |= !(0..=PRICE_STALE_DAYS).contains(&table_age);

    let budget = config.budgets.get(input.tool);
    let eur = priced_any.then_some(eur_sum);
    let lower_bound = !unpriced.is_empty();
    let (kind, meaning) = match budget {
        Some(Budget {
            kind: BudgetKind::Api,
            ..
        }) => ("api_reconstructed", API_MEANING),
        _ => ("list_price_equivalent", LIST_MEANING),
    };
    let share = |value: Option<f64>| match (budget, value) {
        (Some(b), Some(v)) => Some(round4(v / b.monthly_eur * 100.0)),
        _ => None,
    };

    let total_tokens = totals.total();
    let tokens_per_day = if elapsed_days > 0.0 {
        total_tokens as f64 / elapsed_days
    } else {
        0.0
    };
    let eur_per_day = eur.filter(|_| elapsed_days > 0.0).map(|e| e / elapsed_days);
    let reason = if !in_progress {
        Some("the month is complete: the figures above are its total".to_owned())
    } else if elapsed_days < MIN_PROJECTION_DAYS {
        Some(format!(
            "only {elapsed_days:.1} of the {days_in_month} days have passed; a projection needs {MIN_PROJECTION_DAYS:.0}"
        ))
    } else {
        None
    };
    let projection = if reason.is_none() {
        let scale = days_in_month as f64 / elapsed_days;
        Projection {
            available: true,
            reason: None,
            basis: PROJECTION_BASIS,
            eur: eur.map(|e| round4(e * scale)),
            tokens: Some((total_tokens as f64 * scale).round() as u64),
        }
    } else {
        Projection {
            available: false,
            reason,
            basis: PROJECTION_BASIS,
            eur: None,
            tokens: None,
        }
    };
    BudgetReport {
        month: format!("{:04}-{:02}", input.year, input.month),
        state: if in_progress {
            "in_progress"
        } else {
            "complete"
        },
        days_in_month,
        notice: ESTIMATE_NOTICE,
        declared: budget.map(|b| Declared {
            kind: b.kind,
            monthly_eur: b.monthly_eur,
            meaning: match b.kind {
                BudgetKind::Plan => PLAN_MEANING,
                BudgetKind::Api => API_BUDGET_MEANING,
            },
        }),
        against_declared: budget.map(|_| Against {
            estimate_pct: share(eur),
            projection_pct: share(projection.eur),
        }),
        estimate: Estimate {
            kind,
            meaning,
            currency: "EUR",
            eur: eur.map(round4),
            lower_bound,
            unpriced,
        },
        total_tokens,
        tokens: totals,
        rate: Rate {
            eur_per_day: eur_per_day.map(round4),
            tokens_per_day: tokens_per_day.round(),
        },
        projection,
        prices: Prices {
            as_of: config.as_of.clone(),
            source: config.source.clone(),
            age_days: table_age,
            stale_after_days: PRICE_STALE_DAYS,
            stale,
        },
        coverage: Coverage {
            days_elapsed: elapsed_whole as u64,
            days_with_data: from_logs + from_file,
            days_from_logs: from_logs,
            days_from_daily_file: from_file,
            days_without_data: without,
            daily_file: input.stored_file.clone(),
            daily_file_problem: input.stored_problem.clone(),
        },
        models: rows,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONFIG: &str = r#"
[prices]
as_of = 2026-12-01
source = "test table"
cache_read_factor = 0.1
cache_write_5m_factor = 1.25

[[prices.model]]
model = "big"
input = 10
output = 50

[[prices.model]]
model = "mid*"
input = 2
output = 10
cache_read = 0.5
as_of = 2026-01-01
source = "old page"

[budget.claude]
monthly_api_eur = 100

[budget.codex]
monthly_plan_eur = 20
"#;

    fn request(day: &str, model: &str, output: u64) -> Request {
        Request {
            session: "s".into(),
            project: "p".into(),
            source: 0,
            message_id: String::new(),
            time_ms: parse_date_ms(day).unwrap() + 3_600_000,
            model: model.into(),
            sub: false,
            fresh: 1_000_000,
            cache_read: 2_000_000,
            cache_write_5m: 0,
            cache_write_1h: 0,
            output,
            window: None,
            thinking: None,
            speed: None,
            inference_geo: None,
            web_search: 0,
        }
    }

    fn run(
        config: &Config,
        tool: &str,
        requests: &[Request],
        now: &str,
        stored: Option<&Days>,
    ) -> BudgetReport {
        report(&Input {
            tool,
            requests,
            config,
            year: 2026,
            month: 12,
            now_ms: parse_date_ms(now).unwrap(),
            stored,
            stored_file: None,
            stored_problem: None,
        })
    }

    #[test]
    fn prices_follow_the_table_and_missing_prices_are_never_zero() {
        let config = parse_config(CONFIG).unwrap();
        let requests = [
            request("2026-12-01", "big", 1_000_000),
            request("2026-12-02", "mid-2", 1_000_000),
            request("2026-12-02", "other", 1_000_000),
        ];
        let r = run(&config, "claude", &requests, "2026-12-11", None);
        // big: 1M*10 + 1M*50 + 2M*0.1*10 = 62; mid-2: 1M*2 + 1M*10 + 2M*0.5 = 13 (own cache price).
        assert_eq!(r.estimate.eur, Some(75.0));
        assert!(r.estimate.lower_bound);
        assert_eq!(r.estimate.unpriced.len(), 1);
        assert_eq!(r.estimate.unpriced[0].model, "other");
        assert_eq!(r.estimate.kind, "api_reconstructed");
        // Entry-level date and source, old price flagged.
        let mid = r.models.iter().find(|m| m.model == "mid-2").unwrap();
        assert_eq!(mid.price.as_ref().unwrap().source, "old page");
        assert!(r.prices.stale);
        assert!(
            r.models
                .iter()
                .find(|m| m.model == "other")
                .unwrap()
                .eur
                .is_none()
        );
        // 100 EUR budget, 75 spent as a lower bound.
        assert_eq!(r.against_declared.unwrap().estimate_pct, Some(75.0));
    }

    #[test]
    fn a_token_kind_without_a_price_is_named_and_the_rest_is_still_counted() {
        let config = parse_config(CONFIG).unwrap();
        let mut one = request("2026-12-01", "big", 0);
        one.cache_write_1h = 1_000_000;
        let r = run(&config, "claude", &[one], "2026-12-11", None);
        assert_eq!(r.estimate.unpriced[0].reason, "no price for cache write 1h");
        assert!(r.estimate.lower_bound && r.estimate.eur.is_some());
    }

    #[test]
    fn nothing_priced_is_unknown_not_zero() {
        let config = parse_config(CONFIG).unwrap();
        let r = run(
            &config,
            "claude",
            &[request("2026-12-01", "other", 5)],
            "2026-12-11",
            None,
        );
        assert_eq!(r.estimate.eur, None);
        assert_eq!(r.rate.eur_per_day, None);
        assert_eq!(r.projection.eur, None);
        assert!(r.projection.available, "tokens can still be projected");
    }

    #[test]
    fn rate_and_projection_in_a_running_month() {
        let config = parse_config(CONFIG).unwrap();
        let requests = [
            request("2026-12-01", "big", 1_000_000),
            request("2026-12-05", "big", 1_000_000),
        ];
        // Ten days passed: 124 EUR so far, 12.4 a day, 384.4 for 31 days.
        let r = run(&config, "codex", &requests, "2026-12-11", None);
        assert_eq!(r.state, "in_progress");
        assert_eq!(r.estimate.kind, "list_price_equivalent");
        assert_eq!(r.rate.eur_per_day, Some(12.4));
        assert_eq!(r.projection.eur, Some(384.4));
        assert_eq!(r.declared.as_ref().unwrap().kind, BudgetKind::Plan);
        assert_eq!(r.against_declared.unwrap().estimate_pct, Some(620.0));
        assert_eq!(r.coverage.days_elapsed, 10);
        assert_eq!(r.coverage.days_without_data, 8);
        // Two days are too few to extrapolate; a complete month has nothing to project.
        let early = run(&config, "codex", &requests[..1], "2026-12-03", None);
        assert!(!early.projection.available && early.projection.eur.is_none());
        let done = run(&config, "codex", &requests, "2027-01-05", None);
        assert_eq!(done.state, "complete");
        assert!(!done.projection.available);
        assert_eq!(done.coverage.days_elapsed, 31);
    }

    #[test]
    fn days_the_logs_no_longer_hold_come_from_the_daily_file() {
        let config = parse_config(CONFIG).unwrap();
        let old = [
            request("2026-12-01", "big", 1_000_000),
            request("2026-12-02", "big", 1_000_000),
        ];
        let stored = aggregate(old.iter());
        // The logs lost the 1st and kept a part of the 2nd.
        let mut part = request("2026-12-02", "big", 1_000_000);
        part.message_id = "x".into();
        let logs = [part, request("2026-12-04", "big", 1_000_000)];
        let r = run(&config, "claude", &logs, "2026-12-11", Some(&stored));
        assert_eq!(r.tokens.requests, 3);
        assert_eq!(
            (r.coverage.days_from_logs, r.coverage.days_from_daily_file),
            (2, 1)
        );
        // The 2nd has one request in both: the logs win a tie.
        assert_eq!(r.coverage.days_without_data, 7);
    }

    #[test]
    fn the_config_rejects_what_it_does_not_know() {
        for (bad, part) in [
            ("[prices]\nsource = \"x\"\n", "`as_of` is required"),
            ("[prices]\nas_of = 2026-12-01\n", "`source` is required"),
            (
                "[prices]\nas_of = 2026-13-45\nsource = \"x\"\n",
                "not a date",
            ),
            (
                "[prices]\nas_of = 2026-12-01\nsource = \"x\"\n[[prices.model]]\nmodel = \"a\"\ninput = 1\n",
                "`output` is required",
            ),
            (
                "[prices]\nas_of = 2026-12-01\nsource = \"x\"\nfactor = 1\n",
                "unknown key",
            ),
            (
                "[prices]\nas_of = 2026-12-01\nsource = \"x\"\n[budget.claude]\nmonthly_api_eu = 5\n",
                "unknown key",
            ),
            (
                "[prices]\nas_of = 2026-12-01\nsource = \"x\"\n[budget.claude]\nmonthly_api_eur = 5\nmonthly_plan_eur = 5\n",
                "not both",
            ),
            (
                "[prices]\nas_of = 2026-12-01\nsource = \"x\"\n[budget.other]\nmonthly_api_eur = 5\n",
                "unknown table",
            ),
            ("x = 1\n", "outside a table"),
            (
                "[budget.claude]\nmonthly_api_eur = 5\n",
                "[prices] is required",
            ),
        ] {
            let error = parse_config(bad).unwrap_err();
            assert!(error.contains(part), "{bad:?}: {error}");
        }
    }

    #[test]
    fn exact_names_beat_wildcards_and_the_longest_wildcard_wins() {
        let config = parse_config(
            "[prices]\nas_of = 2026-12-01\nsource = \"s\"\n\
             [[prices.model]]\nmodel = \"a*\"\ninput = 1\noutput = 1\n\
             [[prices.model]]\nmodel = \"ab*\"\ninput = 2\noutput = 2\n\
             [[prices.model]]\nmodel = \"abc\"\ninput = 3\noutput = 3\n",
        )
        .unwrap();
        assert_eq!(config.price_for("abc").unwrap().input, 3.0);
        assert_eq!(config.price_for("abd").unwrap().input, 2.0);
        assert_eq!(config.price_for("axe").unwrap().input, 1.0);
        assert!(config.price_for("b").is_none());
    }

    #[test]
    fn months_parse_strictly() {
        assert_eq!(parse_month("2026-10"), Some((2026, 10)));
        for bad in ["2026-1", "2026-13", "26-10", "2026/10", "2026-10-01"] {
            assert_eq!(parse_month(bad), None, "{bad}");
        }
    }
}
