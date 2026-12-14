//! Reconciliation: agentmeter's reconstruction of each session against the cost the tool wrote
//! into the log itself (Claude Code `cost-state`).
//!
//! The tool's figure is its own estimate at list prices, never a bill. It is shown as
//! `tool_estimated`, kept next to the reconstruction and never mixed with it. The comparison is
//! a check of the token reading and the price book: a session that agrees within the tolerance
//! says the two are consistent; one that does not gets a cause class from what the logs show.
//!
//! This module has no I/O. It compares the tool's USD with the book's native amounts, so it needs
//! a book in USD.

use crate::economics::{
    CONFIRMED_SHARE_PCT, Hypothesis, KIND_RECONSTRUCTED, KIND_TOOL, Reading, Resolved, Resolver,
    SESSION_TOLERANCE_PCT, request_tokens,
};
use crate::model::{Dataset, Request};
use crate::prices::{PriceBook, TierUse, price, tier_of_prompt};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};

/// Outliers listed; the counts by cause cover all of them.
const OUTLIERS_LISTED: usize = 10;
/// Token counts of a model that differ by more than this share (of the tool's) are "tokens
/// differ". Uncalibrated.
const TOKEN_TOLERANCE_PCT: f64 = 1.0;
/// Share of the tool's extra tokens that are cache reads, from which they are read as requests
/// the transcript does not store. Uncalibrated.
const SIDE_REQUEST_READ_SHARE: f64 = 0.9;

#[derive(Debug, Clone, Serialize)]
pub struct Usd {
    pub usd: f64,
    /// `reconstructed` or `tool_estimated`.
    pub kind: &'static str,
}

#[derive(Debug, Serialize)]
pub struct Outlier {
    pub session: String,
    /// The tool's cost of the models the logs also hold requests for.
    pub tool: Usd,
    pub reconstructed: Usd,
    /// Reconstruction against the tool's figure in percent; `null` when the tool's is 0.
    pub deviation_pct: Option<f64>,
    /// One of `tool_price_unknown`, `unlogged_side_requests`, `tool_counts_more_tokens`,
    /// `logs_hold_more_tokens`, `fast_or_region`, `prompt_tier`, `price_differs`.
    pub cause: &'static str,
    /// Model names, as the logs write them, that both the logs and the tool's state hold.
    pub models: Vec<String>,
    /// The tool's cost of models the logs hold no request for, not part of the comparison.
    pub tool_only_models_usd: f64,
}

#[derive(Debug, Serialize)]
pub struct CauseCount {
    pub cause: &'static str,
    pub sessions: u64,
}

#[derive(Debug, Serialize)]
pub struct NotComparable {
    pub reason: String,
    pub sessions: u64,
}

#[derive(Debug, Serialize)]
pub struct Reconciliation {
    pub available: bool,
    pub reason: Option<String>,
    /// Always "estimated by the tool": what the tool's figure is.
    pub label: &'static str,
    pub currency: &'static str,
    pub tolerance_pct: f64,
    pub confirmed_share_pct: f64,
    /// Sessions with a `cost-state` entry.
    pub sessions_with_tool_state: u64,
    pub sessions_compared: u64,
    pub sessions_within_tolerance: u64,
    /// Compared sessions that are also within the tolerance when the tool's cost of models the
    /// logs hold no request for is counted (the full session figure).
    pub sessions_within_tolerance_full: u64,
    pub share_within_pct: Option<f64>,
    /// Compared sessions whose token counts of the shared models agree with the tool's within
    /// 1 %, and how many of those are within the cost tolerance: where the tokens agree, a
    /// deviation is the price's.
    pub sessions_tokens_agree: u64,
    pub sessions_tokens_agree_within: u64,
    /// At least `confirmed_share_pct` of the compared sessions are within the tolerance; `null`
    /// when none could be compared.
    pub confirmed: Option<bool>,
    /// Sessions with requests in the logs and no `cost-state` entry.
    pub sessions_without_tool_state: u64,
    /// Compared sessions outside the tolerance whose difference is requests the transcript does
    /// not store (cause `unlogged_side_requests`): the tool bills them, the logs cannot show
    /// them, so the reconstruction is a lower bound there.
    pub sessions_unlogged_side_requests: u64,
    /// Requests of the compared sessions left out because they lie outside the window the tool
    /// counted (before the start of its process or after its latest entry).
    pub requests_outside_window: u64,
    /// Over the compared sessions: the tool's cost of the models both sides hold, and ours.
    pub tool_total: Option<Usd>,
    pub reconstructed_total: Option<Usd>,
    pub deviation_pct_total: Option<f64>,
    /// The tool's cost of models the logs hold no request for (background calls the transcript
    /// does not store), over the compared sessions; not in the comparison above.
    pub tool_only_models_usd: Option<Usd>,
    pub causes: Vec<CauseCount>,
    pub not_comparable: Vec<NotComparable>,
    pub outliers: Vec<Outlier>,
    pub reading: Reading,
}

