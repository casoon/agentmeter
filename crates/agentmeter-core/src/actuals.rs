//! `--actuals`: what the user paid, read from a file, set beside what the logs reconstruct.
//!
//! The paid amounts come only from files the user gives (`kind: paid`, with the file name and its
//! SHA-256 as the origin); nothing is fetched and nothing is computed into them. They are shown next
//! to the reconstruction (the tokens of the logs times the price book, `kind: reconstructed`) and to
//! the plan figures of `--economics`, and are never mixed or added. A deviation is only stated
//! where both sides are there; its possible causes are hypotheses with a test and a refutation,
//! never facts, and the reconstruction is never corrected towards the paid amount.
//!
//! Two formats are read: the own one (`agentmeter-actuals`, version 1) and the response of
//! Anthropic's cost report (`GET /v1/organizations/cost_report`), whose schema is documented.
//! This module has no I/O.

use crate::budget::Unpriced;
use crate::daily::Tokens;
use crate::economics::{
    Amount, Hypothesis, KIND_RECONSTRUCTED, Resolved, Resolver, month_start, request_tokens,
};
use crate::model::Request;
use crate::price_snapshot::sha256_hex;
use crate::prices::{Fx, PriceBook, TierUse, price, tier_of_prompt};
use crate::time::{DAY_MS, format_day, parse_date_ms, parse_iso_ms};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const KIND_PAID: &str = "paid";
pub const FORMAT_OWN: &str = "agentmeter-actuals";
pub const FORMAT_ANTHROPIC: &str = "anthropic-cost-report";

pub const NOTICE: &str = "Paid amounts are what the files you gave state (kind `paid`); the reconstruction is the \
     tokens in the local logs times your price book (kind `reconstructed`). They are shown side by \
     side and never added or mixed, and the reconstruction is never corrected towards the paid amount. \
     Causes named for a deviation are hypotheses to test, not findings. Nothing is a recommendation, \
     tax advice or an accounting record. No network was used; the files were only read.";

/// A reconstruction within this share of the paid basis is not called a deviation. Uncalibrated.
pub const TOLERANCE_PCT: f64 = 2.0;

/// The sums of the items of an entry are compared to the total within this much of the currency.
const ITEM_TOLERANCE: f64 = 0.005;

fn round8(v: f64) -> f64 {
    // `+ 0.0` turns a negative zero into 0.
    (v * 1e8).round() / 1e8 + 0.0
}

fn round4(v: f64) -> f64 {
    (v * 1e4).round() / 1e4
}

