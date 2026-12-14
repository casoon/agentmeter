//! Economics: what a month of usage is worth at list prices, split into cost components, set
//! against the plan history the user declared, with what-if figures for the cache hit rate, the
//! cost of model switches and a check of the reconstruction against the tool's own `cost-state`.
//!
//! Everything is computed from the local logs and the price book; nothing is read from a bill or
//! an account, and nothing is fetched. Every amount carries its kind and its completeness:
//!
//! | `kind` | meaning |
//! |---|---|
//! | `reconstructed` | the logged tokens at the prices of the book, as an API would bill them |
//! | `list_price_equivalent` | the same value on days a declared plan covers: not a payment |
//! | `declared` | what the user stated they pay, prorated by day; not read from a bill |
//! | `scenario` | a what-if with named assumptions; never added to the other kinds |
//! | `tool_estimated` | the tool's own estimate (`cost-state`), kept apart from all of the above |
//!
//! `completeness` is `exact`, `lower_bound` (some usage has no price, so the figure is at least
//! this) or `unknown` (nothing could be priced; the amount is `null`, never 0). Observation,
//! interpretation and hypothesis are separate fields ([`Reading`]).
//!
//! This module has no I/O.

use crate::budget::{Config, PRICE_STALE_DAYS, Prices, Unpriced};
use crate::daily::Tokens;
use crate::model::{Dataset, Request};
use crate::plans;
use crate::prices::{Found, PriceBook, TierUse, Validity, price, tier_of_prompt};
use crate::reconcile::{self, Reconciliation};
use crate::time::{DAY_MS, format_day, parse_date_ms};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub const KIND_RECONSTRUCTED: &str = "reconstructed";
pub const KIND_EQUIVALENT: &str = "list_price_equivalent";
pub const KIND_DECLARED: &str = "declared";
pub const KIND_SCENARIO: &str = "scenario";
pub const KIND_TOOL: &str = "tool_estimated";

/// The sentence every break-even output carries.
pub const QUOTA_NOT_LOCAL: &str = "Quota not local: what a plan allows (its usage limits) is not stored in the logs, so nothing here says whether the plan's limits were or would be reached.";

pub const NOTICE: &str = "Reconstruction: the tokens in the local logs times the prices of your price book. \
     Not a bill, not a quota and not a recommendation; no network was used. Amounts of different \
     kinds are never added.";

/// Hit rates (percent) of the cache sensitivity unless `--cache-hit` names others.
pub const DEFAULT_HIT_LEVELS: [u32; 4] = [50, 70, 90, 95];
/// Sessions whose reconstruction may differ from the tool's figure by at most this share.
pub const SESSION_TOLERANCE_PCT: f64 = 2.0;
/// Share of compared sessions that should be within the tolerance for the reconstruction to
/// count as confirmed.
pub const CONFIRMED_SHARE_PCT: f64 = 95.0;

const CLASSES: [&str; 5] = [
    "fresh",
    "cache_read",
    "cache_write_5m",
    "cache_write_1h",
    "output",
];
/// The name of each class in the `missing` list of [`crate::prices::Priced`].
const CLASS_MISSING: [&str; 5] = [
    "input",
    "cache read",
    "cache write 5m",
    "cache write 1h",
    "output",
];

fn round8(v: f64) -> f64 {
    (v * 1e8).round() / 1e8
}

fn round4(v: f64) -> f64 {
    (v * 1e4).round() / 1e4
}

/// An amount in EUR with what it is and how complete it is. `eur` is `null` exactly when
/// `completeness` is `unknown`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Amount {
    pub eur: Option<f64>,
    pub kind: &'static str,
    /// `exact`, `lower_bound` or `unknown`.
    pub completeness: &'static str,
}

