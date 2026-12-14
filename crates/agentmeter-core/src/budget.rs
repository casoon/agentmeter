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

use crate::daily::{Bucket, Days, Tokens, aggregate_with, day_requests};
use crate::minitoml::{self, Table, Value};
use crate::model::Request;
use crate::prices::{
    CacheFactors, Entry, Found, Fx, PriceBook, Rates, TierUse, Validity, price, tier_for,
};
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
    /// The file has a `[prices]` table; without one the prices must come from a snapshot.
    pub has_table: bool,
    factors: Factors,
    pub prices: Vec<PriceEntry>,
    /// Budget by tool name (`claude`, `codex`).
    pub budgets: BTreeMap<String, Budget>,
    /// The plan history (`[[plan]]`, `[[plan_extra]]`) `--economics` reads.
    pub declarations: crate::plans::Declarations,
}

pub(crate) fn check_keys(table: &Table, allowed: &[&str], place: &str) -> Result<(), String> {
    match table.keys().find(|k| !allowed.contains(&k.as_str())) {
        Some(k) => Err(format!(
            "{place}: unknown key `{k}` (known: {})",
            allowed.join(", ")
        )),
        None => Ok(()),
    }
}

pub(crate) fn text(table: &Table, key: &str, place: &str) -> Result<Option<String>, String> {
    match table.get(key) {
        None => Ok(None),
        Some(Value::Str(s)) if !s.trim().is_empty() => Ok(Some(s.trim().to_owned())),
        Some(_) => Err(format!("{place}: `{key}` must be a non-empty text")),
    }
}

pub(crate) fn date(table: &Table, key: &str, place: &str) -> Result<Option<String>, String> {
    match text(table, key, place)? {
        Some(d) if parse_date_ms(&d).is_some() => Ok(Some(d)),
        Some(d) => Err(format!(
            "{place}: `{key}` = `{d}` is not a date like 2026-12-01"
        )),
        None => Ok(None),
    }
}

pub(crate) fn number(table: &Table, key: &str, place: &str) -> Result<Option<f64>, String> {
    match table.get(key) {
        None => Ok(None),
        Some(Value::Num(n)) if *n >= 0.0 => Ok(Some(*n)),
        Some(_) => Err(format!("{place}: `{key}` must be a number, 0 or more")),
    }
}

pub(crate) fn required<T>(value: Option<T>, key: &str, place: &str) -> Result<T, String> {
    value.ok_or_else(|| format!("{place}: `{key}` is required"))
}

/// Reads `agentmeter.toml`. Unknown tables and keys are errors: a typo must not silently turn a
/// price or a budget off.
pub fn parse_config(input: &str) -> Result<Config, String> {
    parse_config_with(input, true)
}

/// As [`parse_config`]; with `require_prices` false the file may lack `[prices]` (the prices come
/// from a snapshot then), but one that is there is still checked.
pub fn parse_config_with(input: &str, require_prices: bool) -> Result<Config, String> {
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
    if let Some(name) = doc
        .arrays
        .keys()
        .find(|n| !matches!(n.as_str(), "prices.model" | "plan" | "plan_extra"))
    {
        return Err(format!(
            "unknown table [[{name}]] (known: [[prices.model]], [[plan]], [[plan_extra]])"
        ));
    }
    let declarations = crate::plans::parse(&doc)?;
    let empty = Table::new();
    if !require_prices
        && !doc.tables.contains_key("prices")
        && doc.arrays.contains_key("prices.model")
    {
        return Err("[[prices.model]] needs a [prices] table with `as_of` and `source`".into());
    }
    let prices = match doc.tables.get("prices") {
        Some(table) => table,
        None if require_prices => {
            return Err(
                "[prices] is required: it names where the prices come from and from when".into(),
            );
        }
        None => &empty,
    };
    let has_table = doc.tables.contains_key("prices");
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
    let (as_of, source) = if has_table {
        (
            required(date(prices, "as_of", "[prices]")?, "as_of", "[prices]")?,
            required(text(prices, "source", "[prices]")?, "source", "[prices]")?,
        )
    } else {
        (String::new(), String::new())
    };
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
        has_table,
        factors,
        prices: entries,
        budgets,
        declarations,
    })
}

