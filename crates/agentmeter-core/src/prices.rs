//! The price book: the one place prices come from.
//!
//! A [`PriceBook`] holds entries with their origin, quality, retrieval date and validity window,
//! rates in the currency the source names (per million tokens), optional prompt-size tiers and
//! price modifiers (fast mode, region). The budget report and the cache-lifetime estimate of
//! `cache-rebuild` read prices only through it. It is built from a local snapshot file
//! ([`crate::price_snapshot`]), from the price table of `agentmeter.toml`, or, for the cache ratios
//! alone, from [`PriceBook::builtin_ratios`].
//!
//! This module has no I/O. A price that is missing is never read as 0: the class stays unpriced.

use crate::daily::{Stage, Tokens};
use crate::time::parse_date_ms;
use serde::{Deserialize, Serialize};

pub const ORIGINS: [&str; 5] = [
    "manual",
    "provider_page",
    "openrouter_api",
    "litellm_json",
    "derived",
];
pub const QUALITIES: [&str; 4] = ["listed", "aggregator", "derived", "assumed"];

/// `speed` values of a log that need no price modifier.
pub(crate) const STANDARD_SPEEDS: [&str; 1] = ["standard"];
/// `inference_geo` values of a log that need no price modifier.
pub(crate) const NEUTRAL_GEOS: [&str; 2] = ["global", "not_available"];

/// Rates per million tokens in the currency of the book. A class without a rate is unpriced.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rates {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_read: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write_5m: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write_1h: Option<f64>,
}

impl Rates {
    fn values(&self) -> [Option<f64>; 5] {
        [
            self.input,
            self.output,
            self.cache_read,
            self.cache_write_5m,
            self.cache_write_1h,
        ]
    }

    /// `self` with every rate `over` names replaced.
    fn overlaid(&self, over: &Rates) -> Rates {
        Rates {
            input: over.input.or(self.input),
            output: over.output.or(self.output),
            cache_read: over.cache_read.or(self.cache_read),
            cache_write_5m: over.cache_write_5m.or(self.cache_write_5m),
            cache_write_1h: over.cache_write_1h.or(self.cache_write_1h),
        }
    }
}

/// Cache prices as a multiple of the input rate, for an entry that names no absolute rate.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CacheFactors {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_read: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write_5m: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write_1h: Option<f64>,
}

impl CacheFactors {
    pub fn is_empty(&self) -> bool {
        self.cache_read.is_none() && self.cache_write_5m.is_none() && self.cache_write_1h.is_none()
    }
}

/// Rates that replace the base rates of an entry for requests with at least `min_prompt_tokens`
/// of prompt (fresh input plus cache reads and writes). A rate the tier omits is the base rate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tier {
    pub min_prompt_tokens: u64,
    pub rates: Rates,
}

/// A multiplier on every rate of the entry for requests whose log says this `speed` and/or
/// `inference_geo`. A modifier names at least one of the two; one that names both needs both.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Modifier {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub geo: Option<String>,
    pub multiplier: f64,
}

/// One price of one model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    /// The model name as the log writes it, or a name ending in `*` that matches every model
    /// starting with it.
    pub model: String,
    /// One of [`ORIGINS`].
    pub origin: String,
    /// One of [`QUALITIES`].
    pub quality: String,
    /// Where the price is from: a URL or words.
    #[serde(default)]
    pub source: Option<String>,
    /// The day the price was read from its source (`YYYY-MM-DD`).
    pub retrieved_at: String,
    /// First and last day (inclusive) the source says the price holds. `null` is unknown, not
    /// unlimited.
    #[serde(default)]
    pub valid_from: Option<String>,
    #[serde(default)]
    pub valid_to: Option<String>,
    pub rates: Rates,
    #[serde(default, skip_serializing_if = "CacheFactors::is_empty")]
    pub cache_factors: CacheFactors,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tiers: Vec<Tier>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modifiers: Vec<Modifier>,
}

/// An exchange rate stored with a snapshot: `rate` EUR for one unit of `from`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fx {
    pub from: String,
    pub to: String,
    pub rate: f64,
    pub date: String,
    pub source: String,
    /// `user` (you stated it) or `ecb_reference`.
    pub kind: String,
}

/// Whether the day a price is used on lies in a window the source names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Validity {
    /// The entry names a validity window and the day is inside it.
    InWindow,
    /// The entry names no window: the price is from the day it was read, not from the day of use.
    Unknown,
}