// ---- reading files ----

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub model: Option<String>,
    pub cost_type: Option<String>,
    pub amount: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub month: (i64, i64),
    pub provider: String,
    pub currency: String,
    pub total: f64,
    pub usage: Option<f64>,
    pub discount: Option<f64>,
    pub fees: Option<f64>,
    pub tax: Option<f64>,
    pub models: Vec<String>,
    pub lines: Vec<Line>,
    /// Day numbers (days since the epoch) the entry covers; `None` = the whole month.
    pub days: Option<BTreeSet<i64>>,
    /// `statement` (as the user states it) or `api_cost_report`.
    pub evidence: &'static str,
    pub note: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Loaded {
    /// The file name without its directory: the output must not depend on where the file is.
    pub file: String,
    pub sha256: String,
    pub bytes: usize,
    pub format: &'static str,
    pub source: String,
    pub fx: Option<Fx>,
    pub entries: Vec<Entry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OwnFile {
    format: String,
    version: u32,
    source: String,
    currency: Option<String>,
    fx: Option<Fx>,
    entries: Vec<OwnEntry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OwnEntry {
    kind: String,
    month: String,
    provider: String,
    currency: Option<String>,
    total: f64,
    usage: Option<f64>,
    discount: Option<f64>,
    fees: Option<f64>,
    tax: Option<f64>,
    models: Option<Vec<String>>,
    lines: Option<Vec<OwnLine>>,
    note: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OwnLine {
    model: Option<String>,
    cost_type: Option<String>,
    amount: f64,
}

#[derive(Deserialize)]
struct CostReport {
    data: Vec<Bucket>,
}

#[derive(Deserialize)]
struct Bucket {
    starting_at: String,
    ending_at: String,
    results: Vec<CostResult>,
}

#[derive(Deserialize)]
struct CostResult {
    amount: String,
    currency: String,
    #[serde(default)]
    cost_type: Option<String>,
    #[serde(default)]
    model: Option<String>,
}

fn currency_code(text: &str, what: &str) -> Result<String, String> {
    let code = text.trim().to_ascii_uppercase();
    if code.len() == 3 && code.bytes().all(|b| b.is_ascii_uppercase()) {
        Ok(code)
    } else {
        Err(format!("{what} `{text}` is not a currency code like EUR"))
    }
}

fn money(v: f64, what: &str) -> Result<f64, String> {
    if v.is_finite() && v >= 0.0 {
        Ok(v)
    } else {
        Err(format!("{what} must be a number of 0 or more"))
    }
}

fn check_fx(fx: &Fx) -> Result<(), String> {
    if !fx.rate.is_finite() || fx.rate <= 0.0 {
        return Err("fx rate must be above 0".to_owned());
    }
    if parse_date_ms(&fx.date).is_none() {
        return Err(format!(
            "fx date `{}` is not a date like 2026-12-01",
            fx.date
        ));
    }
    if fx.source.trim().is_empty() {
        return Err("fx needs a source".to_owned());
    }
    currency_code(&fx.from, "fx from")?;
    currency_code(&fx.to, "fx to")?;
    if fx.from == fx.to {
        return Err("fx must turn one currency into another".to_owned());
    }
    Ok(())
}

fn own_entry(e: OwnEntry, file_currency: Option<&str>, index: usize) -> Result<Entry, String> {
    let at = |m: &str| format!("entry {}: {m}", index + 1);
    if e.kind != KIND_PAID {
        return Err(at(&format!(
            "kind is `{}`; only `paid` is read (an estimate does not belong in this file)",
            e.kind
        )));
    }
    let month = crate::budget::parse_month(&e.month)
        .ok_or_else(|| at(&format!("month `{}` is not like 2026-11", e.month)))?;
    if e.provider.trim().is_empty() {
        return Err(at("provider is empty"));
    }
    let currency = match (e.currency.as_deref(), file_currency) {
        (Some(c), _) | (None, Some(c)) => currency_code(c, "currency").map_err(|m| at(&m))?,
        (None, None) => return Err(at("currency is missing (in the entry or the file)")),
    };
    let total = money(e.total, "total").map_err(|m| at(&m))?;
    let item = |v: Option<f64>, name: &str| v.map(|v| money(v, name)).transpose();
    let usage = item(e.usage, "usage").map_err(|m| at(&m))?;
    let discount = item(e.discount, "discount").map_err(|m| at(&m))?;
    let fees = item(e.fees, "fees").map_err(|m| at(&m))?;
    let tax = item(e.tax, "tax").map_err(|m| at(&m))?;
    if let (Some(u), Some(d), Some(f), Some(t)) = (usage, discount, fees, tax)
        && (u - d + f + t - total).abs() > ITEM_TOLERANCE
    {
        return Err(at(&format!(
            "usage {u} - discount {d} + fees {f} + tax {t} is {}, not the total {total}",
            u - d + f + t
        )));
    }
    let mut lines = Vec::new();
    for (i, l) in e.lines.unwrap_or_default().into_iter().enumerate() {
        let amount =
            money(l.amount, "a line amount").map_err(|m| at(&format!("line {}: {m}", i + 1)))?;
        if l.model.as_deref().is_some_and(|m| m.trim().is_empty()) {
            return Err(at(&format!("line {}: model is empty", i + 1)));
        }
        lines.push(Line {
            model: l.model,
            cost_type: l.cost_type,
            amount,
        });
    }
    let models = e.models.unwrap_or_default();
    if models.iter().any(|m| m.trim().is_empty()) {
        return Err(at("a model name is empty"));
    }
    Ok(Entry {
        month,
        provider: e.provider.trim().to_owned(),
        currency,
        total,
        usage,
        discount,
        fees,
        tax,
        models,
        lines,
        days: None,
        evidence: "statement",
        note: e.note,
    })
}

fn parse_own(text: &str) -> Result<(String, Option<Fx>, Vec<Entry>), String> {
    let file: OwnFile = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if file.format != FORMAT_OWN {
        return Err(format!("format is `{}`, not `{FORMAT_OWN}`", file.format));
    }
    if file.version != 1 {
        return Err(format!(
            "version {} is not supported (only 1)",
            file.version
        ));
    }
    if file.source.trim().is_empty() {
        return Err("source is empty: say where the figures come from".to_owned());
    }
    let currency = file
        .currency
        .as_deref()
        .map(|c| currency_code(c, "currency"))
        .transpose()?;
    if let Some(fx) = &file.fx {
        check_fx(fx)?;
    }
    if file.entries.is_empty() {
        return Err("entries is empty".to_owned());
    }
    let entries = file
        .entries
        .into_iter()
        .enumerate()
        .map(|(i, e)| own_entry(e, currency.as_deref(), i))
        .collect::<Result<Vec<_>, _>>()?;
    Ok((file.source, file.fx, entries))
}

/// The cost report of Anthropic: one entry per month, from daily buckets in UTC. `amount` is a
/// decimal string in the lowest unit (cents) of `currency`.
fn parse_anthropic(text: &str) -> Result<(String, Option<Fx>, Vec<Entry>), String> {
    let report: CostReport = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if report.data.is_empty() {
        return Err("the report holds no bucket".to_owned());
    }
    let mut months: BTreeMap<(i64, i64), Entry> = BTreeMap::new();
    let mut seen: BTreeSet<i64> = BTreeSet::new();
    for bucket in &report.data {
        let start = parse_iso_ms(&bucket.starting_at)
            .ok_or_else(|| format!("starting_at `{}` is not a time", bucket.starting_at))?;
        let end = parse_iso_ms(&bucket.ending_at)
            .ok_or_else(|| format!("ending_at `{}` is not a time", bucket.ending_at))?;
        if start.rem_euclid(DAY_MS) != 0 || end - start != DAY_MS {
            return Err(format!(
                "the bucket from {} is not one UTC day; the cost report has daily buckets only",
                bucket.starting_at
            ));
        }
        let day = start.div_euclid(DAY_MS);
        if !seen.insert(day) {
            return Err(format!(
                "the day {} is in the file twice",
                format_day(start)
            ));
        }
        let month = crate::budget::parse_month(&format_day(start)[..7]).expect("a day has a month");
        let entry = months.entry(month).or_insert_with(|| Entry {
            month,
            provider: "anthropic".to_owned(),
            currency: String::new(),
            total: 0.0,
            usage: None,
            discount: None,
            fees: None,
            tax: None,
            models: Vec::new(),
            lines: Vec::new(),
            days: Some(BTreeSet::new()),
            evidence: "api_cost_report",
            note: None,
        });
        if let Some(days) = entry.days.as_mut() {
            days.insert(day);
        }
        for r in &bucket.results {
            let currency = currency_code(&r.currency, "currency")?;
            if entry.currency.is_empty() {
                entry.currency = currency;
            } else if entry.currency != currency {
                return Err(format!(
                    "the report mixes {} and {currency}; the amounts cannot be read as one",
                    entry.currency
                ));
            }
            let cents: f64 = r
                .amount
                .trim()
                .parse()
                .map_err(|_| format!("amount `{}` is not a decimal number", r.amount))?;
            let amount = money(cents / 100.0, "an amount")?;
            entry.total += amount;
            entry.lines.push(Line {
                model: r.model.clone().filter(|m| !m.is_empty()),
                cost_type: r.cost_type.clone(),
                amount,
            });
        }
    }
    let mut entries: Vec<Entry> = months.into_values().collect();
    for e in &mut entries {
        if e.currency.is_empty() {
            e.currency = "USD".to_owned();
        }
        e.total = round8(e.total);
        e.note = Some(
            "A cost report is not an invoice: it does not state tax, credits or discounts, and Priority Tier costs are not in it."
                .to_owned(),
        );
    }
    Ok((
        "Anthropic cost report (GET /v1/organizations/cost_report)".to_owned(),
        None,
        entries,
    ))
}

/// Reads one file. The format is recognised from the content; one that is recognised and not
/// supported says why.
pub fn parse(file: &str, bytes: &[u8]) -> Result<Loaded, String> {
    let name = file.rsplit(['/', '\\']).next().unwrap_or(file).to_owned();
    let fail = |m: String| format!("{name}: {m}");
    let text = std::str::from_utf8(bytes).map_err(|_| fail("is not UTF-8 text".to_owned()))?;
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|e| fail(format!("is not JSON ({e})")))?;
    let (format, parsed) = if value.get("format").is_some() {
        (FORMAT_OWN, parse_own(text))
    } else if value.get("has_more").is_some()
        && value["data"]
            .get(0)
            .is_some_and(|b| b.get("starting_at").is_some())
    {
        (FORMAT_ANTHROPIC, parse_anthropic(text))
    } else if value["data"]
        .get(0)
        .is_some_and(|b| b.get("start_time").is_some() && b.get("results").is_some())
    {
        return Err(fail(
            "looks like an OpenAI costs export, which is not read: the unit of `amount.value` is not stated in the documentation. Write the figures into the agentmeter format instead (docs/reference/actuals.md)".to_owned(),
        ));
    } else {
        return Err(fail(format!(
            "is in no format that is read (`{FORMAT_OWN}`, or an Anthropic cost report); see docs/reference/actuals.md"
        )));
    };
    let (source, fx, entries) = parsed.map_err(fail)?;
    Ok(Loaded {
        file: name,
        sha256: sha256_hex(bytes),
        bytes: bytes.len(),
        format,
        source,
        fx,
        entries,
    })
}

// ---- the report ----

#[derive(Debug, Serialize)]
pub struct FileRef {
    pub file: String,
    pub sha256: String,
    pub bytes: usize,
    pub format: &'static str,
    pub source: String,
    pub entries: usize,
}

#[derive(Debug, Serialize)]
pub struct BookRef {
    pub snapshot_id: Option<String>,
    pub as_of: String,
    pub source: String,
    pub currency: String,
}

/// An amount with its currency, what it is and how complete it is. `amount` is `null` exactly when
/// `completeness` is `unknown`.
#[derive(Debug, Clone, Serialize)]
pub struct Money {
    pub amount: Option<f64>,
    pub currency: String,
    /// `paid` or `reconstructed`.
    pub kind: &'static str,
    /// `exact`, `lower_bound` or `unknown`.
    pub completeness: &'static str,
}

fn money_of(amount: Option<f64>, lower: bool, currency: &str, kind: &'static str) -> Money {
    Money {
        amount: amount.map(round8),
        currency: currency.to_owned(),
        kind,
        completeness: match (amount, lower) {
            (None, _) => "unknown",
            (Some(_), true) => "lower_bound",
            (Some(_), false) => "exact",
        },
    }
}

#[derive(Debug, Serialize)]
pub struct Item {
    pub amount: Option<f64>,
    pub currency: String,
    /// `stated` or `not_determinable`.
    pub state: &'static str,
    pub reason: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct PaidItems {
    pub usage: Item,
    pub discount: Item,
    pub fees: Item,
    pub tax: Item,
}

#[derive(Debug, Serialize)]
pub struct Basis {
    /// What the reconstruction is set against: the paid amount without the items that are not
    /// reconstructed (tax, fees) as far as the files state them.
    pub amount: f64,
    pub currency: String,
    /// `lines_with_model`, `usage`, `total_less_stated_items` or `mixed`.
    pub derived_from: &'static str,
    /// `false` when an item the basis depends on is not stated: the basis may still hold it.
    pub complete: bool,
    pub unknown_items: Vec<&'static str>,
    /// Paid lines without a model (web search, code execution, ...): in the paid amount, not
    /// reconstructed and not in the basis.
    pub not_reconstructed: Option<f64>,
}

#[derive(Debug, Serialize)]
pub struct FxUsed {
    pub from: String,
    pub to: String,
    pub rate: f64,
    pub date: String,
    pub source: String,
    /// `file` (the `fx` block of a file you gave) or `price_book`.
    pub origin: &'static str,
}

#[derive(Debug, Serialize)]
pub struct Reconstructed {
    #[serde(flatten)]
    pub money: Money,
    /// The model names or patterns the reconstruction covers.
    pub scope_models: Vec<String>,
    pub requests: u64,
    pub tokens: Tokens,
    /// The figure in the currency of the price book, before any rate.
    pub native_amount: Option<f64>,
    pub native_currency: String,
    pub fx: Option<FxUsed>,
    pub unpriced: Vec<Unpriced>,
    /// Why the amount is not determinable.
    pub reason: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ModelRow {
    pub model: String,
    pub requests: u64,
    /// The paid lines of this model, `null` when the files hold none.
    pub paid: Option<Money>,
    pub reconstructed: Money,
    pub deviation_pct: Option<f64>,
}

#[derive(Debug, Serialize)]
pub struct Deviation {
    pub compared: bool,
    /// Reconstruction against the paid basis in percent; negative = the reconstruction is lower.
    pub pct: Option<f64>,
    /// Reconstruction minus the paid basis, in the currency of the paid amount.
    pub difference: Option<f64>,
    pub currency: String,
    /// `exact`, `lower_bound` (the reconstruction is a lower bound) or `unknown`.
    pub completeness: &'static str,
    pub tolerance_pct: f64,
    pub within_tolerance: Option<bool>,
    pub reason: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Cause {
    pub cause: &'static str,
    #[serde(flatten)]
    pub hypothesis: Hypothesis,
}

#[derive(Debug, Serialize)]
pub struct Period {
    pub whole_month: bool,
    pub days_covered: u64,
    pub days_in_month: u64,
}

#[derive(Debug, Serialize)]
pub struct Origin {
    pub file: String,
    pub sha256: String,
    pub format: &'static str,
    pub evidence: &'static str,
    pub source: String,
}

#[derive(Debug, Serialize)]
pub struct Row {
    pub month: String,
    pub provider: String,
    /// `in_progress` or `complete`.
    pub state: &'static str,
    pub period: Period,
    pub paid: Money,
    pub paid_items: PaidItems,
    pub origin: Vec<Origin>,
    pub basis: Basis,
    pub reconstructed: Reconstructed,
    pub models: Vec<ModelRow>,
    pub deviation: Deviation,
    pub possible_causes: Vec<Cause>,
    pub notes: Vec<String>,
}

/// The plan figures of `--economics` for one month and source, kept apart from paid amounts.
#[derive(Debug, Serialize)]
pub struct PlanContext {
    pub month: String,
    pub tool: String,
    pub available: bool,
    pub reason: Option<String>,
    pub meaning: &'static str,
    /// What you declared you pay for the plan (`declared`), prorated by day.
    pub declared: Option<Amount>,
    /// The usage of the plan days at list prices (`list_price_equivalent`): no payment.
    pub on_plan_days: Option<Amount>,
    pub outside_plan_days: Option<Amount>,
}

#[derive(Debug, Serialize)]
pub struct ActualsReport {
    pub notice: &'static str,
    /// The month the output is limited to, or `null` for every month the files hold.
    pub month_filter: Option<String>,
    pub tolerance_pct: f64,
    pub files: Vec<FileRef>,
    pub prices: BookRef,
    /// The sources whose logs were read.
    pub logs_read: Vec<String>,
    pub rows: Vec<Row>,
    pub plan_context: Vec<PlanContext>,
}

impl ActualsReport {
    /// Refuses an output that breaks its promises: an amount of the wrong kind, a deviation
    /// without both sides, or a possible cause without its test and refutation.
    pub fn check(&self) -> Result<(), String> {
        for r in &self.rows {
            let at = format!("{} {}", r.month, r.provider);
            if r.paid.kind != KIND_PAID || r.paid.amount.is_none() {
                return Err(format!(
                    "{at}: the paid amount is not a stated `paid` amount"
                ));
            }
            if r.reconstructed.money.kind != KIND_RECONSTRUCTED {
                return Err(format!("{at}: the reconstruction has the wrong kind"));
            }
            let d = &r.deviation;
            if d.compared && (d.pct.is_none() || r.reconstructed.money.amount.is_none()) {
                return Err(format!("{at}: a deviation without both sides"));
            }
            if !d.compared && (d.pct.is_some() || d.difference.is_some()) {
                return Err(format!("{at}: a deviation that was not compared"));
            }
            for c in &r.possible_causes {
                let h = &c.hypothesis;
                if h.statement.is_empty() || h.test.is_empty() || h.falsified_if.is_empty() {
                    return Err(format!(
                        "{at}: the cause {} is not a testable hypothesis",
                        c.cause
                    ));
                }
            }
        }
        Ok(())
    }
}

pub struct Input<'a> {
    pub files: &'a [Loaded],
    /// The requests of every source read.
    pub requests: &'a [&'a Request],
    pub logs_read: Vec<String>,
    pub book: &'a PriceBook,
    pub month: Option<(i64, i64)>,
    pub now_ms: i64,
}

fn month_text(m: (i64, i64)) -> String {
    format!("{:04}-{:02}", m.0, m.1)
}

fn sum_opt(values: impl Iterator<Item = Option<f64>>) -> Option<f64> {
    let mut sum = 0.0;
    for v in values {
        sum += v?;
    }
    Some(sum)
}

fn item(amount: Option<f64>, currency: &str, name: &str) -> Item {
    match amount {
        Some(a) => Item {
            amount: Some(round8(a)),
            currency: currency.to_owned(),
            state: "stated",
            reason: None,
        },
        None => Item {
            amount: None,
            currency: currency.to_owned(),
            state: "not_determinable",
            reason: Some(format!("no {name} is stated in the file(s)")),
        },
    }
}

struct EntryBasis {
    amount: f64,
    from: &'static str,
    unknown: Vec<&'static str>,
    outside: Option<f64>,
}

fn basis_of(e: &Entry) -> Result<EntryBasis, String> {
    if e.lines.iter().any(|l| l.model.is_some()) {
        let with: f64 = e
            .lines
            .iter()
            .filter(|l| l.model.is_some())
            .map(|l| l.amount)
            .sum();
        let without: f64 = e
            .lines
            .iter()
            .filter(|l| l.model.is_none())
            .map(|l| l.amount)
            .sum();
        return Ok(EntryBasis {
            amount: with,
            from: "lines_with_model",
            unknown: Vec::new(),
            outside: e.lines.iter().any(|l| l.model.is_none()).then_some(without),
        });
    }
    if let Some(u) = e.usage {
        return Ok(EntryBasis {
            amount: u,
            from: "usage",
            unknown: Vec::new(),
            outside: None,
        });
    }
    let amount = e.total - e.tax.unwrap_or(0.0) - e.fees.unwrap_or(0.0) + e.discount.unwrap_or(0.0);
    if amount < 0.0 {
        return Err(format!(
            "{} {}: tax and fees are more than the total",
            month_text(e.month),
            e.provider
        ));
    }
    let unknown = [("tax", e.tax), ("fees", e.fees), ("discount", e.discount)]
        .into_iter()
        .filter_map(|(n, v)| v.is_none().then_some(n))
        .collect();
    Ok(EntryBasis {
        amount,
        from: "total_less_stated_items",
        unknown,
        outside: None,
    })
}

fn in_scope(patterns: &[String], model: &str) -> bool {
    patterns.iter().any(|p| match p.strip_suffix('*') {
        Some(prefix) => model.starts_with(prefix),
        None => p == model,
    })
}

struct Recon {
    requests: u64,
    tokens: Tokens,
    native: Option<f64>,
    lower: bool,
    unpriced: BTreeMap<(String, String), u64>,
    models: BTreeMap<String, ModelAcc>,
}

#[derive(Default)]
struct ModelAcc {
    requests: u64,
    native: f64,
    priced_any: bool,
    lower: bool,
}

/// Model, price entry, tier, speed and region: what makes tokens price the same way.
type CellKey = (String, usize, TierUse, Option<String>, Option<String>);

fn reconstruct(
    requests: &[&Request],
    book: &PriceBook,
    patterns: &[String],
    range: (i64, i64),
    days: Option<&BTreeSet<i64>>,
) -> Recon {
    let mut resolver = Resolver::new(book);
    let mut cells: BTreeMap<CellKey, Tokens> = BTreeMap::new();
    let mut models: BTreeMap<String, ModelAcc> = BTreeMap::new();
    let mut unpriced: BTreeMap<(String, String), u64> = BTreeMap::new();
    let mut tokens = Tokens::default();
    for r in requests {
        if r.time_ms < range.0
            || r.time_ms >= range.1
            || !in_scope(patterns, &r.model)
            || days.is_some_and(|d| !d.contains(&r.time_ms.div_euclid(DAY_MS)))
        {
            continue;
        }
        let t = request_tokens(r);
        tokens.add(&t);
        let label = if r.model.is_empty() {
            "(no model name)".to_owned()
        } else {
            r.model.clone()
        };
        let acc = models.entry(label.clone()).or_default();
        acc.requests += 1;
        match resolver.lookup(r.time_ms, &r.model).1 {
            Resolved::Entry(index, _) => {
                let tier = tier_of_prompt(&book.entries[index], r.context());
                cells
                    .entry((label, index, tier, r.speed.clone(), r.inference_geo.clone()))
                    .or_default()
                    .add(&t);
            }
            other => {
                acc.lower = true;
                let reason = if other == Resolved::NoEntry {
                    "no price"
                } else {
                    "no price valid on the days of use"
                };
                *unpriced.entry((label, reason.to_owned())).or_default() += 1;
            }
        }
    }
    for ((label, index, tier, speed, geo), cell) in &cells {
        let p = price(
            &book.entries[*index],
            cell,
            *tier,
            speed.as_deref(),
            geo.as_deref(),
        );
        let acc = models.get_mut(label).expect("the model was counted");
        acc.native += p.native;
        acc.priced_any |= p.priced_any;
        if !p.missing.is_empty() {
            acc.lower = true;
            *unpriced
                .entry((
                    label.clone(),
                    format!("no price for {}", p.missing.join(", ")),
                ))
                .or_default() += cell.requests;
        }
        for u in &p.unmatched {
            acc.lower = true;
            *unpriced
                .entry((
                    label.clone(),
                    format!("no price modifier for {u}: priced at the standard rates"),
                ))
                .or_default() += cell.requests;
        }
    }
    let lower = models.values().any(|m| m.lower);
    let any = models.values().any(|m| m.priced_any);
    let native = (models.is_empty() || any).then(|| models.values().map(|m| m.native).sum());
    Recon {
        requests: tokens.requests,
        tokens,
        native,
        lower,
        unpriced,
        models,
    }
}

/// The factor from the book's currency into the currency of the paid amount, with where it is from.
fn rate(
    from: &str,
    to: &str,
    file_fx: &[&Fx],
    book: &PriceBook,
) -> Result<(f64, Option<FxUsed>), String> {
    if from == to {
        return Ok((1.0, None));
    }
    let used = |fx: &Fx, rate: f64, origin| FxUsed {
        from: from.to_owned(),
        to: to.to_owned(),
        rate,
        date: fx.date.clone(),
        source: fx.source.clone(),
        origin,
    };
    for fx in file_fx {
        if fx.from == from && fx.to == to {
            return Ok((fx.rate, Some(used(fx, fx.rate, "file"))));
        }
        if fx.from == to && fx.to == from {
            let r = 1.0 / fx.rate;
            return Ok((r, Some(used(fx, r, "file"))));
        }
    }
    if let Some(fx) = book.fx.as_ref().filter(|f| f.from == from && f.to == to) {
        return Ok((fx.rate, Some(used(fx, fx.rate, "price_book"))));
    }
    Err(format!(
        "no exchange rate from {from} to {to}: add an `fx` block to the file (docs/reference/actuals.md)"
    ))
}

struct CauseInput<'a> {
    pct: f64,
    basis: &'a Basis,
    recon_lower: bool,
    unpriced: bool,
    fx: bool,
    in_progress: bool,
}

fn cause(cause: &'static str, statement: &str, test: &str, falsified_if: &str) -> Cause {
    Cause {
        cause,
        hypothesis: Hypothesis {
            statement: statement.to_owned(),
            test: test.to_owned(),
            falsified_if: falsified_if.to_owned(),
        },
    }
}

/// Possible causes of a deviation outside the tolerance, as hypotheses: what could explain it,
/// how to test it and what would show it wrong. Which ones are named depends on the direction.
fn causes(c: &CauseInput) -> Vec<Cause> {
    let mut out = Vec::new();
    let lower = c.pct < 0.0;
    if lower {
        if c.basis.unknown_items.contains(&"tax") {
            out.push(cause(
                "tax",
                "The paid total may include tax that the file does not state, so the basis is too high.",
                "Add the tax line of the invoice to the file as `tax` and run again.",
                "The invoice shows no tax, or the deviation stays the same once `tax` is stated.",
            ));
        }
        if c.basis.unknown_items.contains(&"fees") {
            out.push(cause(
                "credit_fee",
                "The paid total may include a fee (for example on buying credit) that the file does not state.",
                "Add the fee line of the invoice to the file as `fees` and run again.",
                "The invoice shows no fee, or the deviation stays the same once `fees` is stated.",
            ));
        }
        if c.unpriced || c.recon_lower {
            out.push(cause(
                "missing_prices",
                "Requests of models without a price (or without a modifier for fast or region) are missing from the reconstruction, which makes it a lower bound.",
                "Add the missing prices to the price book (see `unpriced`) and run again.",
                "The deviation does not shrink once the listed requests are priced.",
            ));
        }
        out.push(cause(
            "logs_incomplete",
            "The local logs do not hold all usage: other machines, accounts or API keys, calls the agent does not log (background calls), or logs removed by cleanup.",
            "Compare the paid amount by model or API key (a usage export) with the models in the logs; check `cleanupPeriodDays` and the daily file for old days.",
            "The paid usage is only of models and keys that run on this machine, and the logs reach back to the first day of the month.",
        ));
    } else {
        out.push(cause(
            "discount_or_credits",
            "Discounts, promotional credits or contract prices lowered the charge; the reconstruction uses list prices.",
            "Read the invoice for credits, discounts or a commitment, and state them as `discount` in the file.",
            "The invoice shows no discount or credit and the price book equals the prices the provider charged.",
        ));
        out.push(cause(
            "batch_or_service_tier",
            "Some requests ran as batch or another service tier that is billed at another rate; the logs do not record the tier.",
            "Split the paid amount by service tier (the cost report can group by `description`) and compare with the requests.",
            "The paid lines show no batch or other tier.",
        ));
        out.push(cause(
            "price_book_too_high",
            "A price in the price book is higher than the price the provider charged on those days.",
            "Compare the price entries (see `--prices`) with the unit prices on the invoice.",
            "The unit prices on the invoice equal the price book.",
        ));
    }
    out.push(cause(
        "timezone",
        "The provider may cut the month or the day in another time zone than the UTC the logs are read in, which moves usage across the month boundary.",
        "Use a day-level export (for example the cost report) and compare the first and last day of the month.",
        "A day-level comparison of the covered days shows the same deviation.",
    ));
    out.push(cause(
        "other_account",
        "The file may hold usage of another account, workspace or key, or the logs may hold usage billed elsewhere (a plan, another provider).",
        "Group the paid amount by workspace or key and set `models` to the models this machine uses.",
        "The file covers one workspace and key, and all of its usage runs on this machine.",
    ));
    if c.fx {
        out.push(cause(
            "exchange_rate",
            "The exchange rate used for the comparison may differ from the rate the provider charged.",
            "Use the rate on the invoice in the `fx` block of the file.",
            "The rate on the invoice equals the rate used.",
        ));
    }
    if c.in_progress {
        out.push(cause(
            "month_in_progress",
            "The month is not over: the file and the logs may end at different times.",
            "Run again after the month closed, with the final invoice.",
            "The file and the logs end on the same day.",
        ));
    }
    out
}

struct Part<'a> {
    entry: &'a Entry,
    file: usize,
}

fn row(key: &(Month, String, String), parts: &[Part], input: &Input) -> Result<Row, String> {
    let ((month, provider, currency), now_ms) =
        ((key.0, key.1.clone(), key.2.clone()), input.now_ms);
    let book = input.book;
    let at = format!("{} {provider}", month_text(month));
    let start = month_start(month.0, month.1);
    let (ny, nm) = if month.1 == 12 {
        (month.0 + 1, 1)
    } else {
        (month.0, month.1 + 1)
    };
    let end = month_start(ny, nm);
    let days_in_month = ((end - start) / DAY_MS) as u64;

    // Days: all entries limited to days (their union), or none.
    let limited = parts.iter().filter(|p| p.entry.days.is_some()).count();
    if limited != 0 && limited != parts.len() {
        return Err(format!(
            "{at}: entries for the whole month and entries for single days are mixed; they would count the same days twice"
        ));
    }
    let days = if limited == 0 {
        None
    } else {
        let mut all = BTreeSet::new();
        for p in parts {
            for d in p.entry.days.iter().flatten() {
                if !all.insert(*d) {
                    return Err(format!(
                        "{at}: the day {} is in more than one file; the files overlap",
                        format_day(d * DAY_MS)
                    ));
                }
            }
        }
        Some(all)
    };

    let total: f64 = parts.iter().map(|p| p.entry.total).sum();
    let usage = sum_opt(parts.iter().map(|p| p.entry.usage));
    let discount = sum_opt(parts.iter().map(|p| p.entry.discount));
    let fees = sum_opt(parts.iter().map(|p| p.entry.fees));
    let tax = sum_opt(parts.iter().map(|p| p.entry.tax));
    let paid_items = PaidItems {
        usage: item(usage, &currency, "usage amount"),
        discount: item(discount, &currency, "discount"),
        fees: item(fees, &currency, "fee"),
        tax: item(tax, &currency, "tax"),
    };

    let mut basis_amount = 0.0;
    let mut kinds: BTreeSet<&'static str> = BTreeSet::new();
    let mut unknown: BTreeSet<&'static str> = BTreeSet::new();
    let mut outside: Option<f64> = None;
    for p in parts {
        let b = basis_of(p.entry)?;
        basis_amount += b.amount;
        kinds.insert(b.from);
        unknown.extend(b.unknown);
        if let Some(o) = b.outside {
            *outside.get_or_insert(0.0) += o;
        }
    }
    let basis = Basis {
        amount: round8(basis_amount),
        currency: currency.clone(),
        derived_from: if kinds.len() == 1 {
            kinds.iter().next().copied().expect("one kind")
        } else {
            "mixed"
        },
        complete: unknown.is_empty(),
        unknown_items: unknown.into_iter().collect(),
        not_reconstructed: outside.map(round8),
    };

    // Scope: the models the files name, as patterns.
    let mut scope: BTreeSet<String> = BTreeSet::new();
    for p in parts {
        scope.extend(p.entry.models.iter().cloned());
        scope.extend(p.entry.lines.iter().filter_map(|l| l.model.clone()));
    }
    let scope: Vec<String> = scope.into_iter().collect();

    let in_progress = now_ms < end;
    let covered = days.as_ref().map_or(days_in_month, |d| d.len() as u64);
    let period = Period {
        whole_month: days.is_none(),
        days_covered: covered,
        days_in_month,
    };

    let mut notes: Vec<String> = parts.iter().filter_map(|p| p.entry.note.clone()).collect();
    notes.sort();
    notes.dedup();
    if in_progress {
        notes.push("The month is not over: both sides are what exists so far.".to_owned());
    }
    if let Some(o) = basis.not_reconstructed {
        notes.push(format!(
            "{o} {currency} of the paid amount are lines without a model (web search, code execution, ...): in the paid amount, not reconstructed, not in the basis."
        ));
    }

    let file_fx: Vec<&Fx> = parts
        .iter()
        .filter_map(|p| input.files[p.file].fx.as_ref())
        .collect();
    let recon = reconstruct(input.requests, book, &scope, (start, end), days.as_ref());
    let factor = rate(&book.currency, &currency, &file_fx, book);

    let mut fx_used = None;
    let mut reason: Option<String> = None;
    let mut amount: Option<f64> = None;
    let mut factor_value = 1.0;
    if scope.is_empty() {
        reason = Some(
            "the file names no model, so it is not known which requests belong to it; add `models` (or `lines` with a model, or group the cost report by `description`)"
                .to_owned(),
        );
    } else {
        match factor {
            Ok((f, used)) => {
                factor_value = f;
                fx_used = used;
                amount = recon.native.map(|n| n * f);
                if amount.is_none() {
                    reason = Some("no request of the scope has a price".to_owned());
                }
            }
            Err(e) => reason = Some(e),
        }
    }
    let lower = recon.lower;
    let recon_money = money_of(amount, lower, &currency, KIND_RECONSTRUCTED);
    let unpriced: Vec<Unpriced> = recon
        .unpriced
        .iter()
        .map(|((model, reason), requests)| Unpriced {
            model: model.clone(),
            requests: *requests,
            reason: reason.clone(),
        })
        .collect();
    let reconstructed = Reconstructed {
        money: recon_money.clone(),
        scope_models: scope.clone(),
        requests: recon.requests,
        tokens: recon.tokens.clone(),
        native_amount: recon.native.filter(|_| !scope.is_empty()).map(round8),
        native_currency: book.currency.clone(),
        fx: fx_used,
        unpriced,
        reason: reason.clone(),
    };

    // Deviation: reconstruction against the basis, only with both sides.
    let (pct, difference) = match amount {
        Some(a) if basis_amount > 0.0 => (
            Some(round4((a - basis_amount) / basis_amount * 100.0)),
            Some(round8(a - basis_amount)),
        ),
        _ => (None, None),
    };
    let deviation_reason = match (&reason, pct) {
        (Some(r), _) => Some(r.clone()),
        (None, None) => Some("the paid basis is 0".to_owned()),
        _ => None,
    };
    let deviation = Deviation {
        compared: pct.is_some(),
        pct,
        difference,
        currency: currency.clone(),
        completeness: match (pct, lower) {
            (None, _) => "unknown",
            (Some(_), true) => "lower_bound",
            (Some(_), false) => "exact",
        },
        tolerance_pct: TOLERANCE_PCT,
        within_tolerance: pct.map(|p| p.abs() <= TOLERANCE_PCT),
        reason: deviation_reason,
    };
    let possible_causes = match pct {
        Some(p) if p.abs() > TOLERANCE_PCT => causes(&CauseInput {
            pct: p,
            basis: &basis,
            recon_lower: lower,
            unpriced: !recon.unpriced.is_empty(),
            fx: reconstructed.fx.is_some(),
            in_progress,
        }),
        _ => Vec::new(),
    };

    // Per model: paid lines against the reconstruction of the same model.
    let mut paid_by_model: BTreeMap<&str, f64> = BTreeMap::new();
    for p in parts {
        for l in &p.entry.lines {
            if let Some(m) = &l.model {
                *paid_by_model.entry(m).or_default() += l.amount;
            }
        }
    }
    let mut names: BTreeSet<String> = recon.models.keys().cloned().collect();
    names.extend(paid_by_model.keys().map(|m| (*m).to_owned()));
    let models = names
        .into_iter()
        .map(|name| {
            let acc = recon.models.get(&name);
            let native = acc
                .filter(|a| a.priced_any || a.requests == 0)
                .map(|a| a.native)
                .or_else(|| acc.is_none().then_some(0.0));
            let rec = money_of(
                native
                    .map(|n| n * factor_value)
                    .filter(|_| reason.is_none()),
                acc.is_some_and(|a| a.lower),
                &currency,
                KIND_RECONSTRUCTED,
            );
            let paid = paid_by_model
                .get(name.as_str())
                .map(|v| money_of(Some(*v), false, &currency, KIND_PAID));
            let deviation_pct = match (&paid, rec.amount) {
                (
                    Some(Money {
                        amount: Some(p), ..
                    }),
                    Some(r),
                ) if *p > 0.0 => Some(round4((r - p) / p * 100.0)),
                _ => None,
            };
            ModelRow {
                requests: acc.map_or(0, |a| a.requests),
                model: name,
                paid,
                reconstructed: rec,
                deviation_pct,
            }
        })
        .collect();

    let origin = parts
        .iter()
        .map(|p| {
            let f = &input.files[p.file];
            Origin {
                file: f.file.clone(),
                sha256: f.sha256.clone(),
                format: f.format,
                evidence: p.entry.evidence,
                source: f.source.clone(),
            }
        })
        .collect();
    Ok(Row {
        month: month_text(month),
        provider,
        state: if in_progress {
            "in_progress"
        } else {
            "complete"
        },
        period,
        paid: money_of(Some(total), false, &currency, KIND_PAID),
        paid_items,
        origin,
        basis,
        reconstructed,
        models,
        deviation,
        possible_causes,
        notes,
    })
}

type Month = (i64, i64);

pub fn report(input: &Input) -> Result<ActualsReport, String> {
    let mut groups: BTreeMap<(Month, String, String), Vec<Part>> = BTreeMap::new();
    let mut seen: Vec<&Entry> = Vec::new();
    for (file, loaded) in input.files.iter().enumerate() {
        for entry in &loaded.entries {
            if seen.contains(&entry) {
                return Err(format!(
                    "{}: the entry for {} {} is in more than one file (or twice in one)",
                    loaded.file,
                    month_text(entry.month),
                    entry.provider
                ));
            }
            seen.push(entry);
            if input.month.is_some_and(|m| m != entry.month) {
                continue;
            }
            groups
                .entry((entry.month, entry.provider.clone(), entry.currency.clone()))
                .or_default()
                .push(Part { entry, file });
        }
    }
    let rows = groups
        .iter()
        .map(|(key, parts)| row(key, parts, input))
        .collect::<Result<Vec<_>, _>>()?;
    let files = input
        .files
        .iter()
        .map(|f| FileRef {
            file: f.file.clone(),
            sha256: f.sha256.clone(),
            bytes: f.bytes,
            format: f.format,
            source: f.source.clone(),
            entries: f.entries.len(),
        })
        .collect();
    let book = input.book;
    Ok(ActualsReport {
        notice: NOTICE,
        month_filter: input.month.map(month_text),
        tolerance_pct: TOLERANCE_PCT,
        files,
        prices: BookRef {
            snapshot_id: book.snapshot_id.clone(),
            as_of: book.retrieved_at.clone(),
            source: book.source.clone(),
            currency: book.currency.clone(),
        },
        logs_read: input.logs_read.clone(),
        rows,
        plan_context: Vec::new(),
    })
}

/// The meaning line of [`PlanContext`].
pub const PLAN_MEANING: &str = "From --economics: what you declared for the plan and the list-price equivalent of the usage on its days. Neither is a payment and neither is in the paid amount.";

#[cfg(test)]
mod tests {
    use super::*;

    fn own(entries: &str) -> String {
        format!(
            r#"{{"format":"agentmeter-actuals","version":1,"source":"test","currency":"USD","entries":[{entries}]}}"#
        )
    }

    #[test]
    fn required_fields_are_required() {
        for bad in [
            r#"{"month":"2026-11","provider":"p","total":1}"#,
            r#"{"kind":"paid","provider":"p","total":1}"#,
            r#"{"kind":"paid","month":"2026-11","total":1}"#,
            r#"{"kind":"paid","month":"2026-11","provider":"p"}"#,
            r#"{"kind":"estimate","month":"2026-11","provider":"p","total":1}"#,
            r#"{"kind":"paid","month":"2026-13","provider":"p","total":1}"#,
            r#"{"kind":"paid","month":"2026-11","provider":"p","total":-1}"#,
            r#"{"kind":"paid","month":"2026-11","provider":"p","total":1,"extra":1}"#,
        ] {
            assert!(parse("a.json", own(bad).as_bytes()).is_err(), "{bad}");
        }
        let good = r#"{"kind":"paid","month":"2026-11","provider":"p","total":1}"#;
        assert!(parse("a.json", own(good).as_bytes()).is_ok());
        // No currency anywhere.
        let no_currency = r#"{"format":"agentmeter-actuals","version":1,"source":"t","entries":[{"kind":"paid","month":"2026-11","provider":"p","total":1}]}"#;
        assert!(
            parse("a.json", no_currency.as_bytes())
                .unwrap_err()
                .contains("currency")
        );
        // No origin.
        let no_source = r#"{"format":"agentmeter-actuals","version":1,"source":" ","currency":"USD","entries":[{"kind":"paid","month":"2026-11","provider":"p","total":1}]}"#;
        assert!(
            parse("a.json", no_source.as_bytes())
                .unwrap_err()
                .contains("source")
        );
    }

    #[test]
    fn items_must_add_up_to_the_total() {
        let ok = r#"{"kind":"paid","month":"2026-11","provider":"p","total":119,"usage":100,"tax":19,"fees":0,"discount":0}"#;
        assert!(parse("a.json", own(ok).as_bytes()).is_ok());
        let off = r#"{"kind":"paid","month":"2026-11","provider":"p","total":120,"usage":100,"tax":19,"fees":0,"discount":0}"#;
        assert!(
            parse("a.json", own(off).as_bytes())
                .unwrap_err()
                .contains("not the total")
        );
    }

    #[test]
    fn an_anthropic_cost_report_reads_cents_per_utc_day() {
        let text = r#"{"data":[
          {"starting_at":"2026-11-10T00:00:00Z","ending_at":"2026-11-11T00:00:00Z","results":[
            {"amount":"123.5","currency":"USD","cost_type":"tokens","model":"m-main"},
            {"amount":"6.5","currency":"USD","cost_type":"web_search","model":null}]},
          {"starting_at":"2026-11-11T00:00:00Z","ending_at":"2026-11-12T00:00:00Z","results":[]}],
          "has_more":false,"next_page":null}"#;
        let f = parse("r.json", text.as_bytes()).unwrap();
        assert_eq!(f.format, FORMAT_ANTHROPIC);
        let e = &f.entries[0];
        assert_eq!(e.month, (2026, 11));
        assert!((e.total - 1.30).abs() < 1e-9, "{}", e.total);
        assert_eq!(e.days.as_ref().unwrap().len(), 2);
        assert_eq!(e.lines.len(), 2);
        assert!(e.usage.is_none() && e.tax.is_none());
        // Not a UTC day, or the same day twice.
        let hourly = text.replace(
            "2026-11-11T00:00:00Z\",\"results\":[\n            {",
            "2026-11-10T01:00:00Z\",\"results\":[\n            {",
        );
        assert!(parse("r.json", hourly.as_bytes()).is_err());
        let twice = text.replace(
            "2026-11-11T00:00:00Z\",\"ending_at\":\"2026-11-12",
            "2026-11-10T00:00:00Z\",\"ending_at\":\"2026-11-11",
        );
        assert!(parse("r.json", twice.as_bytes()).is_err());
    }

    #[test]
    fn an_openai_export_is_recognised_and_refused_with_the_reason() {
        let text = r#"{"object":"page","data":[{"object":"bucket","start_time":1,"end_time":2,"results":[]}],"has_more":false}"#;
        let e = parse("o.json", text.as_bytes()).unwrap_err();
        assert!(e.contains("OpenAI") && e.contains("unit"), "{e}");
        assert!(parse("x.json", b"{}").is_err());
        assert!(parse("x.json", b"nope").is_err());
    }

    #[test]
    fn the_origin_carries_a_hash_of_the_bytes_and_no_directory() {
        let text = own(r#"{"kind":"paid","month":"2026-11","provider":"p","total":1}"#);
        let a = parse("/one/dir/a.json", text.as_bytes()).unwrap();
        let b = parse("/other/a.json", text.as_bytes()).unwrap();
        assert_eq!(a.file, "a.json");
        assert_eq!((a.file, a.sha256.len()), (b.file, 64));
        assert_eq!(a.sha256, b.sha256);
    }
}
