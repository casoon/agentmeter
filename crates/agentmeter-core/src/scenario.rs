//! `--scenario`: price scenarios on the historical tokens of one month.
//!
//! A scenario answers one question: what would the same tokens cost at other prices. It is not
//! evidence of performance. Nothing here says that another model or provider would do the same
//! work, as well, or with the same tokens, and nothing is ranked, scored or recommended.
//!
//! * `provider_model`: every request of the month priced (a) as the model that ran it, at the
//!   prices of another price book (same model, other provider or snapshot), and (b) as another
//!   model, in each book.
//! * `subagents`: only the sub-agent requests, priced as another model. Each row carries a
//!   `hypothesis` (statement, test, what refutes it) and the section names the disadvantages.
//!
//! Every amount of a scenario has the kind `scenario`; the baseline (the requests as run, at the
//! prices of the baseline book) is `reconstructed`. They are never added. A price that is missing
//! makes a figure a lower bound or `null`, never 0, and a difference to the baseline is only given
//! when both sides are completely priced: otherwise the row says it is not comparable and why.
//!
//! This module has no I/O.

use crate::budget::{PRICE_STALE_DAYS, PriceRef, Unpriced};
use crate::daily::Tokens;
use crate::economics::{
    Amount, Hypothesis, KIND_RECONSTRUCTED, KIND_SCENARIO, NotDeterminable, Resolved, Resolver,
    month_start, request_tokens, reshape,
};
use crate::model::{Dataset, Request};
use crate::prices::{
    Fx, NEUTRAL_GEOS, PriceBook, STANDARD_SPEEDS, TierUse, Validity, price, tier_of_prompt,
};
use crate::time::{DAY_MS, parse_date_ms};
use serde::Serialize;
use std::collections::BTreeMap;

pub const NOTICE: &str = "Price scenarios on historical tokens: what the same tokens would cost at other prices. \
     This is not evidence of performance: nothing here says that another model or provider would do \
     the same work, as well, or with the same tokens. No ranking, no score, no recommendation; \
     amounts of different kinds are never added. No network was used.";

/// Sub-agent requests of one kind needed before a test of a hypothesis says anything.
pub const MIN_TEST_GROUP: u32 = 5;

#[derive(Debug, Serialize)]
pub struct BookRef {
    /// `baseline` or `alt-1`, `alt-2`, ... in the order of `--scenario-prices`; rows name it.
    pub id: String,
    /// `baseline` (`--prices` or the table of `agentmeter.toml`) or `alternative`.
    pub role: &'static str,
    pub snapshot_id: Option<String>,
    pub sha256: Option<String>,
    /// The day the book as a whole was read from its source.
    pub as_of: String,
    pub source: String,
    pub age_days: i64,
    /// The book or a price used from it is older than `stale_after_days` or dated in the future.
    pub stale: bool,
    pub stale_after_days: i64,
    pub currency: String,
    pub fx: Option<Fx>,
    /// A price used from this book names no validity window: it is the price of the day it was
    /// read, not necessarily of the day of use.
    pub validity_unknown: bool,
}