pub enum Found<'a> {
    Entry(&'a Entry, Validity),
    NoEntry,
    /// Entries match the model, but none is valid on that day.
    NotValidOn,
}

/// Which rates a bucket of tokens was priced with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum TierUse {
    Base,
    /// The tier with this `min_prompt_tokens`.
    Tier(u64),
    /// The entry has tiers and the prompt size of the tokens is not known.
    Unknown,
}

/// Cache prices relative to the input rate of the same entry.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ratios {
    pub read: f64,
    pub write_5m: f64,
    pub write_1h: f64,
}

/// The part of a priced amount that each token class contributes, in the currency of the book. A
/// class without tokens or without a rate contributes 0 here and is named in [`Priced::missing`]
/// when it has tokens: 0 means "nothing priced", never "free".
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Parts {
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
    pub cache_write_5m: f64,
    pub cache_write_1h: f64,
}

/// Tokens priced with one entry.
#[derive(Debug)]
pub struct Priced {
    /// In the currency of the book, before any exchange rate; the sum of `parts`.
    pub native: f64,
    pub parts: Parts,
    /// Token classes that have tokens and no rate.
    pub missing: Vec<&'static str>,
    pub tier: TierUse,
    /// Product of the modifiers that matched; 1 when none did.
    pub multiplier: f64,
    /// At least one class with tokens had a rate (or there were no tokens to price).
    pub priced_any: bool,
    /// A `speed` or `inference_geo` that raises the price in general but has no modifier here:
    /// the figure is then a lower bound.
    pub unmatched: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct PriceBook {
    /// `snapshot_id` of the file the book was read from; `None` for the table of
    /// `agentmeter.toml` and the built-in ratios.
    pub snapshot_id: Option<String>,
    pub sha256: Option<String>,
    /// The day the table as a whole was read from its source.
    pub retrieved_at: String,
    pub source: String,
    pub currency: String,
    pub fx: Option<Fx>,
    pub entries: Vec<Entry>,
}

fn entry_matches(pattern: &str, model: &str) -> bool {
    match pattern.strip_suffix('*') {
        Some(prefix) => model.starts_with(prefix),
        None => pattern == model,
    }
}

fn contains_day(e: &Entry, day: &str) -> bool {
    e.valid_from.as_deref().is_none_or(|f| f <= day)
        && e.valid_to.as_deref().is_none_or(|t| day <= t)
}

impl PriceBook {
    /// The cache ratios of Anthropic's pricing page (retrieved 2026-12-14) and nothing else: no
    /// absolute rate. Used where no price table is given, for the ratio-based estimate of
    /// `cache-rebuild`. The last entry is the fallback for any other model and is marked
    /// `assumed`: the earlier list ratio, not a statement about that model.
    pub fn builtin_ratios() -> PriceBook {
        const PAGE: &str = "https://platform.claude.com/docs/en/about-claude/pricing";
        let entry = |model: &str, read: f64, quality: &str, origin: &str| Entry {
            model: model.to_owned(),
            origin: origin.to_owned(),
            quality: quality.to_owned(),
            source: Some(PAGE.to_owned()),
            retrieved_at: "2026-12-14".to_owned(),
            valid_from: None,
            valid_to: None,
            rates: Rates {
                input: Some(1.0),
                output: None,
                cache_read: Some(read),
                cache_write_5m: Some(1.25),
                cache_write_1h: Some(2.0),
            },
            cache_factors: CacheFactors::default(),
            tiers: Vec::new(),
            modifiers: Vec::new(),
        };
        PriceBook {
            snapshot_id: None,
            sha256: None,
            retrieved_at: "2026-12-14".to_owned(),
            source: "cache ratios of the Anthropic pricing page, built in".to_owned(),
            currency: "ratio".to_owned(),
            fx: None,
            entries: vec![
                entry("claude-fable*", 0.025, "listed", "provider_page"),
                entry("claude-mythos*", 0.025, "listed", "provider_page"),
                entry("claude-opus-5-5*", 0.05, "listed", "provider_page"),
                entry("claude-sonnet-5-5*", 0.05, "listed", "provider_page"),
                entry("*", 0.1, "assumed", "manual"),
            ],
        }
    }