fn usd_short(v: f64) -> String {
    format!("${v:.2}")
}

fn empty(reason: String) -> Reconciliation {
    Reconciliation {
        available: false,
        reason: Some(reason),
        label: crate::model::ToolEstimatedCost::LABEL,
        currency: "USD",
        tolerance_pct: SESSION_TOLERANCE_PCT,
        confirmed_share_pct: CONFIRMED_SHARE_PCT,
        sessions_with_tool_state: 0,
        sessions_compared: 0,
        sessions_within_tolerance: 0,
        sessions_within_tolerance_full: 0,
        share_within_pct: None,
        sessions_tokens_agree: 0,
        sessions_tokens_agree_within: 0,
        confirmed: None,
        sessions_without_tool_state: 0,
        sessions_unlogged_side_requests: 0,
        requests_outside_window: 0,
        tool_total: None,
        reconstructed_total: None,
        deviation_pct_total: None,
        tool_only_models_usd: None,
        causes: Vec::new(),
        not_comparable: Vec::new(),
        outliers: Vec::new(),
        reading: Reading {
            observation: "No comparison with the tool's own cost was possible.".to_owned(),
            interpretation: "Nothing to confirm or contradict.".to_owned(),
            hypothesis: None,
        },
    }
}

/// The log's model name without a context-size suffix such as `[1m]`.
fn normal(model: &str) -> &str {
    match model.find('[') {
        Some(i) if model.ends_with(']') => &model[..i],
        _ => model,
    }
}

#[derive(Default)]
struct ModelSum {
    tokens: u64,
    cache_read: u64,
    native: f64,
    /// A price modifier applied or was missing (fast mode, region).
    modified: bool,
    /// A prompt-size tier applied.
    tiered: bool,
}