impl Amount {
    pub fn new(eur: Option<f64>, lower_bound: bool, kind: &'static str) -> Amount {
        Amount {
            eur: eur.map(round8),
            kind,
            completeness: match (eur, lower_bound) {
                (None, _) => "unknown",
                (Some(_), true) => "lower_bound",
                (Some(_), false) => "exact",
            },
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Hypothesis {
    pub statement: String,
    /// What to measure to test it.
    pub test: String,
    /// What would show it wrong.
    pub falsified_if: String,
}

/// What was observed, what it is read to mean and what could be tested next, kept apart.
#[derive(Debug, Clone, Serialize)]
pub struct Reading {
    pub observation: String,
    pub interpretation: String,
    pub hypothesis: Option<Hypothesis>,
}

#[derive(Debug, Serialize)]
pub struct Component {
    /// `fresh`, `cache_read`, `cache_write_5m`, `cache_write_1h` or `output`.
    pub class: &'static str,
    pub tokens: u64,
    /// Tokens of this class without a price (no entry or no rate for the class).
    pub unpriced_tokens: u64,
    /// This component as a share of the total of the components that have an amount.
    pub share_pct: Option<f64>,
    #[serde(flatten)]
    pub amount: Amount,
}

/// The part of the output tokens the logs call thinking, priced at the output rate. A part of
/// the `output` component, never added to it.
#[derive(Debug, Serialize)]
pub struct Thinking {
    pub part_of: &'static str,
    /// Requests whose log line records thinking tokens, and all requests.
    pub requests_with_field: u64,
    pub requests: u64,
    pub tokens: u64,
    #[serde(flatten)]
    pub amount: Amount,
}

#[derive(Debug, Serialize)]
pub struct ModelCost {
    pub model: String,
    pub requests: u64,
    pub total_tokens: u64,
    pub components: Vec<Component>,
    #[serde(flatten)]
    pub amount: Amount,
}

#[derive(Debug, Serialize)]
pub struct Reconstruction {
    pub requests: u64,
    pub tokens: Tokens,
    pub total_tokens: u64,
    /// The sum of `components`, to rounding at 8 decimals.
    pub total: Amount,
    pub components: Vec<Component>,
    pub thinking: Thinking,
    /// Usage without a price, with the reason; any entry makes `total` a lower bound.
    pub unpriced: Vec<Unpriced>,
    pub models: Vec<ModelCost>,
}

#[derive(Debug, Serialize)]
pub struct Coverage {
    pub days_elapsed: u64,
    pub days_with_requests: u64,
    /// Elapsed days with no request in the logs. `--economics` reads the logs only, not the
    /// daily file.
    pub days_without_requests: u64,
}

#[derive(Debug, Serialize)]
pub struct SegmentRow {
    /// The name you gave the plan, or `null`.
    pub plan: Option<String>,
    pub from: String,
    pub to: String,
    pub days: u64,
    pub monthly_price: f64,
    pub currency: String,
    pub fx_rate: Option<f64>,
    /// What these days cost by your declaration, prorated by day.
    pub declared: Amount,
    /// What the usage of these days is worth at list prices.
    pub equivalent: Amount,
    pub equivalent_pct_of_declared: Option<f64>,
}

#[derive(Debug, Serialize)]
pub struct ExtraRow {
    pub date: String,
    pub label: Option<String>,
    pub price: f64,
    pub currency: String,
    pub declared: Amount,
}

#[derive(Debug, Serialize)]
pub struct PlanSection {
    /// `false` without a `[[plan]]` of this tool that holds a day of the month.
    pub available: bool,
    pub reason: Option<String>,
    pub meaning: &'static str,
    pub days_with_plan: u64,
    pub days_without_plan: u64,
    pub segments: Vec<SegmentRow>,
    pub extras: Vec<ExtraRow>,
    /// The prorated plan prices plus the extras of the days counted.
    pub declared: Option<Amount>,
    /// The usage of the plan days at list prices: an equivalent value, no payment.
    pub on_plan_days: Option<Amount>,
    /// The usage of days no plan holds, as a reconstruction.
    pub outside_plan_days: Option<Amount>,
}

/// A value with the lowest and the highest it takes over the range of assumptions.
#[derive(Debug, Clone, Serialize)]
pub struct Figure {
    pub value: Option<f64>,
    pub low: Option<f64>,
    pub high: Option<f64>,
}

#[derive(Debug, Serialize)]
pub struct Equivalent {
    pub eur: Option<f64>,
    pub low_eur: Option<f64>,
    pub high_eur: Option<f64>,
    pub kind: &'static str,
    pub completeness: &'static str,
}

#[derive(Debug, Serialize)]
pub struct BreakEven {
    pub available: bool,
    pub reason: Option<String>,
    /// Days of the month a plan holds; days among them with at least one request.
    pub plan_days: u64,
    pub active_days: u64,
    /// The declared plan cost of these days, extras included.
    pub declared: Option<Amount>,
    /// The monthly price the plan days imply: the declared plan prices as if every day of the
    /// month had been covered.
    pub effective_monthly: Option<Amount>,
    pub equivalent: Option<Equivalent>,
    /// `equivalent` as a share of `declared`.
    pub equivalent_pct_of_declared: Option<Figure>,
    /// Active days per month at which the equivalent per active day would reach
    /// `effective_monthly`.
    pub break_even_active_days: Option<Figure>,
    /// Millions of tokens per month at which the equivalent per token would reach it.
    pub break_even_million_tokens: Option<Figure>,
    /// Whether the observed rate reaches `effective_monthly` within the days of the month.
    pub reached_within_month: Option<bool>,
    /// What the low and the high of every range vary.
    pub range_basis: String,
    pub assumptions: Vec<String>,
    /// Always [`QUOTA_NOT_LOCAL`].
    pub quota: &'static str,
    pub reading: Reading,
}

impl BreakEven {
    /// A break-even output without its assumptions, the quota sentence or (when it has figures)
    /// the range is an error: it would read as more certain than it is.
    pub fn check(&self) -> Result<(), String> {
        if self.quota != QUOTA_NOT_LOCAL {
            return Err("break-even output without the quota sentence".to_owned());
        }
        if self.assumptions.is_empty() {
            return Err("break-even output without its list of assumptions".to_owned());
        }
        if self.range_basis.trim().is_empty() {
            return Err("break-even output without the basis of its range".to_owned());
        }
        if self.available {
            let ranged = |f: &Option<Figure>| {
                f.as_ref()
                    .is_some_and(|f| f.low.is_some() && f.high.is_some())
            };
            let equivalent = self
                .equivalent
                .as_ref()
                .is_some_and(|e| e.low_eur.is_some() && e.high_eur.is_some());
            if !equivalent || !ranged(&self.equivalent_pct_of_declared) {
                return Err("break-even output without a range".to_owned());
            }
        }
        Ok(())
    }
}

#[derive(Debug, Serialize)]
pub struct SensitivityRow {
    /// The assumed share of the prompt tokens read from the cache, in percent.
    pub hit_rate_pct: u32,
    pub read_tokens: u64,
    pub delta_vs_observed_eur: Option<f64>,
    #[serde(flatten)]
    pub amount: Amount,
}

#[derive(Debug, Serialize)]
pub struct CacheSensitivity {
    pub available: bool,
    pub reason: Option<String>,
    /// Fresh input, cache reads and writes of all requests: what the requests sent.
    pub prompt_tokens: u64,
    pub observed_hit_rate_pct: Option<f64>,
    /// The reconstruction as logged, for comparison with the scenarios.
    pub observed: Amount,
    pub scenarios: Vec<SensitivityRow>,
    pub assumptions: Vec<String>,
    pub reading: Reading,
}

#[derive(Debug, Serialize)]
pub struct SwitchPair {
    pub from: String,
    pub to: String,
    pub switches: u64,
    pub write_tokens: u64,
    #[serde(flatten)]
    pub amount: Amount,
}

#[derive(Debug, Serialize)]
pub struct ModelSwitches {
    pub available: bool,
    pub reason: Option<String>,
    /// Consecutive requests of one log file whose model differs.
    pub switches: u64,
    /// Switches whose first request afterwards wrote to the cache.
    pub with_cache_write: u64,
    /// Switches whose first request afterwards wrote at least `rebuild_min_write_tokens`.
    pub rebuild_sized: u64,
    pub rebuild_min_write_tokens: u64,
    pub write_tokens: u64,
    /// The cache writes of the first request after each switch, at the prices of its model.
    pub observed: Amount,
    /// The same for the switches that wrote `rebuild_min_write_tokens` or more.
    pub rebuild_sized_cost: Amount,
    pub pairs: Vec<SwitchPair>,
    pub reading: Reading,
}

#[derive(Debug, Serialize)]
pub struct NotDeterminable {
    pub topic: &'static str,
    pub reason: String,
}

#[derive(Debug, Serialize)]
pub struct EconomicsReport {
    pub month: String,
    /// `in_progress` or `complete`.
    pub state: &'static str,
    pub days_in_month: u64,
    pub notice: &'static str,
    pub prices: Prices,
    pub coverage: Coverage,
    pub reconstruction: Reconstruction,
    pub plans: PlanSection,
    pub break_even: BreakEven,
    pub cache_sensitivity: CacheSensitivity,
    pub model_switches: ModelSwitches,
    pub reconciliation: Reconciliation,
    pub not_determinable: Vec<NotDeterminable>,
}

impl EconomicsReport {
    /// Refuses an output that breaks its own promises: a break-even without range, assumptions
    /// or the quota sentence, or components that do not add up to the total.
    pub fn check(&self) -> Result<(), String> {
        self.break_even.check()?;
        let sum: f64 = self
            .reconstruction
            .components
            .iter()
            .filter_map(|c| c.amount.eur)
            .sum();
        let total = self.reconstruction.total.eur;
        if total.is_some_and(|t| (t - sum).abs() >= 1e-6) {
            return Err(format!(
                "the components add up to {sum} but the total is {total:?}"
            ));
        }
        Ok(())
    }
}

pub struct Input<'a> {
    pub tool: &'a str,
    pub dataset: &'a Dataset,
    pub config: &'a Config,
    pub book: &'a PriceBook,
    pub year: i64,
    pub month: i64,
    pub now_ms: i64,
    /// Hit rates in percent for the cache sensitivity, ascending.
    pub hit_levels: &'a [u32],
}

/// What the price book says about one model on one day.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Resolved {
    NoEntry,
    NotValid,
    /// Index into the book's entries and whether the day is inside a window.
    Entry(usize, Validity),
}

/// Finds the price entry for a model and a day once per pair.
pub(crate) struct Resolver<'a> {
    book: &'a PriceBook,
    days: HashMap<i64, String>,
    found: HashMap<(i64, &'a str), Resolved>,
}

impl<'a> Resolver<'a> {
    pub(crate) fn new(book: &'a PriceBook) -> Self {
        Resolver {
            book,
            days: HashMap::new(),
            found: HashMap::new(),
        }
    }