impl Config {
    /// The price table of the file as a [`PriceBook`]: EUR per million tokens, every entry
    /// `manual` and `listed`, valid for no stated window, cache factors as the table gives them.
    pub fn price_book(&self) -> PriceBook {
        let factors = CacheFactors {
            cache_read: self.factors.cache_read,
            cache_write_5m: self.factors.cache_write_5m,
            cache_write_1h: self.factors.cache_write_1h,
        };
        PriceBook {
            snapshot_id: None,
            sha256: None,
            retrieved_at: self.as_of.clone(),
            source: self.source.clone(),
            currency: "EUR".to_owned(),
            fx: None,
            entries: self
                .prices
                .iter()
                .map(|e| Entry {
                    model: e.model.clone(),
                    origin: "manual".to_owned(),
                    quality: "listed".to_owned(),
                    source: Some(e.source.clone()),
                    retrieved_at: e.as_of.clone(),
                    valid_from: None,
                    valid_to: None,
                    rates: Rates {
                        input: Some(e.input),
                        output: Some(e.output),
                        cache_read: e.cache_read,
                        cache_write_5m: e.cache_write_5m,
                        cache_write_1h: e.cache_write_1h,
                    },
                    cache_factors: factors.clone(),
                    tiers: Vec::new(),
                    modifiers: Vec::new(),
                })
                .collect(),
        }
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
    /// The budgets of the user; the prices come from `book`.
    pub config: &'a Config,
    pub book: &'a PriceBook,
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
    /// `no price` (no entry matches), or what the entry lacks for these requests.
    pub reason: String,
}

#[derive(Debug, Serialize)]
pub struct Native {
    pub currency: String,
    /// The same figure in the currency of the price table, before the exchange rate.
    pub amount: f64,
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
    /// `eur` in the currency of the price table when that is not EUR.
    pub native: Option<Native>,
}

/// A price entry as it was used, with where it comes from and what the source says about when it
/// holds.
#[derive(Debug, Serialize)]
pub struct PriceRef {
    pub entry: String,
    /// The day the price was read from its source (`retrieved_at`); kept under its first name.
    pub as_of: String,
    pub source: String,
    pub age_days: i64,
    pub origin: String,
    pub quality: String,
    pub retrieved_at: String,
    /// First and last day the source says the price holds; `null` is unknown, not unlimited.
    pub valid_from: Option<String>,
    pub valid_to: Option<String>,
    /// `in_window` (the day of use is inside the window the entry names) or `unknown` (the entry
    /// names none: the price is from the day it was read, not from the day of use).
    pub valid_status: Validity,
}

/// Tokens of one model priced the same way: same entry, prompt tier, speed and region.
#[derive(Debug, Serialize)]
pub struct Line {
    /// `speed` of the log; `null` where it says nothing.
    pub speed: Option<String>,
    /// `inference_geo` of the log.
    pub geo: Option<String>,
    /// `min_prompt_tokens` of the tier whose rates were used; `null` for the base rates.
    pub tier_min_prompt_tokens: Option<u64>,
    /// The entry has prompt-size tiers and these tokens come from a day stored without sizes: the
    /// base rates were used and the figure is a lower bound.
    pub tier_unknown: bool,
    /// The product of the price modifiers (fast mode, region) that applied; 1 without any.
    pub multiplier: f64,
    pub tokens: Tokens,
    pub price: Option<PriceRef>,
    pub eur: Option<f64>,
}

#[derive(Debug, Serialize)]
pub struct ModelRow {
    pub model: String,
    pub tokens: Tokens,
    pub total_tokens: u64,
    /// The entry that priced most of the tokens; `lines` list every way they were priced.
    pub price: Option<PriceRef>,
    pub eur: Option<f64>,
    pub lines: Vec<Line>,
}

#[derive(Debug, Serialize)]
pub struct Prices {
    /// The day the table was read from its source.
    pub as_of: String,
    pub source: String,
    pub age_days: i64,
    pub stale_after_days: i64,
    /// The table or a price used for this month is older than `stale_after_days` or dated in the
    /// future.
    pub stale: bool,
    /// The snapshot the prices come from; `null` for the table of `agentmeter.toml`.
    pub snapshot_id: Option<String>,
    /// Full SHA-256 of that snapshot's content.
    pub sha256: Option<String>,
    /// The currency of the price table (`EUR` for `agentmeter.toml`).
    pub currency: String,
    /// The exchange rate into EUR the snapshot carries, or `null`.
    pub fx: Option<Fx>,
    /// A price used here names no validity window: it is the price of the day it was read, not
    /// necessarily of the day of use.
    pub validity_unknown: bool,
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
    let book = input.book;
    let logs = aggregate_with(
        input
            .requests
            .iter()
            .filter(|r| r.time_ms >= start && r.time_ms < end),
        &book.thresholds(),
    );
    let empty = Days::new();
    let stored = input.stored.unwrap_or(&empty);
    let mut chosen: Vec<(String, &BTreeMap<Bucket, Tokens>)> = Vec::new();
    let (mut from_logs, mut from_file, mut without) = (0u64, 0u64, 0u64);
    let elapsed_whole = (elapsed_ms + DAY_MS - 1) / DAY_MS;
    for i in 0..elapsed_whole {
        let day = format_day(start + i * DAY_MS);
        match (logs.get(&day), stored.get(&day)) {
            (Some(l), Some(s)) if day_requests(s) > day_requests(l) => {
                chosen.push((day, s));
                from_file += 1;
            }
            (Some(l), _) => {
                chosen.push((day, l));
                from_logs += 1;
            }
            (None, Some(s)) => {
                chosen.push((day, s));
                from_file += 1;
            }
            (None, None) => without += 1,
        }
    }