/// Compares every session that has both requests and a `cost-state`, over the requests inside
/// the window the tool counted (not only one month: the tool's figure is cumulative over the
/// process that wrote it).
pub fn run(dataset: &Dataset, book: &PriceBook) -> Reconciliation {
    if dataset.tool_states.is_empty() {
        return empty(
            "this source has no cost-state entries; only Claude Code writes the tool's own cost"
                .to_owned(),
        );
    }
    if book.currency != "USD" {
        return empty(format!(
            "the tool's cost is in USD and the price book is in {}; the comparison needs a book with USD prices (a snapshot), not a converted table",
            book.currency
        ));
    }
    let mut by_session: HashMap<&str, Vec<&Request>> = HashMap::new();
    for r in &dataset.requests {
        by_session.entry(r.session.as_str()).or_default().push(r);
    }
    let with_state: std::collections::HashSet<&str> = dataset
        .tool_states
        .iter()
        .map(|s| s.session.as_str())
        .collect();
    let without_state = by_session
        .iter()
        .filter(|(s, reqs)| !with_state.contains(*s) && reqs.iter().any(|r| r.context() > 0))
        .count() as u64;
    let mut resolver = Resolver::new(book);
    let mut not_comparable: BTreeMap<String, u64> = BTreeMap::new();
    let mut outliers: Vec<Outlier> = Vec::new();
    let (mut compared, mut within, mut within_full) = (0u64, 0u64, 0u64);
    let (mut agree, mut agree_within) = (0u64, 0u64);
    let mut outside_window = 0u64;
    let (mut tool_total, mut ours_total, mut tool_only_total) = (0.0, 0.0, 0.0);
    for state in &dataset.tool_states {
        let Some(requests) = by_session.get(state.session.as_str()) else {
            *not_comparable
                .entry(
                    "no request of the session in the logs (deleted, or read from elsewhere)"
                        .to_owned(),
                )
                .or_default() += 1;
            continue;
        };
        let in_window = |r: &&&Request| {
            state.start_ms.is_none_or(|s| r.time_ms >= s)
                && state.end_ms.is_none_or(|e| r.time_ms <= e)
        };
        let counted: Vec<&Request> = requests
            .iter()
            .filter(|r| r.context() + r.output > 0)
            .filter(in_window)
            .copied()
            .collect();
        let outside = requests
            .iter()
            .filter(|r| r.context() + r.output > 0)
            .count()
            - counted.len();
        if counted.is_empty() && outside > 0 {
            *not_comparable
                .entry("no request of the session inside the window the tool counted".to_owned())
                .or_default() += 1;
            continue;
        }
        let mut models: BTreeMap<&str, ModelSum> = BTreeMap::new();
        let mut why: Option<String> = None;
        for r in counted {
            let (_, resolved) = resolver.lookup(r.time_ms, &r.model);
            let Resolved::Entry(index, _) = resolved else {
                why.get_or_insert_with(|| {
                    "a model of the session has no price valid on its days".to_owned()
                });
                continue;
            };
            let entry = &book.entries[index];
            let tier = tier_of_prompt(entry, r.context());
            let p = price(
                entry,
                &request_tokens(r),
                tier,
                r.speed.as_deref(),
                r.inference_geo.as_deref(),
            );
            if !p.missing.is_empty() {
                why.get_or_insert_with(|| {
                    format!(
                        "the price book has no price for {} of a model of the session",
                        p.missing.join(", ")
                    )
                });
                continue;
            }
            let sum = models.entry(normal(&r.model)).or_default();
            sum.tokens += r.context() + r.output;
            sum.cache_read += r.cache_read;
            sum.native += p.native;
            sum.modified |= !p.unmatched.is_empty() || (p.multiplier - 1.0).abs() > f64::EPSILON;
            sum.tiered |= matches!(tier, TierUse::Tier(_));
        }
        if let Some(reason) = why {
            *not_comparable.entry(reason).or_default() += 1;
            continue;
        }
        // The tool's figure by normalised model name.
        let mut theirs: BTreeMap<&str, (f64, u64, u64)> = BTreeMap::new();
        for (name, m) in &state.models {
            let at = theirs.entry(normal(name)).or_default();
            at.0 += m.cost_usd;
            at.1 += m.input + m.output + m.cache_read + m.cache_write;
            at.2 += m.cache_read;
        }
        // Like with like: only models both sides hold. The tool also bills background calls
        // (titles, summaries) whose requests the transcript does not store.
        let matched: Vec<&str> = models
            .keys()
            .filter(|m| theirs.contains_key(**m))
            .copied()
            .collect();
        if matched.is_empty() {
            *not_comparable
                .entry(if theirs.is_empty() {
                    "the tool's state names no model".to_owned()
                } else {
                    "no model in common between the logs and the tool's state".to_owned()
                })
                .or_default() += 1;
            continue;
        }
        let tool_cost: f64 = matched.iter().map(|m| theirs[m].0).sum();
        let tool_tokens: u64 = matched.iter().map(|m| theirs[m].1).sum();
        let ours: f64 = matched.iter().map(|m| models[m].native).sum();
        let our_tokens: u64 = matched.iter().map(|m| models[m].tokens).sum();
        let tool_reads: u64 = matched.iter().map(|m| theirs[m].2).sum();
        let our_reads: u64 = matched.iter().map(|m| models[m].cache_read).sum();
        let tool_only: f64 = theirs
            .iter()
            .filter(|(m, _)| !models.contains_key(**m))
            .map(|(_, v)| v.0)
            .sum();
        let logs_only: f64 = models
            .iter()
            .filter(|(m, _)| !theirs.contains_key(**m))
            .map(|(_, v)| v.native)
            .sum();
        tool_total += tool_cost;
        ours_total += ours;
        tool_only_total += tool_only;
        compared += 1;
        outside_window += outside as u64;
        let deviation = (tool_cost > 0.0).then(|| (ours - tool_cost) / tool_cost * 100.0);
        let ok = match deviation {
            Some(d) => d.abs() <= SESSION_TOLERANCE_PCT,
            None => ours <= 1e-12,
        };
        let (full_tool, full_ours) = (tool_cost + tool_only, ours + logs_only);
        let ok_full = if full_tool > 0.0 {
            ((full_ours - full_tool) / full_tool * 100.0).abs() <= SESSION_TOLERANCE_PCT
        } else {
            full_ours <= 1e-12
        };
        within_full += u64::from(ok && ok_full);
        if tool_tokens > 0
            && (our_tokens as f64 - tool_tokens as f64).abs() / tool_tokens as f64 * 100.0
                <= TOKEN_TOLERANCE_PCT
        {
            agree += 1;
            agree_within += u64::from(ok);
        }
        if ok {
            within += 1;
            continue;
        }
        outliers.push(Outlier {
            session: state.session.clone(),
            tool: Usd {
                usd: tool_cost,
                kind: KIND_TOOL,
            },
            reconstructed: Usd {
                usd: ours,
                kind: KIND_RECONSTRUCTED,
            },
            deviation_pct: deviation.map(|d| (d * 100.0).round() / 100.0),
            cause: cause(
                state.unknown_model_cost,
                (our_tokens, tool_tokens),
                (our_reads, tool_reads),
                matched.iter().map(|m| &models[m]),
            ),
            models: matched.iter().map(|m| (*m).to_owned()).collect(),
            tool_only_models_usd: tool_only,
        });
    }
    let mut causes: BTreeMap<&'static str, u64> = BTreeMap::new();
    for o in &outliers {
        *causes.entry(o.cause).or_default() += 1;
    }
    outliers.sort_by(|a, b| {
        let key = |o: &Outlier| o.deviation_pct.map_or(f64::INFINITY, f64::abs);
        key(b)
            .partial_cmp(&key(a))
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.session.cmp(&b.session))
    });
    outliers.truncate(OUTLIERS_LISTED);
    let side = causes.get("unlogged_side_requests").copied().unwrap_or(0);
    let share =
        (compared > 0).then(|| (within as f64 / compared as f64 * 10_000.0).round() / 100.0);
    let confirmed = share.map(|s| s >= CONFIRMED_SHARE_PCT);
    let total_dev = (tool_total > 0.0 && compared > 0)
        .then(|| ((ours_total - tool_total) / tool_total * 10_000.0).round() / 100.0);
    let sessions = dataset.tool_states.len() as u64;
    let not_comparable: Vec<NotComparable> = not_comparable
        .into_iter()
        .map(|(reason, sessions)| NotComparable { reason, sessions })
        .collect();
    let reading = Reading {
        observation: match share {
            Some(s) => format!(
                "{within} of {compared} comparable sessions ({s:.1} %) lie within {SESSION_TOLERANCE_PCT:.0} % of the tool's own cost estimate for the models both sides hold; over all of them the reconstruction is {} of it. Where the token counts agree with the tool's within {TOKEN_TOLERANCE_PCT:.0} % ({agree} sessions), {agree_within} are within the cost tolerance. {within_full} of the compared sessions are also within it when the tool's cost of models the logs hold no request for ({}) is counted. {} of {sessions} sessions with a cost-state could not be compared.",
                total_dev.map_or("unknown".to_owned(), |d| format!("{d:+.2} %")),
                usd_short(tool_only_total),
                sessions - compared
            ),
            None => format!("None of the {sessions} sessions with a cost-state could be compared."),
        } + &if side > 0 {
            format!(" {side} more differ by tokens that are almost all cache reads the tool counted and the transcript does not hold: requests it does not store (a side request per turn on the conversation's cache). For those sessions the reconstruction is a lower bound; with them {} of {compared} sessions ({:.1} %) agree or differ only by such requests.", within + side, (within + side) as f64 / compared.max(1) as f64 * 100.0)
        } else {
            String::new()
        } + &if outside_window > 0 {
            format!(" {outside_window} requests of the compared sessions lie outside the window the tool counted (before its process started or after its latest entry) and are left out.")
        } else {
            String::new()
        },
        interpretation: match confirmed {
            Some(true) => "The reconstruction and the tool's estimate agree for most sessions, so the token reading and the prices are consistent with the tool's. The tool's figure is itself an estimate at list prices, so this says nothing about an invoice.".to_owned(),
            Some(false) => "Fewer sessions agree than expected; the causes below say where they differ. The tool's figure is an estimate at list prices, so a difference may lie in its prices or in this book's.".to_owned(),
            None => "Nothing to confirm or contradict.".to_owned(),
        },
        hypothesis: Some(Hypothesis {
            statement: format!(
                "For sessions of models with list prices the reconstruction deviates from the tool's cost by at most {SESSION_TOLERANCE_PCT:.0} % in at least {CONFIRMED_SHARE_PCT:.0} % of sessions."
            ),
            test: "Compare every session that has a cost-state entry, as above.".to_owned(),
            falsified_if: format!(
                "more than {:.0} % of the compared sessions deviate by more than {SESSION_TOLERANCE_PCT:.0} %",
                100.0 - CONFIRMED_SHARE_PCT
            ),
        }),
    };
    Reconciliation {
        available: true,
        reason: None,
        label: crate::model::ToolEstimatedCost::LABEL,
        currency: "USD",
        tolerance_pct: SESSION_TOLERANCE_PCT,
        confirmed_share_pct: CONFIRMED_SHARE_PCT,
        sessions_with_tool_state: sessions,
        sessions_compared: compared,
        sessions_within_tolerance: within,
        sessions_within_tolerance_full: within_full,
        share_within_pct: share,
        sessions_tokens_agree: agree,
        sessions_tokens_agree_within: agree_within,
        confirmed,
        sessions_without_tool_state: without_state,
        sessions_unlogged_side_requests: side,
        requests_outside_window: outside_window,
        tool_total: (compared > 0).then_some(Usd {
            usd: tool_total,
            kind: KIND_TOOL,
        }),
        reconstructed_total: (compared > 0).then_some(Usd {
            usd: ours_total,
            kind: KIND_RECONSTRUCTED,
        }),
        deviation_pct_total: total_dev,
        tool_only_models_usd: (compared > 0).then_some(Usd {
            usd: tool_only_total,
            kind: KIND_TOOL,
        }),
        causes: causes
            .into_iter()
            .map(|(cause, sessions)| CauseCount { cause, sessions })
            .collect(),
        not_comparable,
        outliers,
        reading,
    }
}

