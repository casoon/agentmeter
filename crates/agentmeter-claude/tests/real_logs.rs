//! Optional check against the maintainer's real logs. Runs only with `AGENTMETER_REAL_LOGS=1`
//! and otherwise passes without doing anything. The logs keep evolving, so the days of the
//! acceptance table (`plan/referenz/00-konzept.md` section 6, counted in local time there, in UTC
//! here) are compared with a tolerance and the totals are printed.

use agentmeter_claude::{config_dirs, read};
use agentmeter_core::report::summarize;

/// Day, requests, input in millions, compactions (acceptance values, 2026-10-29 noon).
const ACCEPTANCE: &[(&str, f64, f64, f64)] = &[
    ("2026-10-23", 3576.0, 739.0, 0.0),
    ("2026-10-24", 4344.0, 1169.0, 1.0),
    ("2026-10-25", 866.0, 274.0, 1.0),
    ("2026-10-26", 8927.0, 2198.0, 4.0),
    ("2026-10-27", 7299.0, 2021.0, 8.0),
    ("2026-10-28", 2809.0, 898.0, 4.0),
];
/// Relative tolerance: days shift with the time zone and the logs keep changing.
const TOLERANCE: f64 = 0.10;

#[test]
fn real_logs_match_the_acceptance_values() {
    if std::env::var_os("AGENTMETER_REAL_LOGS").is_none_or(|v| v != "1") {
        eprintln!("skipped: set AGENTMETER_REAL_LOGS=1 to run against real logs");
        return;
    }
    let dataset = read(&config_dirs());
    assert!(dataset.stats.files > 0, "no real logs found");
    let requests: Vec<_> = dataset.requests.iter().collect();
    let compactions: Vec<_> = dataset.compactions.iter().collect();
    let summary = summarize(&requests, &compactions);
    println!(
        "total: {} requests, input {} M, {} compactions, {} sessions",
        summary.requests,
        summary.input / 1_000_000,
        summary.compactions.total,
        summary.sessions
    );
    for (date, want_requests, want_input_m, want_compactions) in ACCEPTANCE {
        let day = summary.days.iter().find(|d| d.date == *date).unwrap();
        let input_m = day.input as f64 / 1e6;
        println!(
            "{date}: {} requests (want {want_requests}), {input_m:.0} M (want {want_input_m}), {} compactions (want {want_compactions})",
            day.requests, day.compactions
        );
        assert!((day.requests as f64 - want_requests).abs() <= want_requests * TOLERANCE);
        assert!((input_m - want_input_m).abs() <= want_input_m * TOLERANCE);
        assert!(
            (day.compactions as f64 - want_compactions).abs() <= 1.0 + want_compactions * TOLERANCE
        );
    }
}

/// USD list prices of the models the maintainer's logs hold most, as the maintainer recorded
/// them (Fable at an assumed 2.5 times Opus); only for this optional check.
const USD_PRICES: &str = r#"{
  "schema_version": 1, "retrieved_at": "2026-12-14", "source": "maintainer's recorded list prices",
  "currency": "USD",
  "fx": { "from": "USD", "to": "EUR", "rate": 0.92, "date": "2026-12-14", "source": "test value", "kind": "user" },
  "entries": [
    { "model": "claude-opus-5-5", "origin": "manual", "quality": "listed", "source": "recorded", "retrieved_at": "2026-12-14", "valid_from": null, "valid_to": null,
      "rates": { "input": 4.0, "output": 20.0, "cache_read": 0.2, "cache_write_5m": 5.0, "cache_write_1h": 8.0 } },
    { "model": "claude-sonnet-5-5", "origin": "manual", "quality": "listed", "source": "recorded", "retrieved_at": "2026-12-14", "valid_from": null, "valid_to": null,
      "rates": { "input": 2.0, "output": 10.0, "cache_read": 0.1, "cache_write_5m": 2.5, "cache_write_1h": 4.0 } },
    { "model": "claude-fable-5-1", "origin": "manual", "quality": "assumed", "source": "assumed", "retrieved_at": "2026-12-14", "valid_from": null, "valid_to": null,
      "rates": { "input": 10.0, "output": 50.0, "cache_read": 0.25, "cache_write_5m": 12.5, "cache_write_1h": 20.0 } }
  ]
}"#;

/// Compares the reconstruction with the tool's `cost-state` per session and prints numbers only.
/// The stage 2 hypothesis (95 % of the compared sessions within 2 %) is reported, not asserted:
/// the logs hold requests the tool's estimate does not, and the other way round.
#[test]
fn real_logs_reconcile_with_the_tools_own_cost_estimate() {
    if std::env::var_os("AGENTMETER_REAL_LOGS").is_none_or(|v| v != "1") {
        eprintln!("skipped: set AGENTMETER_REAL_LOGS=1 to run against real logs");
        return;
    }
    let dataset = read(&config_dirs());
    assert!(dataset.stats.files > 0, "no real logs found");
    let body = agentmeter_core::price_snapshot::parse_draft(USD_PRICES).unwrap();
    let book = agentmeter_core::price_snapshot::Snapshot::seal(body, "2026-12-14".to_owned())
        .unwrap()
        .book();
    let r = agentmeter_core::reconcile::run(&dataset, &book);
    println!(
        "sessions with cost-state {}, compared {}, within {} % {} ({:?} %), confirmed {:?}",
        r.sessions_with_tool_state,
        r.sessions_compared,
        r.tolerance_pct,
        r.sessions_within_tolerance,
        r.share_within_pct,
        r.confirmed
    );
    println!(
        "token counts agree in {} sessions, {} of them within the cost tolerance; total deviation {:?} %",
        r.sessions_tokens_agree, r.sessions_tokens_agree_within, r.deviation_pct_total
    );
    for c in &r.causes {
        println!("cause {}: {} sessions", c.cause, c.sessions);
    }
    for n in &r.not_comparable {
        println!("not comparable: {} sessions ({})", n.sessions, n.reason);
    }
    assert!(r.available && r.sessions_compared > 0);
    assert!(r.sessions_within_tolerance <= r.sessions_compared);
}