    // How a bucket of tokens was priced: one line per way, per model.
    #[derive(PartialEq, Eq, PartialOrd, Ord)]
    enum Status {
        NoEntry,
        NotValid,
        Priced(usize, Validity, TierUse),
    }
    #[derive(Default)]
    struct LineAcc {
        tokens: Tokens,
        native: f64,
        priced_any: bool,
        multiplier: f64,
        missing: Vec<&'static str>,
        unmatched: Vec<String>,
    }
    type LineKey = (Option<String>, Option<String>, Status);
    let mut by_model: BTreeMap<&str, BTreeMap<LineKey, LineAcc>> = BTreeMap::new();
    for (day, buckets) in &chosen {
        for (bucket, t) in *buckets {
            let (status, priced) = match book.find(&bucket.model, day) {
                Found::NoEntry => (Status::NoEntry, None),
                Found::NotValidOn => (Status::NotValid, None),
                Found::Entry(entry, validity) => {
                    let tier = tier_for(entry, bucket.stage);
                    let p = price(
                        entry,
                        t,
                        tier,
                        bucket.speed.as_deref(),
                        bucket.geo.as_deref(),
                    );
                    let index = book.entries.iter().position(|e| std::ptr::eq(e, entry));
                    (Status::Priced(index.unwrap_or(0), validity, tier), Some(p))
                }
            };
            let line = by_model
                .entry(&bucket.model)
                .or_default()
                .entry((bucket.speed.clone(), bucket.geo.clone(), status))
                .or_default();
            line.tokens.add(t);
            if let Some(p) = priced {
                line.native += p.native;
                line.priced_any |= p.priced_any;
                line.multiplier = p.multiplier;
                for m in p.missing {
                    if !line.missing.contains(&m) {
                        line.missing.push(m);
                    }
                }
                for u in p.unmatched {
                    if !line.unmatched.contains(&u) {
                        line.unmatched.push(u);
                    }
                }
            }
        }
    }
    let factor = book.eur_factor();
    let mut totals = Tokens::default();
    let mut rows = Vec::new();
    let mut unpriced: BTreeMap<(String, String), u64> = BTreeMap::new();
    let (mut eur_sum, mut native_sum, mut priced_any) = (0.0, 0.0, false);
    let (mut stale, mut validity_unknown) = (false, false);
    let age = |as_of: &str| (input.now_ms - parse_date_ms(as_of).unwrap_or(0)).div_euclid(DAY_MS);
    for (model, lines) in by_model {
        let label = if model.is_empty() {
            "(no model name)"
        } else {
            model
        };
        let mut model_tokens = Tokens::default();
        let (mut model_eur, mut model_native, mut model_priced) = (0.0, 0.0, false);
        let mut out_lines: Vec<Line> = Vec::new();
        for ((speed, geo, status), line) in lines {
            model_tokens.add(&line.tokens);
            let mut reasons: Vec<String> = Vec::new();
            let mut price_ref = None;
            let mut tier = (None, false);
            match status {
                Status::NoEntry => reasons.push("no price".to_owned()),
                Status::NotValid => {
                    reasons.push("no price valid on the days of use".to_owned());
                }
                Status::Priced(index, validity, used) => {
                    let e = &book.entries[index];
                    let age_days = age(&e.retrieved_at);
                    stale |= !(0..=PRICE_STALE_DAYS).contains(&age_days);
                    validity_unknown |= validity == Validity::Unknown;
                    tier = match used {
                        TierUse::Tier(min) => (Some(min), false),
                        TierUse::Unknown => (None, true),
                        TierUse::Base => (None, false),
                    };
                    price_ref = Some(PriceRef {
                        entry: e.model.clone(),
                        as_of: e.retrieved_at.clone(),
                        source: e.source.clone().unwrap_or_else(|| book.source.clone()),
                        age_days,
                        origin: e.origin.clone(),
                        quality: e.quality.clone(),
                        retrieved_at: e.retrieved_at.clone(),
                        valid_from: e.valid_from.clone(),
                        valid_to: e.valid_to.clone(),
                        valid_status: validity,
                    });
                    if !line.missing.is_empty() {
                        reasons.push(format!("no price for {}", line.missing.join(", ")));
                    }
                    if tier.1 {
                        reasons.push(
                            "prompt size unknown (day stored without it): priced at the base rates"
                                .to_owned(),
                        );
                    }
                    for u in &line.unmatched {
                        reasons.push(format!(
                            "no price modifier for {u}: priced at the standard rates"
                        ));
                    }
                }
            }
            // The exchange rate may be missing: the amount stays in the table's currency.
            if factor.is_none() && line.priced_any {
                reasons.push(format!("no exchange rate from {} to EUR", book.currency));
            }
            for reason in reasons {
                *unpriced.entry((label.to_owned(), reason)).or_default() += line.tokens.requests;
            }
            // A line that prices only part of the tokens still counts what it prices; tokens
            // without any price never count as 0 euros.
            let counted = line.priced_any && factor.is_some();
            let eur = counted.then(|| line.native * factor.unwrap_or(0.0));
            if counted {
                model_priced = true;
                model_native += line.native;
                model_eur += line.native * factor.unwrap_or(0.0);
            }
            out_lines.push(Line {
                speed,
                geo,
                tier_min_prompt_tokens: tier.0,
                tier_unknown: tier.1,
                multiplier: if line.multiplier == 0.0 {
                    1.0
                } else {
                    line.multiplier
                },
                tokens: line.tokens,
                price: price_ref,
                eur: eur.map(round4),
            });
        }
        totals.add(&model_tokens);
        if model_priced {
            eur_sum += model_eur;
            native_sum += model_native;
            priced_any = true;
        }
        out_lines.sort_by(|a, b| {
            b.tokens
                .total()
                .cmp(&a.tokens.total())
                .then(a.speed.cmp(&b.speed))
                .then(a.geo.cmp(&b.geo))
        });
        let main_price = out_lines
            .iter()
            .find_map(|l| l.price.as_ref())
            .map(|p| PriceRef {
                entry: p.entry.clone(),
                as_of: p.as_of.clone(),
                source: p.source.clone(),
                age_days: p.age_days,
                origin: p.origin.clone(),
                quality: p.quality.clone(),
                retrieved_at: p.retrieved_at.clone(),
                valid_from: p.valid_from.clone(),
                valid_to: p.valid_to.clone(),
                valid_status: p.valid_status,
            });
        rows.push(ModelRow {
            model: label.to_owned(),
            total_tokens: model_tokens.total(),
            tokens: model_tokens,
            price: main_price,
            eur: model_priced.then(|| round4(model_eur)),
            lines: out_lines,
        });
    }
    let unpriced: Vec<Unpriced> = unpriced
        .into_iter()
        .map(|((model, reason), requests)| Unpriced {
            model,
            requests,
            reason,
        })
        .collect();
    rows.sort_by(|a, b| {
        b.total_tokens
            .cmp(&a.total_tokens)
            .then(a.model.cmp(&b.model))
    });
    let table_age = age(&book.retrieved_at);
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
            native: (book.currency != "EUR" && priced_any).then(|| Native {
                currency: book.currency.clone(),
                amount: round4(native_sum),
            }),
        },
        total_tokens,
        tokens: totals,
        rate: Rate {
            eur_per_day: eur_per_day.map(round4),
            tokens_per_day: tokens_per_day.round(),
        },
        projection,
        prices: Prices {
            as_of: book.retrieved_at.clone(),
            source: book.source.clone(),
            age_days: table_age,
            stale_after_days: PRICE_STALE_DAYS,
            stale,
            snapshot_id: book.snapshot_id.clone(),
            sha256: book.sha256.clone(),
            currency: book.currency.clone(),
            fx: book.fx.clone(),
            validity_unknown,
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
    use crate::prices::{Modifier, Tier};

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
            book: &config.price_book(),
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
        let stored = crate::daily::aggregate(old.iter());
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

    fn eur_book(entries: Vec<Entry>) -> PriceBook {
        PriceBook {
            snapshot_id: None,
            sha256: None,
            retrieved_at: "2026-12-01".into(),
            source: "test".into(),
            currency: "EUR".into(),
            fx: None,
            entries,
        }
    }

    fn entry(model: &str, rates: Rates) -> Entry {
        Entry {
            model: model.into(),
            origin: "manual".into(),
            quality: "listed".into(),
            source: Some("test page".into()),
            retrieved_at: "2026-12-01".into(),
            valid_from: None,
            valid_to: None,
            rates,
            cache_factors: CacheFactors::default(),
            tiers: Vec::new(),
            modifiers: Vec::new(),
        }
    }

    fn rates(input: f64, output: f64) -> Rates {
        Rates {
            input: Some(input),
            output: Some(output),
            ..Rates::default()
        }
    }

    fn with_book(book: &PriceBook, requests: &[Request], stored: Option<&Days>) -> BudgetReport {
        let config = parse_config(CONFIG).unwrap();
        report(&Input {
            tool: "claude",
            requests,
            config: &config,
            book,
            year: 2026,
            month: 12,
            now_ms: parse_date_ms("2027-01-05").unwrap(),
            stored,
            stored_file: None,
            stored_problem: None,
        })
    }

    fn prompt_request(prompt: u64) -> Request {
        let mut r = request("2026-12-02", "h", 0);
        r.fresh = prompt;
        r.cache_read = 0;
        r
    }

    fn haiku_book() -> PriceBook {
        let mut e = entry("h", rates(1.0, 5.0));
        e.tiers = vec![Tier {
            min_prompt_tokens: 100_000,
            rates: rates(5.0, 25.0),
        }];
        eur_book(vec![e])
    }

    #[test]
    fn the_prompt_tier_starts_exactly_at_the_threshold_and_a_daily_file_gives_the_same_figure() {
        let book = haiku_book();
        let (below, at, above) = (99_999u64, 100_000u64, 100_001u64);
        let expected =
            |prompt: u64| prompt as f64 * if prompt >= 100_000 { 5.0 } else { 1.0 } / 1e6;
        for (prompt, tier) in [(below, None), (at, Some(100_000)), (above, Some(100_000))] {
            let r = with_book(&book, &[prompt_request(prompt)], None);
            assert_eq!(
                r.models[0].lines[0].tier_min_prompt_tokens, tier,
                "{prompt}"
            );
            assert_eq!(r.estimate.eur, Some(round4(expected(prompt))), "{prompt}");
            assert!(!r.estimate.lower_bound);
        }
        let all = [
            prompt_request(below),
            prompt_request(at),
            prompt_request(above),
        ];
        let from_logs = with_book(&book, &all, None);
        let stored = crate::daily::aggregate(all.iter());
        let from_file = with_book(&book, &[], Some(&stored));
        assert_eq!(from_logs.estimate.eur, from_file.estimate.eur);
        assert_eq!(from_file.coverage.days_from_daily_file, 1);
        assert_eq!(
            from_logs.estimate.eur,
            Some(round4(expected(below) + expected(at) + expected(above)))
        );
    }

    #[test]
    fn a_threshold_off_the_ladder_still_splits_the_logs_but_not_a_coarse_daily_file() {
        let mut e = entry("h", rates(1.0, 5.0));
        e.tiers = vec![Tier {
            min_prompt_tokens: 150_000,
            rates: rates(5.0, 25.0),
        }];
        let book = eur_book(vec![e]);
        let all = [prompt_request(149_999), prompt_request(150_000)];
        let from_logs = with_book(&book, &all, None);
        assert!(!from_logs.estimate.lower_bound);
        // The ladder has no boundary at 150k: the stored bucket 100k to 200k holds both sizes.
        let stored = crate::daily::aggregate(all.iter());
        let from_file = with_book(&book, &[], Some(&stored));
        assert!(from_file.estimate.lower_bound);
        assert!(from_file.models[0].lines[0].tier_unknown);
        assert!(
            from_file.estimate.unpriced[0]
                .reason
                .contains("prompt size unknown")
        );
        // The figure is still the base rates: at least, never less.
        assert!(from_file.estimate.eur.unwrap() <= from_logs.estimate.eur.unwrap());
    }

    #[test]
    fn a_version_1_day_has_no_prompt_size_so_a_tiered_model_is_a_lower_bound() {
        let book = haiku_book();
        let mut stored = Days::new();
        stored.insert(
            "2026-12-02".into(),
            BTreeMap::from([(
                Bucket {
                    model: "h".into(),
                    speed: None,
                    geo: None,
                    stage: None,
                },
                Tokens {
                    requests: 1,
                    fresh: 200_000,
                    ..Tokens::default()
                },
            )]),
        );
        let r = with_book(&book, &[], Some(&stored));
        assert!(r.estimate.lower_bound && r.models[0].lines[0].tier_unknown);
        assert_eq!(r.estimate.eur, Some(0.2));
        // A model without tiers does not care.
        let flat = with_book(
            &eur_book(vec![entry("h", rates(1.0, 5.0))]),
            &[],
            Some(&stored),
        );
        assert!(!flat.estimate.lower_bound);
    }

    #[test]
    fn fast_mode_doubles_by_the_table_and_is_shown_and_an_unknown_speed_is_a_lower_bound() {
        let mut e = entry("o", rates(4.0, 20.0));
        e.modifiers = vec![Modifier {
            speed: Some("fast".into()),
            geo: None,
            multiplier: 2.0,
        }];
        let book = eur_book(vec![e]);
        let request = |speed: Option<&str>| {
            let mut r = request("2026-12-02", "o", 1_000_000);
            r.fresh = 0;
            r.cache_read = 0;
            r.speed = speed.map(str::to_owned);
            r
        };
        let standard = with_book(&book, &[request(Some("standard"))], None);
        let fast = with_book(&book, &[request(Some("fast"))], None);
        assert_eq!(standard.estimate.eur, Some(20.0));
        assert_eq!(fast.estimate.eur, Some(40.0));
        let line = &fast.models[0].lines[0];
        assert_eq!(
            (line.speed.as_deref(), line.multiplier),
            (Some("fast"), 2.0)
        );
        assert!(!fast.estimate.lower_bound);
        let turbo = with_book(&book, &[request(Some("turbo"))], None);
        assert!(turbo.estimate.lower_bound);
        assert!(turbo.estimate.unpriced[0].reason.contains("speed turbo"));
    }

    #[test]
    fn whatever_class_has_no_rate_is_unpriced_and_the_sum_is_a_lower_bound_never_a_zero() {
        // Every subset of the five token classes that the table prices.
        let names = [
            "input",
            "output",
            "cache read",
            "cache write 5m",
            "cache write 1h",
        ];
        for mask in 0u32..32 {
            let rate = |i: u32| (mask >> i & 1 == 1).then_some(2.0);
            let e = entry(
                "p",
                Rates {
                    input: rate(0),
                    output: rate(1),
                    cache_read: rate(2),
                    cache_write_5m: rate(3),
                    cache_write_1h: rate(4),
                },
            );
            let mut r = request("2026-12-02", "p", 1_000_000);
            r.fresh = 1_000_000;
            r.cache_read = 1_000_000;
            r.cache_write_5m = 1_000_000;
            r.cache_write_1h = 1_000_000;
            let out = with_book(&eur_book(vec![e]), &[r], None);
            let priced = mask.count_ones();
            if priced == 5 {
                assert!(!out.estimate.lower_bound && out.estimate.unpriced.is_empty());
                assert_eq!(out.estimate.eur, Some(10.0));
                continue;
            }
            assert!(out.estimate.lower_bound, "mask {mask}");
            let reason = &out.estimate.unpriced[0].reason;
            for (i, name) in names.iter().enumerate() {
                assert_eq!(
                    reason.contains(name),
                    mask >> i & 1 == 0,
                    "{mask} {name} in {reason}"
                );
            }
            if priced == 0 {
                assert_eq!(out.estimate.eur, None, "nothing priced is unknown, not 0");
            } else {
                assert_eq!(out.estimate.eur, Some(2.0 * priced as f64), "mask {mask}");
            }
        }
    }

    fn snapshot_book(rate: f64) -> PriceBook {
        let mut e = entry("h", rates(1.0, 5.0));
        e.retrieved_at = "2026-12-01".into();
        let body = crate::price_snapshot::Body {
            schema_version: 1,
            retrieved_at: "2026-12-01".into(),
            source: "a file".into(),
            currency: "USD".into(),
            fx: rate_fx(rate),
            entries: vec![e],
        };
        crate::price_snapshot::Snapshot::seal(body, "2026-12-01T00:00:00Z".into())
            .unwrap()
            .book()
    }

    fn rate_fx(rate: f64) -> Option<Fx> {
        (rate > 0.0).then(|| Fx {
            from: "USD".into(),
            to: "EUR".into(),
            rate,
            date: "2026-12-01".into(),
            source: "me".into(),
            kind: "user".into(),
        })
    }

    #[test]
    fn a_snapshot_is_named_in_the_report_and_its_currency_is_converted_with_its_own_rate() {
        let r = with_book(&snapshot_book(0.5), &[prompt_request(1_000_000)], None);
        assert_eq!(r.estimate.eur, Some(0.5));
        let native = r.estimate.native.as_ref().unwrap();
        assert_eq!((native.currency.as_str(), native.amount), ("USD", 1.0));
        assert_eq!(r.prices.currency, "USD");
        assert_eq!(r.prices.fx.as_ref().unwrap().rate, 0.5);
        let id = r.prices.snapshot_id.as_deref().unwrap();
        assert_eq!(id.len(), 16);
        assert!(r.prices.sha256.as_deref().unwrap().starts_with(id));
        // No rate: the dollars are not turned into euros by a guess.
        let none = with_book(&snapshot_book(0.0), &[prompt_request(1_000_000)], None);
        assert_eq!(none.estimate.eur, None);
        assert!(
            none.estimate.unpriced[0]
                .reason
                .contains("no exchange rate")
        );
    }

    #[test]
    fn a_window_decides_by_day_and_a_price_object_always_carries_its_provenance() {
        let mut old = entry("h", rates(1.0, 5.0));
        old.valid_from = Some("2026-12-01".into());
        old.valid_to = Some("2026-12-02".into());
        let mut open = entry("g", rates(1.0, 5.0));
        open.origin = "provider_page".into();
        let book = eur_book(vec![old, open]);
        let mut late = prompt_request(1_000_000);
        late.time_ms = parse_date_ms("2026-12-03").unwrap() + 1000;
        let mut g = prompt_request(1_000_000);
        g.model = "g".into();
        let r = with_book(&book, &[prompt_request(1_000_000), late, g], None);
        // Day 2 is inside the window; day 3 is not covered and stays unpriced.
        assert_eq!(r.estimate.eur, Some(2.0));
        assert!(r.estimate.lower_bound);
        assert!(r.estimate.unpriced[0].reason.contains("no price valid"));
        assert!(r.prices.validity_unknown);
        let json = serde_json::to_value(&r).unwrap();
        let mut seen = 0;
        for model in json["models"].as_array().unwrap() {
            let mut prices = vec![&model["price"]];
            prices.extend(
                model["lines"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|l| &l["price"]),
            );
            for p in prices.into_iter().filter(|p| !p.is_null()) {
                seen += 1;
                for key in [
                    "origin",
                    "quality",
                    "retrieved_at",
                    "valid_from",
                    "valid_to",
                    "valid_status",
                ] {
                    assert!(p.get(key).is_some(), "{key} in {p}");
                }
                assert!(["in_window", "unknown"].contains(&p["valid_status"].as_str().unwrap()));
                assert!(p["origin"].is_string() && p["quality"].is_string());
            }
        }
        assert!(seen >= 4);
    }

    #[test]
    fn months_parse_strictly() {
        assert_eq!(parse_month("2026-10"), Some((2026, 10)));
        for bad in ["2026-1", "2026-13", "26-10", "2026/10", "2026-10-01"] {
            assert_eq!(parse_month(bad), None, "{bad}");
        }
    }
}