/// The first of these that the logs show for the session; the order goes from what the tool
/// says itself to what only the figures suggest.
fn cause<'a>(
    unknown_model_cost: bool,
    (ours, theirs): (u64, u64),
    (our_reads, their_reads): (u64, u64),
    models: impl Iterator<Item = &'a ModelSum>,
) -> &'static str {
    if unknown_model_cost {
        return "tool_price_unknown";
    }
    if theirs > 0
        && (ours as f64 - theirs as f64).abs() / theirs as f64 * 100.0 > TOKEN_TOLERANCE_PCT
    {
        if theirs > ours {
            // Requests the transcript does not store (a side request per turn on the
            // conversation's cache) show as extra tokens that are almost all cache reads.
            let extra_reads = their_reads.saturating_sub(our_reads) as f64;
            return if extra_reads >= SIDE_REQUEST_READ_SHARE * (theirs - ours) as f64 {
                "unlogged_side_requests"
            } else {
                "tool_counts_more_tokens"
            };
        }
        return "logs_hold_more_tokens";
    }
    let models: Vec<&ModelSum> = models.collect();
    if models.iter().any(|m| m.modified) {
        return "fast_or_region";
    }
    if models.iter().any(|m| m.tiered) {
        return "prompt_tier";
    }
    "price_differs"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ToolModelState, ToolSessionState};
    use crate::prices::{CacheFactors, Entry, Rates};

    fn book() -> PriceBook {
        // Made-up USD prices per million tokens: 3 in, 15 out, cache read 0.3, 5 min write 3.75.
        PriceBook {
            snapshot_id: None,
            sha256: None,
            retrieved_at: "2026-12-01".to_owned(),
            source: "test".to_owned(),
            currency: "USD".to_owned(),
            fx: None,
            entries: vec![Entry {
                model: "m".to_owned(),
                origin: "manual".to_owned(),
                quality: "listed".to_owned(),
                source: None,
                retrieved_at: "2026-12-01".to_owned(),
                valid_from: None,
                valid_to: None,
                rates: Rates {
                    input: Some(3.0),
                    output: Some(15.0),
                    cache_read: Some(0.3),
                    cache_write_5m: Some(3.75),
                    cache_write_1h: Some(6.0),
                },
                cache_factors: CacheFactors::default(),
                tiers: Vec::new(),
                modifiers: Vec::new(),
            }],
        }
    }

    fn request(session: &str, model: &str) -> Request {
        Request {
            session: session.to_owned(),
            project: "p".to_owned(),
            source: 0,
            message_id: String::new(),
            time_ms: 1_700_000_000_000,
            model: model.to_owned(),
            sub: false,
            fresh: 1_000,
            cache_read: 100_000,
            cache_write_5m: 20_000,
            cache_write_1h: 10_000,
            output: 2_000,
            window: None,
            thinking: None,
            speed: None,
            inference_geo: None,
            web_search: 0,
        }
    }

    /// 1,000 x 3 + 2,000 x 15 + 100,000 x 0.3 + 20,000 x 3.75 + 10,000 x 6 per million.
    const COST: f64 = 0.003 + 0.03 + 0.03 + 0.075 + 0.06;

    fn state(session: &str, model: &str, cost: f64) -> ToolSessionState {
        let mut models = BTreeMap::new();
        models.insert(
            model.to_owned(),
            ToolModelState {
                cost_usd: cost,
                input: 1_000,
                output: 2_000,
                cache_read: 100_000,
                cache_write: 30_000,
                ..ToolModelState::default()
            },
        );
        ToolSessionState {
            session: session.to_owned(),
            models,
            unknown_model_cost: false,
            start_ms: None,
            end_ms: None,
        }
    }

    #[test]
    fn sessions_within_two_percent_agree_and_the_others_get_a_cause() {
        let dataset = Dataset {
            requests: vec![
                request("same", "m"),
                request("close", "m"),
                request("off", "m"),
                request("unknown", "m"),
                request("nothing", "m"),
                request("absent", "other"),
            ],
            tool_states: vec![
                state("same", "m", COST),
                // The tool's figure is 1 % higher: within 2 %, and the `[1m]` suffix is ignored.
                state("close", "m[1m]", COST * 1.01),
                state("off", "m", COST * 1.5),
                ToolSessionState {
                    unknown_model_cost: true,
                    ..state("unknown", "m", COST * 2.0)
                },
                state("gone", "m", 1.0),
                state("absent", "other", 1.0),
            ],
            ..Dataset::default()
        };
        let r = run(&dataset, &book());
        assert!(r.available);
        assert_eq!(r.sessions_with_tool_state, 6);
        // `absent` has a model without a price and `gone` has no request: four are compared.
        assert_eq!(r.sessions_compared, 4);
        assert_eq!(r.sessions_within_tolerance, 2);
        assert_eq!(r.share_within_pct, Some(50.0));
        assert_eq!(r.confirmed, Some(false));
        assert_eq!(r.not_comparable.len(), 2);
        let cause_of = |s: &str| r.outliers.iter().find(|o| o.session == s).unwrap().cause;
        assert_eq!(cause_of("unknown"), "tool_price_unknown");
        // Same tokens, price 50 % higher at the tool: the tool's prices differ.
        assert_eq!(cause_of("off"), "price_differs");
        let off = r.outliers.iter().find(|o| o.session == "off").unwrap();
        assert_eq!(off.tool.kind, "tool_estimated");
        assert_eq!(off.reconstructed.kind, "reconstructed");
        assert!((off.reconstructed.usd - COST).abs() < 1e-12);
        assert_eq!(off.deviation_pct, Some(-33.33));
    }

    #[test]
    fn a_different_token_count_is_named_before_the_price_and_other_models_are_set_apart() {
        // The tool counts three times the cache reads the logs hold: requests the transcript
        // does not store.
        let mut more = state("t", "m", COST * 3.0);
        more.models.get_mut("m").unwrap().cache_read = 300_000;
        // The tool counts more output and writes, not only reads.
        let mut other = state("o", "m", COST * 3.0);
        other.models.get_mut("m").unwrap().output = 200_000;
        // The logs hold more tokens than the tool counted.
        let mut fewer = state("f", "m", COST * 0.5);
        fewer.models.get_mut("m").unwrap().cache_read = 10_000;
        // A background model the logs hold no request for: its cost is not part of the
        // comparison, the session agrees on the model both hold.
        let mut background = state("b", "m", COST);
        background.models.insert(
            "small".to_owned(),
            ToolModelState {
                cost_usd: 5.0,
                input: 10,
                ..ToolModelState::default()
            },
        );
        let dataset = Dataset {
            requests: vec![
                request("t", "m"),
                request("o", "m"),
                request("f", "m"),
                request("b", "m"),
                request("u", "m"),
            ],
            tool_states: vec![more, other, fewer, background, state("u", "n", COST)],
            ..Dataset::default()
        };
        let r = run(&dataset, &book());
        let cause_of = |s: &str| r.outliers.iter().find(|o| o.session == s).unwrap().cause;
        assert_eq!(cause_of("t"), "unlogged_side_requests");
        assert_eq!(cause_of("o"), "tool_counts_more_tokens");
        assert_eq!(cause_of("f"), "logs_hold_more_tokens");
        assert!(r.outliers.iter().all(|o| o.session != "b"));
        assert_eq!(r.sessions_compared, 4, "t, o, f and b; u shares no model");
        assert_eq!(r.sessions_within_tolerance, 1);
        // `b` agrees on the shared model but not on the whole session.
        assert_eq!(r.sessions_within_tolerance_full, 0);
        assert!((r.tool_only_models_usd.as_ref().unwrap().usd - 5.0).abs() < 1e-12);
        assert_eq!(
            r.not_comparable[0].reason,
            "no model in common between the logs and the tool's state"
        );
    }

    #[test]
    fn only_requests_inside_the_window_the_tool_counted_are_compared() {
        let at = |ms: i64| Request {
            time_ms: ms,
            ..request("w", "m")
        };
        // Before the process started (an earlier run of a resumed session) and after the latest
        // entry: neither is in the tool's figure.
        let mut early_late = state("w", "m", COST);
        early_late.start_ms = Some(1_000);
        early_late.end_ms = Some(2_000);
        let mut outside = state("x", "m", COST);
        outside.start_ms = Some(5_000);
        let dataset = Dataset {
            requests: vec![
                at(500),
                at(1_500),
                at(2_500),
                Request {
                    time_ms: 100,
                    ..request("x", "m")
                },
            ],
            tool_states: vec![early_late, outside],
            ..Dataset::default()
        };
        let r = run(&dataset, &book());
        assert_eq!(r.sessions_compared, 1);
        assert_eq!(
            r.sessions_within_tolerance, 1,
            "one request in the window, as counted"
        );
        assert_eq!(r.requests_outside_window, 2);
        assert_eq!(
            r.not_comparable[0].reason,
            "no request of the session inside the window the tool counted"
        );
    }

    #[test]
    fn a_book_in_euro_or_a_source_without_cost_state_cannot_compare() {
        let none = run(&Dataset::default(), &book());
        assert!(!none.available && none.reason.unwrap().contains("no cost-state"));
        let mut eur = book();
        eur.currency = "EUR".to_owned();
        let dataset = Dataset {
            requests: vec![request("a", "m")],
            tool_states: vec![state("a", "m", COST)],
            ..Dataset::default()
        };
        let r = run(&dataset, &eur);
        assert!(!r.available && r.reason.unwrap().contains("in EUR"));
    }
}