    /// The day number (days since the epoch) and the entry for a request's model on that day.
    pub(crate) fn lookup(&mut self, time_ms: i64, model: &'a str) -> (i64, Resolved) {
        let n = time_ms.div_euclid(DAY_MS);
        if let Some(r) = self.found.get(&(n, model)) {
            return (n, *r);
        }
        let day = self
            .days
            .entry(n)
            .or_insert_with(|| format_day(n * DAY_MS))
            .clone();
        let resolved = match self.book.find(model, &day) {
            Found::NoEntry => Resolved::NoEntry,
            Found::NotValidOn => Resolved::NotValid,
            Found::Entry(entry, validity) => {
                let index = self
                    .book
                    .entries
                    .iter()
                    .position(|e| std::ptr::eq(e, entry));
                Resolved::Entry(index.unwrap_or(0), validity)
            }
        };
        self.found.insert((n, model), resolved);
        (n, resolved)
    }
}

pub(crate) fn request_tokens(r: &Request) -> Tokens {
    Tokens {
        requests: 1,
        fresh: r.fresh,
        cache_read: r.cache_read,
        cache_write_5m: r.cache_write_5m,
        cache_write_1h: r.cache_write_1h,
        output: r.output,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Key {
    day: i64,
    model: String,
    speed: Option<String>,
    geo: Option<String>,
    resolved: Resolved,
    tier: TierUse,
}

#[derive(Default)]
struct Cell {
    tokens: Tokens,
    /// Thinking tokens of the requests that record them, and how many do.
    thinking_tokens: u64,
    thinking_requests: u64,
}

#[derive(Default, Clone)]
struct ClassAcc {
    tokens: u64,
    unpriced: u64,
    native: f64,
}

#[derive(Default)]
struct ModelAcc {
    requests: u64,
    classes: [ClassAcc; 5],
    thinking_tokens: u64,
    thinking_requests: u64,
    thinking_unpriced: bool,
    thinking_native: f64,
}

#[derive(Default)]
struct DayAcc {
    native: f64,
    priced_any: bool,
    unpriced: bool,
    requests: u64,
    tokens: u64,
}

fn class_counts(t: &Tokens) -> [u64; 5] {
    [
        t.fresh,
        t.cache_read,
        t.cache_write_5m,
        t.cache_write_1h,
        t.output,
    ]
}

fn class_parts(p: &crate::prices::Parts) -> [f64; 5] {
    [
        p.input,
        p.cache_read,
        p.cache_write_5m,
        p.cache_write_1h,
        p.output,
    ]
}

/// The tokens of `t` with the cache hit rate changed to `pct` percent of the prompt: reads take
/// that share of fresh input plus cache reads and writes, the rest is split between fresh input
/// and the two write kinds as it was observed (all fresh input when it was none), output stays.
pub fn reshape(t: &Tokens, pct: u32) -> Tokens {
    let prompt = t.fresh + t.cache_read + t.cache_write_5m + t.cache_write_1h;
    let read = (prompt as u128 * u128::from(pct) / 100) as u64;
    let rest = prompt - read;
    let old_rest = t.fresh + t.cache_write_5m + t.cache_write_1h;
    let mut out = Tokens {
        cache_read: read,
        output: t.output,
        requests: t.requests,
        ..Tokens::default()
    };
    if old_rest == 0 {
        out.fresh = rest;
        return out;
    }
    let part = |x: u64| (rest as u128 * x as u128 / old_rest as u128) as u64;
    let (fresh, w5, w1) = (
        part(t.fresh),
        part(t.cache_write_5m),
        part(t.cache_write_1h),
    );
    // The few tokens lost to rounding go to the class that was largest.
    let left = rest - fresh - w5 - w1;
    let mut parts = [fresh, w5, w1];
    let largest = [t.fresh, t.cache_write_5m, t.cache_write_1h]
        .iter()
        .enumerate()
        .max_by_key(|(_, x)| **x)
        .map_or(0, |(i, _)| i);
    parts[largest] += left;
    out.fresh = parts[0];
    out.cache_write_5m = parts[1];
    out.cache_write_1h = parts[2];
    out
}

pub(crate) fn month_start(year: i64, month: i64) -> i64 {
    parse_date_ms(&format!("{year:04}-{month:02}-01")).expect("a valid month")
}

struct Priced<'a> {
    book: &'a PriceBook,
    factor: Option<f64>,
}

impl Priced<'_> {
    /// The value of the cells' usage on the days `day_ok` accepts, with the share of cells
    /// that had unpriced usage. `hit` re-shapes every cell to that hit rate first.
    fn cost(
        &self,
        cells: &BTreeMap<Key, Cell>,
        hit: Option<u32>,
        day_ok: &dyn Fn(i64) -> bool,
    ) -> (Option<f64>, bool) {
        let (mut native, mut any, mut lower) = (0.0, false, false);
        for (key, cell) in cells.iter().filter(|(k, _)| day_ok(k.day)) {
            let Resolved::Entry(index, _) = key.resolved else {
                lower |= cell.tokens.total() > 0;
                continue;
            };
            let tokens = match hit {
                Some(pct) => reshape(&cell.tokens, pct),
                None => cell.tokens.clone(),
            };
            let p = price(
                &self.book.entries[index],
                &tokens,
                key.tier,
                key.speed.as_deref(),
                key.geo.as_deref(),
            );
            native += p.native;
            any |= p.priced_any;
            lower |= !p.missing.is_empty() || !p.unmatched.is_empty();
        }
        match self.factor {
            Some(f) if any || !lower => (Some(native * f), lower),
            _ => (None, lower),
        }
    }
}

pub fn report(input: &Input) -> EconomicsReport {
    let book = input.book;
    let dataset = input.dataset;
    let start = month_start(input.year, input.month);
    let (ny, nm) = if input.month == 12 {
        (input.year + 1, 1)
    } else {
        (input.year, input.month + 1)
    };
    let end = month_start(ny, nm);
    let days_in_month = ((end - start) / DAY_MS) as u64;
    let upto = input.now_ms.min(end);
    let in_progress = input.now_ms < end;
    let elapsed_whole = (((upto - start).max(0) + DAY_MS - 1) / DAY_MS) as u64;

    // Group the month's requests into cells of tokens priced the same way. Each request has its
    // own prompt size, so a tier threshold is exact.
    let mut resolver = Resolver::new(book);
    let mut cells: BTreeMap<Key, Cell> = BTreeMap::new();
    let mut days_seen: BTreeSet<i64> = BTreeSet::new();
    for r in dataset
        .requests
        .iter()
        .filter(|r| r.time_ms >= start && r.time_ms < upto)
    {
        let (day, resolved) = resolver.lookup(r.time_ms, &r.model);
        let tier = match resolved {
            Resolved::Entry(index, _) => tier_of_prompt(&book.entries[index], r.context()),
            _ => TierUse::Base,
        };
        days_seen.insert(day);
        let cell = cells
            .entry(Key {
                day,
                model: r.model.clone(),
                speed: r.speed.clone(),
                geo: r.inference_geo.clone(),
                resolved,
                tier,
            })
            .or_default();
        cell.tokens.add(&request_tokens(r));
        if let Some(t) = r.thinking {
            cell.thinking_tokens += t;
            cell.thinking_requests += 1;
        }
    }

    let factor = book.eur_factor();
    let age = |as_of: &str| (input.now_ms - parse_date_ms(as_of).unwrap_or(0)).div_euclid(DAY_MS);
    let mut by_model: BTreeMap<&str, ModelAcc> = BTreeMap::new();
    let mut by_day: BTreeMap<i64, DayAcc> = BTreeMap::new();
    let mut unpriced: BTreeMap<(String, String), u64> = BTreeMap::new();
    let mut unmatched_any = false;
    let (mut stale, mut validity_unknown) = (false, false);
    for (key, cell) in &cells {
        let acc = by_model.entry(&key.model).or_default();
        let day = by_day.entry(key.day).or_default();
        let counts = class_counts(&cell.tokens);
        acc.requests += cell.tokens.requests;
        day.requests += cell.tokens.requests;
        day.tokens += cell.tokens.total();
        let label = if key.model.is_empty() {
            "(no model name)"
        } else {
            &key.model
        };
        let mut reasons: Vec<String> = Vec::new();
        match key.resolved {
            Resolved::NoEntry | Resolved::NotValid => {
                reasons.push(if key.resolved == Resolved::NoEntry {
                    "no price".to_owned()
                } else {
                    "no price valid on the days of use".to_owned()
                });
                for (i, c) in counts.iter().enumerate() {
                    acc.classes[i].tokens += c;
                    acc.classes[i].unpriced += c;
                }
                acc.thinking_tokens += cell.thinking_tokens;
                acc.thinking_requests += cell.thinking_requests;
                acc.thinking_unpriced |= cell.thinking_tokens > 0;
                day.unpriced = true;
            }
            Resolved::Entry(index, validity) => {
                let entry = &book.entries[index];
                stale |= !(0..=PRICE_STALE_DAYS).contains(&age(&entry.retrieved_at));
                validity_unknown |= validity == Validity::Unknown;
                let p = price(
                    entry,
                    &cell.tokens,
                    key.tier,
                    key.speed.as_deref(),
                    key.geo.as_deref(),
                );
                let parts = class_parts(&p.parts);
                for i in 0..5 {
                    acc.classes[i].tokens += counts[i];
                    if counts[i] > 0 && p.missing.contains(&CLASS_MISSING[i]) {
                        acc.classes[i].unpriced += counts[i];
                    } else {
                        acc.classes[i].native += parts[i];
                    }
                }
                day.native += p.native;
                day.priced_any |= p.priced_any;
                day.unpriced |= !p.missing.is_empty() || !p.unmatched.is_empty();
                if !p.missing.is_empty() {
                    reasons.push(format!("no price for {}", p.missing.join(", ")));
                }
                for u in &p.unmatched {
                    unmatched_any = true;
                    reasons.push(format!(
                        "no price modifier for {u}: priced at the standard rates"
                    ));
                }
                acc.thinking_tokens += cell.thinking_tokens;
                acc.thinking_requests += cell.thinking_requests;
                if cell.thinking_tokens > 0 {
                    let t = price(
                        entry,
                        &Tokens {
                            output: cell.thinking_tokens,
                            ..Tokens::default()
                        },
                        key.tier,
                        key.speed.as_deref(),
                        key.geo.as_deref(),
                    );
                    if t.missing.is_empty() {
                        acc.thinking_native += t.parts.output;
                    } else {
                        acc.thinking_unpriced = true;
                    }
                }
            }
        }
        if factor.is_none() && cell.tokens.total() > 0 {
            reasons.push(format!("no exchange rate from {} to EUR", book.currency));
        }
        for reason in reasons {
            *unpriced.entry((label.to_owned(), reason)).or_default() += cell.tokens.requests;
        }
    }
    stale |= !(0..=PRICE_STALE_DAYS).contains(&age(&book.retrieved_at));

    // Components: the classes summed over the models. A class with tokens and no price in any of
    // them is unknown, never 0.
    let to_eur = |native: f64| factor.map(|f| native * f);
    let component = |class: usize, accs: &[&ModelAcc]| -> (Component, Option<f64>) {
        let tokens: u64 = accs.iter().map(|a| a.classes[class].tokens).sum();
        let unpriced_tokens: u64 = accs.iter().map(|a| a.classes[class].unpriced).sum();
        let native: f64 = accs.iter().map(|a| a.classes[class].native).sum();
        let priced_tokens = tokens - unpriced_tokens;
        let eur = if tokens > 0 && (factor.is_none() || priced_tokens == 0) {
            None
        } else {
            to_eur(native)
        };
        let lower = unpriced_tokens > 0 || (unmatched_any && tokens > 0);
        (
            Component {
                class: CLASSES[class],
                tokens,
                unpriced_tokens,
                share_pct: None,
                amount: Amount::new(eur, lower, KIND_RECONSTRUCTED),
            },
            eur,
        )
    };
    let build = |accs: &[&ModelAcc]| -> (Vec<Component>, Amount) {
        let mut comps: Vec<Component> = Vec::new();
        let mut eurs: Vec<Option<f64>> = Vec::new();
        for class in 0..5 {
            let (c, e) = component(class, accs);
            comps.push(c);
            eurs.push(e);
        }
        let sum: f64 = comps.iter().filter_map(|c| c.amount.eur).sum();
        // A class without tokens is exactly 0; the total is unknown when tokens exist and none
        // of them could be priced.
        let any = comps.iter().all(|c| c.tokens == 0)
            || comps.iter().any(|c| c.tokens > 0 && c.amount.eur.is_some());
        let lower = comps
            .iter()
            .any(|c| c.amount.completeness != "exact" && c.tokens > 0);
        let total = Amount::new(any.then_some(sum), lower, KIND_RECONSTRUCTED);
        if let Some(t) = total.eur.filter(|t| *t > 0.0) {
            for c in &mut comps {
                c.share_pct = c.amount.eur.map(|e| round4(e / t * 100.0));
            }
        }
        (comps, total)
    };
    let all: Vec<&ModelAcc> = by_model.values().collect();
    let (components, total) = build(&all);
    let mut tokens_total = Tokens::default();
    for cell in cells.values() {
        tokens_total.add(&cell.tokens);
    }
    let requests = tokens_total.requests;
    let thinking_tokens: u64 = all.iter().map(|a| a.thinking_tokens).sum();
    let thinking_requests: u64 = all.iter().map(|a| a.thinking_requests).sum();
    let thinking_native: f64 = all.iter().map(|a| a.thinking_native).sum();
    let thinking_unpriced = all.iter().any(|a| a.thinking_unpriced);
    let output_unpriced = components[4].tokens > 0 && components[4].amount.eur.is_none();
    let thinking = Thinking {
        part_of: "output",
        requests_with_field: thinking_requests,
        requests,
        tokens: thinking_tokens,
        amount: Amount::new(
            if (factor.is_none() && thinking_tokens > 0) || (output_unpriced && thinking_tokens > 0)
            {
                None
            } else {
                to_eur(thinking_native)
            },
            thinking_unpriced || thinking_requests < requests,
            KIND_RECONSTRUCTED,
        ),
    };
    let mut models: Vec<ModelCost> = by_model
        .iter()
        .map(|(model, acc)| {
            let (components, amount) = build(&[acc]);
            let tokens: u64 = components.iter().map(|c| c.tokens).sum();
            ModelCost {
                model: if model.is_empty() {
                    "(no model name)".to_owned()
                } else {
                    (*model).to_owned()
                },
                requests: acc.requests,
                total_tokens: tokens,
                components,
                amount,
            }
        })
        .collect();
    models.sort_by(|a, b| {
        b.total_tokens
            .cmp(&a.total_tokens)
            .then(a.model.cmp(&b.model))
    });
    let unpriced: Vec<Unpriced> = unpriced
        .into_iter()
        .map(|((model, reason), requests)| Unpriced {
            model,
            requests,
            reason,
        })
        .collect();

    let priced = Priced { book, factor };
    let all_days = |_: i64| true;
    let day_value = |days: &dyn Fn(i64) -> bool| -> (Option<f64>, bool) {
        let (mut native, mut any, mut lower) = (0.0, false, false);
        for (_, d) in by_day.iter().filter(|(n, _)| days(**n)) {
            native += d.native;
            any |= d.priced_any;
            lower |= d.unpriced;
        }
        match factor {
            Some(f) if any || !lower => (Some(native * f), lower),
            _ => (None, lower),
        }
    };

    // Plans.
    let tool = input.tool;
    let declarations = &input.config.declarations;
    let segments = plans::segments(declarations, tool, input.year, input.month, elapsed_whole);
    let extras = plans::extras_in(declarations, tool, input.year, input.month, elapsed_whole);
    let in_segment = |s: &plans::Segment| {
        let (a, b) = (
            parse_date_ms(&s.from).unwrap_or(0).div_euclid(DAY_MS),
            parse_date_ms(&s.to).unwrap_or(0).div_euclid(DAY_MS),
        );
        move |n: i64| a <= n && n <= b
    };
    let plan_days: u64 = segments.iter().map(|s| s.days).sum();
    let on_plan = |n: i64| segments.iter().any(|s| in_segment(s)(n));
    let plans_section = if segments.is_empty() {
        PlanSection {
            available: false,
            reason: Some(format!(
                "no [[plan]] for {tool} holds a day of {:04}-{:02} in agentmeter.toml",
                input.year, input.month
            )),
            meaning: PLAN_MEANING,
            days_with_plan: 0,
            days_without_plan: elapsed_whole,
            segments: Vec::new(),
            extras: Vec::new(),
            declared: None,
            on_plan_days: None,
            outside_plan_days: None,
        }
    } else {
        let rows: Vec<SegmentRow> = segments
            .iter()
            .map(|s| {
                let plan = &declarations.plans[s.plan];
                let (eur, lower) = day_value(&in_segment(s));
                SegmentRow {
                    plan: plan.name.clone(),
                    from: s.from.clone(),
                    to: s.to.clone(),
                    days: s.days,
                    monthly_price: plan.monthly_price,
                    currency: plan.currency.clone(),
                    fx_rate: plan.fx_rate,
                    declared: Amount::new(Some(s.declared_eur), false, KIND_DECLARED),
                    equivalent: Amount::new(eur, lower, KIND_EQUIVALENT),
                    equivalent_pct_of_declared: eur
                        .filter(|_| s.declared_eur > 0.0)
                        .map(|e| round4(e / s.declared_eur * 100.0)),
                }
            })
            .collect();
        let extra_rows: Vec<ExtraRow> = extras
            .iter()
            .map(|e| ExtraRow {
                date: e.date.clone(),
                label: e.label.clone(),
                price: e.price,
                currency: e.currency.clone(),
                declared: Amount::new(Some(e.eur), false, KIND_DECLARED),
            })
            .collect();
        let declared: f64 = segments.iter().map(|s| s.declared_eur).sum::<f64>()
            + extras.iter().map(|e| e.eur).sum::<f64>();
        let (on, on_lower) = day_value(&on_plan);
        let (off, off_lower) = day_value(&|n| !on_plan(n));
        PlanSection {
            available: true,
            reason: None,
            meaning: PLAN_MEANING,
            days_with_plan: plan_days,
            days_without_plan: elapsed_whole - plan_days,
            segments: rows,
            extras: extra_rows,
            declared: Some(Amount::new(Some(declared), false, KIND_DECLARED)),
            on_plan_days: Some(Amount::new(on, on_lower, KIND_EQUIVALENT)),
            outside_plan_days: Some(Amount::new(off, off_lower, KIND_RECONSTRUCTED)),
        }
    };

    // Cache sensitivity.
    let prompt_tokens = tokens_total.fresh
        + tokens_total.cache_read
        + tokens_total.cache_write_5m
        + tokens_total.cache_write_1h;
    let observed_rate = (prompt_tokens > 0)
        .then(|| round4(tokens_total.cache_read as f64 / prompt_tokens as f64 * 100.0));
    let (observed_eur, observed_lower) = priced.cost(&cells, None, &all_days);
    let observed = Amount::new(observed_eur, observed_lower, KIND_RECONSTRUCTED);
    let sensitivity_assumptions = vec![
        "Every request keeps its prompt size and its output; only the split of the prompt between cache reads and everything else changes.".to_owned(),
        "The tokens that are not read from the cache stay split between fresh input and cache writes (5 min, 1 h) as observed for the same model and day; where none were observed they count as fresh input.".to_owned(),
        "The hit rate applies to every model and day alike.".to_owned(),
        "Prices are those of the price book; a hit rate is not independent of how you work, so a row is a calculation, not a forecast.".to_owned(),
    ];
    let scenarios: Vec<SensitivityRow> = input
        .hit_levels
        .iter()
        .map(|pct| {
            let (eur, lower) = priced.cost(&cells, Some(*pct), &all_days);
            let lower = lower || observed_lower;
            SensitivityRow {
                hit_rate_pct: *pct,
                read_tokens: (prompt_tokens as u128 * u128::from(*pct) / 100) as u64,
                delta_vs_observed_eur: eur.zip(observed_eur).map(|(a, b)| round8(a - b)),
                amount: Amount::new(eur, lower, KIND_SCENARIO),
            }
        })
        .collect();
    let sensitivity = if prompt_tokens == 0 {
        CacheSensitivity {
            available: false,
            reason: Some("no requests with a prompt in this month".to_owned()),
            prompt_tokens,
            observed_hit_rate_pct: None,
            observed,
            scenarios: Vec::new(),
            assumptions: sensitivity_assumptions,
            reading: Reading {
                observation: "No usage in this month.".to_owned(),
                interpretation: "Nothing to vary.".to_owned(),
                hypothesis: None,
            },
        }
    } else {
        let rate = observed_rate.unwrap_or(0.0);
        let first = scenarios.first();
        let last = scenarios.last();
        let spoken = |r: Option<&SensitivityRow>| {
            r.and_then(|r| {
                r.amount
                    .eur
                    .map(|e| format!("{} % -> {}", r.hit_rate_pct, eur_text(e)))
            })
            .unwrap_or_else(|| "unknown".to_owned())
        };
        CacheSensitivity {
            available: true,
            reason: None,
            prompt_tokens,
            observed_hit_rate_pct: observed_rate,
            reading: Reading {
                observation: format!(
                    "{rate:.1} % of the prompt tokens were cache reads; reconstructed cost {}{}.",
                    if observed.completeness == "lower_bound" { "at least " } else { "" },
                    observed.eur.map_or("unknown".to_owned(), eur_text)
                ),
                interpretation: format!(
                    "Scenario rows ({} .. {}) show the same prompt tokens at other hit rates. They are calculations with the assumptions listed, not predictions.",
                    spoken(first),
                    spoken(last)
                ),
                hypothesis: Some(Hypothesis {
                    statement: "A higher cache hit rate lowers the cost per prompt token by about the difference between the rows.".to_owned(),
                    test: "Change one thing that should raise the hit rate (see the cache-rebuild finding), then compare the cost per million prompt tokens of the periods with --compare.".to_owned(),
                    falsified_if: "the cost per million prompt tokens does not fall by roughly the shown difference once the observed hit rate has risen".to_owned(),
                }),
            },
            observed,
            scenarios,
            assumptions: sensitivity_assumptions,
        }
    };

    // Break-even.
    let break_even = break_even(
        &plans_section,
        &segments,
        &PlanDays {
            days: &by_day,
            on_plan: &on_plan,
        },
        &priced,
        &cells,
        input.hit_levels,
        days_in_month,
    );

    // Model switches.
    let model_switches = model_switches(dataset, book, start, upto, factor);

    let reconciliation = reconcile::run(dataset, book);

    // What cannot be determined.
    let mut not_determinable = vec![
        NotDeterminable {
            topic: "plan quota",
            reason: "The usage limits of a plan are not stored in the logs; nothing here says what a plan allows or what is left of it.".to_owned(),
        },
        NotDeterminable {
            topic: "what you paid",
            reason: "No invoice or usage export is read; amounts you paid are only what you declare in agentmeter.toml.".to_owned(),
        },
        NotDeterminable {
            topic: "discounts and contracts",
            reason: "Batch, priority and enterprise prices, credits and discounts are not in the logs; the book lists one price per class.".to_owned(),
        },
    ];
    if segments.is_empty() {
        not_determinable.push(NotDeterminable {
            topic: "plan history",
            reason: format!(
                "no plan declared for {tool} in this month, so no declared cost and no break-even"
            ),
        });
    } else {
        not_determinable.push(NotDeterminable {
            topic: "access type",
            reason: "The log does not say whether a request ran under a subscription or with an API key. The cache lifetime differs (a subscription's main conversation writes 1 h, API access 5 min by default), so the cost of the same work through the API may differ from the equivalent shown.".to_owned(),
        });
    }
    if !unpriced.is_empty() {
        let mut names: Vec<&str> = unpriced.iter().map(|u| u.model.as_str()).collect();
        names.dedup();
        not_determinable.push(NotDeterminable {
            topic: "unpriced usage",
            reason: format!(
                "no price (or no price for a token class) for: {}; the totals are lower bounds",
                names.join(", ")
            ),
        });
    }
    if validity_unknown {
        not_determinable.push(NotDeterminable {
            topic: "price on the day of use",
            reason: "A price used names no validity window: it is the price of the day it was read, not necessarily of the day of use.".to_owned(),
        });
    }
    if factor.is_none() && requests > 0 {
        not_determinable.push(NotDeterminable {
            topic: "amounts in EUR",
            reason: format!(
                "the prices are in {} and no exchange rate is stored: nothing can be shown in EUR",
                book.currency
            ),
        });
    }
    if dataset.stats.web_search_requests > 0 {
        not_determinable.push(NotDeterminable {
            topic: "web searches",
            reason: format!(
                "{} web searches are counted in the logs and not priced",
                dataset.stats.web_search_requests
            ),
        });
    }
    if thinking_requests < requests && requests > 0 {
        not_determinable.push(NotDeterminable {
            topic: "thinking tokens",
            reason: format!(
                "{} of {} requests record thinking tokens; the thinking part of the output is a lower bound",
                thinking_requests, requests
            ),
        });
    }
    let elapsed_without = elapsed_whole - days_seen.len() as u64;
    if elapsed_without > 0 {
        not_determinable.push(NotDeterminable {
            topic: "days without requests",
            reason: format!(
                "{elapsed_without} of {elapsed_whole} days have no request in the logs; a pause and deleted logs look the same, and the daily file is not read here"
            ),
        });
    }
    if reconciliation.available {
        // Nothing missing.
    } else if let Some(reason) = &reconciliation.reason {
        not_determinable.push(NotDeterminable {
            topic: "comparison with the tool's own cost",
            reason: reason.clone(),
        });
    }

    let prices = Prices {
        as_of: book.retrieved_at.clone(),
        source: book.source.clone(),
        age_days: age(&book.retrieved_at),
        stale_after_days: PRICE_STALE_DAYS,
        stale,
        snapshot_id: book.snapshot_id.clone(),
        sha256: book.sha256.clone(),
        currency: book.currency.clone(),
        fx: book.fx.clone(),
        validity_unknown,
    };
    EconomicsReport {
        month: format!("{:04}-{:02}", input.year, input.month),
        state: if in_progress {
            "in_progress"
        } else {
            "complete"
        },
        days_in_month,
        notice: NOTICE,
        prices,
        coverage: Coverage {
            days_elapsed: elapsed_whole,
            days_with_requests: elapsed_whole - elapsed_without,
            days_without_requests: elapsed_without,
        },
        reconstruction: Reconstruction {
            requests,
            total_tokens: tokens_total.total(),
            tokens: tokens_total,
            total,
            components,
            thinking,
            unpriced,
            models,
        },
        plans: plans_section,
        break_even,
        cache_sensitivity: sensitivity,
        model_switches,
        reconciliation,
        not_determinable,
    }
}

const PLAN_MEANING: &str = "`declared` is what you state you pay, prorated by day from the plan prices in agentmeter.toml; it is not read from a bill. `on_plan_days` is the API list-price equivalent of the usage on those days: what the tokens are worth at list prices, not what you paid and not a saving.";

pub fn eur_text(v: f64) -> String {
    if v < 1.0 {
        format!("€{v:.4}")
    } else {
        format!("€{v:.2}")
    }
}

struct PlanDays<'a> {
    days: &'a BTreeMap<i64, DayAcc>,
    on_plan: &'a dyn Fn(i64) -> bool,
}