#[derive(Debug, Serialize)]
pub struct Assumptions {
    pub prices: Vec<BookRef>,
    /// The token volume priced: `as logged` or the logged tokens times the factor.
    pub tokens: String,
    /// The factor applied to every token class of the scenario rows; 1 is no adjustment.
    pub token_factor: f64,
    pub token_factor_note: String,
    /// How the cache is treated.
    pub cache: String,
    /// What happens to `speed` and region of the logged requests.
    pub speed_and_region: String,
    pub currency: String,
    /// The currency of every amount of the report (the fields named `eur` included): `EUR`, or
    /// the price currency all books share when one of them has no exchange rate to EUR.
    pub amount_currency: String,
    /// All assumptions as sentences; never empty.
    pub items: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct Baseline {
    pub requests: u64,
    pub tokens: Tokens,
    /// The requests as run, at the prices of the baseline book: kind `reconstructed`.
    #[serde(flatten)]
    pub amount: Amount,
    pub unpriced: Vec<Unpriced>,
    pub prices_used: Vec<PriceRef>,
}

#[derive(Debug, Serialize)]
pub struct HitRow {
    /// The assumed share of the prompt tokens read from the cache, in percent.
    pub hit_rate_pct: u32,
    pub read_tokens: u64,
    pub delta_vs_baseline_eur: Option<f64>,
    #[serde(flatten)]
    pub amount: Amount,
}

#[derive(Debug, Serialize)]
pub struct Row {
    pub label: String,
    /// `same_models_other_prices` (every request priced as the model that ran it, at this book's
    /// prices) or `other_model` (every request priced as `model`).
    pub change: &'static str,
    /// The model the tokens are priced as; `null` for `same_models_other_prices`.
    pub model: Option<String>,
    /// The `id` of the book in `assumptions.prices`.
    pub prices: String,
    pub requests: u64,
    /// The tokens as priced: the logged ones times the token factor.
    pub tokens: Tokens,
    #[serde(flatten)]
    pub amount: Amount,
    /// Against the baseline, only when `comparable`.
    pub delta_vs_baseline_eur: Option<f64>,
    /// Both this row and the baseline are completely priced.
    pub comparable: bool,
    pub not_comparable_reason: Option<String>,
    /// The same row at the hit rates of `--cache-hit`; empty without it.
    pub by_hit_rate: Vec<HitRow>,
    pub unpriced: Vec<Unpriced>,
    pub prices_used: Vec<PriceRef>,
    pub notes: Vec<String>,
    /// Only on sub-agent rows.
    pub hypothesis: Option<Hypothesis>,
}

#[derive(Debug, Serialize)]
pub struct Section {
    pub available: bool,
    pub reason: Option<String>,
    pub baseline: Option<Baseline>,
    pub rows: Vec<Row>,
    /// What the rows cannot say, as sentences; never empty in an available section.
    pub caveats: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct ScenarioReport {
    pub month: String,
    /// `in_progress` or `complete`.
    pub state: &'static str,
    pub days_in_month: u64,
    pub notice: &'static str,
    pub assumptions: Assumptions,
    pub provider_model: Section,
    pub subagents: Section,
    pub not_determinable: Vec<NotDeterminable>,
}

impl ScenarioReport {
    /// Refuses an output that breaks its own promises: a scenario without assumptions, an amount
    /// of another kind than `scenario`, a difference where a side is not completely priced, a
    /// sub-agent row without a complete hypothesis or a section without its caveats.
    pub fn check(&self) -> Result<(), String> {
        if self.assumptions.items.is_empty() || self.assumptions.prices.is_empty() {
            return Err("a scenario output without its assumptions".to_owned());
        }
        for (name, section) in [
            ("provider_model", &self.provider_model),
            ("subagents", &self.subagents),
        ] {
            if section.available && section.caveats.is_empty() {
                return Err(format!("{name} has rows without caveats"));
            }
            for row in &section.rows {
                let place = format!("{name} row `{}`", row.label);
                if row.amount.kind != KIND_SCENARIO
                    || row
                        .by_hit_rate
                        .iter()
                        .any(|h| h.amount.kind != KIND_SCENARIO)
                {
                    return Err(format!("{place} has an amount that is not a scenario"));
                }
                if row.comparable != row.delta_vs_baseline_eur.is_some() {
                    return Err(format!(
                        "{place}: a difference exactly when the row is comparable"
                    ));
                }
                if !row.comparable && row.not_comparable_reason.is_none() {
                    return Err(format!("{place} is not comparable and does not say why"));
                }
                match (&row.hypothesis, name) {
                    (Some(h), "subagents") => {
                        if [&h.statement, &h.test, &h.falsified_if]
                            .iter()
                            .any(|s| s.trim().is_empty())
                        {
                            return Err(format!("{place} has an incomplete hypothesis"));
                        }
                    }
                    (None, "subagents") => {
                        return Err(format!("{place} has no hypothesis"));
                    }
                    (Some(_), _) => return Err(format!("{place} has a hypothesis")),
                    (None, _) => {}
                }
            }
        }
        Ok(())
    }
}

pub struct Input<'a> {
    pub dataset: &'a Dataset,
    /// The baseline book: what the requests as run are priced with.
    pub book: &'a PriceBook,
    /// The books of `--scenario-prices`.
    pub alternatives: &'a [PriceBook],
    /// The models of `--scenario-model`.
    pub models: &'a [String],
    /// Multiplies every token class of the scenario rows; 1 is no adjustment.
    pub token_factor: f64,
    /// Hit rates in percent, ascending; empty for none.
    pub hit_levels: &'a [u32],
    pub year: i64,
    pub month: i64,
    pub now_ms: i64,
}

#[derive(Clone, Copy)]
enum Target<'a> {
    /// Each request as the model that ran it.
    AsRun,
    /// Each request as this model.
    Model(&'a str),
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct CellKey {
    entry: usize,
    tier: TierUse,
    speed: Option<String>,
    geo: Option<String>,
    model: String,
}

/// The requests of a scenario sorted into cells of tokens that are priced the same way.
struct Collected {
    cells: BTreeMap<CellKey, Tokens>,
    /// All tokens, also those that have no price.
    tokens: Tokens,
    unpriced: BTreeMap<(String, String), u64>,
    any_unpriced: bool,
    used: BTreeMap<usize, Validity>,
    /// Requests that ran with a `speed` or in a region that a price modifier covers on the
    /// model that ran them, and are priced at the standard rates for another model.
    standard_rates: u64,
}

fn scale(t: &Tokens, factor: f64) -> Tokens {
    if factor == 1.0 {
        return t.clone();
    }
    let s = |x: u64| (x as f64 * factor).round() as u64;
    Tokens {
        requests: t.requests,
        fresh: s(t.fresh),
        cache_read: s(t.cache_read),
        cache_write_5m: s(t.cache_write_5m),
        cache_write_1h: s(t.cache_write_1h),
        output: s(t.output),
    }
}

fn prompt(t: &Tokens) -> u64 {
    t.fresh + t.cache_read + t.cache_write_5m + t.cache_write_1h
}

fn collect<'a>(
    requests: &[&'a Request],
    book: &'a PriceBook,
    target: Target<'a>,
    factor: f64,
) -> Collected {
    let mut out = Collected {
        cells: BTreeMap::new(),
        tokens: Tokens::default(),
        unpriced: BTreeMap::new(),
        any_unpriced: false,
        used: BTreeMap::new(),
        standard_rates: 0,
    };
    let mut resolver = Resolver::new(book);
    for r in requests {
        let model: &str = match target {
            Target::AsRun => &r.model,
            Target::Model(m) => m,
        };
        let label = if model.is_empty() {
            "(no model name)"
        } else {
            model
        };
        let tokens = scale(&request_tokens(r), factor);
        out.tokens.add(&tokens);
        let (_, resolved) = resolver.lookup(r.time_ms, model);
        match resolved {
            Resolved::Entry(index, validity) => {
                let carried = model == r.model;
                let (speed, geo) = if carried {
                    (r.speed.clone(), r.inference_geo.clone())
                } else {
                    let fast = r
                        .speed
                        .as_deref()
                        .is_some_and(|s| !STANDARD_SPEEDS.contains(&s));
                    let region = r
                        .inference_geo
                        .as_deref()
                        .is_some_and(|g| !NEUTRAL_GEOS.contains(&g));
                    out.standard_rates += u64::from(fast || region);
                    (None, None)
                };
                let tier = tier_of_prompt(&book.entries[index], prompt(&tokens));
                out.cells
                    .entry(CellKey {
                        entry: index,
                        tier,
                        speed,
                        geo,
                        model: label.to_owned(),
                    })
                    .or_default()
                    .add(&tokens);
                let seen = out.used.entry(index).or_insert(validity);
                *seen = (*seen).max(validity);
            }
            Resolved::NoEntry | Resolved::NotValid => {
                let reason = if resolved == Resolved::NoEntry {
                    "no price"
                } else {
                    "no price valid on the days of use"
                };
                *out.unpriced
                    .entry((label.to_owned(), reason.to_owned()))
                    .or_default() += 1;
                out.any_unpriced = true;
            }
        }
    }
    out
}

struct Valued {
    eur: Option<f64>,
    lower: bool,
    unpriced: BTreeMap<(String, String), u64>,
}

/// The cells priced with `book`, with the cache hit rate set to `hit` percent first if given, and
/// converted with `factor` (`None`: the book has no rate to the report's currency).
fn value(book: &PriceBook, c: &Collected, hit: Option<u32>, factor: Option<f64>) -> Valued {
    let (mut native, mut any, mut lower) = (0.0, false, c.any_unpriced);
    let mut unpriced = c.unpriced.clone();
    for (key, cell) in &c.cells {
        let tokens = match hit {
            Some(pct) => reshape(cell, pct),
            None => cell.clone(),
        };
        let p = price(
            &book.entries[key.entry],
            &tokens,
            key.tier,
            key.speed.as_deref(),
            key.geo.as_deref(),
        );
        native += p.native;
        any |= p.priced_any;
        if !p.missing.is_empty() {
            lower = true;
            *unpriced
                .entry((
                    key.model.clone(),
                    format!("no price for {}", p.missing.join(", ")),
                ))
                .or_default() += tokens.requests;
        }
        for u in &p.unmatched {
            lower = true;
            *unpriced
                .entry((
                    key.model.clone(),
                    format!("no price modifier for {u}: priced at the standard rates"),
                ))
                .or_default() += tokens.requests;
        }
    }
    if factor.is_none() && c.tokens.total() > 0 {
        lower = true;
        unpriced.insert(
            (
                "(all models)".to_owned(),
                format!("no exchange rate from {} to EUR", book.currency),
            ),
            c.tokens.requests,
        );
    }
    let eur = match factor {
        Some(f) if any || !lower => Some(native * f),
        _ => None,
    };
    Valued {
        eur,
        lower,
        unpriced,
    }
}

fn unpriced_rows(map: &BTreeMap<(String, String), u64>) -> Vec<Unpriced> {
    map.iter()
        .map(|((model, reason), requests)| Unpriced {
            model: model.clone(),
            requests: *requests,
            reason: reason.clone(),
        })
        .collect()
}

fn describe(rows: &[Unpriced]) -> String {
    let mut parts: Vec<String> = rows
        .iter()
        .take(4)
        .map(|u| format!("{}: {}", u.model, u.reason))
        .collect();
    if rows.len() > 4 {
        parts.push(format!("and {} more", rows.len() - 4));
    }
    if parts.is_empty() {
        "a token class has no price".to_owned()
    } else {
        parts.join("; ")
    }
}

fn age_days(as_of: &str, now_ms: i64) -> i64 {
    (now_ms - parse_date_ms(as_of).unwrap_or(0)).div_euclid(DAY_MS)
}

fn price_refs(book: &PriceBook, c: &Collected, now_ms: i64) -> Vec<PriceRef> {
    c.used
        .iter()
        .map(|(index, validity)| {
            let e = &book.entries[*index];
            PriceRef {
                entry: e.model.clone(),
                as_of: e.retrieved_at.clone(),
                source: e.source.clone().unwrap_or_else(|| book.source.clone()),
                age_days: age_days(&e.retrieved_at, now_ms),
                origin: e.origin.clone(),
                quality: e.quality.clone(),
                retrieved_at: e.retrieved_at.clone(),
                valid_from: e.valid_from.clone(),
                valid_to: e.valid_to.clone(),
                valid_status: *validity,
            }
        })
        .collect()
}

fn baseline(book: &PriceBook, factor: Option<f64>, requests: &[&Request], now_ms: i64) -> Baseline {
    let c = collect(requests, book, Target::AsRun, 1.0);
    let v = value(book, &c, None, factor);
    Baseline {
        requests: c.tokens.requests,
        amount: Amount::new(v.eur, v.lower, KIND_RECONSTRUCTED),
        unpriced: unpriced_rows(&v.unpriced),
        prices_used: price_refs(book, &c, now_ms),
        tokens: c.tokens,
    }
}

struct Spec<'a> {
    label: String,
    change: &'static str,
    target: Target<'a>,
    book_id: &'a str,
    book: &'a PriceBook,
    /// From the book's price currency to the report's.
    factor: Option<f64>,
}

fn row<'a>(
    spec: &Spec<'a>,
    requests: &[&'a Request],
    base: &Baseline,
    input: &Input,
    hypothesis: Option<Hypothesis>,
) -> Row {
    let c = collect(requests, spec.book, spec.target, input.token_factor);
    let v = value(spec.book, &c, None, spec.factor);
    let amount = Amount::new(v.eur, v.lower, KIND_SCENARIO);
    let unpriced = unpriced_rows(&v.unpriced);
    let base_exact = base.amount.completeness == "exact";
    let exact = amount.completeness == "exact";
    let delta = |eur: Option<f64>| {
        base.amount
            .eur
            .zip(eur)
            .filter(|_| base_exact)
            .map(|(b, e)| ((e - b) * 1e8).round() / 1e8)
    };
    let comparable = base_exact && exact;
    let not_comparable_reason = (!comparable).then(|| {
        let mut why = Vec::new();
        if !base_exact {
            why.push(format!(
                "the baseline is not completely priced ({})",
                describe(&base.unpriced)
            ));
        }
        if !exact {
            why.push(format!(
                "this scenario is not completely priced ({})",
                describe(&unpriced)
            ));
        }
        why.join("; ")
    });
    let prompt_tokens = prompt(&c.tokens);
    let by_hit_rate = input
        .hit_levels
        .iter()
        .map(|pct| {
            let h = value(spec.book, &c, Some(*pct), spec.factor);
            let amount = Amount::new(h.eur, h.lower, KIND_SCENARIO);
            HitRow {
                hit_rate_pct: *pct,
                read_tokens: (prompt_tokens as u128 * u128::from(*pct) / 100) as u64,
                delta_vs_baseline_eur: if amount.completeness == "exact" {
                    delta(amount.eur)
                } else {
                    None
                },
                amount,
            }
        })
        .collect();
    let mut notes = Vec::new();
    if c.standard_rates > 0 {
        notes.push(format!(
            "{} requests ran with a speed or in a region that is not standard; priced at the standard rates of {}",
            c.standard_rates,
            match spec.target {
                Target::Model(m) => m,
                Target::AsRun => "the model",
            }
        ));
    }
    Row {
        label: spec.label.clone(),
        change: spec.change,
        model: match spec.target {
            Target::Model(m) => Some(m.to_owned()),
            Target::AsRun => None,
        },
        prices: spec.book_id.to_owned(),
        requests: c.tokens.requests,
        amount,
        delta_vs_baseline_eur: if comparable { delta(v.eur) } else { None },
        comparable,
        not_comparable_reason,
        by_hit_rate,
        unpriced,
        prices_used: price_refs(spec.book, &c, input.now_ms),
        notes,
        hypothesis,
        tokens: c.tokens,
    }
}

fn hypothesis(model: &str, book_id: &str) -> Hypothesis {
    Hypothesis {
        statement: format!(
            "Sub-agent tasks like the logged ones could run on {model} (prices {book_id}) at the cost shown, without a worse result."
        ),
        test: format!(
            "Run a set of comparable sub-agent tasks (at least {MIN_TEST_GROUP} per group, e.g. one agent type) on the model of the row and on the model that ran them. Compare accepted results, rework and tokens per task, and the cost per accepted result."
        ),
        falsified_if: "the tasks on the model of the row need more rework or more tokens per accepted result, or fail more often, so that the cost per accepted result is not lower than on the model that ran them".to_owned(),
    }
}

const PROVIDER_CAVEATS: [&str; 4] = [
    "A model or provider may count other tokens for the same text (a tokenizer difference) and may think or write more or less; the rows keep the logged tokens times the token factor.",
    "Cache semantics differ: a write premium, a storage fee per token-hour or a different cache lifetime is only priced where the price book lists a rate for it; a class without a rate makes the row a lower bound.",
    "A price tier by prompt size applies per request at the prompt size of the row; time-of-day prices and batch or priority prices are not modelled.",
    "The rows say nothing about quality, reliability, speed or limits of the model or provider.",
];

const SUBAGENT_CAVEATS: [&str; 4] = [
    "Quality and reliability are not claimed to be equal: a cheaper model may solve the same task worse, need more turns or fail more often.",
    "Another model counts other tokens for the same text and may think or write more or less; the rows keep the logged tokens times the token factor.",
    "The prompt cache does not carry over between models: the context an agent has built up is written again at the cache write price of the new model, and the hit rate may differ.",
    "Only the sub-agent requests of the month are priced; the main session is unchanged.",
];

/// The price currency every book shares when one of them has no rate to EUR: the amounts are
/// then compared in it, unconverted, instead of borrowing one book's rate for another. `None`
/// when every book converts to EUR, or when the books list different currencies.
fn shared_currency(books: &[(String, &PriceBook)]) -> Option<String> {
    let first = &books.first()?.1.currency;
    (books.iter().any(|(_, b)| b.eur_factor().is_none())
        && books.iter().all(|(_, b)| &b.currency == first))
    .then(|| first.clone())
}

fn sentences(input: &Input, books: &[(String, &PriceBook)], shared: Option<&str>) -> Assumptions {
    let factor = input.token_factor;
    let tokens = if factor == 1.0 {
        "as logged: the same tokens in every row".to_owned()
    } else {
        format!("the logged tokens times {factor} in every scenario row; the baseline is as logged")
    };
    let note = if factor == 1.0 {
        "No adjustment (factor 1). A different tokenizer counts other tokens for the same text; Anthropic's pricing page names about 30 % more for Claude models from 4.7 on (read 2026-12-14). Set --token-factor, e.g. 1.3, to see the effect.".to_owned()
    } else {
        format!(
            "You set the factor {factor}; it applies to fresh input, cache reads, cache writes and output alike. The logs say nothing about which factor is right for a model."
        )
    };
    let cache = if input.hit_levels.is_empty() {
        "as observed: cache reads and writes as logged, priced with the cache rates of the price book".to_owned()
    } else {
        let list: Vec<String> = input.hit_levels.iter().map(|p| format!("{p}%")).collect();
        format!(
            "as observed in the main rows; `by_hit_rate` shows the same rows at {}: every request keeps its prompt size and output, only the split of the prompt between cache reads and the rest changes",
            list.join(", ")
        )
    };
    let speed =
        "A request priced as the model that ran it keeps its logged speed and region (a price modifier applies where the book names one). Priced as another model, it is priced at the standard rates and the row counts those requests.".to_owned();
    let currencies: Vec<String> = books
        .iter()
        .map(|(id, b)| match b.eur_factor() {
            Some(_) if b.currency == "EUR" => format!("{id}: EUR"),
            Some(f) => format!("{id}: {} at {f} EUR per unit", b.currency),
            None => format!("{id}: {} without an exchange rate", b.currency),
        })
        .collect();
    let currency = match shared {
        Some(c) => format!(
            "Every amount is in {c}, the price currency all books list, unconverted: not every book has a rate to EUR ({}), and no book's rate is used for another.",
            currencies.join("; ")
        ),
        None => format!(
            "Every amount is converted to EUR with the rate stored in its own book ({}); a book without a rate gives no EUR amount. Rates of different books may be from different days.",
            currencies.join("; ")
        ),
    };
    let items = vec![
        "Prices come from the books listed under `prices`, each with its snapshot id and day; a price names its own validity where the source does, otherwise it is the price of the day it was read.".to_owned(),
        format!("Token volume: {tokens}."),
        format!("Cache: {cache}."),
        speed.clone(),
        currency.clone(),
        "A row is a calculation on past usage, not a forecast: how you work would change with another model or provider.".to_owned(),
    ];
    Assumptions {
        prices: Vec::new(),
        tokens,
        token_factor: factor,
        token_factor_note: note,
        cache,
        speed_and_region: speed,
        currency,
        amount_currency: shared.unwrap_or("EUR").to_owned(),
        items,
    }
}

pub fn report(input: &Input) -> ScenarioReport {
    let start = month_start(input.year, input.month);
    let (ny, nm) = if input.month == 12 {
        (input.year + 1, 1)
    } else {
        (input.year, input.month + 1)
    };
    let end = month_start(ny, nm);
    let upto = input.now_ms.min(end);
    let in_month: Vec<&Request> = input
        .dataset
        .requests
        .iter()
        .filter(|r| r.time_ms >= start && r.time_ms < upto)
        .collect();
    let subs: Vec<&Request> = in_month.iter().copied().filter(|r| r.sub).collect();

    let mut books: Vec<(String, &PriceBook)> = vec![("baseline".to_owned(), input.book)];
    for (i, b) in input.alternatives.iter().enumerate() {
        books.push((format!("alt-{}", i + 1), b));
    }

    let shared = shared_currency(&books);
    let factor = |b: &PriceBook| {
        if shared.is_some() {
            Some(1.0)
        } else {
            b.eur_factor()
        }
    };

    let section = |requests: &[&Request], subagent: bool| -> Section {
        let (unavailable, caveats): (Option<String>, &[&str]) = if requests.is_empty() {
            (
                Some(if subagent {
                    "no sub-agent requests in this month".to_owned()
                } else {
                    "no requests in this month".to_owned()
                }),
                &[],
            )
        } else if subagent && input.models.is_empty() {
            (
                Some(
                    "name the model the sub-agent requests would have run on with --scenario-model"
                        .to_owned(),
                ),
                &[],
            )
        } else if subagent {
            (None, &SUBAGENT_CAVEATS)
        } else {
            (None, &PROVIDER_CAVEATS)
        };
        if let Some(reason) = unavailable {
            return Section {
                available: false,
                reason: Some(reason),
                baseline: None,
                rows: Vec::new(),
                caveats: Vec::new(),
            };
        }
        let base = baseline(input.book, factor(input.book), requests, input.now_ms);
        let mut specs: Vec<Spec> = Vec::new();
        if !subagent {
            for (id, book) in &books {
                specs.push(Spec {
                    label: format!("models as run · prices {id}"),
                    change: "same_models_other_prices",
                    target: Target::AsRun,
                    book_id: id,
                    book,
                    factor: factor(book),
                });
            }
        }
        for model in input.models {
            for (id, book) in &books {
                specs.push(Spec {
                    label: format!("{model} · prices {id}"),
                    change: "other_model",
                    target: Target::Model(model),
                    book_id: id,
                    book,
                    factor: factor(book),
                });
            }
        }
        let rows = specs
            .iter()
            .map(|spec| {
                let h = match spec.target {
                    Target::Model(m) if subagent => Some(hypothesis(m, spec.book_id)),
                    _ => None,
                };
                row(spec, requests, &base, input, h)
            })
            .collect();
        Section {
            available: true,
            reason: None,
            baseline: Some(base),
            rows,
            caveats: caveats.iter().map(|s| (*s).to_owned()).collect(),
        }
    };
    let provider_model = section(&in_month, false);
    let subagents = section(&subs, true);

    let mut assumptions = sentences(input, &books, shared.as_deref());
    let mut unknown_validity = false;
    for (id, book) in &books {
        let mut stale =
            !(0..=PRICE_STALE_DAYS).contains(&age_days(&book.retrieved_at, input.now_ms));
        let mut validity_unknown = false;
        for section in [&provider_model, &subagents] {
            let refs = section
                .baseline
                .iter()
                .filter(|_| id == "baseline")
                .flat_map(|b| b.prices_used.iter())
                .chain(
                    section
                        .rows
                        .iter()
                        .filter(|r| &r.prices == id)
                        .flat_map(|r| r.prices_used.iter()),
                );
            for p in refs {
                stale |= !(0..=PRICE_STALE_DAYS).contains(&p.age_days);
                validity_unknown |= p.valid_status == Validity::Unknown;
            }
        }
        unknown_validity |= validity_unknown;
        assumptions.prices.push(BookRef {
            id: id.clone(),
            role: if id == "baseline" {
                "baseline"
            } else {
                "alternative"
            },
            snapshot_id: book.snapshot_id.clone(),
            sha256: book.sha256.clone(),
            as_of: book.retrieved_at.clone(),
            source: book.source.clone(),
            age_days: age_days(&book.retrieved_at, input.now_ms),
            stale,
            stale_after_days: PRICE_STALE_DAYS,
            currency: book.currency.clone(),
            fx: book.fx.clone(),
            validity_unknown,
        });
    }

    let mut not_determinable = vec![
        NotDeterminable {
            topic: "quality and reliability",
            reason: "A price scenario cannot say whether another model or provider would do the same work, as well, or as reliably.".to_owned(),
        },
        NotDeterminable {
            topic: "tokens at another model",
            reason: "How many tokens, how much thinking and how many turns the same work takes differs by model; the logs hold only what the model that ran it used.".to_owned(),
        },
        NotDeterminable {
            topic: "discounts and limits",
            reason: "Discounts, contracts, quotas and rate limits of a provider are not in the logs or the price books.".to_owned(),
        },
    ];
    if unknown_validity {
        not_determinable.push(NotDeterminable {
            topic: "price on the day of use",
            reason: "A price used names no validity window: it is the price of the day it was read, not necessarily of the day of use.".to_owned(),
        });
    }
    if input.models.is_empty() {
        not_determinable.push(NotDeterminable {
            topic: "sub-agent scenario",
            reason: "No model named with --scenario-model, so no sub-agent request is priced as another model.".to_owned(),
        });
    }

    ScenarioReport {
        month: format!("{:04}-{:02}", input.year, input.month),
        state: if input.now_ms < end {
            "in_progress"
        } else {
            "complete"
        },
        days_in_month: ((end - start) / DAY_MS) as u64,
        notice: NOTICE,
        assumptions,
        provider_model,
        subagents,
        not_determinable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prices::{CacheFactors, Entry, Modifier, Rates, Tier};

    // 2026-11-10 12:00 UTC and a "now" after the month.
    const T: i64 = 1_794_312_000_000;
    const NOW: i64 = 1_798_000_000_000;

    fn entry(model: &str, rates: [f64; 5]) -> Entry {
        Entry {
            model: model.to_owned(),
            origin: "manual".to_owned(),
            quality: "listed".to_owned(),
            source: Some("synthetic".to_owned()),
            retrieved_at: "2026-11-01".to_owned(),
            valid_from: None,
            valid_to: None,
            rates: Rates {
                input: Some(rates[0]),
                output: Some(rates[1]),
                cache_read: Some(rates[2]),
                cache_write_5m: Some(rates[3]),
                cache_write_1h: Some(rates[4]),
            },
            cache_factors: CacheFactors::default(),
            tiers: Vec::new(),
            modifiers: Vec::new(),
        }
    }

    fn book(id: &str, entries: Vec<Entry>) -> PriceBook {
        PriceBook {
            snapshot_id: Some(id.to_owned()),
            sha256: Some(format!("{id}-sha")),
            retrieved_at: "2026-11-01".to_owned(),
            source: "synthetic".to_owned(),
            currency: "EUR".to_owned(),
            fx: None,
            entries,
        }
    }

    fn request(model: &str, sub: bool, tokens: [u64; 5]) -> Request {
        Request {
            session: "s".to_owned(),
            project: "p".to_owned(),
            source: 0,
            message_id: String::new(),
            time_ms: T,
            model: model.to_owned(),
            sub,
            fresh: tokens[0],
            cache_read: tokens[1],
            cache_write_5m: tokens[2],
            cache_write_1h: tokens[3],
            output: tokens[4],
            window: None,
            thinking: None,
            speed: None,
            inference_geo: None,
            web_search: 0,
        }
    }

    fn run(
        requests: Vec<Request>,
        base: &PriceBook,
        alts: &[PriceBook],
        models: &[&str],
        factor: f64,
        hits: &[u32],
    ) -> ScenarioReport {
        let dataset = Dataset {
            requests,
            ..Dataset::default()
        };
        let models: Vec<String> = models.iter().map(|m| (*m).to_owned()).collect();
        let r = report(&Input {
            dataset: &dataset,
            book: base,
            alternatives: alts,
            models: &models,
            token_factor: factor,
            hit_levels: hits,
            year: 2026,
            month: 11,
            now_ms: NOW,
        });
        r.check().expect("the report keeps its promises");
        r
    }

    fn close(v: Option<f64>, expected: f64) {
        let v = v.expect("a figure");
        assert!((v - expected).abs() < 1e-9, "{v} is not {expected}");
    }

    // Rates per million: input, output, cache read, write 5m, write 1h.
    const A: [f64; 5] = [3.0, 15.0, 0.3, 3.75, 6.0];

    #[test]
    fn the_same_model_at_another_providers_price_is_hand_calculated() {
        // One request: 1M fresh, 2M read, 1M write 5m, 0.5M output.
        let t = [1_000_000, 2_000_000, 1_000_000, 0, 500_000];
        let base = book("a", vec![entry("m", A)]);
        let other = book("b", vec![entry("m", [2.0, 10.0, 0.2, 2.5, 4.0])]);
        let r = run(vec![request("m", false, t)], &base, &[other], &[], 1.0, &[]);
        // Baseline: 3 + 0.6 + 3.75 + 7.5 = 14.85. Other: 2 + 0.4 + 2.5 + 5 = 9.9.
        let b = r.provider_model.baseline.as_ref().unwrap();
        close(b.amount.eur, 14.85);
        assert_eq!(
            (b.amount.kind, b.amount.completeness),
            ("reconstructed", "exact")
        );
        let row = r
            .provider_model
            .rows
            .iter()
            .find(|x| x.prices == "alt-1")
            .unwrap();
        assert_eq!(row.change, "same_models_other_prices");
        close(row.amount.eur, 9.9);
        assert_eq!(row.amount.kind, "scenario");
        close(row.delta_vs_baseline_eur, -4.95);
        assert!(row.comparable);
        // The row of the baseline book itself is the baseline.
        let same = r
            .provider_model
            .rows
            .iter()
            .find(|x| x.prices == "baseline")
            .unwrap();
        close(same.delta_vs_baseline_eur, 0.0);
    }

    fn usd(id: &str, entries: Vec<Entry>, rate: Option<f64>) -> PriceBook {
        PriceBook {
            currency: "USD".to_owned(),
            fx: rate.map(|rate| crate::prices::Fx {
                from: "USD".to_owned(),
                to: "EUR".to_owned(),
                rate,
                date: "2026-11-01".to_owned(),
                source: "synthetic".to_owned(),
                kind: "user".to_owned(),
            }),
            ..book(id, entries)
        }
    }

    #[test]
    fn books_in_one_currency_compare_in_it_when_one_has_no_rate() {
        let t = [1_000_000, 2_000_000, 1_000_000, 0, 500_000];
        let base = usd("a", vec![entry("m", A)], Some(0.5));
        let other = usd("b", vec![entry("m", [2.0, 10.0, 0.2, 2.5, 4.0])], None);
        let r = run(vec![request("m", false, t)], &base, &[other], &[], 1.0, &[]);
        // In USD, unconverted: the baseline's rate is not borrowed for the other book.
        assert_eq!(r.assumptions.amount_currency, "USD");
        assert!(r.assumptions.currency.contains("in USD"));
        close(
            r.provider_model.baseline.as_ref().unwrap().amount.eur,
            14.85,
        );
        let row = r
            .provider_model
            .rows
            .iter()
            .find(|x| x.prices == "alt-1")
            .unwrap();
        assert!(row.comparable && row.unpriced.is_empty());
        close(row.amount.eur, 9.9);
        close(row.delta_vs_baseline_eur, -4.95);

        // Both books with a rate: EUR as before, each at its own rate.
        let other = usd("b", vec![entry("m", [2.0, 10.0, 0.2, 2.5, 4.0])], Some(0.8));
        let r = run(vec![request("m", false, t)], &base, &[other], &[], 1.0, &[]);
        assert_eq!(r.assumptions.amount_currency, "EUR");
        close(
            r.provider_model.baseline.as_ref().unwrap().amount.eur,
            7.425,
        );
        let row = r.provider_model.rows.iter().find(|x| x.prices == "alt-1");
        close(row.unwrap().amount.eur, 7.92);

        // Different currencies, one without a rate: not comparable, as before.
        let eur = book("c", vec![entry("m", A)]);
        let other = usd("b", vec![entry("m", A)], None);
        let r = run(vec![request("m", false, t)], &eur, &[other], &[], 1.0, &[]);
        assert_eq!(r.assumptions.amount_currency, "EUR");
        let row = r.provider_model.rows.iter().find(|x| x.prices == "alt-1");
        let row = row.unwrap();
        assert!(!row.comparable && row.amount.eur.is_none());
        assert!(
            row.not_comparable_reason
                .as_deref()
                .unwrap()
                .contains("no exchange rate from USD to EUR")
        );
    }

    #[test]
    fn another_model_at_the_same_volume_is_priced_per_request() {
        let t = [1_000_000, 0, 0, 0, 1_000_000];
        let base = book(
            "a",
            vec![entry("m", A), entry("cheap", [0.5, 2.0, 0.05, 0.6, 1.0])],
        );
        let r = run(
            vec![request("m", false, t), request("m", false, t)],
            &base,
            &[],
            &["cheap"],
            1.0,
            &[],
        );
        // Baseline 2 x (3 + 15) = 36; as cheap 2 x (0.5 + 2) = 5.
        close(r.provider_model.baseline.as_ref().unwrap().amount.eur, 36.0);
        let row = r
            .provider_model
            .rows
            .iter()
            .find(|x| x.change == "other_model")
            .unwrap();
        assert_eq!(row.model.as_deref(), Some("cheap"));
        close(row.amount.eur, 5.0);
        close(row.delta_vs_baseline_eur, -31.0);
    }

    #[test]
    fn a_cache_hit_rate_changes_only_the_split_of_the_prompt() {
        // Prompt 1M: 200k fresh, 800k read; output 100k. Observed: 0.6 + 0.24 + 1.5 = 2.34.
        let t = [200_000, 800_000, 0, 0, 100_000];
        let base = book("a", vec![entry("m", A)]);
        let r = run(
            vec![request("m", false, t)],
            &base,
            &[],
            &[],
            1.0,
            &[50, 100],
        );
        let row = &r.provider_model.rows[0];
        close(row.amount.eur, 2.34);
        // 50 %: 500k read (0.15), 500k fresh (1.5), output 1.5 = 3.15.
        let h50 = &row.by_hit_rate[0];
        assert_eq!(
            (h50.hit_rate_pct, h50.read_tokens, h50.amount.kind),
            (50, 500_000, "scenario")
        );
        close(h50.amount.eur, 3.15);
        close(h50.delta_vs_baseline_eur, 3.15 - 2.34);
        // 100 %: 1M read (0.3), output 1.5 = 1.8.
        close(row.by_hit_rate[1].amount.eur, 1.8);
    }

    #[test]
    fn the_token_factor_scales_the_scenario_and_not_the_baseline() {
        let t = [1_000_000, 0, 0, 0, 1_000_000];
        let base = book("a", vec![entry("m", A)]);
        let r = run(vec![request("m", false, t)], &base, &[], &[], 1.3, &[]);
        close(r.provider_model.baseline.as_ref().unwrap().amount.eur, 18.0);
        let row = &r.provider_model.rows[0];
        assert_eq!(row.tokens.fresh, 1_300_000);
        close(row.amount.eur, 23.4);
        assert_eq!(r.assumptions.token_factor, 1.3);
        assert!(r.assumptions.tokens.contains("times 1.3"));
        // The default leaves the tokens as logged and names the tokenizer difference.
        let d = run(vec![request("m", false, t)], &base, &[], &[], 1.0, &[]);
        assert_eq!(d.provider_model.rows[0].tokens.fresh, 1_000_000);
        assert!(d.assumptions.token_factor_note.contains("No adjustment"));
    }

    #[test]
    fn a_missing_price_is_not_comparable_and_never_zero() {
        let t = [1_000_000, 0, 0, 0, 1_000_000];
        let base = book("a", vec![entry("m", A)]);
        let r = run(
            vec![request("m", false, t)],
            &base,
            &[],
            &["unknown-model"],
            1.0,
            &[50],
        );
        let row = r
            .provider_model
            .rows
            .iter()
            .find(|x| x.change == "other_model")
            .unwrap();
        assert_eq!((row.amount.eur, row.amount.completeness), (None, "unknown"));
        assert!(!row.comparable && row.delta_vs_baseline_eur.is_none());
        let why = row.not_comparable_reason.as_deref().unwrap();
        assert!(
            why.contains("unknown-model") && why.contains("no price"),
            "{why}"
        );
        assert!(row.by_hit_rate[0].amount.eur.is_none());
        assert_eq!(row.unpriced[0].requests, 1);

        // A baseline without a price makes every row not comparable, with its own reason.
        let alt = book("b", vec![entry("m", A)]);
        let none = book("c", vec![]);
        let r = run(vec![request("m", false, t)], &none, &[alt], &[], 1.0, &[]);
        let base = r.provider_model.baseline.as_ref().unwrap();
        assert_eq!(base.amount.eur, None);
        for row in &r.provider_model.rows {
            assert!(!row.comparable);
        }
        let priced = r
            .provider_model
            .rows
            .iter()
            .find(|x| x.prices == "alt-1")
            .unwrap();
        close(priced.amount.eur, 18.0);
        assert!(
            priced
                .not_comparable_reason
                .as_deref()
                .unwrap()
                .contains("baseline")
        );
    }

    #[test]
    fn a_partly_priced_row_is_a_lower_bound() {
        let t = [1_000_000, 0, 0, 0, 0];
        let base = book("a", vec![entry("m", A), entry("n", A)]);
        // The alternative book prices m only: the sum is at least the priced part.
        let alt = book("b", vec![entry("m", [1.0, 5.0, 0.1, 1.0, 2.0])]);
        let r = run(
            vec![request("m", false, t), request("n", false, t)],
            &base,
            &[alt],
            &[],
            1.0,
            &[],
        );
        let row = r
            .provider_model
            .rows
            .iter()
            .find(|x| x.prices == "alt-1")
            .unwrap();
        close(row.amount.eur, 1.0);
        assert_eq!(row.amount.completeness, "lower_bound");
        assert!(!row.comparable);
    }

    #[test]
    fn a_book_without_an_exchange_rate_gives_no_eur_amount() {
        let t = [1_000_000, 0, 0, 0, 0];
        let base = book("a", vec![entry("m", A)]);
        let mut usd = book("b", vec![entry("m", A)]);
        usd.currency = "USD".to_owned();
        let r = run(vec![request("m", false, t)], &base, &[usd], &[], 1.0, &[]);
        let row = r
            .provider_model
            .rows
            .iter()
            .find(|x| x.prices == "alt-1")
            .unwrap();
        assert_eq!(row.amount.eur, None);
        assert!(
            row.unpriced
                .iter()
                .any(|u| u.reason.contains("exchange rate"))
        );
        assert!(!row.comparable);
    }

    #[test]
    fn the_subagent_scenario_prices_only_subagent_requests_and_changes_at_the_prompt_tier() {
        let mut haiku = entry("haiku", [1.0, 5.0, 0.1, 1.25, 2.0]);
        haiku.tiers = vec![Tier {
            min_prompt_tokens: 100_000,
            rates: Rates {
                input: Some(2.0),
                output: Some(10.0),
                ..Rates::default()
            },
        }];
        let base = book("a", vec![entry("big", A), haiku]);
        let below = [99_999, 0, 0, 0, 1_000_000];
        let at = [100_000, 0, 0, 0, 1_000_000];
        let main = request("big", false, [1_000_000, 0, 0, 0, 0]);
        let r_below = run(
            vec![main.clone(), request("big", true, below)],
            &base,
            &[],
            &["haiku"],
            1.0,
            &[],
        );
        let r_at = run(
            vec![main, request("big", true, at)],
            &base,
            &[],
            &["haiku"],
            1.0,
            &[],
        );
        let sub = |r: &ScenarioReport| {
            let s = &r.subagents;
            assert_eq!(
                s.baseline.as_ref().unwrap().requests,
                1,
                "the main request is not in it"
            );
            s.rows[0].amount.eur
        };
        // 99,999 at the base rates: 0.099999 + 5 (the 1M output at 5); at 100,000 the tier: 0.2 + 10.
        close(sub(&r_below), 0.099999 + 5.0);
        close(sub(&r_at), 0.2 + 10.0);
        // The row cannot be read as advice: it carries a complete hypothesis and disadvantages.
        let row = &r_at.subagents.rows[0];
        let h = row.hypothesis.as_ref().unwrap();
        assert!(h.statement.contains("haiku") && h.test.contains("at least 5"));
        assert!(h.falsified_if.contains("rework"));
        assert!(r_at.subagents.caveats.iter().any(|c| c.contains("Quality")));
        assert!(r_at.subagents.caveats.iter().any(|c| c.contains("cache")));
    }

    #[test]
    fn the_subagent_scenario_needs_a_model_and_sub_agent_requests() {
        let t = [1_000, 0, 0, 0, 1_000];
        let base = book("a", vec![entry("m", A)]);
        let none = run(vec![request("m", false, t)], &base, &[], &["m"], 1.0, &[]);
        assert!(!none.subagents.available);
        assert!(
            none.subagents
                .reason
                .as_deref()
                .unwrap()
                .contains("no sub-agent")
        );
        let unnamed = run(vec![request("m", true, t)], &base, &[], &[], 1.0, &[]);
        assert!(
            unnamed
                .subagents
                .reason
                .as_deref()
                .unwrap()
                .contains("--scenario-model")
        );
        assert!(unnamed.subagents.rows.is_empty());
    }

    #[test]
    fn a_fast_request_priced_as_another_model_is_priced_at_standard_rates_and_counted() {
        let mut fast = entry("m", A);
        fast.modifiers = vec![Modifier {
            speed: Some("fast".to_owned()),
            geo: None,
            multiplier: 2.0,
        }];
        let base = book("a", vec![fast, entry("n", A)]);
        let mut r = request("m", false, [1_000_000, 0, 0, 0, 0]);
        r.speed = Some("fast".to_owned());
        let rep = run(vec![r], &base, &[], &["n"], 1.0, &[]);
        // As run: 3 x 2 (fast). As n: 3 at the standard rate; the row says so.
        close(
            rep.provider_model.baseline.as_ref().unwrap().amount.eur,
            6.0,
        );
        let row = rep
            .provider_model
            .rows
            .iter()
            .find(|x| x.change == "other_model")
            .unwrap();
        close(row.amount.eur, 3.0);
        assert!(row.notes[0].contains("1 requests"));
        // The same model keeps its speed.
        let same = rep
            .provider_model
            .rows
            .iter()
            .find(|x| x.change == "same_models_other_prices")
            .unwrap();
        close(same.amount.eur, 6.0);
    }

    #[test]
    fn check_refuses_an_output_without_assumptions_a_hypothesis_or_a_reason() {
        let t = [1_000, 0, 0, 0, 1_000];
        let base = book("a", vec![entry("m", A)]);
        let ok = run(vec![request("m", true, t)], &base, &[], &["m"], 1.0, &[]);
        let json = |r: &ScenarioReport| serde_json::to_value(r).unwrap();
        assert!(json(&ok)["subagents"]["rows"][0]["hypothesis"].is_object());

        let mut r = run(vec![request("m", true, t)], &base, &[], &["m"], 1.0, &[]);
        r.assumptions.items.clear();
        assert!(r.check().is_err());
        let mut r = run(vec![request("m", true, t)], &base, &[], &["m"], 1.0, &[]);
        r.subagents.rows[0]
            .hypothesis
            .as_mut()
            .unwrap()
            .falsified_if
            .clear();
        assert!(r.check().is_err());
        let mut r = run(vec![request("m", true, t)], &base, &[], &["m"], 1.0, &[]);
        r.subagents.rows[0].hypothesis = None;
        assert!(r.check().is_err());
        let mut r = run(vec![request("m", true, t)], &base, &[], &["m"], 1.0, &[]);
        r.provider_model.rows[0].not_comparable_reason = None;
        r.provider_model.rows[0].comparable = false;
        r.provider_model.rows[0].delta_vs_baseline_eur = None;
        assert!(r.check().is_err());
        let mut r = run(vec![request("m", true, t)], &base, &[], &["m"], 1.0, &[]);
        r.provider_model.rows[0].amount.kind = "reconstructed";
        assert!(r.check().is_err());
    }
}