    /// The factor that turns an amount in the currency of the book into EUR: 1 for EUR, the rate
    /// of the `fx` block otherwise, `None` when there is none.
    pub fn eur_factor(&self) -> Option<f64> {
        if self.currency == "EUR" {
            Some(1.0)
        } else {
            self.fx.as_ref().map(|f| f.rate)
        }
    }

    /// Every prompt size at which some entry's price changes.
    pub fn thresholds(&self) -> Vec<u64> {
        let mut all: Vec<u64> = self
            .entries
            .iter()
            .flat_map(|e| e.tiers.iter().map(|t| t.min_prompt_tokens))
            .collect();
        all.sort_unstable();
        all.dedup();
        all
    }

    /// The entry for `model` on `day` (`YYYY-MM-DD`): an exact name first, else the longest
    /// `prefix*` that matches. Among entries of that name, one whose window holds the day beats
    /// one without a window.
    pub fn find(&self, model: &str, day: &str) -> Found<'_> {
        let exact: Vec<&Entry> = self.entries.iter().filter(|e| e.model == model).collect();
        let group = if exact.is_empty() {
            let best = self
                .entries
                .iter()
                .filter(|e| e.model.ends_with('*') && entry_matches(&e.model, model))
                .map(|e| e.model.as_str())
                .max_by_key(|m| m.len());
            match best {
                Some(name) => self.entries.iter().filter(|e| e.model == name).collect(),
                None => return Found::NoEntry,
            }
        } else {
            exact
        };
        let windowed =
            |e: &Entry| (e.valid_from.is_some() || e.valid_to.is_some()) && contains_day(e, day);
        if let Some(e) = group.iter().find(|e| windowed(e)) {
            return Found::Entry(e, Validity::InWindow);
        }
        match group
            .iter()
            .find(|e| e.valid_from.is_none() && e.valid_to.is_none())
        {
            Some(e) => Found::Entry(e, Validity::Unknown),
            None => Found::NotValidOn,
        }
    }

    /// Cache prices of `model` on `day` relative to its input rate; `None` unless the entry
    /// prices input and all three cache classes.
    pub fn ratios(&self, model: &str, day: &str) -> Option<Ratios> {
        let Found::Entry(entry, _) = self.find(model, day) else {
            return None;
        };
        let rates = resolve(entry, None);
        let input = rates.input.filter(|i| *i > 0.0)?;
        Some(Ratios {
            read: rates.cache_read? / input,
            write_5m: rates.cache_write_5m? / input,
            write_1h: rates.cache_write_1h? / input,
        })
    }
}

/// The rates of `entry` at `tier`: the base rates overlaid with the tier's, cache classes still
/// without a rate derived from the entry's factors and the input rate in force.
fn resolve(entry: &Entry, tier: Option<&Tier>) -> Rates {
    let mut rates = match tier {
        Some(t) => entry.rates.overlaid(&t.rates),
        None => entry.rates.clone(),
    };
    if let Some(input) = rates.input {
        let f = &entry.cache_factors;
        rates.cache_read = rates.cache_read.or(f.cache_read.map(|x| x * input));
        rates.cache_write_5m = rates.cache_write_5m.or(f.cache_write_5m.map(|x| x * input));
        rates.cache_write_1h = rates.cache_write_1h.or(f.cache_write_1h.map(|x| x * input));
    }
    rates
}

/// The tier of `entry` that applies to tokens of this prompt-size bucket. A bucket that a tier
/// threshold cuts in two, or one whose size is unknown, has no single tier.
pub fn tier_for(entry: &Entry, stage: Option<Stage>) -> TierUse {
    if entry.tiers.is_empty() {
        return TierUse::Base;
    }
    let Some(stage) = stage else {
        return TierUse::Unknown;
    };
    let cut = entry.tiers.iter().any(|t| {
        t.min_prompt_tokens > stage.from && stage.below.is_none_or(|b| t.min_prompt_tokens < b)
    });
    if cut {
        return TierUse::Unknown;
    }
    entry
        .tiers
        .iter()
        .filter(|t| t.min_prompt_tokens <= stage.from)
        .map(|t| t.min_prompt_tokens)
        .max()
        .map_or(TierUse::Base, TierUse::Tier)
}

/// The tier of `entry` for a request with a prompt of `prompt` tokens.
pub fn tier_of_prompt(entry: &Entry, prompt: u64) -> TierUse {
    entry
        .tiers
        .iter()
        .filter(|t| t.min_prompt_tokens <= prompt)
        .map(|t| t.min_prompt_tokens)
        .max()
        .map_or(TierUse::Base, TierUse::Tier)
}