#[allow(clippy::too_many_arguments)]
fn break_even(
    section: &PlanSection,
    segments: &[plans::Segment],
    plan_days: &PlanDays,
    priced: &Priced,
    cells: &BTreeMap<Key, Cell>,
    levels: &[u32],
    days_in_month: u64,
) -> BreakEven {
    let assumptions = vec![
        "Usage and cache behaviour are taken as logged. Under a subscription the main conversation caches for 1 h, with an API key the default is 5 min, so the same work through the API can cost more or less than the equivalent shown.".to_owned(),
        "Prices are those of the price book, per class and request; discounts, batch and priority prices are not modelled.".to_owned(),
        "Each day costs the monthly price of the plan declared for it divided by the days of that calendar month (UTC); billing cycles, refunds and taxes are not modelled. Extras you declared count on their day.".to_owned(),
        "Only days a declared plan holds are compared; days without a plan are in neither side.".to_owned(),
        "The range varies only the cache hit rate; tokenizer, model choice and your behaviour are not varied.".to_owned(),
        "The break-even figures assume every active day looks like the average active day observed.".to_owned(),
    ];
    let range_basis = format!(
        "the equivalent value at the observed cache hit rate and at the hit rate levels {} % (--cache-hit); the low and the high of every figure come from these",
        levels
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(", ")
    );
    let unavailable = |reason: String| BreakEven {
        available: false,
        reason: Some(reason),
        plan_days: 0,
        active_days: 0,
        declared: None,
        effective_monthly: None,
        equivalent: None,
        equivalent_pct_of_declared: None,
        break_even_active_days: None,
        break_even_million_tokens: None,
        reached_within_month: None,
        range_basis: range_basis.clone(),
        assumptions: assumptions.clone(),
        quota: QUOTA_NOT_LOCAL,
        reading: Reading {
            observation: "No break-even: nothing to compare.".to_owned(),
            interpretation: QUOTA_NOT_LOCAL.to_owned(),
            hypothesis: None,
        },
    };
    let (Some(declared), true) = (section.declared.as_ref(), section.available) else {
        return unavailable(
            section
                .reason
                .clone()
                .unwrap_or_else(|| "no plan declared".to_owned()),
        );
    };
    let plan_day_count = section.days_with_plan;
    let prorated: f64 = segments.iter().map(|s| s.declared_eur).sum();
    let effective = prorated / plan_day_count as f64 * days_in_month as f64;
    let active: Vec<(&i64, &DayAcc)> = plan_days
        .days
        .iter()
        .filter(|(n, d)| (plan_days.on_plan)(**n) && d.requests > 0)
        .collect();
    let active_days = active.len() as u64;
    let tokens: u64 = active.iter().map(|(_, d)| d.tokens).sum();
    // The equivalent at the observed rate and at each level, on the plan days.
    let (observed, observed_lower) = priced.cost(cells, None, plan_days.on_plan);
    let mut values: Vec<Option<f64>> = vec![observed];
    let mut lower = observed_lower;
    for pct in levels {
        let (v, l) = priced.cost(cells, Some(*pct), plan_days.on_plan);
        values.push(v);
        lower |= l;
    }
    let known: Vec<f64> = values.iter().flatten().copied().collect();
    let (low, high) = (
        known.iter().copied().fold(f64::INFINITY, f64::min),
        known.iter().copied().fold(f64::NEG_INFINITY, f64::max),
    );
    let have = !known.is_empty();
    if !have {
        return unavailable("the usage on the plan days could not be priced".to_owned());
    }
    let pct_of = |v: f64| {
        declared
            .eur
            .filter(|d| *d > 0.0)
            .map(|d| round4(v / d * 100.0))
    };
    let figure = |f: &dyn Fn(f64) -> Option<f64>| {
        let (a, b) = (f(low), f(high));
        Figure {
            value: observed.and_then(f),
            low: a.zip(b).map(|(x, y)| x.min(y)),
            high: a.zip(b).map(|(x, y)| x.max(y)),
        }
    };
    let per_day =
        |v: f64| (active_days > 0 && v > 0.0).then(|| effective / (v / active_days as f64));
    let per_mtok =
        |v: f64| (tokens > 0 && v > 0.0).then(|| effective / (v / (tokens as f64 / 1_000_000.0)));
    let days_figure = figure(&per_day);
    let reached = days_figure.value.map(|d| d <= days_in_month as f64);
    let eq = Equivalent {
        eur: observed.map(round8),
        low_eur: Some(round8(low)),
        high_eur: Some(round8(high)),
        kind: KIND_EQUIVALENT,
        completeness: if lower { "lower_bound" } else { "exact" },
    };
    let pct_figure = figure(&pct_of);
    let describe = |v: Option<f64>| v.map_or("unknown".to_owned(), eur_text);
    let reading = Reading {
        observation: format!(
            "On {plan_day_count} plan days ({active_days} with requests) the logged tokens are worth {} at list prices (range {} to {} over the cache hit rates); the plan cost you declared for these days is {}.",
            describe(eq.eur),
            describe(eq.low_eur),
            describe(eq.high_eur),
            describe(declared.eur)
        ),
        interpretation: format!(
            "That is {} of the declared cost (range {} to {}). The equivalent is a value at list prices: not a payment, not what an API bill would have been, and not a saving. {QUOTA_NOT_LOCAL}",
            pct_figure.value.map_or("unknown".to_owned(), |v| format!("{v:.0} %")),
            pct_figure.low.map_or("unknown".to_owned(), |v| format!("{v:.0} %")),
            pct_figure.high.map_or("unknown".to_owned(), |v| format!("{v:.0} %"))
        ),
        hypothesis: Some(Hypothesis {
            statement: "The next months look like this one, so these ranges carry over.".to_owned(),
            test: "Run --economics for the following months and compare the equivalent per active day.".to_owned(),
            falsified_if: "the equivalent per active day of a later month lies outside the range shown here".to_owned(),
        }),
    };
    BreakEven {
        available: true,
        reason: None,
        plan_days: plan_day_count,
        active_days,
        declared: Some(declared.clone()),
        effective_monthly: Some(Amount::new(Some(effective), false, KIND_DECLARED)),
        equivalent: Some(eq),
        equivalent_pct_of_declared: Some(pct_figure),
        break_even_active_days: Some(days_figure),
        break_even_million_tokens: Some(figure(&per_mtok)),
        reached_within_month: reached,
        range_basis,
        assumptions,
        quota: QUOTA_NOT_LOCAL,
        reading,
    }
}

fn model_switches(
    dataset: &Dataset,
    book: &PriceBook,
    start: i64,
    upto: i64,
    factor: Option<f64>,
) -> ModelSwitches {
    let min_write = crate::findings::REBUILD_MIN_WRITE_TOKENS;
    let mut streams: BTreeMap<usize, Vec<&Request>> = BTreeMap::new();
    for r in &dataset.requests {
        streams.entry(r.source).or_default().push(r);
    }
    let mut resolver = Resolver::new(book);
    #[derive(Default)]
    struct Sum {
        switches: u64,
        write_tokens: u64,
        native: f64,
        any: bool,
        lower: bool,
    }
    let (mut all, mut sized) = (Sum::default(), Sum::default());
    let mut pairs: BTreeMap<(String, String), Sum> = BTreeMap::new();
    let (mut with_write, mut rebuild_sized) = (0u64, 0u64);
    for stream in streams.values_mut() {
        stream.sort_by_key(|r| r.time_ms);
        for pair in stream.windows(2) {
            let (prev, cur) = (pair[0], pair[1]);
            if prev.model.is_empty()
                || cur.model.is_empty()
                || prev.model == cur.model
                || cur.time_ms < start
                || cur.time_ms >= upto
            {
                continue;
            }
            let write = cur.cache_write();
            let (_, resolved) = resolver.lookup(cur.time_ms, &cur.model);
            let writes = Tokens {
                cache_write_5m: cur.cache_write_5m,
                cache_write_1h: cur.cache_write_1h,
                ..Tokens::default()
            };
            let (native, any, lower) = match resolved {
                Resolved::Entry(index, _) => {
                    let entry = &book.entries[index];
                    let p = price(
                        entry,
                        &writes,
                        tier_of_prompt(entry, cur.context()),
                        cur.speed.as_deref(),
                        cur.inference_geo.as_deref(),
                    );
                    (
                        p.native,
                        p.priced_any,
                        !p.missing.is_empty() || !p.unmatched.is_empty(),
                    )
                }
                _ => (0.0, false, write > 0),
            };
            let add = |s: &mut Sum| {
                s.switches += 1;
                s.write_tokens += write;
                s.native += native;
                s.any |= any;
                s.lower |= lower;
            };
            add(&mut all);
            add(pairs
                .entry((prev.model.clone(), cur.model.clone()))
                .or_default());
            if write > 0 {
                with_write += 1;
            }
            if write >= min_write {
                rebuild_sized += 1;
                add(&mut sized);
            }
        }
    }
    let amount = |s: &Sum| {
        let eur = match factor {
            Some(f) if s.any || !s.lower => Some(s.native * f),
            _ => None,
        };
        Amount::new(eur, s.lower, KIND_RECONSTRUCTED)
    };
    let mut rows: Vec<SwitchPair> = pairs
        .iter()
        .map(|((from, to), s)| SwitchPair {
            from: from.clone(),
            to: to.clone(),
            switches: s.switches,
            write_tokens: s.write_tokens,
            amount: amount(s),
        })
        .collect();
    rows.sort_by(|a, b| {
        b.amount
            .eur
            .partial_cmp(&a.amount.eur)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(b.switches.cmp(&a.switches))
            .then(a.from.cmp(&b.from))
            .then(a.to.cmp(&b.to))
    });
    rows.truncate(10);
    let observed = amount(&all);
    let sized_amount = amount(&sized);
    let reading = Reading {
        observation: format!(
            "{} model switches in one log file; {} of them were followed by a cache write, {} by a write of {}+ tokens. The writes of the first request after each switch cost {}{}.",
            all.switches,
            with_write,
            rebuild_sized,
            min_write,
            if observed.completeness == "lower_bound" { "at least " } else { "" },
            observed.eur.map_or("unknown".to_owned(), eur_text),
        ),
        interpretation: "A switch needs the new model's own cache, so the first request writes the context again. These are the writes' cost, not the value of the switch: a switch can be right. Part of such a write is new content that would have been written anyway, so the figure is an upper reading of the rebuild.".to_owned(),
        hypothesis: Some(Hypothesis {
            statement: "Fewer switches inside one session mean fewer large cache writes.".to_owned(),
            test: "Compare the number of rebuild-sized switches and their cost between two periods with --compare.".to_owned(),
            falsified_if: "periods with fewer switches show no fewer rebuild-sized cache writes".to_owned(),
        }),
    };
    ModelSwitches {
        available: !dataset.requests.is_empty(),
        reason: dataset
            .requests
            .is_empty()
            .then(|| "no requests in the logs".to_owned()),
        switches: all.switches,
        with_cache_write: with_write,
        rebuild_sized,
        rebuild_min_write_tokens: min_write,
        write_tokens: all.write_tokens,
        observed,
        rebuild_sized_cost: sized_amount,
        pairs: rows,
        reading,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn break_even() -> BreakEven {
        let figure = Figure {
            value: Some(1.0),
            low: Some(0.5),
            high: Some(2.0),
        };
        BreakEven {
            available: true,
            reason: None,
            plan_days: 30,
            active_days: 3,
            declared: Some(Amount::new(Some(60.0), false, "declared")),
            effective_monthly: Some(Amount::new(Some(60.0), false, "declared")),
            equivalent: Some(Equivalent {
                eur: Some(1.0),
                low_eur: Some(0.5),
                high_eur: Some(2.0),
                kind: "list_price_equivalent",
                completeness: "exact",
            }),
            equivalent_pct_of_declared: Some(figure),
            break_even_active_days: None,
            break_even_million_tokens: None,
            reached_within_month: Some(false),
            range_basis: "the cache hit rate".to_owned(),
            assumptions: vec!["an assumption".to_owned()],
            quota: QUOTA_NOT_LOCAL,
            reading: Reading {
                observation: String::new(),
                interpretation: String::new(),
                hypothesis: None,
            },
        }
    }

    #[test]
    fn a_break_even_without_range_assumptions_or_the_quota_sentence_is_an_error() {
        assert!(break_even().check().is_ok());

        let mut b = break_even();
        b.assumptions.clear();
        assert!(b.check().unwrap_err().contains("assumptions"));

        let mut b = break_even();
        b.quota = "";
        assert!(b.check().unwrap_err().contains("quota sentence"));

        let mut b = break_even();
        b.range_basis = " ".to_owned();
        assert!(b.check().unwrap_err().contains("range"));

        let mut b = break_even();
        b.equivalent.as_mut().unwrap().high_eur = None;
        assert!(b.check().unwrap_err().contains("range"));

        let mut b = break_even();
        b.equivalent_pct_of_declared = None;
        assert!(b.check().unwrap_err().contains("range"));

        // Without figures the sentence and the assumptions are still required.
        let mut b = break_even();
        b.available = false;
        b.equivalent = None;
        assert!(b.check().is_ok());
        b.assumptions.clear();
        assert!(b.check().is_err());
    }

    #[test]
    fn a_hit_rate_keeps_the_prompt_and_the_output_and_splits_the_rest_as_observed() {
        let t = Tokens {
            fresh: 100,
            cache_read: 600,
            cache_write_5m: 200,
            cache_write_1h: 100,
            output: 77,
            requests: 2,
        };
        // 1,000 prompt tokens; at 90 % 900 are reads and the 100 others split 100:200:100.
        let r = reshape(&t, 90);
        assert_eq!(r.cache_read, 900);
        assert_eq!((r.fresh, r.cache_write_5m, r.cache_write_1h), (25, 50, 25));
        assert_eq!((r.output, r.requests), (77, 2));
        let sum = |t: &Tokens| t.fresh + t.cache_read + t.cache_write_5m + t.cache_write_1h;
        assert_eq!(sum(&r), sum(&t));
        // Nothing observed outside the reads: all of the rest is fresh input.
        let reads = Tokens {
            cache_read: 1000,
            ..Tokens::default()
        };
        let r = reshape(&reads, 50);
        assert_eq!((r.cache_read, r.fresh), (500, 500));
        // Rounding never loses a token.
        let odd = Tokens {
            fresh: 3,
            cache_write_5m: 3,
            cache_write_1h: 3,
            cache_read: 1,
            ..Tokens::default()
        };
        assert_eq!(sum(&reshape(&odd, 33)), 10);
    }

    #[test]
    fn a_missing_price_is_unknown_or_a_lower_bound_never_zero() {
        let unknown = Amount::new(None, true, "reconstructed");
        assert_eq!((unknown.eur, unknown.completeness), (None, "unknown"));
        let partial = Amount::new(Some(1.5), true, "reconstructed");
        assert_eq!(partial.completeness, "lower_bound");
        assert_eq!(
            Amount::new(Some(1.5), false, "scenario").completeness,
            "exact"
        );
    }
}