fn matched(entry: &Entry, speed: Option<&str>, geo: Option<&str>) -> (f64, Vec<String>) {
    let mut multiplier = 1.0;
    let (mut speed_named, mut geo_named) = (false, false);
    for m in &entry.modifiers {
        let speed_ok = m.speed.as_deref().is_none_or(|s| speed == Some(s));
        let geo_ok = m.geo.as_deref().is_none_or(|g| geo == Some(g));
        if speed_ok && geo_ok {
            multiplier *= m.multiplier;
            speed_named |= m.speed.is_some();
            geo_named |= m.geo.is_some();
        }
    }
    let mut unmatched = Vec::new();
    if let Some(s) = speed
        && !STANDARD_SPEEDS.contains(&s)
        && !speed_named
    {
        unmatched.push(format!("speed {s}"));
    }
    if let Some(g) = geo
        && !NEUTRAL_GEOS.contains(&g)
        && !geo_named
    {
        unmatched.push(format!("region {g}"));
    }
    (multiplier, unmatched)
}

/// Prices `tokens` with `entry` at `tier`, `speed` and `geo`. A class with tokens and no rate is
/// listed in `missing` and adds nothing; it is never 0 euros.
pub fn price(
    entry: &Entry,
    tokens: &Tokens,
    tier: TierUse,
    speed: Option<&str>,
    geo: Option<&str>,
) -> Priced {
    let chosen = match tier {
        TierUse::Tier(min) => entry.tiers.iter().find(|t| t.min_prompt_tokens == min),
        _ => None,
    };
    let rates = resolve(entry, chosen);
    let (multiplier, unmatched) = matched(entry, speed, geo);
    let counts = [
        ("input", tokens.fresh),
        ("output", tokens.output),
        ("cache read", tokens.cache_read),
        ("cache write 5m", tokens.cache_write_5m),
        ("cache write 1h", tokens.cache_write_1h),
    ];
    let mut native = 0.0;
    let mut missing = Vec::new();
    let mut any = false;
    let mut amounts = [0.0; 5];
    for (((name, count), rate), amount) in counts
        .into_iter()
        .zip(rates.values())
        .zip(amounts.iter_mut())
    {
        if count == 0 {
            continue;
        }
        match rate {
            Some(r) => {
                *amount = count as f64 * r * multiplier / 1_000_000.0;
                native += *amount;
                any = true;
            }
            None => missing.push(name),
        }
    }
    Priced {
        native,
        parts: Parts {
            input: amounts[0],
            output: amounts[1],
            cache_read: amounts[2],
            cache_write_5m: amounts[3],
            cache_write_1h: amounts[4],
        },
        priced_any: any || missing.is_empty(),
        missing,
        tier,
        multiplier,
        unmatched,
    }
}

/// Checks the dates and numbers of an entry; the place names it in the error.
pub fn validate_entry(e: &Entry) -> Result<(), String> {
    let place = format!("entry `{}`", e.model);
    if e.model.trim().is_empty() {
        return Err("an entry has no model name".to_owned());
    }
    if !ORIGINS.contains(&e.origin.as_str()) {
        return Err(format!(
            "{place}: origin `{}` is not one of {}",
            e.origin,
            ORIGINS.join(", ")
        ));
    }
    if !QUALITIES.contains(&e.quality.as_str()) {
        return Err(format!(
            "{place}: quality `{}` is not one of {}",
            e.quality,
            QUALITIES.join(", ")
        ));
    }
    let date = |name: &str, d: &str| -> Result<(), String> {
        parse_date_ms(d)
            .map(|_| ())
            .ok_or_else(|| format!("{place}: {name} `{d}` is not a date like 2026-12-01"))
    };
    date("retrieved_at", &e.retrieved_at)?;
    for (name, d) in [("valid_from", &e.valid_from), ("valid_to", &e.valid_to)] {
        if let Some(d) = d {
            date(name, d)?;
        }
    }
    if let (Some(f), Some(t)) = (&e.valid_from, &e.valid_to)
        && f > t
    {
        return Err(format!("{place}: valid_from {f} is after valid_to {t}"));
    }
    let number = |name: &str, v: Option<f64>| -> Result<(), String> {
        match v {
            Some(x) if !x.is_finite() || x < 0.0 => {
                Err(format!("{place}: {name} must be a number, 0 or more"))
            }
            _ => Ok(()),
        }
    };
    let rates = |r: &Rates| -> Result<(), String> {
        for (name, v) in [
            "input",
            "output",
            "cache_read",
            "cache_write_5m",
            "cache_write_1h",
        ]
        .into_iter()
        .zip(r.values())
        {
            number(name, v)?;
        }
        Ok(())
    };
    rates(&e.rates)?;
    let f = &e.cache_factors;
    number("cache_factors.cache_read", f.cache_read)?;
    number("cache_factors.cache_write_5m", f.cache_write_5m)?;
    number("cache_factors.cache_write_1h", f.cache_write_1h)?;
    let mut last = 0;
    for t in &e.tiers {
        if t.min_prompt_tokens == 0 || t.min_prompt_tokens <= last {
            return Err(format!(
                "{place}: tiers need `min_prompt_tokens` above 0, in ascending order and not repeated"
            ));
        }
        last = t.min_prompt_tokens;
        rates(&t.rates)?;
    }
    for m in &e.modifiers {
        if m.speed.is_none() && m.geo.is_none() {
            return Err(format!("{place}: a modifier names `speed`, `geo` or both"));
        }
        if !m.multiplier.is_finite() || m.multiplier <= 0.0 {
            return Err(format!("{place}: a modifier's multiplier must be above 0"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn entry(model: &str, input: f64, output: f64) -> Entry {
        Entry {
            model: model.to_owned(),
            origin: "manual".to_owned(),
            quality: "listed".to_owned(),
            source: None,
            retrieved_at: "2026-12-01".to_owned(),
            valid_from: None,
            valid_to: None,
            rates: Rates {
                input: Some(input),
                output: Some(output),
                ..Rates::default()
            },
            cache_factors: CacheFactors::default(),
            tiers: Vec::new(),
            modifiers: Vec::new(),
        }
    }

    fn haiku() -> Entry {
        let mut e = entry("haiku", 1.0, 5.0);
        e.cache_factors = CacheFactors {
            cache_read: Some(0.1),
            cache_write_5m: Some(1.25),
            cache_write_1h: Some(2.0),
        };
        e.tiers = vec![Tier {
            min_prompt_tokens: 100_000,
            rates: Rates {
                input: Some(5.0),
                output: Some(25.0),
                ..Rates::default()
            },
        }];
        e
    }

    #[test]
    fn the_tier_changes_exactly_at_its_threshold() {
        let e = haiku();
        for (prompt, tier) in [
            (99_999, TierUse::Base),
            (100_000, TierUse::Tier(100_000)),
            (100_001, TierUse::Tier(100_000)),
        ] {
            assert_eq!(tier_of_prompt(&e, prompt), tier, "{prompt}");
        }
        // A bucket that the threshold cuts in two has no single tier; whole buckets do.
        let stage = |from, below| Some(Stage { from, below });
        assert_eq!(tier_for(&e, stage(0, Some(100_000))), TierUse::Base);
        assert_eq!(tier_for(&e, stage(100_000, None)), TierUse::Tier(100_000));
        assert_eq!(tier_for(&e, stage(0, Some(200_000))), TierUse::Unknown);
        assert_eq!(tier_for(&e, None), TierUse::Unknown);
        assert_eq!(tier_for(&entry("x", 1.0, 1.0), None), TierUse::Base);
    }

    #[test]
    fn a_tier_derives_cache_rates_from_its_own_input_rate() {
        let e = haiku();
        let t = Tokens {
            requests: 1,
            cache_read: 1_000_000,
            ..Tokens::default()
        };
        assert_eq!(price(&e, &t, TierUse::Base, None, None).native, 0.1);
        assert_eq!(
            price(&e, &t, TierUse::Tier(100_000), None, None).native,
            0.5
        );
    }

    #[test]
    fn fast_and_region_modifiers_multiply_and_unknown_ones_are_flagged() {
        let mut e = entry("opus", 4.0, 20.0);
        e.modifiers = vec![
            Modifier {
                speed: Some("fast".into()),
                geo: None,
                multiplier: 2.0,
            },
            Modifier {
                speed: None,
                geo: Some("us".into()),
                multiplier: 1.1,
            },
        ];
        let t = Tokens {
            requests: 1,
            output: 1_000_000,
            ..Tokens::default()
        };
        let p = |s, g| price(&e, &t, TierUse::Base, s, g);
        assert_eq!(p(Some("standard"), Some("global")).native, 20.0);
        assert_eq!(p(Some("fast"), None).native, 40.0);
        assert!((p(Some("fast"), Some("us")).native - 44.0).abs() < 1e-9);
        let other = p(Some("turbo"), Some("eu"));
        assert_eq!(other.native, 20.0);
        assert_eq!(other.unmatched, ["speed turbo", "region eu"]);
        assert!(p(Some("fast"), None).unmatched.is_empty());
    }

    #[test]
    fn a_class_without_a_rate_is_missing_and_adds_nothing() {
        let e = entry("m", 2.0, 10.0);
        let t = Tokens {
            requests: 1,
            fresh: 1_000_000,
            cache_write_1h: 1_000_000,
            ..Tokens::default()
        };
        let p = price(&e, &t, TierUse::Base, None, None);
        assert_eq!(p.native, 2.0);
        assert_eq!(p.missing, ["cache write 1h"]);
    }

    #[test]
    fn exact_names_beat_wildcards_the_longest_wildcard_wins_and_windows_are_by_day() {
        let mut book = PriceBook::builtin_ratios();
        book.entries = vec![
            entry("a*", 1.0, 1.0),
            entry("ab*", 2.0, 2.0),
            entry("abc", 3.0, 3.0),
        ];
        let input = |model: &str| match book.find(model, "2026-12-01") {
            Found::Entry(e, _) => e.rates.input,
            _ => None,
        };
        assert_eq!(input("abc"), Some(3.0));
        assert_eq!(input("abd"), Some(2.0));
        assert_eq!(input("axe"), Some(1.0));
        assert!(matches!(book.find("b", "2026-12-01"), Found::NoEntry));

        let mut old = entry("w", 1.0, 1.0);
        old.valid_from = Some("2026-01-01".into());
        old.valid_to = Some("2026-06-30".into());
        let mut new = entry("w", 2.0, 2.0);
        new.valid_from = Some("2026-07-01".into());
        book.entries = vec![old, new];
        let at = |book: &PriceBook, day: &str| match book.find("w", day) {
            Found::Entry(e, v) => Some((e.rates.input.unwrap(), v)),
            _ => None,
        };
        assert_eq!(at(&book, "2026-06-30"), Some((1.0, Validity::InWindow)));
        assert_eq!(at(&book, "2026-07-01"), Some((2.0, Validity::InWindow)));
        assert_eq!(at(&book, "2025-12-31"), None);
        assert!(matches!(book.find("w", "2025-12-31"), Found::NotValidOn));
        // An entry without a window is used for any day and says so.
        book.entries = vec![entry("w", 5.0, 5.0)];
        assert_eq!(at(&book, "2020-01-01"), Some((5.0, Validity::Unknown)));
    }

    #[test]
    fn the_builtin_cache_ratios_follow_the_model_family() {
        let book = PriceBook::builtin_ratios();
        let read = |m: &str| book.ratios(m, "2026-12-01").unwrap().read;
        assert_eq!(read("claude-sonnet-5-5"), 0.05);
        assert_eq!(read("claude-opus-5-5"), 0.05);
        assert_eq!(read("claude-fable-5-2"), 0.025);
        assert_eq!(read("claude-haiku-5-5"), 0.1);
        assert_eq!(read("unknown"), 0.1);
        let r = book.ratios("claude-opus-5-5", "2026-12-01").unwrap();
        assert_eq!((r.write_5m, r.write_1h), (1.25, 2.0));
    }

    #[test]
    fn entries_are_validated() {
        let ok = entry("m", 1.0, 2.0);
        assert!(validate_entry(&ok).is_ok());
        let mut bad = ok.clone();
        bad.origin = "guess".into();
        assert!(validate_entry(&bad).unwrap_err().contains("origin"));
        let mut bad = ok.clone();
        bad.valid_from = Some("2026-02-01".into());
        bad.valid_to = Some("2026-01-01".into());
        assert!(validate_entry(&bad).unwrap_err().contains("after"));
        let mut bad = ok.clone();
        bad.rates.input = Some(-1.0);
        assert!(validate_entry(&bad).is_err());
        let mut bad = ok;
        bad.modifiers = vec![Modifier {
            speed: None,
            geo: None,
            multiplier: 2.0,
        }];
        assert!(validate_entry(&bad).unwrap_err().contains("modifier"));
    }
}
