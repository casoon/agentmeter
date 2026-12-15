//! Text and JSON output.

use agentmeter_core::findings::{Evaluation, Finding, Part};
use agentmeter_core::format::{count, tokens};
use agentmeter_core::instructions::{InstructionScan, LoadState};
use agentmeter_core::model::{DataQuality, PROBE_EMPTY_PLACE, Probe, ProbeItem, ReadStats};
use agentmeter_core::report::{ProjectRow, SessionRow, Summary};
use agentmeter_core::toolcalls::ToolAnalysis;
use runemark::{ColorMode, Console, SymbolTheme, Tone, Verdict};
use serde_json::{Value, json};
use std::path::PathBuf;

/// Rows shown per table; the JSON output carries all of them.
const TABLE_ROWS: usize = 20;
/// Rows of the requested-against-ran model split listed per agent type.
const MODEL_SPLIT_ROWS: usize = 6;

/// Colour through runemark's tones, switched off for pipes and `NO_COLOR`. Bars and symbols stay
/// without colour, so a pipe or `NO_COLOR` keeps the picture. Links to files follow the colour.
#[derive(Clone, Copy)]
pub struct Style {
    pub color: bool,
    /// Columns the text fills, from [`MIN_WIDTH`] to [`WIDTH`].
    pub width: usize,
    /// Cost reports with their assumptions, caveats and evidence blocks (`--explain`).
    pub explain: bool,
}

impl Style {
    /// A style for `columns` of terminal, or [`WIDTH`] when there is no terminal.
    pub fn new(color: bool, columns: Option<usize>) -> Style {
        Style {
            color,
            width: columns.map_or(WIDTH, |c| c.clamp(MIN_WIDTH, WIDTH)),
            explain: false,
        }
    }
    /// The same style, with the cost reports explained or not.
    pub fn explained(self, explain: bool) -> Style {
        Style { explain, ..self }
    }
    /// Cells of a bar: [`BAR`] at full width, fewer in a narrower terminal.
    fn bar_width(self) -> usize {
        BAR - (WIDTH - self.width).min(BAR - 8)
    }
    fn console(self) -> Console {
        Console::new(
            if self.color {
                ColorMode::Always
            } else {
                ColorMode::Never
            },
            true,
        )
    }
    fn tone(self, tone: Tone, text: &str) -> String {
        self.console().paint(tone, text)
    }
    fn bold(self, text: &str) -> String {
        if self.color {
            format!("\x1b[1m{text}\x1b[0m")
        } else {
            text.to_owned()
        }
    }
    fn dim(self, text: &str) -> String {
        self.tone(Tone::Muted, text)
    }
    /// The symbol of a verdict in its tone.
    fn mark(self, verdict: Verdict) -> String {
        self.tone(verdict.tone(), symbol(verdict))
    }
}

/// States as runemark verdicts: something to act on, something to look at, nothing to report,
/// not measurable. None of them is an error; `Warning` and `Failed` mark the reading only.
const ACT: Verdict = Verdict::ActionRequired;
const LOOK: Verdict = Verdict::Info;
const FINE: Verdict = Verdict::Passed;
const UNMEASURED: Verdict = Verdict::Skipped;

/// The verdict's symbol, the same with and without colour.
fn symbol(verdict: Verdict) -> &'static str {
    verdict.symbol(SymbolTheme::Unicode)
}

/// The verdict of a rule status.
fn status_verdict(status: &str) -> Verdict {
    match status {
        "observed" => ACT,
        "checked_none" => FINE,
        _ => UNMEASURED,
    }
}

/// What a run selected and measured.
pub struct Report<'a> {
    pub tool: &'a str,
    pub label: &'a str,
    pub period: String,
    pub project: Option<&'a str>,
    /// The directories the logs were read from.
    pub places: &'a [PathBuf],
    pub quality: &'a DataQuality,
    pub summary: Option<&'a Summary>,
    pub sessions: Option<&'a [SessionRow]>,
    pub projects: Option<&'a [ProjectRow]>,
    pub findings: Option<&'a Evaluation>,
    pub probe: Option<&'a Probe>,
    pub instructions: Option<&'a InstructionScan>,
    pub tool_calls: Option<&'a ToolAnalysis>,
    pub transitions: Option<&'a agentmeter_core::transitions::TransitionReport>,
    pub compare: Option<&'a agentmeter_core::compare::Comparison>,
    pub subagents: Option<&'a agentmeter_core::subagents::SubagentReport>,
    pub skills: Option<&'a agentmeter_core::skills::SkillAnalysis>,
    pub compaction_causes: Option<&'a agentmeter_core::compaction::CausesReport>,
    pub before_after: Option<&'a agentmeter_core::before_after::BeforeAfter>,
    pub retention: Option<&'a agentmeter_core::gaps::Retention>,
    pub budget: Option<&'a agentmeter_core::budget::BudgetReport>,
    pub economics: Option<&'a agentmeter_core::economics::EconomicsReport>,
    pub scenario: Option<&'a agentmeter_core::scenario::ScenarioReport>,
    pub ai_report: Option<&'a agentmeter_core::ai_report::AiReport>,
    pub tasks: Option<&'a agentmeter_core::tasks::TasksReport>,
}

/// Widest the text gets, also in a wider terminal or a pipe; bars are at most [`BAR`] cells.
const WIDTH: usize = 88;
/// Narrower terminals are not followed: the tables need this much.
const MIN_WIDTH: usize = 80;
const BAR: usize = 24;

/// The columns of the terminal on stdout, if stdout is one.
#[cfg(unix)]
pub fn terminal_columns() -> Option<usize> {
    // SAFETY: `winsize` is a plain C struct the ioctl fills completely.
    let size = unsafe {
        let mut size: libc::winsize = std::mem::zeroed();
        if libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, &raw mut size) != 0 {
            return None;
        }
        size
    };
    (size.ws_col > 0).then_some(usize::from(size.ws_col))
}

#[cfg(not(unix))]
pub fn terminal_columns() -> Option<usize> {
    None
}
/// Width of the label column in breakdowns.
const LABEL: usize = 30;

fn pct(value: f64) -> String {
    format!("{value:.0} %")
}

fn clip(text: &str, width: usize) -> String {
    if text.chars().count() <= width {
        text.to_owned()
    } else {
        let mut clipped: String = text.chars().take(width - 1).collect();
        clipped.push('…');
        clipped
    }
}

fn heading(style: Style, title: &str) -> String {
    format!("\n{}\n", style.tone(Tone::Title, title))
}

/// A horizontal bar of `width` cells for `value` of `max`, in eighths; the empty rest is a dim
/// track so bars of one block line up.
fn bar(style: Style, tone: Tone, value: u64, max: u64, width: usize) -> String {
    const EIGHTHS: [&str; 8] = ["", "▏", "▎", "▍", "▌", "▋", "▊", "▉"];
    let eighths = if max == 0 {
        0
    } else {
        ((value as f64 / max as f64) * (width * 8) as f64).round() as usize
    };
    // A value above zero always shows.
    let eighths = if value > 0 { eighths.max(1) } else { 0 }.min(width * 8);
    let mut filled = "█".repeat(eighths / 8);
    filled += EIGHTHS[eighths % 8];
    let used = eighths / 8 + usize::from(eighths % 8 > 0);
    format!(
        "{}{}",
        style.tone(tone, &filled),
        style.dim(&"·".repeat(width - used))
    )
}

/// Words wrapped to the style's width: the first line after `first`, the others after `rest`.
/// A word too long for a line of its own, such as a path, is broken after its `/`.
fn wrap(style: Style, text: &str, first: &str, rest: &str, visible_first: usize) -> String {
    let mut out = String::from(first);
    let mut column = visible_first;
    let indent = rest.chars().count();
    let mut at_start = true;
    for word in text.split_whitespace() {
        let pieces: Vec<&str> = if word.chars().count() > style.width - indent {
            word.split_inclusive('/').collect()
        } else {
            vec![word]
        };
        for (i, piece) in pieces.into_iter().enumerate() {
            // Only a word's first piece is set off by a space.
            let space = usize::from(i == 0);
            let len = piece.chars().count();
            if !at_start && column + space + len > style.width {
                out += "\n";
                out += rest;
                column = indent;
                at_start = true;
            }
            if !at_start && space == 1 {
                out.push(' ');
                column += 1;
            }
            out += piece;
            column += len;
            at_start = false;
        }
    }
    out += "\n";
    out
}

pub fn text(report: &Report, style: Style) -> String {
    let mut out = String::new();
    let scope = report
        .project
        .map_or(String::new(), |p| format!(" · project \"{p}\""));
    out += &format!(
        "{} · {} · {}{scope}\n",
        style.bold("agentmeter"),
        report.label,
        report.period
    );
    out += &read_text(report, style);
    if let Some(summary) = report.summary {
        out += &summary_text(summary, style);
    }
    if let Some(findings) = report.findings {
        out += &findings_text(findings, report.probe, report.places, style);
    }
    if let Some(b) = report.budget {
        out += &budget_text(b, style);
    }
    if let Some(e) = report.economics {
        out += &economics_text(e, style);
    }
    if let Some(s) = report.scenario {
        out += &scenario_text(s, style);
    }
    if let Some(t) = report.tasks {
        out += &tasks_text(t, style);
    }
    if let Some(c) = report.compare {
        out += &compare_text(c, style);
    }
    if let Some(b) = report.before_after {
        out += &before_after_text(b, style);
    }
    if let Some(t) = report.transitions {
        out += &transitions_text(t, report.places, style);
    }
    if let Some(s) = report.subagents {
        out += &subagents_text(s, report.places, style);
    }
    if let Some(c) = report.compaction_causes {
        out += &compaction_causes_text(c, style);
    }
    if let Some(tools) = report.tool_calls {
        out += &tool_calls_text(tools, report.places, style);
    }
    if let Some(skills) = report.skills {
        out += &skills_text(skills, style);
    }
    if let Some(scan) = report.instructions {
        out += &instructions_text(scan, style);
    }
    if let Some(sessions) = report.sessions {
        out += &sessions_text(sessions, style);
    }
    if let Some(projects) = report.projects {
        out += &projects_text(projects, style);
    }
    out
}

fn duration(ms: i64) -> String {
    let minutes = ms / 60_000;
    match minutes {
        0..60 => format!("{minutes} min"),
        60..2880 => format!("{:.1} h", minutes as f64 / 60.0),
        _ => format!("{:.1} d", minutes as f64 / 1440.0),
    }
}

/// Context size: the log's number, or the word for not recorded.
fn ctx_or_unknown(value: Option<u64>) -> String {
    value.map_or("unknown".to_owned(), tokens)
}

fn compare_value(name: &str, value: Option<f64>) -> String {
    match (name, value) {
        (_, None) => "unknown".to_owned(),
        ("cache_read_pct" | "sub_agent_pct", Some(v)) => format!("{v:.1} %"),
        ("median_start_context" | "input_per_request", Some(v)) => tokens(v.round() as u64),
        (_, Some(v)) if v.fract() == 0.0 => count(v as u64),
        (_, Some(v)) => format!("{v:.1}"),
    }
}

fn before_after_text(b: &agentmeter_core::before_after::BeforeAfter, style: Style) -> String {
    let mut out = heading(style, "BEFORE AND AFTER");
    let change = match &b.label {
        Some(label) => format!("{} ({label})", &b.change_point[..10]),
        None => b.change_point[..10].to_owned(),
    };
    out += &wrap(
        style,
        &format!("{change} · {} days each side", count(b.period_days as u64)),
        "  change     ",
        "             ",
        13,
    );
    out += &wrap(style, b.notice, "  note       ", "             ", 13);
    out += &compare_body(&b.comparison, style);
    out
}

/// Outliers of the reconciliation listed in text without `--explain`; the JSON holds them all.
const OUTLIERS_SHORT: usize = 5;

/// The last line of a cost report shown without `--explain`.
fn explain_hint(style: Style) -> String {
    format!(
        "\n{}\n",
        style.dim("  assumptions, hypotheses and how to test them: --explain")
    )
}

/// US dollars as text, for the cost the tool itself wrote into the log.
fn usd_text(value: f64) -> String {
    let cents = (value * 100.0).round() as u64;
    format!("${}.{:02}", count(cents / 100), cents % 100)
}

/// Euros as text: thousands separated, cents shown.
fn eur(value: f64) -> String {
    if value < 1.0 {
        return format!("€{value:.4}");
    }
    let cents = (value * 100.0).round() as u64;
    format!("€{}.{:02}", count(cents / 100), cents % 100)
}

/// An amount as text: `at least` for a lower bound, `unknown` without a figure, and always what
/// kind it is.
fn amount_text(a: &agentmeter_core::economics::Amount) -> String {
    amount_in(a, "EUR")
}

/// A value in `currency`: euros and dollars with their sign, others with the code after it.
fn money_in(value: f64, currency: &str) -> String {
    let text = eur(value);
    match currency {
        "EUR" => text,
        "USD" => text.replacen('€', "$", 1),
        other => format!("{} {other}", text.trim_start_matches('€')),
    }
}

/// [`amount_text`] for an amount in `currency` (a scenario whose books share a currency without
/// a rate to EUR).
fn amount_in(a: &agentmeter_core::economics::Amount, currency: &str) -> String {
    let kind = a.kind.replace('_', " ");
    match (a.eur, a.completeness) {
        (Some(v), "lower_bound") => format!("at least {} [{kind}]", money_in(v, currency)),
        (Some(v), _) => format!("{} [{kind}]", money_in(v, currency)),
        (None, _) => format!("unknown [{kind}]"),
    }
}

/// A paid or reconstructed amount in its own currency, with its kind.
fn money_text(m: &agentmeter_core::actuals::Money) -> String {
    let kind = m.kind.replace('_', " ");
    match (m.amount, m.completeness) {
        (Some(v), "lower_bound") => format!("at least {v:.2} {} [{kind}]", m.currency),
        (Some(v), _) => format!("{v:.2} {} [{kind}]", m.currency),
        (None, _) => format!("not determinable [{kind}]"),
    }
}

/// `--actuals`: paid amounts beside the reconstruction and the plan figures, never added.
pub fn actuals_text(r: &agentmeter_core::actuals::ActualsReport, style: Style) -> String {
    let mut out = heading(
        style,
        "PAID AGAINST RECONSTRUCTED (side by side, never added)",
    );
    let row =
        |label: &str, text: &str| wrap(style, text, &format!("  {label:<16}"), &" ".repeat(18), 18);
    out += &row("note", r.notice);
    out += &row(
        "prices",
        &format!(
            "{} as of {} · {} · source: {}",
            r.prices
                .snapshot_id
                .as_ref()
                .map_or("table".to_owned(), |id| format!("snapshot {id}")),
            r.prices.as_of,
            r.prices.currency,
            r.prices.source
        ),
    );
    out += &row("logs read", &r.logs_read.join(", "));
    for f in &r.files {
        out += &row(
            "file",
            &format!(
                "{} · {} · {} entries · sha256 {} · source: {}",
                f.file,
                f.format,
                f.entries,
                &f.sha256[..16],
                f.source
            ),
        );
    }
    if r.rows.is_empty() {
        out += &row("rows", "the files hold nothing for this month");
    }
    for x in &r.rows {
        let state = if x.state == "complete" {
            ""
        } else {
            " · month in progress"
        };
        let period = if x.period.whole_month {
            String::new()
        } else {
            format!(
                " · {} of {} days covered",
                x.period.days_covered, x.period.days_in_month
            )
        };
        out += &format!(
            "\n{}\n",
            style.bold(&format!("  {} · {}{state}{period}", x.month, x.provider))
        );
        out += &row("paid", &money_text(&x.paid));
        for (name, i) in [
            ("usage", &x.paid_items.usage),
            ("discount", &x.paid_items.discount),
            ("fees", &x.paid_items.fees),
            ("tax", &x.paid_items.tax),
        ] {
            let text = match i.amount {
                Some(v) => format!("{v:.2} {}", i.currency),
                None => "not determinable (not stated in the file)".to_owned(),
            };
            out += &row("", &format!("  {name}: {text}"));
        }
        let basis_note = match (x.basis.derived_from, x.basis.complete) {
            ("lines_with_model", _) => "the paid lines that name a model".to_owned(),
            ("usage", _) => "the usage amount of the file".to_owned(),
            (_, true) => "the paid total less the items the file states".to_owned(),
            _ => format!(
                "the paid total less the items the file states; {} not stated, so it may still hold them",
                x.basis.unknown_items.join(", ")
            ),
        };
        out += &row(
            "compared with",
            &format!("{:.2} {} = {basis_note}", x.basis.amount, x.basis.currency),
        );
        out += &row("reconstructed", &money_text(&x.reconstructed.money));
        if let Some(reason) = &x.reconstructed.reason {
            out += &row("", &format!("  not determinable: {reason}"));
        } else {
            out += &row(
                "",
                &format!(
                    "  {} requests of {}",
                    count(x.reconstructed.requests),
                    x.reconstructed.scope_models.join(", ")
                ),
            );
        }
        if let Some(fx) = &x.reconstructed.fx {
            out += &row(
                "",
                &format!(
                    "  at {} {} per {} ({}, {}, from {})",
                    fx.rate,
                    fx.to,
                    fx.from,
                    fx.date,
                    fx.source,
                    fx.origin.replace('_', " ")
                ),
            );
        }
        for u in &x.reconstructed.unpriced {
            out += &row(
                "",
                &format!(
                    "  unpriced: {} · {} requests · {}",
                    u.model,
                    count(u.requests),
                    u.reason
                ),
            );
        }
        let d = &x.deviation;
        match (d.pct, d.difference) {
            (Some(p), Some(diff)) => {
                let lower = if d.completeness == "lower_bound" {
                    " (the reconstruction is a lower bound)"
                } else {
                    ""
                };
                let within = if d.within_tolerance == Some(true) {
                    format!(" · within {}%", d.tolerance_pct)
                } else {
                    String::new()
                };
                out += &row(
                    "deviation",
                    &format!(
                        "{p:+.2}% ({diff:+.2} {}) reconstructed against the paid basis{within}{lower}",
                        d.currency
                    ),
                );
            }
            _ => {
                out += &row(
                    "deviation",
                    &format!("not determinable: {}", d.reason.as_deref().unwrap_or("")),
                );
            }
        }
        for m in x.models.iter().filter(|m| m.paid.is_some()) {
            out += &row(
                "",
                &format!(
                    "  {}: {} · {}{}",
                    m.model,
                    m.paid.as_ref().map_or(String::new(), money_text),
                    money_text(&m.reconstructed),
                    m.deviation_pct
                        .map_or(String::new(), |p| format!(" · {p:+.2}%"))
                ),
            );
        }
        for c in &x.possible_causes {
            if !style.explain {
                out += &row("possible cause", &format!("{} (hypothesis)", c.cause));
                continue;
            }
            out += &row(
                "possible cause",
                &format!("{} (hypothesis): {}", c.cause, c.hypothesis.statement),
            );
            out += &row("", &format!("  test: {}", c.hypothesis.test));
            out += &row("", &format!("  refuted if: {}", c.hypothesis.falsified_if));
        }
        for n in &x.notes {
            out += &row("note", n);
        }
        for o in &x.origin {
            out += &row(
                "origin",
                &format!(
                    "{} (sha256 {}) · {} · {}",
                    o.file,
                    &o.sha256[..16],
                    o.format,
                    o.evidence.replace('_', " ")
                ),
            );
        }
    }
    if !r.plan_context.is_empty() {
        out += &format!(
            "\n{}\n",
            style.bold("  Plan figures of --economics (not payments)")
        );
        for p in &r.plan_context {
            let text = if p.available {
                let part = |label: &str, a: &Option<agentmeter_core::economics::Amount>| {
                    a.as_ref()
                        .map_or(String::new(), |a| format!(" · {label}: {}", amount_text(a)))
                };
                format!(
                    "{}{}{}",
                    part("declared", &p.declared).trim_start_matches(" · "),
                    part("on plan days", &p.on_plan_days),
                    part("outside plan days", &p.outside_plan_days)
                )
            } else {
                format!("no plan declared: {}", p.reason.as_deref().unwrap_or(""))
            };
            out += &row(&format!("{} {}", p.month, p.tool), &text);
        }
        if let Some(p) = r.plan_context.first() {
            out += &row("meaning", p.meaning);
        }
    }
    if !style.explain && r.rows.iter().any(|x| !x.possible_causes.is_empty()) {
        out += &explain_hint(style);
    }
    out
}

fn scenario_text(r: &agentmeter_core::scenario::ScenarioReport, style: Style) -> String {
    use agentmeter_core::scenario::{Row, Section};
    let mut out = heading(
        style,
        "SCENARIOS (price scenarios, not evidence of performance)",
    );
    let row =
        |label: &str, text: &str| wrap(style, text, &format!("  {label:<16}"), &" ".repeat(18), 18);
    let state = match r.state {
        "complete" => "complete".to_owned(),
        _ => "in progress".to_owned(),
    };
    out += &row("month", &format!("{} (UTC) · {state}", r.month));
    out += &row("note", r.notice);
    let a = &r.assumptions;
    let unit = a.amount_currency.as_str();
    out += &format!("\n{}\n", style.bold("  Assumptions"));
    for p in &a.prices {
        out += &row(
            &p.id,
            &format!(
                "{} as of {} ({} days old) · {} · source: {}{}{}",
                p.snapshot_id
                    .as_ref()
                    .map_or("table".to_owned(), |id| format!("snapshot {id}")),
                p.as_of,
                p.age_days,
                p.currency,
                p.source,
                if p.stale {
                    format!(
                        " · CHECK: a price is more than {} days old or dated in the future",
                        p.stale_after_days
                    )
                } else {
                    String::new()
                },
                if p.validity_unknown {
                    " · a price names no validity window"
                } else {
                    ""
                }
            ),
        );
    }
    out += &row("tokens", &a.tokens);
    if style.explain {
        out += &row("token factor", &a.token_factor_note);
        out += &row("cache", &a.cache);
        out += &row("speed, region", &a.speed_and_region);
    }
    out += &row("currency", &a.currency);

    let section = |out: &mut String, title: &str, s: &Section| {
        *out += &format!("\n{}\n", style.bold(&format!("  {title}")));
        let Some(base) = &s.baseline else {
            *out += &row("not available", s.reason.as_deref().unwrap_or(""));
            return;
        };
        *out += &row(
            "as run",
            &format!(
                "{} · {} requests · {} tokens · at the prices of baseline",
                amount_in(&base.amount, unit),
                count(base.requests),
                tokens(base.tokens.total())
            ),
        );
        let base_eur = base
            .amount
            .eur
            .filter(|_| base.amount.completeness == "exact");
        let difference = |delta: Option<f64>| match (delta, base_eur) {
            (Some(d), Some(b)) if b > 0.0 => format!(" ({:+.1}%)", d / b * 100.0 + 0.0),
            _ => String::new(),
        };
        let signed = |d: f64| {
            format!(
                "{}{}",
                if d >= 0.0 { "+" } else { "-" },
                money_in(d.abs(), unit)
            )
        };
        for r in &s.rows {
            let Row {
                label,
                amount,
                delta_vs_baseline_eur,
                comparable,
                ..
            } = r;
            let compared = match (delta_vs_baseline_eur, comparable) {
                (Some(d), true) => {
                    format!(
                        " · {} against the baseline{}",
                        signed(*d),
                        difference(Some(*d))
                    )
                }
                _ => format!(
                    " · not comparable: {}",
                    r.not_comparable_reason.as_deref().unwrap_or("")
                ),
            };
            *out += &row(
                "scenario",
                &format!("{label} · {}{compared}", amount_in(amount, unit)),
            );
            for h in &r.by_hit_rate {
                let at = match (h.delta_vs_baseline_eur, h.amount.eur) {
                    (Some(d), _) => format!(
                        "{} · {} against the baseline{}",
                        amount_in(&h.amount, unit),
                        signed(d),
                        difference(Some(d))
                    ),
                    _ => amount_in(&h.amount, unit),
                };
                *out += &row("", &format!("  at {}% cache reads: {at}", h.hit_rate_pct));
            }
            for n in &r.notes {
                *out += &row("", &format!("  note: {n}"));
            }
            if let Some(h) = r.hypothesis.as_ref().filter(|_| style.explain) {
                *out += &row("hypothesis", &h.statement);
            }
        }
        if !style.explain {
            return;
        }
        if let Some(h) = s.rows.iter().find_map(|r| r.hypothesis.as_ref()) {
            *out += &row("test (each)", &h.test);
            *out += &row("refuted if", &h.falsified_if);
        }
        for c in &s.caveats {
            *out += &row("caveat", c);
        }
    };
    section(&mut out, "All requests of the month", &r.provider_model);
    section(
        &mut out,
        "Sub-agent requests as another model (a hypothesis, not a recommendation)",
        &r.subagents,
    );
    out += &format!("\n{}\n", style.bold("  Not determinable"));
    for n in &r.not_determinable {
        out += &wrap(
            style,
            &n.reason,
            &format!("    {}: ", n.topic),
            "      ",
            6 + n.topic.chars().count() + 2,
        );
    }
    if !style.explain {
        out += &explain_hint(style);
    }
    out
}

fn economics_text(e: &agentmeter_core::economics::EconomicsReport, style: Style) -> String {
    use agentmeter_core::economics::Reading;
    let mut out = heading(style, "ECONOMICS");
    let row =
        |label: &str, text: &str| wrap(style, text, &format!("  {label:<16}"), &" ".repeat(18), 18);
    let reading = |out: &mut String, r: &Reading| {
        if !style.explain {
            return;
        }
        *out += &row("observed", &r.observation);
        *out += &row("interpreted", &r.interpretation);
        if let Some(h) = &r.hypothesis {
            *out += &row("hypothesis", &h.statement);
            *out += &row("test", &h.test);
            *out += &row("refuted if", &h.falsified_if);
        }
    };
    let state = match e.state {
        "complete" => "complete".to_owned(),
        _ => format!(
            "in progress, {} of {} days",
            e.coverage.days_elapsed, e.days_in_month
        ),
    };
    out += &row("month", &format!("{} (UTC) · {state}", e.month));
    out += &row("note", e.notice);
    let p = &e.prices;
    out += &row(
        "prices",
        &format!(
            "{} as of {} ({} days old) · source: {}{}",
            p.snapshot_id
                .as_ref()
                .map_or("table".to_owned(), |id| format!("snapshot {id}")),
            p.as_of,
            p.age_days,
            p.source,
            if p.stale {
                format!(
                    " · CHECK: a price is more than {} days old or dated in the future",
                    p.stale_after_days
                )
            } else {
                String::new()
            }
        ),
    );
    if let Some(sha) = &p.sha256 {
        out += &row("sha256", sha);
    }
    if p.validity_unknown {
        out += &row(
            "validity",
            "a price names no validity window: it is the price of the day it was read, not necessarily of the day of use",
        );
    }

    // Cost components.
    let r = &e.reconstruction;
    out += &format!(
        "
{}
",
        style.bold("  Cost components")
    );
    out += &row(
        "total",
        &format!(
            "{} · {} requests · {} tokens",
            amount_text(&r.total),
            count(r.requests),
            tokens(r.total_tokens)
        ),
    );
    for c in &r.components {
        let share = c
            .share_pct
            .map_or(String::new(), |s| format!(" · {s:.1} %"));
        let missing = if c.unpriced_tokens > 0 {
            format!(" · {} tokens without a price", tokens(c.unpriced_tokens))
        } else {
            String::new()
        };
        out += &row(
            &c.class.replace('_', " "),
            &format!(
                "{} · {} tokens{share}{missing}",
                amount_text(&c.amount),
                tokens(c.tokens)
            ),
        );
    }
    let t = &r.thinking;
    out += &row(
        "thinking",
        &format!(
            "{} · {} tokens, part of the output, not added; {} of {} requests record it",
            amount_text(&t.amount),
            tokens(t.tokens),
            count(t.requests_with_field),
            count(t.requests)
        ),
    );
    for u in &r.unpriced {
        out += &row(
            "unpriced",
            &format!(
                "{} · {} requests · {}",
                u.model,
                count(u.requests),
                u.reason
            ),
        );
    }
    for m in r.models.iter().take(6) {
        let parts: Vec<String> = m
            .components
            .iter()
            .filter(|c| c.tokens > 0)
            .map(|c| {
                format!(
                    "{} {}",
                    c.class.replace('_', " "),
                    c.amount.eur.map_or("unknown".to_owned(), eur)
                )
            })
            .collect();
        out += &wrap(
            style,
            &format!(
                "{} · {} requests · {}",
                m.amount.eur.map_or("unknown".to_owned(), eur),
                count(m.requests),
                parts.join(", ")
            ),
            &format!("    {:<28} ", clip(&m.model, 28)),
            &" ".repeat(34),
            33,
        );
    }

    // Plan history.
    out += &format!(
        "
{}
",
        style.bold("  Plan history and list-price equivalent")
    );
    let pl = &e.plans;
    out += &row("meaning", pl.meaning);
    if !pl.available {
        out += &row("plan", pl.reason.as_deref().unwrap_or("none declared"));
    } else {
        out += &row(
            "days",
            &format!(
                "{} with a declared plan, {} without",
                pl.days_with_plan, pl.days_without_plan
            ),
        );
        for s in &pl.segments {
            out += &wrap(
                style,
                &format!(
                    "{} to {} · {} days · {} {} a month · declared {} · list-price equivalent {}{}",
                    s.from,
                    s.to,
                    s.days,
                    s.monthly_price,
                    s.currency,
                    amount_text(&s.declared),
                    amount_text(&s.equivalent),
                    s.equivalent_pct_of_declared
                        .map_or(String::new(), |v| format!(" ({v:.0} % of declared)"))
                ),
                &format!("    {:<12} ", clip(s.plan.as_deref().unwrap_or("plan"), 12)),
                &" ".repeat(17),
                17,
            );
        }
        for x in &pl.extras {
            out += &row(
                "extra",
                &format!(
                    "{} {} · {}",
                    x.date,
                    x.label.as_deref().unwrap_or(""),
                    amount_text(&x.declared)
                ),
            );
        }
        if let Some(a) = &pl.declared {
            out += &row("declared", &amount_text(a));
        }
        if let Some(a) = &pl.on_plan_days {
            out += &row("on plan days", &amount_text(a));
        }
        if let Some(a) = &pl.outside_plan_days {
            out += &row("other days", &amount_text(a));
        }
    }

    // Break-even: always with range, assumptions and the quota sentence.
    let b = &e.break_even;
    out += &format!(
        "
{}
",
        style.bold("  Break-even, subscription against API list prices")
    );
    if b.available {
        if let (Some(eq), Some(d)) = (&b.equivalent, &b.declared) {
            let span = |lo: Option<f64>, hi: Option<f64>| match (lo, hi) {
                (Some(l), Some(h)) => format!("{} to {}", eur(l), eur(h)),
                _ => "unknown".to_owned(),
            };
            out += &row(
                "equivalent",
                &format!(
                    "{} · range {} · {} plan days, {} with requests",
                    eq.eur.map_or("unknown".to_owned(), eur),
                    span(eq.low_eur, eq.high_eur),
                    b.plan_days,
                    b.active_days
                ),
            );
            out += &row("declared", &amount_text(d));
        }
        let figure = |f: &Option<agentmeter_core::economics::Figure>, unit: &str| {
            f.as_ref().map_or("unknown".to_owned(), |f| {
                let v = |x: Option<f64>| x.map_or("unknown".to_owned(), |x| format!("{x:.1}"));
                format!(
                    "{unit}: {} (range {} to {})",
                    v(f.value),
                    v(f.low),
                    v(f.high)
                )
            })
        };
        out += &row(
            "share",
            &figure(&b.equivalent_pct_of_declared, "% of declared"),
        );
        if let Some(m) = &b.effective_monthly {
            out += &row("monthly price", &amount_text(m));
        }
        out += &row(
            "break-even",
            &format!(
                "{} · {}{}",
                figure(&b.break_even_active_days, "active days a month"),
                figure(&b.break_even_million_tokens, "million tokens a month"),
                match b.reached_within_month {
                    Some(true) => " · reached within the month at the observed rate",
                    Some(false) => " · not reached within the month at the observed rate",
                    None => "",
                }
            ),
        );
    } else {
        out += &row("break-even", b.reason.as_deref().unwrap_or("not available"));
    }
    out += &row("range basis", &b.range_basis);
    for a in b.assumptions.iter().filter(|_| style.explain) {
        out += &wrap(style, a, "    - ", "      ", 6);
    }
    out += &row("quota", b.quota);
    reading(&mut out, &b.reading);

    // Cache sensitivity.
    let c = &e.cache_sensitivity;
    out += &format!(
        "
{}
",
        style.bold("  Cache what-if (scenarios)")
    );
    if c.available {
        out += &row(
            "observed",
            &format!(
                "hit rate {:.1} % of {} prompt tokens · {}",
                c.observed_hit_rate_pct.unwrap_or(0.0),
                tokens(c.prompt_tokens),
                amount_text(&c.observed)
            ),
        );
        for s in &c.scenarios {
            out += &row(
                &format!("{} % hit", s.hit_rate_pct),
                &format!(
                    "{}{}",
                    amount_text(&s.amount),
                    s.delta_vs_observed_eur.map_or(String::new(), |d| format!(
                        " · {}{} against observed",
                        if d < 0.0 { "-" } else { "+" },
                        eur(d.abs())
                    ))
                ),
            );
        }
    } else {
        out += &row("what-if", c.reason.as_deref().unwrap_or("not available"));
    }
    for a in c.assumptions.iter().filter(|_| style.explain) {
        out += &wrap(style, a, "    - ", "      ", 6);
    }
    reading(&mut out, &c.reading);

    // Model switches.
    let m = &e.model_switches;
    out += &format!(
        "
{}
",
        style.bold("  Model switches")
    );
    if m.available {
        out += &row(
            "switches",
            &format!(
                "{} · {} with a cache write · {} with {}+ tokens written · {} tokens in the first writes",
                count(m.switches),
                count(m.with_cache_write),
                count(m.rebuild_sized),
                count(m.rebuild_min_write_tokens),
                tokens(m.write_tokens)
            ),
        );
        out += &row("write cost", &amount_text(&m.observed));
        out += &row("rebuild-sized", &amount_text(&m.rebuild_sized_cost));
        for p in &m.pairs {
            out += &wrap(
                style,
                &format!(
                    "{} switches · {} tokens · {}",
                    count(p.switches),
                    tokens(p.write_tokens),
                    amount_text(&p.amount)
                ),
                &format!("    {} -> {}: ", clip(&p.from, 20), clip(&p.to, 20)),
                &" ".repeat(8),
                8,
            );
        }
    } else {
        out += &row("switches", m.reason.as_deref().unwrap_or("not available"));
    }
    reading(&mut out, &m.reading);

    // Reconciliation with the tool's own cost.
    let c = &e.reconciliation;
    out += &format!(
        "
{}
",
        style.bold("  Against the tool's own cost estimate")
    );
    if c.available {
        out += &row(
            "compared",
            &format!(
                "{} of {} sessions with a cost-state; {} within {:.0} % ({}), {}; {} also within it with the tool's cost of models the logs hold no request for",
                count(c.sessions_compared),
                count(c.sessions_with_tool_state),
                count(c.sessions_within_tolerance),
                c.tolerance_pct,
                c.share_within_pct
                    .map_or("none".to_owned(), |s| format!("{s:.1} %")),
                match c.confirmed {
                    Some(true) => "confirmed",
                    Some(false) => "not confirmed",
                    None => "nothing to confirm",
                },
                count(c.sessions_within_tolerance_full)
            ),
        );
        if let (Some(t), Some(o)) = (&c.tool_total, &c.reconstructed_total) {
            out += &row(
                "totals",
                &format!(
                    "{} {} (estimated by the tool) · {} {} (reconstructed) · {}",
                    usd_text(t.usd),
                    t.kind.replace('_', " "),
                    usd_text(o.usd),
                    o.kind,
                    c.deviation_pct_total
                        .map_or("no deviation figure".to_owned(), |d| format!(
                            "{d:+.2} % against the tool"
                        ))
                ),
            );
        }
        out += &row(
            "tokens agree",
            &format!(
                "{} sessions have token counts within 1 % of the tool's; {} of them are within the cost tolerance",
                count(c.sessions_tokens_agree),
                count(c.sessions_tokens_agree_within)
            ),
        );
        if let Some(o) = &c.tool_only_models_usd {
            out += &row(
                "tool only",
                &format!(
                    "{} {} for models the logs hold no request for (background calls the transcript does not store); not in the comparison",
                    usd_text(o.usd),
                    o.kind.replace('_', " ")
                ),
            );
        }
        for n in &c.not_comparable {
            out += &row(
                "not compared",
                &format!("{} sessions: {}", count(n.sessions), n.reason),
            );
        }
        for cause in &c.causes {
            out += &row(
                "cause",
                &format!(
                    "{} · {} sessions outside the tolerance",
                    cause.cause,
                    count(cause.sessions)
                ),
            );
        }
        let shown = if style.explain {
            c.outliers.len()
        } else {
            OUTLIERS_SHORT
        };
        for o in c.outliers.iter().take(shown) {
            out += &row(
                "outlier",
                &format!(
                    "{} · tool {} · reconstructed {} · {} · {}",
                    clip(&o.session, 36),
                    usd_text(o.tool.usd),
                    usd_text(o.reconstructed.usd),
                    o.deviation_pct
                        .map_or("n/a".to_owned(), |d| format!("{d:+.1} %")),
                    o.cause
                ),
            );
        }
    } else {
        out += &row("compared", c.reason.as_deref().unwrap_or("not available"));
    }
    reading(&mut out, &c.reading);

    // What cannot be determined.
    out += &format!(
        "
{}
",
        style.bold("  Not determinable")
    );
    for n in &e.not_determinable {
        out += &wrap(
            style,
            &n.reason,
            &format!("    {}: ", n.topic),
            "      ",
            6 + n.topic.chars().count() + 2,
        );
    }
    if !style.explain {
        out += &explain_hint(style);
    }
    out
}

fn budget_text(b: &agentmeter_core::budget::BudgetReport, style: Style) -> String {
    use agentmeter_core::budget::BudgetKind;
    let mut out = heading(style, "BUDGET");
    let row =
        |label: &str, text: &str| wrap(style, text, &format!("  {label:<14}"), &" ".repeat(16), 16);
    let state = match b.state {
        "complete" => "complete".to_owned(),
        _ => format!(
            "in progress, {} of {} days",
            b.coverage.days_elapsed, b.days_in_month
        ),
    };
    out += &row("month", &format!("{} (UTC) · {state}", b.month));
    out += &row("note", b.notice);
    // What the user declares: never read from a log or a bill.
    match &b.declared {
        Some(d) => {
            out += &row(
                "declared",
                &format!("{} per month. {}", eur(d.monthly_eur), d.meaning),
            );
        }
        None => {
            out += &row(
                "declared",
                "nothing for this source ([budget.<tool>] in agentmeter.toml); no comparison",
            );
        }
    }
    // The computed value, named for what it is.
    let e = &b.estimate;
    let value = match (e.eur, e.lower_bound) {
        (Some(v), false) => eur(v),
        (Some(v), true) => format!("at least {}", eur(v)),
        (None, _) => "unknown (no price for any of the usage)".to_owned(),
    };
    let name = if e.kind == "api_reconstructed" {
        "reconstructed API price"
    } else {
        "list-price equivalent"
    };
    out += &row("computed", &format!("{name}: {value}"));
    out += &row("means", e.meaning);
    if let Some(a) = &b.against_declared {
        let of = match b.declared.as_ref().map(|d| d.kind) {
            Some(BudgetKind::Plan) => "of the price",
            _ => "of the budget",
        };
        let pct = |v: Option<f64>, bound: bool| {
            v.map_or("unknown".to_owned(), |v| {
                format!("{}{v:.0} %", if bound { "at least " } else { "" })
            })
        };
        let mut text = if a.estimate_pct.is_some() {
            format!(
                "estimate {} {of}",
                pct(a.estimate_pct, b.estimate.lower_bound)
            )
        } else {
            "estimate unknown, nothing could be priced".to_owned()
        };
        if b.projection.available {
            text += &format!(
                "; projected {}",
                pct(a.projection_pct, b.estimate.lower_bound)
            );
        }
        out += &row("against", &text);
    }
    out += &row(
        "rate",
        &format!(
            "{} · {} tokens per day (average over the days passed)",
            b.rate
                .eur_per_day
                .map_or("euros unknown".to_owned(), |v| format!(
                    "{} per day",
                    eur(v)
                )),
            tokens(b.rate.tokens_per_day as u64)
        ),
    );
    let p = &b.projection;
    out += &row(
        "projection",
        &if p.available {
            format!(
                "{} · {} tokens by the end of the month. {}",
                p.eur.map_or("euros unknown".to_owned(), eur),
                tokens(p.tokens.unwrap_or(0)),
                p.basis
            )
        } else {
            format!("none: {}", p.reason.as_deref().unwrap_or("not available"))
        },
    );
    let p = &b.prices;
    let table = match &p.snapshot_id {
        Some(id) => format!("snapshot {id}"),
        None => "table".to_owned(),
    };
    out += &row(
        "prices",
        &format!(
            "{table} as of {} ({} days old) · source: {}{}",
            p.as_of,
            p.age_days,
            p.source,
            if p.stale {
                format!(
                    " · CHECK: a price is more than {} days old or dated in the future",
                    p.stale_after_days
                )
            } else {
                String::new()
            }
        ),
    );
    if let Some(sha) = &p.sha256 {
        out += &row("sha256", sha);
    }
    if p.currency != "EUR" {
        out += &row(
            "currency",
            &match (&p.fx, &b.estimate.native) {
                (Some(fx), native) => format!(
                    "prices in {}, converted at {} EUR per {} ({}, {}, {}){}",
                    p.currency,
                    fx.rate,
                    fx.from,
                    fx.date,
                    fx.kind,
                    fx.source,
                    native.as_ref().map_or(String::new(), |n| format!(
                        "; {:.2} {} before conversion",
                        n.amount, n.currency
                    ))
                ),
                (None, _) => format!(
                    "prices in {} and no exchange rate stored: nothing can be shown in EUR",
                    p.currency
                ),
            },
        );
    }
    if p.validity_unknown {
        out += &row(
            "validity",
            "a price names no validity window: it is the price of the day it was read, not necessarily of the day of use",
        );
    }
    let c = &b.coverage;
    out += &row(
        "data",
        &format!(
            "{} of {} days with data ({} from logs, {} from the daily file), {} without; \
             a day without data may be a pause or deleted logs",
            c.days_with_data,
            c.days_elapsed,
            c.days_from_logs,
            c.days_from_daily_file,
            c.days_without_data
        ),
    );
    if let Some(problem) = &c.daily_file_problem {
        out += &row("daily file", &format!("not used: {problem}"));
    }
    for m in &b.models {
        let name = clip(&m.model, 28);
        let priced = match (&m.price, m.eur) {
            (Some(p), Some(v)) => format!(
                "{} · {} ({}, {}) as of {} ({})",
                eur(v),
                p.entry,
                p.origin,
                p.quality,
                p.as_of,
                p.source
            ),
            _ => "no price in your table".to_owned(),
        };
        out += &wrap(
            style,
            &format!(
                "{} requests · {} tokens · {priced}",
                count(m.tokens.requests),
                tokens(m.total_tokens)
            ),
            &format!("    {name:<28} "),
            &" ".repeat(34),
            33,
        );
        // Ways of pricing that differ from the plain rates: fast mode, region, prompt tier.
        for l in m
            .lines
            .iter()
            .filter(|l| l.multiplier != 1.0 || l.tier_min_prompt_tokens.is_some() || l.tier_unknown)
        {
            let mut how: Vec<String> = Vec::new();
            if let Some(s) = &l.speed {
                how.push(format!("speed {s}"));
            }
            if let Some(g) = &l.geo {
                how.push(format!("region {g}"));
            }
            if l.multiplier != 1.0 {
                how.push(format!("x{}", l.multiplier));
            }
            if let Some(min) = l.tier_min_prompt_tokens {
                how.push(format!("prompts from {} tokens", count(min)));
            }
            if l.tier_unknown {
                how.push("prompt size unknown, base rates".to_owned());
            }
            out += &wrap(
                style,
                &format!(
                    "{} requests · {}{}",
                    count(l.tokens.requests),
                    how.join(", "),
                    l.eur.map_or(String::new(), |v| format!(" · {}", eur(v)))
                ),
                "      ",
                &" ".repeat(6),
                6,
            );
        }
    }
    for u in b
        .estimate
        .unpriced
        .iter()
        .filter(|u| u.reason != "no price")
    {
        out += &row("unpriced", &format!("{}: {}", u.model, u.reason));
    }
    out
}

fn compare_text(c: &agentmeter_core::compare::Comparison, style: Style) -> String {
    let out = heading(style, "COMPARISON");
    out + &compare_body(c, style)
}

fn compare_body(c: &agentmeter_core::compare::Comparison, style: Style) -> String {
    let mut out = String::new();
    out += &wrap(style, c.method, "  method     ", "             ", 13);
    for (name, w) in [("earlier", &c.earlier), ("later  ", &c.later)] {
        out += &wrap(
            style,
            &format!(
                "{} to {} · {} requests · {} of {} days with logs, {} without",
                &w.from[..10],
                &w.to[..10],
                count(w.requests),
                count(w.active_days),
                count(w.days),
                count(w.days_without_logs)
            ),
            &format!("  {name}    "),
            "             ",
            13,
        );
    }
    out += "\n";
    out += &style.dim(&format!(
        "  {:<30} {:>9} {:>9} {:>9} {:>8}\n",
        "Metric", "Earlier", "Later", "Change", "Rel."
    ));
    for m in &c.metrics {
        let change = match (m.change, m.change_pct) {
            (Some(x), _) if m.unit == "%" => format!("{x:+.1} pp"),
            (Some(x), _) => format!("{x:+.1}"),
            (None, _) => "-".to_owned(),
        };
        let rel = m
            .change_pct
            .map_or("-".to_owned(), |x| format!("{x:+.0} %"));
        out += &format!(
            "  {:<30} {:>9} {:>9} {:>9} {:>8}\n",
            m.name.replace('_', " "),
            compare_value(m.name, m.earlier),
            compare_value(m.name, m.later),
            change,
            rel
        );
        out += &style.dim(&format!(
            "    per {} · {} / {}\n",
            m.denominator_unit,
            count(m.denominator_earlier),
            count(m.denominator_later)
        ));
        if let Some(n) = &m.note {
            out += &wrap(style, &format!("not measured: {n}"), "      ", "      ", 6);
        }
    }
    if c.verdict != "compared" {
        out += "\n";
        out += &wrap(
            style,
            "no change is stated: a window is empty or too small",
            "  note  ",
            "        ",
            8,
        );
    }
    for l in &c.limitations {
        out += &wrap(
            style,
            &format!("{}: {}", l.kind, l.text),
            "  limit ",
            "        ",
            8,
        );
    }
    out
}

fn transitions_text(
    r: &agentmeter_core::transitions::TransitionReport,
    roots: &[PathBuf],
    style: Style,
) -> String {
    let mut out = heading(style, "TRANSITIONS");
    out += &wrap(style, r.method, "  method     ", "             ", 13);
    let c = &r.counts;
    out += &wrap(
        style,
        &format!(
            "{} starts · {} resumed or forked · {} incomplete logs · {} compactions · {} pauses of 1 h or more",
            count(c.starts),
            count(c.resumed_or_forked),
            count(c.incomplete_log),
            count(c.compactions),
            count(c.pauses)
        ),
        "  observed   ",
        "             ",
        13,
    );
    if !r.tool_data {
        out += &wrap(
            style,
            "tool calls were not read: add --tool-calls to check what is read again after a compaction",
            "  note       ",
            "             ",
            13,
        );
    }
    out += "\n";
    for p in r
        .projects
        .iter()
        .filter(|p| p.counts.compactions > 0)
        .take(TABLE_ROWS)
    {
        out += &format!(
            "  {} · {} compactions, median {} before",
            style.bold(&clip(&p.project, 28)),
            count(p.counts.compactions),
            ctx_or_unknown(p.median_context_before_compaction)
        );
        if p.windows_checked > 0 {
            out += &format!(
                " · {} of {} followed by re-read areas ({})",
                count(p.compactions_with_rereads),
                count(p.windows_checked),
                count(p.rereads_after_compaction)
            );
        }
        out += "\n";
        if let Some(h) = &p.hint {
            out += &wrap(style, h, "    hint  ", "          ", 10);
        }
    }
    // The compactions with the most re-read areas, each with its evidence.
    let mut shown: Vec<&agentmeter_core::transitions::Transition> = r
        .transitions
        .iter()
        .filter(|t| t.kind == "compaction")
        .collect();
    shown.sort_by_key(|t| std::cmp::Reverse(t.repeats.as_ref().map_or(0, |x| x.reread_areas)));
    for t in shown.into_iter().take(5) {
        out += &format!("\n  compaction {} · {}\n", t.time, clip(&t.project, 30));
        out += &wrap(
            style,
            &format!(
                "context before {} · after {} (log) · next request {} after {}",
                ctx_or_unknown(t.context_before),
                ctx_or_unknown(t.context_after),
                ctx_or_unknown(t.next_request_context),
                t.ms_to_next_request.map_or("unknown".to_owned(), duration)
            ),
            "    ",
            "    ",
            4,
        );
        out += &wrap(
            style,
            &format!(
                "{} requests until {}",
                count(t.requests_to_next_compaction.unwrap_or(0)),
                if t.then_log_ends == Some(true) {
                    "the end of the log"
                } else {
                    "the next compaction"
                }
            ),
            "    ",
            "    ",
            4,
        );
        if let Some(x) = &t.repeats {
            out += &wrap(
                style,
                &format!(
                    "{} of {} reads in {} cover areas read before; {} repeated failed calls",
                    x.reread_areas, x.reads, x.window, x.failures_repeated
                ),
                "    ",
                "    ",
                4,
            );
            for e in &x.examples {
                out += &wrap(style, e, "    · ", "      ", 6);
            }
        }
        out += &evidence_text(style, roots, &t.file, t.event.as_deref().unwrap_or("-"));
    }
    out += "\n";
    for n in &r.notes {
        out += &wrap(style, n, "  note  ", "        ", 8);
    }
    out
}

fn usage_line(u: &agentmeter_core::subagents::Usage) -> String {
    let mut models: Vec<(&String, &u64)> = u.models.iter().collect();
    models.sort_by_key(|(name, n)| (std::cmp::Reverse(**n), (*name).clone()));
    let mix: Vec<String> = models
        .iter()
        .take(3)
        .map(|(name, n)| format!("{} {}", clip(name, 24), count(**n)))
        .collect();
    format!(
        "{} requests · input {} (fresh {} · cached {} · written {}) · models {}",
        count(u.requests),
        tokens(u.input),
        tokens(u.fresh),
        tokens(u.cache_read),
        tokens(u.cache_write),
        if mix.is_empty() {
            "-".to_owned()
        } else {
            mix.join(", ")
        }
    )
}

fn cause_group_line(g: &agentmeter_core::compaction::Group) -> String {
    let before = g.tokens_before.as_ref().map_or("unknown".to_owned(), |s| {
        format!(
            "{} / {} / {} (min / median / max), quartiles {} and {}",
            tokens(s.min),
            tokens(s.median),
            tokens(s.max),
            tokens(s.q1),
            tokens(s.q3)
        )
    });
    format!(
        "{} compactions · {} per 1,000 requests · {} automatic, {} manual, {} unknown trigger · before {}{}",
        count(g.compactions),
        g.per_1000_requests
            .map_or("unknown".to_owned(), |r| r.to_string()),
        count(g.triggers.auto),
        count(g.triggers.manual),
        count(g.triggers.unknown),
        before,
        if g.without_tokens_after > 0 {
            format!(" · {} without size after", count(g.without_tokens_after))
        } else {
            String::new()
        }
    )
}

fn optional_count(value: Option<u64>) -> String {
    value.map_or("not measurable".to_owned(), count)
}

/// A length of time; zero is "none", since a run of one request has no observed length.
fn run_length(ms: i64) -> String {
    if ms == 0 {
        "none".to_owned()
    } else {
        duration(ms)
    }
}

fn subagents_text(
    r: &agentmeter_core::subagents::SubagentReport,
    roots: &[PathBuf],
    style: Style,
) -> String {
    let mut out = heading(style, "SUBAGENTS");
    out += &wrap(style, r.method, "  method     ", "             ", 13);
    let c = &r.counts;
    out += &wrap(
        style,
        &format!(
            "{} sessions · {} delegated · {} agents (deepest chain {}, {} nested) · {} without a named parent",
            count(c.sessions),
            count(c.sessions_with_agents),
            count(c.agents),
            c.max_depth,
            count(c.nested_agents),
            count(c.unassigned_agents)
        ),
        "  observed   ",
        "             ",
        13,
    );
    let t = &r.totals;
    out += &wrap(
        style,
        &format!(
            "of {} requests: {} direct · {} by agents with a named parent · {} by agents without",
            count(t.requests),
            count(t.direct.requests),
            count(t.delegated.requests),
            count(t.unassigned.requests)
        ),
        "  split      ",
        "             ",
        13,
    );
    if let Some(types) = &r.by_type {
        out += &style.dim("  by agent type, as the log names it\n");
        for row in types.iter().take(TABLE_ROWS) {
            out += &wrap(
                style,
                &format!(
                    "{} · {} agents · {}{}",
                    style.bold(&clip(&row.agent_type, 24)),
                    count(row.agents),
                    usage_line(&row.usage),
                    row.logged_run_ms.map_or(String::new(), |ms| format!(
                        " · logged run time {} for {} agents",
                        duration(ms as i64),
                        count(row.agents_with_logged_run)
                    ))
                ),
                "    ",
                "      ",
                4,
            );
            for split in row.by_model.iter().take(MODEL_SPLIT_ROWS) {
                let price = match (split.eur, split.lower_bound) {
                    (Some(e), Some(true)) => format!(" · at least {}", eur(e)),
                    (Some(e), _) => format!(" · {}", eur(e)),
                    (None, Some(_)) => " · not priced".to_owned(),
                    (None, None) => String::new(),
                };
                out += &wrap(
                    style,
                    &format!(
                        "asked {} ({}) · ran {} · {} agents · {} requests · input {} · output {}{}",
                        split.requested.as_deref().map_or("-", |m| m),
                        split.requested_kind.replace('_', " "),
                        clip(&split.ran, 28),
                        count(split.agents),
                        count(split.requests),
                        tokens(split.input),
                        tokens(split.output),
                        price
                    ),
                    "      ",
                    "        ",
                    6,
                );
            }
            if row.by_model.len() > MODEL_SPLIT_ROWS {
                out += &style.dim(&format!(
                    "      {} more rows in --json\n",
                    row.by_model.len() - MODEL_SPLIT_ROWS
                ));
            }
        }
    }
    for hint in &r.model_hints {
        let models: Vec<String> = hint
            .pricier_models
            .iter()
            .map(|(m, n)| format!("{} {}", clip(m, 28), count(*n)))
            .collect();
        out += &wrap(
            style,
            &format!(
                "model hint · {} · {} of {} agents with no model named mostly ran on a pricier model than {} (the model of {} of {} agents): {}",
                style.bold(&clip(&hint.agent_type, 24)),
                count(hint.pricier_agents),
                count(hint.agents_without_model),
                clip(&hint.majority_model, 28),
                count(hint.majority_agents),
                count(hint.agents),
                models.join(", ")
            ),
            "  ",
            "    ",
            2,
        );
    }
    out += "\n";
    for root in r.roots.iter().take(TABLE_ROWS) {
        out += &format!(
            "  {} · {}{}\n",
            style.bold(&clip(&root.session, 36)),
            clip(&root.project, 28),
            if root.in_logs {
                ""
            } else {
                " · session log not read"
            }
        );
        out += &wrap(
            style,
            &format!("direct   {}", usage_line(&root.direct)),
            "    ",
            "             ",
            4,
        );
        out += &wrap(
            style,
            &format!("agents   {}", usage_line(&root.delegated)),
            "    ",
            "             ",
            4,
        );
        out += &wrap(
            style,
            &format!(
                "{} agents, chain depth {} · input with agents {} (derived, not a total)",
                count(root.agents),
                root.max_depth,
                tokens(root.inclusive_input)
            ),
            "    ",
            "    ",
            4,
        );
        out += &wrap(
            style,
            &format!(
                "{} runs · span {} · inside runs {} · paused {} (run length includes waiting)",
                count(root.runs),
                run_length(root.span_ms),
                run_length(root.active_ms),
                run_length(root.paused_ms)
            ),
            "    ",
            "    ",
            4,
        );
        if let Some(ms) = root.logged_run_ms {
            out += &wrap(
                style,
                &format!(
                    "logged run time of {} of {} agents: {} added up (waiting included; agents can run at once)",
                    count(root.agents_with_logged_run),
                    count(root.agents),
                    duration(ms as i64)
                ),
                "    ",
                "    ",
                4,
            );
        }
        if let Some(s) = &root.start_context {
            out += &wrap(
                style,
                &format!(
                    "first requests of {} agents sent {} (cached {} · written {}); a measure, not a verdict",
                    count(s.agents),
                    tokens(s.context),
                    tokens(s.cache_read),
                    tokens(s.cache_write)
                ),
                "    ",
                "    ",
                4,
            );
        }
        if r.file_data {
            out += &wrap(
                style,
                &format!(
                    "files: {} areas read by several · {} written by several · {} read at other lines only",
                    optional_count(root.shared_reads),
                    optional_count(root.shared_writes),
                    optional_count(root.shared_reads_other_ranges)
                ),
                "    ",
                "    ",
                4,
            );
            for e in &root.shared_examples {
                out += &wrap(style, e, "    · ", "      ", 6);
            }
        }
        for child in root.children.iter().take(3) {
            out += &wrap(
                style,
                &format!(
                    "agent {} (depth {}, parent {} via {}): {} requests, input {}{}",
                    child.agent.as_deref().unwrap_or("unknown"),
                    child.depth.map_or("?".to_owned(), |d| d.to_string()),
                    child.parent.as_deref().unwrap_or("unknown"),
                    child.parent_basis.unwrap_or("-"),
                    count(child.usage.requests),
                    tokens(child.usage.input),
                    child.logged_run_ms.map_or(String::new(), |ms| format!(
                        ", logged run time {} in {} {}",
                        duration(ms as i64),
                        count(child.logged_runs),
                        if child.logged_runs == 1 {
                            "run"
                        } else {
                            "runs"
                        }
                    ))
                ),
                "    · ",
                "      ",
                6,
            );
        }
        if let Some(first) = root.children.first() {
            out += &evidence_text(style, roots, &first.file, &first.first);
        }
        out += "\n";
    }
    if !r.unassigned.is_empty() {
        out += &format!(
            "  without a named parent ({}):\n",
            count(r.unassigned.len() as u64)
        );
        for child in r.unassigned.iter().take(5) {
            out += &wrap(
                style,
                &format!(
                    "{}: {} requests, input {}",
                    child.agent.as_deref().unwrap_or("unknown agent"),
                    count(child.usage.requests),
                    tokens(child.usage.input)
                ),
                "    · ",
                "      ",
                6,
            );
            out += &evidence_text(style, roots, &child.file, &child.first);
        }
        out += "\n";
    }
    if !r.overlaps.is_empty() {
        out += &format!(
            "  overlapping runs: {} with a delegation, {} agents of one session, {} in time only\n",
            count(c.overlaps_delegation),
            count(c.overlaps_same_task),
            count(c.overlaps_time_only)
        );
        for o in r.overlaps.iter().take(5) {
            let relation = match o.relation {
                "delegation" => "delegation",
                "same_task" => "same session",
                _ => "time only",
            };
            out += &wrap(
                style,
                &format!(
                    "{} + {} · {} · {}{}",
                    clip(&o.first, 28),
                    clip(&o.second, 28),
                    relation,
                    if o.overlap_ms == 0 {
                        "at one request time".to_owned()
                    } else {
                        format!("{} together", duration(o.overlap_ms))
                    },
                    o.shared_writes.map_or(String::new(), |w| format!(
                        " · {} files written by both, {} areas read by both",
                        count(w),
                        count(o.shared_reads.unwrap_or(0))
                    ))
                ),
                "    · ",
                "      ",
                6,
            );
        }
        out += "\n";
    }
    for e in &r.counterexamples {
        out += &wrap(style, e, "  counter  ", "           ", 11);
    }
    for n in &r.notes {
        out += &wrap(style, n, "  note  ", "        ", 8);
    }
    out
}

fn compaction_causes_text(r: &agentmeter_core::compaction::CausesReport, style: Style) -> String {
    let mut out = heading(style, "COMPACTION CAUSES");
    out += &wrap(style, r.method, "  method     ", "             ", 13);
    out += &wrap(
        style,
        &cause_group_line(&r.totals),
        "  all        ",
        "             ",
        13,
    );
    for (title, rows) in [("PROJECTS", &r.projects), ("MODELS", &r.models)] {
        if rows.is_empty() {
            continue;
        }
        out += &format!("\n  {title}\n");
        for g in rows.iter().take(TABLE_ROWS) {
            out += &wrap(
                style,
                &cause_group_line(g),
                &format!("  {} · ", style.bold(&clip(&g.key, 28))),
                "    ",
                clip(&g.key, 28).chars().count() + 5,
            );
        }
    }
    if !r.sessions.is_empty() {
        out += "\n  SESSIONS\n";
        for s in r.sessions.iter().take(5) {
            out += &wrap(
                style,
                &format!(
                    "{} · {} · {} requests over {} · peak context {}",
                    clip(&s.project, 24),
                    cause_group_line(&s.group),
                    count(s.group.requests),
                    duration(s.span_ms),
                    tokens(s.peak_context)
                ),
                &format!("  {} · ", clip(&s.group.key, 12)),
                "    ",
                clip(&s.group.key, 12).chars().count() + 5,
            );
        }
    }
    out += "\n  OBSERVATIONS\n";
    if r.observations.is_empty() {
        out += &wrap(
            style,
            "no pattern above the thresholds: no narrow band of sizes, no concentration in long sessions or in one project",
            "    ",
            "    ",
            4,
        );
    }
    for o in &r.observations {
        out += &wrap(
            style,
            &format!("{} (hint, lever: {})", o.message, o.lever),
            "    · ",
            "      ",
            6,
        );
        if let Some(rule) = o.see_rule {
            out += &wrap(
                style,
                &format!(
                    "the same behaviour is reported by `{rule}`; these are its compactions, not a new finding"
                ),
                "      see   ",
                "            ",
                12,
            );
        }
        out += &wrap(style, &o.check, "      check ", "            ", 12);
    }
    out += "\n  EXISTING RULES\n";
    for x in &r.related_rules {
        out += &wrap(
            style,
            x.message
                .as_deref()
                .or(x.reason.as_deref())
                .unwrap_or("not measured"),
            &format!("    {} ({}) · ", x.rule, x.status),
            "      ",
            x.rule.len() + x.status.len() + 10,
        );
    }
    if let Some(s) = &r.settings {
        out += "\n  SETTINGS\n";
        out += &wrap(style, s.reference, "    docs  ", "          ", 10);
        out += &wrap(style, s.as_of, "    as of ", "          ", 10);
        for f in s.files.iter().filter(|f| f.state != "read") {
            out += &wrap(
                style,
                &format!("{} ({} settings): {}", f.path, f.scope, f.state),
                "    file  ",
                "          ",
                10,
            );
        }
        let read = s.files.iter().filter(|f| f.state == "read").count();
        out += &format!("    settings files read: {}\n", count(read as u64));
        if !s.projects_not_read.is_empty() {
            out += &wrap(
                style,
                &format!(
                    "{}: working directory unknown or gone, so project and local settings were not looked at",
                    s.projects_not_read
                        .iter()
                        .map(|p| clip(p, 28))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
                "    not read ",
                "             ",
                13,
            );
        }
        for w in &s.windows {
            out += &wrap(
                style,
                &format!(
                    "{} {} {}{}",
                    w.scope,
                    w.model.as_deref().unwrap_or("every model"),
                    w.tokens.map_or("auto".to_owned(), tokens),
                    w.note
                        .as_deref()
                        .map_or(String::new(), |n| format!(" ({n})"))
                ),
                "    window ",
                "           ",
                11,
            );
        }
        for c in &r.settings_comparison {
            out += &wrap(
                style,
                &format!(
                    "{}{}",
                    c.message,
                    if c.auto_compact_enabled == Some(false) {
                        "; autoCompactEnabled is false there today"
                    } else {
                        ""
                    }
                ),
                &format!("    {} · {} · ", clip(&c.project, 20), clip(&c.model, 24)),
                "      ",
                clip(&c.project, 20).chars().count() + clip(&c.model, 24).chars().count() + 10,
            );
        }
    }
    out += "\n";
    for n in &r.notes {
        out += &wrap(style, n, "  note  ", "        ", 8);
    }
    out
}

fn tool_calls_text(a: &ToolAnalysis, roots: &[PathBuf], style: Style) -> String {
    let mut out = heading(style, "TOOL CALLS");
    out += &wrap(style, a.method, "  method     ", "             ", 13);
    out += &format!(
        "  calls      {} in the period · {} without a result · {} merged duplicates\n",
        style.bold(&count(a.calls)),
        count(a.stats.calls_without_result),
        count(a.stats.duplicates_merged)
    );
    for r in &a.rules {
        out += &format!(
            "\n  {} {} (v{}) · {}\n",
            style.mark(status_verdict(r.status)),
            style.bold(r.id),
            r.version,
            match r.status {
                "observed" => "observed",
                "checked_none" => "checked, nothing to report",
                _ => "not measurable",
            }
        );
        let indent = "    ";
        if let Some(reason) = &r.reason {
            out += &wrap(style, reason, indent, indent, 4);
            continue;
        }
        if let Some(m) = &r.message {
            out += &wrap(style, m, indent, indent, 4);
        }
        if let (Some(from), Some(to)) = (&r.from, &r.to) {
            out += &wrap(
                style,
                &format!("period  {from} to {to}"),
                indent,
                "            ",
                4,
            );
        }
        if let (Some(n), Some(of)) = (r.count, r.of) {
            out += &wrap(
                style,
                &format!(
                    "sample  {} of {} calls · limit: {} (uncalibrated)",
                    count(n),
                    count(of),
                    r.threshold
                ),
                indent,
                "            ",
                4,
            );
        }
        for e in &r.examples {
            let bytes = e.bytes.map_or(String::new(), |b| match b {
                0..1000 => format!(" · {b} B"),
                _ => format!(" · {} KB", b / 1000),
            });
            out += &wrap(
                style,
                &format!("{} × {}{bytes}", count(e.count), e.label),
                "    · ",
                "      ",
                6,
            );
        }
        for c in &r.counterexamples {
            out += &wrap(
                style,
                &format!("not counted  {c}"),
                indent,
                "                 ",
                4,
            );
        }
        if let Some(u) = &r.uncertainty {
            out += &wrap(
                style,
                &format!("uncertain  {u}"),
                indent,
                "               ",
                4,
            );
        }
        for ev in &r.evidence {
            out += &evidence_text(style, roots, &ev.file, &ev.event);
        }
        if let Some(n) = &r.next_step {
            out += &wrap(style, &format!("next  {n}"), indent, "          ", 4);
        }
    }
    out
}

/// Rows of the used skills shown in the text; the JSON has all.
const SKILL_ROWS: usize = 10;

fn skills_text(a: &agentmeter_core::skills::SkillAnalysis, style: Style) -> String {
    use agentmeter_core::skills::ListState;
    let mut out = heading(style, "SKILLS");
    out += &wrap(style, a.method, "  method     ", "             ", 13);
    out += &wrap(style, a.rules_version, "  rules      ", "             ", 13);
    out += &wrap(
        style,
        &format!(
            "{} installed · {} listed · {} manual only · {} unreadable · {} called in the period \
             ({} calls)",
            count(a.installed),
            count(a.listed),
            count(a.user_only),
            count(a.unreadable),
            count(a.used),
            count(a.calls)
        ),
        "  skills     ",
        "             ",
        13,
    );
    out += &wrap(
        style,
        &format!(
            "{} bytes, ≈{} tokens (estimated) for {} listed entries",
            count(a.listed_bytes),
            tokens(a.listed_est_tokens),
            count(a.listed)
        ),
        "  list size  ",
        "             ",
        13,
    );
    if let Some(p) = &a.probe {
        out += &wrap(
            style,
            &format!(
                "/context ({}) counts ≈{} tokens for Skills; the scan of user and plugin skills \
                 gives ≈{}. Different scope, not a check of one against the other",
                p.place,
                tokens(p.probe_tokens),
                tokens(p.scanned_est_tokens)
            ),
            "  probe      ",
            "             ",
            13,
        );
    }
    let word = match a.status {
        "observed" => "not observed in the period",
        "checked_none" => "checked, nothing to report",
        _ => "not measurable",
    };
    out += &format!(
        "\n  {} {} · {}\n",
        style.mark(status_verdict(a.status)),
        style.bold("unused-skills"),
        word
    );
    let indent = "    ";
    if let Some(reason) = &a.reason {
        out += &wrap(style, reason, indent, indent, 4);
    }
    if let Some(m) = &a.message {
        out += &wrap(style, m, indent, indent, 4);
    }
    for r in &a.largest_unused {
        out += &wrap(
            style,
            &format!(
                "{} B ≈{} tokens  {} [{}]",
                count(r.list_bytes),
                tokens(r.list_est_tokens),
                r.name,
                r.source
            ),
            "    · ",
            "      ",
            6,
        );
    }
    let used: Vec<_> = a.skills.iter().filter(|r| r.calls > 0).collect();
    if !used.is_empty() {
        out += "\n    called in the period\n";
    }
    for r in used.iter().take(SKILL_ROWS) {
        let last = r.last_used.as_deref().unwrap_or("?");
        out += &wrap(
            style,
            &format!(
                "{} × {} [{}] · last {last}",
                count(r.calls),
                r.name,
                r.source
            ),
            "    · ",
            "      ",
            6,
        );
    }
    if used.len() > SKILL_ROWS {
        out += &format!(
            "    … and {} more (all in --json)\n",
            used.len() - SKILL_ROWS
        );
    }
    if !a.called_not_scanned.is_empty() {
        let names: Vec<String> = a
            .called_not_scanned
            .iter()
            .map(|c| format!("{} × {}", count(c.calls), c.name))
            .collect();
        out += "\n";
        out += &wrap(
            style,
            &format!("called, not among the scanned skills  {}", names.join(", ")),
            "    ",
            "    ",
            4,
        );
    }
    let manual = a
        .skills
        .iter()
        .filter(|r| r.state == ListState::UserOnly)
        .count();
    if manual > 0 {
        out += &wrap(
            style,
            &format!(
                "{manual} skill(s) are manual only: no entry in the list, not counted as unused"
            ),
            "    ",
            "    ",
            4,
        );
    }
    if let Some(n) = &a.next_step {
        out += &wrap(style, &format!("next  {n}"), indent, "          ", 4);
    }
    out += "\n";
    for n in &a.notes {
        out += &wrap(style, n, "  note  ", "        ", 8);
    }
    out
}

fn state_word(state: LoadState) -> &'static str {
    match state {
        LoadState::Confirmed => "confirmed",
        LoadState::Expected => "expected",
        LoadState::OnDemand => "on demand",
        LoadState::NotLoaded => "not loaded",
        LoadState::Unreadable => "unreadable",
        LoadState::Missing => "missing",
    }
}

fn instructions_text(scan: &InstructionScan, style: Style) -> String {
    let mut out = heading(style, "INSTRUCTIONS");
    out += &wrap(style, &scan.dir, "  directory  ", "             ", 13);
    out += &wrap(
        style,
        scan.rules_version,
        "  rules      ",
        "             ",
        13,
    );
    out += &wrap(style, scan.method, "  method     ", "             ", 13);
    let loaded = scan.files.iter().filter(|f| f.state.is_loaded()).count();
    out += &format!(
        "  at start   {} from {} of {} files (not counted: on demand, not loaded, missing)\n\n",
        style.bold(&format!("≈{}", tokens(scan.loaded_est_tokens))),
        loaded,
        scan.files.len()
    );
    if scan.files.is_empty() {
        out += "  no instruction files found\n";
    }
    // Paths below the scanned directory are shown relative to it; JSON keeps absolute paths.
    let shown = |path: &str| -> String {
        match std::path::Path::new(path).strip_prefix(&scan.dir) {
            Ok(rel) if !rel.as_os_str().is_empty() => format!("./{}", rel.display()),
            _ => path.to_owned(),
        }
    };
    for file in &scan.files {
        let size = if file.bytes == 0 {
            "-".to_owned()
        } else {
            format!("≈{}", tokens(file.est_tokens))
        };
        let prefix = format!("  {:<10} {:>7}  ", state_word(file.state), size);
        let rest = " ".repeat(prefix.chars().count());
        let origin = match &file.via {
            Some(via) => format!("{} (imported by {})", shown(&file.path), shown(via)),
            None => format!("{} [{}]", shown(&file.path), file.scope),
        };
        out += &wrap(style, &origin, &prefix, &rest, prefix.chars().count());
        if let Some(note) = &file.note {
            out += &wrap(style, note, &rest, &rest, rest.chars().count());
        }
    }
    for f in &scan.findings {
        out += &format!(
            "\n  {} {} · certainty {}\n",
            style.mark(ACT),
            style.bold(f.rule),
            f.certainty
        );
        out += &wrap(
            style,
            &format!("file    {}", shown(&f.file)),
            "    ",
            "            ",
            4,
        );
        out += &wrap(
            style,
            &format!("measure {}", f.measure),
            "    ",
            "            ",
            4,
        );
        out += &wrap(
            style,
            &format!("check   {}", f.check),
            "    ",
            "            ",
            4,
        );
    }
    if scan.findings.is_empty() {
        out += "\n  no findings\n";
    }
    out += "\n";
    for note in &scan.notes {
        out += &wrap(style, note, "  note  ", "        ", 8);
    }
    out
}

/// `codex 5 h` or `codex 7 days`: the limit and the length of its window.
fn window_label(w: &agentmeter_core::limits::RateWindow) -> String {
    let m = w.window_minutes;
    let length = if m.is_multiple_of(1440) {
        format!("{} days", m / 1440)
    } else if m.is_multiple_of(60) {
        format!("{} h", m / 60)
    } else {
        format!("{m} min")
    };
    format!("{} {length}", w.limit)
}

/// Above this many day rows the summary shows months.
const MAX_DAY_ROWS: usize = 31;

/// One row of the summary's day or month table.
struct PeriodRow {
    label: String,
    requests: u64,
    input: u64,
    cache_read_pct: f64,
    compactions: u64,
}

/// The day rows summed per calendar month (the dates are UTC already).
fn month_rows(days: &[agentmeter_core::report::DayRow]) -> Vec<PeriodRow> {
    let mut rows: Vec<PeriodRow> = Vec::new();
    // Cache read tokens per month, from each day's share, to weight the month's share.
    let mut cache_read: Vec<f64> = Vec::new();
    for d in days {
        let month = &d.date[..7];
        if rows.last().is_none_or(|r| r.label != month) {
            rows.push(PeriodRow {
                label: month.to_owned(),
                requests: 0,
                input: 0,
                cache_read_pct: 0.0,
                compactions: 0,
            });
            cache_read.push(0.0);
        }
        let (row, read) = (rows.last_mut().unwrap(), cache_read.last_mut().unwrap());
        row.requests += d.requests;
        row.input += d.input;
        row.compactions += d.compactions;
        *read += d.cache_read_pct * d.input as f64 / 100.0;
    }
    for (row, read) in rows.iter_mut().zip(cache_read) {
        if row.input > 0 {
            row.cache_read_pct = read * 100.0 / row.input as f64;
        }
    }
    rows
}

fn summary_text(s: &Summary, style: Style) -> String {
    let mut out = heading(style, "SUMMARY");
    let sub = if s.requests == 0 {
        0.0
    } else {
        s.sub_agent_requests as f64 * 100.0 / s.requests as f64
    };
    out += &format!(
        "  Requests      {}  (sub-agents {})\n",
        style.bold(&count(s.requests)),
        pct(sub)
    );
    out += &format!(
        "  Sessions      {}  in {} projects\n",
        style.bold(&count(s.sessions)),
        count(s.projects)
    );
    out += &format!(
        "  Input         {}  cache read {} · written {} (5 min {} · 1 h {})\n",
        style.bold(&tokens(s.input)),
        pct(s.cache_read_pct),
        tokens(s.cache_write_5m + s.cache_write_1h),
        tokens(s.cache_write_5m),
        tokens(s.cache_write_1h)
    );
    out += &format!(
        "                {} {}\n",
        bar(
            style,
            Tone::Success,
            s.cache_read_pct.round() as u64,
            100,
            style.bar_width()
        ),
        style.dim("share read from cache")
    );
    out += &format!("  Output        {}\n", style.bold(&tokens(s.output)));
    if let Some(t) = &s.thinking {
        out += &format!(
            "                of which thinking {} ({}, over {} requests that record it)\n",
            tokens(t.tokens),
            pct(t.share_pct),
            count(t.requests)
        );
    }
    let c = &s.compactions;
    if c.total == 0 {
        out += "  Compactions   none\n";
    } else {
        out += &wrap(
            style,
            &format!(
                "{} (auto {}, manual {}, trigger unknown {}) · before: avg {}, min {}, max {}",
                count(c.total),
                count(c.auto),
                count(c.manual),
                count(c.trigger_unknown),
                tokens(c.avg_tokens_before),
                tokens(c.min_tokens_before),
                tokens(c.max_tokens_before)
            ),
            "  Compactions   ",
            "                ",
            16,
        );
    }
    if !s.rate_limits.is_empty() {
        out += &heading(style, "RATE LIMITS");
        out += &style
            .dim("  as the provider reports them: share of each limit window used, not tokens\n");
        for w in &s.rate_limits {
            let windows = match (w.windows_seen, w.windows_at_90, w.windows_full) {
                (Some(seen), Some(high), Some(full)) => format!(
                    " · {} windows: {} reached 90 %, {} reached 100 %",
                    count(seen),
                    count(high),
                    count(full)
                ),
                _ => String::new(),
            };
            let reached = if w.reached.is_empty() {
                String::new()
            } else {
                format!(" · limit reached: {}", list(&w.reached))
            };
            out += &wrap(
                style,
                &format!(
                    "{}: peak {:.0} % ({}) · latest {:.0} % ({}){windows}{reached}",
                    window_label(w),
                    w.peak_percent,
                    &w.peak_at[..10],
                    w.latest_percent,
                    &w.latest_at[..10],
                ),
                "  ",
                "    ",
                2,
            );
        }
    }
    if !s.days.is_empty() {
        // More rows than a month has days: one row per month instead.
        let by_month = s.days.len() > MAX_DAY_ROWS;
        let rows = if by_month {
            month_rows(&s.days)
        } else {
            s.days
                .iter()
                .map(|d| PeriodRow {
                    label: d.date.clone(),
                    requests: d.requests,
                    input: d.input,
                    cache_read_pct: d.cache_read_pct,
                    compactions: d.compactions,
                })
                .collect()
        };
        let max = rows.iter().map(|d| d.input).max().unwrap_or(0);
        out += &heading(
            style,
            if by_month {
                "MONTHS (UTC)"
            } else {
                "DAYS (UTC)"
            },
        );
        out += &style.dim(&format!(
            "  {:<10}   Requests     Input  {:<w$}  Cache  Compactions",
            if by_month { "Month" } else { "Day" },
            "Input",
            w = style.bar_width()
        ));
        out += "\n";
        for d in &rows {
            out += &format!(
                "  {:<10}  {:>8}  {:>8}  {}  {:>5}  {:>11}\n",
                d.label,
                count(d.requests),
                tokens(d.input),
                bar(style, Tone::Info, d.input, max, style.bar_width()),
                pct(d.cache_read_pct),
                d.compactions
            );
        }
        if by_month {
            let active = s.days.iter().filter(|d| d.requests > 0).count() as u64;
            out += &style.dim(&format!(
                "  {} days with requests; --since 31d (or a narrower period) lists them by day\n",
                count(active)
            ));
        }
    }
    if !s.models.is_empty() {
        let max = s.models.iter().map(|m| m.requests).max().unwrap_or(0);
        out += &heading(style, "MODELS");
        for m in s.models.iter().take(TABLE_ROWS) {
            let name = if m.model.is_empty() {
                "(unknown)"
            } else {
                &m.model
            };
            out += &format!(
                "  {:<28} {:>8}  {}\n",
                clip(name, 28),
                count(m.requests),
                bar(style, Tone::Info, m.requests, max, style.bar_width())
            );
        }
    }
    out
}

/// Verdict and word of a conclusion kind.
fn kind_mark(kind: &str) -> (Verdict, &'static str) {
    match kind {
        "lever" => (ACT, "lever"),
        "look" => (LOOK, "look at it"),
        _ => (FINE, "fine"),
    }
}

fn kind_rank(kind: &str) -> u8 {
    match kind {
        "lever" => 0,
        "look" => 1,
        _ => 2,
    }
}

fn value_text(value: u64, unit: &str) -> String {
    match unit {
        "tokens" => tokens(value),
        "hours" => format!("{value} h"),
        _ => count(value),
    }
}

/// One row per part: label, bar against the largest part, value and count.
fn parts_text(parts: &[Part], tone: Tone, style: Style) -> String {
    let max = parts.iter().map(|p| p.value).max().unwrap_or(0);
    let mut out = String::new();
    for p in parts {
        let counted = match (p.count, p.count_unit) {
            (Some(n), Some(unit)) => format!("  {} {unit}", count(n)),
            _ => String::new(),
        };
        out += &format!(
            "    {:<LABEL$} {} {:>7}{}\n",
            clip(&p.label, LABEL),
            bar(style, tone, p.value, max, style.bar_width()),
            value_text(p.value, p.unit),
            style.dim(&counted)
        );
    }
    out
}

/// Where the session starts lie: smallest, quartiles, median and largest on one scale.
fn spread_text(f: &Finding, style: Style) -> String {
    let get = |key: &str| f.values.get(key).and_then(Value::as_u64);
    let (Some(min), Some(p25), Some(p75), Some(max)) = (
        get("min_tokens"),
        get("p25_tokens"),
        get("p75_tokens"),
        get("max_tokens"),
    ) else {
        return String::new();
    };
    let median = f.measure.value as u64;
    let width = style.bar_width() + 8;
    let at = |v: u64| ((v as f64 / max.max(1) as f64) * (width - 1) as f64).round() as usize;
    let mut cells = vec![' '; width];
    for (i, cell) in cells.iter_mut().enumerate() {
        if i >= at(min) && i <= at(max) {
            *cell = '─';
        }
        if i >= at(p25) && i <= at(p75) {
            *cell = '━';
        }
    }
    cells[at(min)] = '├';
    cells[at(max)] = '┤';
    cells[at(median)] = '┃';
    let line: String = cells.into_iter().collect();
    format!(
        "    {:<LABEL$} {}\n      {}\n",
        "spread of session starts",
        style.tone(Tone::Info, &line),
        style.dim(&format!(
            "smallest {} · quartiles {} / {} · median {} · largest {}",
            tokens(min),
            tokens(p25),
            tokens(p75),
            tokens(median),
            tokens(max)
        ))
    )
}

/// The median start as one stacked bar: configuration, the rest of the smallest start, and
/// what varies per session.
fn stacked_text(parts: &[Part], style: Style) -> String {
    let total: u64 = parts.iter().map(|p| p.value).sum();
    let tones = [Tone::Warning, Tone::Info, Tone::Muted];
    let glyphs = ["█", "▓", "░"];
    let mut line = String::new();
    let mut used = 0;
    for (i, p) in parts.iter().enumerate().take(3) {
        let cells = if i == parts.len().min(3) - 1 {
            (style.bar_width() + 8).saturating_sub(used)
        } else {
            ((p.value as f64 / total.max(1) as f64) * (style.bar_width() + 8) as f64).round()
                as usize
        };
        used += cells;
        line += &style.tone(tones[i], &glyphs[i].repeat(cells));
    }
    let mut out = format!(
        "    {:<LABEL$} {} {:>7}\n",
        "median start, split",
        line,
        tokens(total)
    );
    for (i, p) in parts.iter().enumerate().take(3) {
        out += &format!(
            "      {} {:<w$} {:>7}\n",
            style.tone(tones[i], glyphs[i]),
            p.label,
            tokens(p.value),
            w = LABEL - 3 + style.bar_width() + 8
        );
    }
    out
}

/// An evidence line: file and event, broken before ` · ` and after `/` where the line would
/// be too wide, the rest under the first.
fn evidence_text(style: Style, roots: &[PathBuf], file: &str, event: &str) -> String {
    const INDENT: &str = "              ";
    let room = style.width - INDENT.len();
    let url = if style.color {
        file_url(roots, file)
    } else {
        None
    };
    let link = |text: &str| match &url {
        Some(url) => runemark::format_osc8(url, text),
        None => text.to_owned(),
    };
    let event = format!(" · {event}");
    // Each line: the part of the path on it, then the event where it lands.
    let mut lines: Vec<(String, &str)> = vec![(String::new(), "")];
    for piece in file.split_inclusive('/') {
        let (line, _) = lines.last_mut().expect("lines starts with one");
        if line.is_empty() || line.chars().count() + piece.chars().count() <= room {
            *line += piece;
        } else {
            lines.push((piece.to_owned(), ""));
        }
    }
    let (last, _) = lines.last().expect("lines starts with one");
    if last.chars().count() + event.chars().count() <= room {
        lines.last_mut().expect("lines starts with one").1 = &event;
    } else {
        lines.push((String::new(), event.trim_start()));
    }
    let mut out = String::new();
    for (i, (path, event)) in lines.iter().enumerate() {
        out += if i == 0 { "    evidence  " } else { INDENT };
        if !path.is_empty() {
            out += &link(path);
        }
        out += event;
        out += "\n";
    }
    out
}

/// An evidence line of a finding, dimmed line by line. The link in it is an escape sequence
/// that [`Style::dim`] would spell out as text, so the dimming is put around it here.
fn dim_evidence(style: Style, roots: &[PathBuf], file: &str, event: &str) -> String {
    let text = evidence_text(style, roots, file, event);
    if !style.color {
        return text;
    }
    text.lines()
        .map(|line| format!("\x1b[2m{line}\x1b[0m\n"))
        .collect()
}

/// The `file://` address of a log file named relative to one of the places read, if it is there.
/// Claude Code names files below the place, Codex below the directory that holds it.
fn file_url(roots: &[PathBuf], file: &str) -> Option<String> {
    let path = roots
        .iter()
        .flat_map(|root| [Some(root.as_path()), root.parent()])
        .flatten()
        .map(|dir| dir.join(file))
        .find(|path| path.is_file())?;
    let path = path.canonicalize().ok()?;
    let mut url = String::from("file://");
    for byte in path.to_str()?.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'-' | b'.' | b'_' | b'~') {
            url.push(char::from(byte));
        } else {
            url += &format!("%{byte:02X}");
        }
    }
    Some(url)
}

/// What `/context` reported: the configuration run in full, the project runs as differences.
fn probe_text(probe: &Probe, style: Style) -> String {
    let mut out = String::new();
    if let Some(base) = probe.baseline() {
        out += &format!(
            "\n    {}\n",
            style.bold(&format!(
                "today's configuration, /context in an empty directory{}",
                base.model
                    .as_deref()
                    .map_or(String::new(), |m| format!(" · {m}"))
            ))
        );
        let max = base.sent.iter().map(|i| i.tokens).max().unwrap_or(0);
        for item in &base.sent {
            out += &format!(
                "    {:<LABEL$} {} {:>7}\n",
                clip(&item.label, LABEL),
                bar(style, Tone::Warning, item.tokens, max, style.bar_width()),
                tokens(item.tokens)
            );
        }
        let list = |items: &[ProbeItem], n: usize| {
            items
                .iter()
                .take(n)
                .map(|i| format!("{} {}", i.label, tokens(i.tokens)))
                .collect::<Vec<_>>()
                .join(" · ")
        };
        if !base.deferred.is_empty() {
            out += &wrap(
                style,
                &style.dim(&format!(
                    "loaded on demand, not sent at start: {}",
                    list(&base.deferred, 5)
                )),
                "    ",
                "    ",
                4,
            );
        }
        if !base.mcp_servers.is_empty() {
            out += &wrap(
                style,
                &format!("MCP servers: {}", list(&base.mcp_servers, 6)),
                "    ",
                "      ",
                4,
            );
        }
        if !base.memory_files.is_empty() {
            out += &wrap(
                style,
                &format!("memory files: {}", list(&base.memory_files, 6)),
                "    ",
                "      ",
                4,
            );
        }
        let projects: Vec<String> = probe
            .runs
            .iter()
            .filter(|r| r.place != PROBE_EMPTY_PLACE)
            .map(|r| {
                let delta = r.total as i64 - base.total as i64;
                let sign = if delta >= 0 { "+" } else { "−" };
                format!("{} {sign}{}", r.place, tokens(delta.unsigned_abs()))
            })
            .collect();
        if !projects.is_empty() {
            out += &wrap(
                style,
                &format!("in the project directory: {}", projects.join(" · ")),
                "    ",
                "      ",
                4,
            );
        }
    }
    for failure in &probe.failures {
        out += &format!(
            "    {} probe in {} failed: {}\n",
            style.mark(Verdict::Failed),
            failure.place,
            failure.reason
        );
    }
    out
}

fn findings_text(
    evaluation: &Evaluation,
    probe: Option<&Probe>,
    roots: &[PathBuf],
    style: Style,
) -> String {
    let mut out = String::new();
    let tally = |kind: &str| {
        evaluation
            .findings
            .iter()
            .filter(|f| f.conclusion.kind == kind)
            .count()
    };
    let status = |s: &str| evaluation.rules.iter().filter(|r| r.status == s).count();
    let headline = [
        (tally("lever"), "lever", "levers", ACT),
        (tally("look"), "to look at", "to look at", LOOK),
        (tally("fine"), "fine", "fine", FINE),
        (
            status("checked_none"),
            "nothing found",
            "nothing found",
            FINE,
        ),
        (
            status("not_measurable"),
            "not measurable",
            "not measurable",
            UNMEASURED,
        ),
    ]
    .iter()
    .filter(|(n, ..)| *n > 0)
    .map(|(n, one, many, verdict)| {
        style.tone(
            verdict.tone(),
            &format!(
                "{} {n} {}",
                symbol(*verdict),
                if *n == 1 { one } else { many }
            ),
        )
    })
    .collect::<Vec<_>>()
    .join("   ");
    out += &format!("\n{}   {headline}\n", style.tone(Tone::Title, "FINDINGS"));
    out += &style.dim(&format!("{}\n", "─".repeat(style.width)));
    match evaluation.verdict {
        "no_data" => {
            out += "  No analysis possible: no requests with usage in the selected period.\n"
        }
        "none" => {
            out += "  No findings. Every rule that could be measured found nothing to report.\n"
        }
        _ => {}
    }
    let mut findings: Vec<&Finding> = evaluation.findings.iter().collect();
    findings.sort_by_key(|f| (kind_rank(f.conclusion.kind), f.level));
    for f in findings {
        let (verdict, word) = kind_mark(f.conclusion.kind);
        let tone = verdict.tone();
        let title = format!("{} {}", symbol(verdict), f.rule);
        let tags = format!(
            "{word} · {} · {} · v{}",
            f.level.label(),
            f.certainty,
            f.rule_version
        );
        let pad = style
            .width
            .saturating_sub(title.chars().count() + tags.chars().count() + 2);
        out += &format!(
            "\n{}{}{}\n",
            style.tone(tone, &title),
            " ".repeat(pad + 2),
            style.dim(&tags)
        );
        out += &wrap(style, &style.bold(&f.conclusion.text), "  ⇒ ", "    ", 4);
        out += "\n";
        if f.rule == "baseline-load" {
            out += &spread_text(f, style);
            if probe.and_then(Probe::baseline).is_some() {
                out += &stacked_text(&f.parts, style);
            } else {
                out += &parts_text(&f.parts, tone, style);
            }
            if let Some(probe) = probe {
                out += &probe_text(probe, style);
            }
        } else {
            out += &parts_text(&f.parts, tone, style);
        }
        if f.rule == "cache-rebuild" {
            let get = |key: &str| f.values.get(key).and_then(Value::as_u64);
            if let (Some(saved), Some(extra)) = (
                get("ttl_1h_saved_equivalent"),
                get("ttl_1h_extra_equivalent"),
            ) {
                out += &format!(
                    "    {:<LABEL$} {}\n",
                    "1 h lifetime, estimate",
                    style.dim(&format!(
                        "saves {} · costs {} more · net {}{}",
                        tokens(saved),
                        tokens(extra),
                        if saved >= extra { "+" } else { "−" },
                        tokens(saved.abs_diff(extra))
                    ))
                );
            }
        }
        out += "\n";
        out += &wrap(style, &f.message, "    measured  ", "              ", 14);
        let m = &f.measure;
        out += &wrap(
            style,
            &style.dim(&format!(
                "{} = {} {} of {} {} (sample {} {})",
                m.name,
                m.value,
                m.unit,
                count(m.denominator),
                m.denominator_unit,
                count(m.sample),
                m.sample_unit
            )),
            "              ",
            "              ",
            14,
        );
        for e in &f.evidence {
            out += &dim_evidence(style, roots, &e.file, &e.event);
        }
        for c in &f.counterexamples {
            out += &wrap(
                style,
                &style.dim(c),
                &style.dim("    but       "),
                "              ",
                14,
            );
        }
        out += &wrap(
            style,
            &f.next_step,
            &format!("    {}      ", style.bold("next")),
            "              ",
            14,
        );
    }
    // Every rule appears once per source: observed above, the others as checked or not measurable.
    let quiet: Vec<_> = evaluation
        .rules
        .iter()
        .filter(|r| r.status != "observed")
        .collect();
    if !quiet.is_empty() {
        out += "\n";
    }
    for r in quiet.iter() {
        let (verdict, line) = match (r.status, &r.message, &r.reason) {
            ("checked_none", Some(message), _) => (FINE, format!("nothing to report: {message}")),
            (_, _, reason) => (
                UNMEASURED,
                format!("not measurable: {}", reason.as_deref().unwrap_or("")),
            ),
        };
        let first = format!("{} {:<16}", style.mark(verdict), r.rule);
        out += &wrap(
            style,
            &style.dim(&format!("{line} (v{})", r.rule_version)),
            &first,
            "                  ",
            18,
        );
    }
    // Without a baseline-load card the probe still has its say.
    if let Some(probe) = probe.filter(|_| {
        !evaluation
            .findings
            .iter()
            .any(|f| f.rule == "baseline-load")
    }) {
        out += &format!("\n{}\n", style.tone(Tone::Title, "CONTEXT PROBE"));
        out += &probe_text(probe, style);
    }
    out
}

fn sessions_text(rows: &[SessionRow], style: Style) -> String {
    let mut out = heading(
        style,
        &format!(
            "SESSIONS (top {} of {} by input)",
            rows.len().min(TABLE_ROWS),
            count(rows.len() as u64)
        ),
    );
    let max = rows.iter().map(|r| r.input).max().unwrap_or(0);
    // The columns without the bar take 78; the bar gets what is left, or goes.
    let bar_cells = table_bar(style, 78);
    out += &style.dim(&format!(
        "  Session   Project        Requests   Span     Peak   Input  {}Cache  Compact",
        bar_cells.map_or(String::new(), |w| format!("{:<w$}  ", ""))
    ));
    out += "\n";
    for r in rows.iter().take(TABLE_ROWS) {
        out += &format!(
            "  {:<8}  {:<14} {:>8}  {:>5.1} h  {:>6}  {:>6}  {}{:>5}  {:>7}\n",
            clip(&r.session, 8),
            clip(&r.project, 14),
            count(r.requests),
            r.hours,
            tokens(r.peak_context),
            tokens(r.input),
            bar_cells.map_or(String::new(), |w| format!(
                "{}  ",
                bar(style, Tone::Info, r.input, max, w)
            )),
            pct(r.cache_read_pct),
            r.compactions
        );
    }
    out
}

/// Cells for a table's bar column next to `columns` of other columns: at most [`BAR`], none
/// if fewer than 6 fit.
fn table_bar(style: Style, columns: usize) -> Option<usize> {
    let cells = style.width.saturating_sub(columns).min(BAR);
    (cells >= 6).then_some(cells)
}

fn projects_text(rows: &[ProjectRow], style: Style) -> String {
    let mut out = heading(
        style,
        &format!(
            "PROJECTS (top {} of {} by input)",
            rows.len().min(TABLE_ROWS),
            count(rows.len() as u64)
        ),
    );
    let bar_cells = table_bar(style, 69);
    out += &style.dim(&format!(
        "  Project                  Sessions  Requests   Input  Share  {}Cache",
        bar_cells.map_or(String::new(), |w| format!("{:<w$}  ", ""))
    ));
    out += "\n";
    for r in rows.iter().take(TABLE_ROWS) {
        out += &format!(
            "  {:<24} {:>8}  {:>8}  {:>6}  {:>5}  {}{:>5}\n",
            clip(&r.project, 24),
            count(r.sessions),
            count(r.requests),
            tokens(r.input),
            pct(r.input_share_pct),
            bar_cells.map_or(String::new(), |w| format!(
                "{}  ",
                bar(
                    style,
                    Tone::Info,
                    (r.input_share_pct * 10.0).round() as u64,
                    1000,
                    w
                )
            )),
            pct(r.cache_read_pct)
        );
    }
    out
}

/// What was read and how well: one line per stage, a mark for its state.
fn read_text(report: &Report, style: Style) -> String {
    let quality = report.quality;
    let stats: &ReadStats = &quality.read;
    let ok = style.mark(FINE);
    let note = style.mark(Verdict::Warning);
    let bad = style.mark(Verdict::Failed);
    let mut out = heading(style, "READ");
    let line = |mark: &str, what: &str, text: String| {
        wrap(
            style,
            &text,
            &format!("  {mark} {what:<9} "),
            "              ",
            14,
        )
    };
    let places: Vec<String> = report
        .places
        .iter()
        .map(|p| p.display().to_string())
        .collect();
    let versions = match (&stats.first_version, &stats.last_version) {
        (Some(a), Some(b)) if a != b => format!(" · version {a} – {b}"),
        (Some(a), _) => format!(" · version {a}"),
        _ => String::new(),
    };
    out += &line(
        if stats.files > 0 { &ok } else { &bad },
        "logs",
        format!(
            "{} files, {} lines from {}{versions}",
            count(stats.files),
            count(stats.lines),
            if places.is_empty() {
                "(none)".to_owned()
            } else {
                places.join(", ")
            }
        ),
    );
    match (&quality.observed_from, &quality.observed_to) {
        (Some(from), Some(to)) => {
            out += &line(
                &ok,
                "observed",
                format!(
                    "{from} – {to} · {} requests in all",
                    count(quality.requests)
                ),
            )
        }
        _ => out += &line(&bad, "observed", "no requests with usage".to_owned()),
    }
    // A period without gaps shows nothing.
    if let Some(gaps) = quality.gaps.as_ref().filter(|g| g.gap_days > 0) {
        let longest = gaps.longest_gap.as_ref().map_or(String::new(), |l| {
            format!(" · longest {} days ({} – {})", l.days, l.from, l.to)
        });
        out += &line(
            &note,
            "gaps",
            format!(
                "{} of {} days between the first and the last request have none, in {} runs{longest}. {}",
                count(gaps.gap_days),
                count(gaps.span_days),
                count(gaps.periods.len() as u64),
                agentmeter_core::gaps::GAP_NOTE
            ),
        );
    }
    if let Some(r) = report.retention {
        out += &retention_text(r, &line, &ok, &note);
    }

    // Problems lose data; limits leave something unmeasured; info only says what was done.
    let mut problems = Vec::new();
    let mut notes = Vec::new();
    let mut info = Vec::new();
    if stats.skipped_lines > 0 {
        problems.push(format!(
            "{} unreadable entries skipped",
            count(stats.skipped_lines)
        ));
    }
    if stats.compressed_files_unreadable > 0 {
        problems.push(format!(
            "{} compressed files unreadable (damaged or over the limits)",
            count(stats.compressed_files_unreadable)
        ));
    }
    if stats.compressed_files_read
        + stats.compressed_files_unreadable
        + stats.compressed_files_shadowed
        > 0
    {
        info.push(format!(
            "compressed files (.zst): {} read, {} unreadable (damaged or over the limits), {} skipped because a plain copy exists",
            count(stats.compressed_files_read),
            count(stats.compressed_files_unreadable),
            count(stats.compressed_files_shadowed)
        ));
    }
    if stats.files_without_usage > 0 {
        notes.push(format!(
            "{} files without usage",
            count(stats.files_without_usage)
        ));
    }
    if stats.placeholder_version_entries > 0 {
        info.push(format!(
            "{} entries carry the placeholder version 0.0.0, left out of the version range",
            count(stats.placeholder_version_entries)
        ));
    }
    if !stats.cache_write_measured && quality.requests > 0 {
        notes.push("cache writes not recorded in this source: not measured".to_owned());
    }
    if stats.usage_delta_mismatches > 0 {
        notes.push(format!(
            "{} usage events whose change of the running total differs from the event's own value",
            count(stats.usage_delta_mismatches)
        ));
    }
    if stats.requests_without_model > 0 {
        notes.push(format!(
            "{} requests without a model name",
            count(stats.requests_without_model)
        ));
    }
    if stats.compactions_without_post_tokens > 0 {
        notes.push(format!(
            "{} compactions without size after compaction",
            count(stats.compactions_without_post_tokens)
        ));
    }
    if stats.requests_flat_cache > 0 {
        notes.push(format!(
            "{} usage lines without cache lifetime split (5 min / 1 h)",
            count(stats.requests_flat_cache)
        ));
    }
    if stats.duplicates_merged > 0 || stats.replays_dropped > 0 {
        info.push(format!(
            "{} duplicate lines merged, {} sub-agent replays dropped",
            count(stats.duplicates_merged),
            count(stats.replays_dropped)
        ));
    }
    // Only labels other than the default ones say something about pricing.
    let unusual_label = stats.request_speeds.keys().any(|s| s != "standard")
        || stats
            .request_inference_geos
            .keys()
            .any(|g| g != "global" && g != "not_available");
    if unusual_label {
        let mut parts = Vec::new();
        if !stats.request_speeds.is_empty() {
            parts.push(format!("speed {}", list(&stats.request_speeds)));
        }
        if !stats.request_inference_geos.is_empty() {
            parts.push(format!(
                "inference geo {}",
                list(&stats.request_inference_geos)
            ));
        }
        info.push(format!(
            "requests by the log's own labels: {}; --budget prices fast mode and region only where the price list names a modifier for the label",
            parts.join(", ")
        ));
    }
    if stats.web_search_requests > 0 {
        info.push(format!(
            "{} web searches in the log; counted only, not priced",
            count(stats.web_search_requests)
        ));
    }
    if let Some(cost) = &stats.tool_estimated_cost {
        let unknown = if stats.cost_state_sessions_unknown_model_cost > 0 {
            format!(
                "; sessions with a model the tool has no price for: {}",
                count(stats.cost_state_sessions_unknown_model_cost)
            )
        } else {
            String::new()
        };
        info.push(format!(
            "cost-state: {} entries in {} sessions; {} {} (last state per session, the tool's own list-price estimate, not a bill and not an agentmeter figure; shown apart from every cost agentmeter calculates){unknown}",
            count(stats.cost_state_entries),
            count(stats.cost_state_sessions),
            cost.label,
            usd_text(cost.usd),
        ));
    }
    if !stats.unknown_types.is_empty() {
        notes.push(unknown_types_text(&stats.unknown_types));
    }
    if !stats.unknown_usage_fields.is_empty() {
        notes.push(format!(
            "unknown usage fields: {}",
            list(&stats.unknown_usage_fields)
        ));
    }
    if problems.is_empty() {
        out += &line(&ok, "quality", "every line readable".to_owned());
    }
    for problem in problems {
        out += &line(&bad, "quality", problem);
    }
    for n in notes {
        out += &line(&note, "limit", n);
    }
    let dot = style.dim("·");
    for n in info {
        out += &line(&dot, "info", n);
    }
    if let Some(evaluation) = report.findings {
        let measured = evaluation
            .rules
            .iter()
            .filter(|r| r.status != "not_measurable")
            .count();
        let total = evaluation.rules.len();
        out += &line(
            if measured == total { &ok } else { &note },
            "rules",
            format!("{measured} of {total} measurable in this source"),
        );
    }
    if let Some(probe) = report.probe {
        let mark = if probe.failures.is_empty() {
            &ok
        } else if probe.runs.is_empty() {
            &bad
        } else {
            &note
        };
        let places: Vec<&str> = probe.runs.iter().map(|r| r.place.as_str()).collect();
        out += &line(
            mark,
            "probe",
            format!(
                "/context in {} of {} places ({}); answered locally, no model request · {}",
                probe.runs.len(),
                probe.runs.len() + probe.failures.len(),
                if places.is_empty() {
                    "none".to_owned()
                } else {
                    places.join(", ")
                },
                probe.command
            ),
        );
    }
    out
}

/// The `--retention` lines of the READ block.
fn retention_text(
    r: &agentmeter_core::gaps::Retention,
    line: &dyn Fn(&str, &str, String) -> String,
    ok: &str,
    note: &str,
) -> String {
    let mut out = String::new();
    if !r.measurable {
        return line(note, "retention", r.note.clone());
    }
    match (r.effective_days, r.basis) {
        (Some(days), Some(basis)) => {
            out += &line(
                ok,
                "retention",
                format!("{} {days} days ({basis}); {}", r.key, r.note),
            )
        }
        _ => out += &line(note, "retention", r.note.clone()),
    }
    for f in r
        .files
        .iter()
        .filter(|f| !matches!(f.state, "read" | "missing"))
    {
        out += &line(
            note,
            "retention",
            format!("{} ({} settings): {}", f.path, f.scope, f.state),
        );
    }
    for v in r.values.iter().filter(|v| v.days.is_none()) {
        out += &line(
            note,
            "retention",
            format!("{} ({} settings): value not usable", v.file, v.scope),
        );
    }
    if !r.projects_not_read.is_empty() {
        out += &line(
            note,
            "retention",
            format!(
                "working directory unknown or gone for {}: their project and local settings were not looked at",
                r.projects_not_read.join(", ")
            ),
        );
    }
    if let Some(h) = &r.hint {
        out += &line(note, "retention", h.text.clone());
    }
    out
}

/// The count of unknown entry types and their lines, with the three most frequent.
fn unknown_types_text(types: &std::collections::BTreeMap<String, u64>) -> String {
    const SHOWN: usize = 3;
    let plural =
        |n: u64, one: &str, many: &str| format!("{} {}", count(n), if n == 1 { one } else { many });
    let mut ranked: Vec<(&String, &u64)> = types.iter().collect();
    ranked.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
    let top = ranked
        .iter()
        .take(SHOWN)
        .map(|(name, n)| format!("{name} ({})", count(**n)))
        .collect::<Vec<_>>()
        .join(", ");
    let shown = if ranked.len() > SHOWN {
        format!(
            "most frequent {top} +{} more (--json lists all)",
            ranked.len() - SHOWN
        )
    } else {
        top
    };
    format!(
        "unknown entry types: {} in {}; {shown}",
        plural(types.len() as u64, "type", "types"),
        plural(types.values().sum(), "line", "lines")
    )
}

fn list(map: &std::collections::BTreeMap<String, u64>) -> String {
    map.iter()
        .map(|(name, n)| format!("{name} ({})", count(*n)))
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn json(
    reports: &[Report],
    actuals: Option<&agentmeter_core::actuals::ActualsReport>,
) -> String {
    let sources: Vec<Value> = reports.iter().map(json_source).collect();
    let mut root = json!({ "schema_version": SCHEMA_VERSION, "sources": sources });
    if let (Some(a), Some(map)) = (actuals, root.as_object_mut()) {
        map.insert("actuals".to_owned(), json!(a));
    }
    serde_json::to_string_pretty(&root).expect("serialisable")
}

/// `--renderreport`: the sections of `--json` as a request for `renderreport render`, which makes
/// a PDF of it. Built from the JSON value, so it carries what `--json` carries and nothing else.
pub fn renderreport_request(reports: &[Report]) -> String {
    let mut components: Vec<Value> = Vec::new();
    for report in reports {
        let source = json_source(report);
        let tool = if report.tool == "codex" {
            "Codex CLI"
        } else {
            "Claude Code"
        };
        components.push(json!({ "type": "section", "data": {
            "title": tool, "subtitle": report.period, "level": 1 } }));
        if let Some(summary) = source.get("summary") {
            components.extend(request_summary(summary));
        }
        if let Some(projects) = source.get("projects").and_then(Value::as_array) {
            components.push(request_projects(projects));
        }
        if let Some(findings) = source.get("findings").and_then(Value::as_array) {
            components.extend(request_findings(findings, &source["rules"]));
        }
        components.push(request_quality(&source["data_quality"]));
    }
    let periods: Vec<&str> = reports.iter().map(|r| r.period.as_str()).collect();
    let tools: Vec<&str> = reports.iter().map(|r| r.tool).collect();
    serde_json::to_string_pretty(&json!({
        "template_id": "default",
        "title": "Coding-agent usage report",
        "subtitle": format!("{} · {}", periods.first().copied().unwrap_or(""), tools.join(", ")),
        "metadata": { "author": "agentmeter", "lang": "en" },
        "components": components,
    }))
    .expect("serialisable")
}

fn request_summary(summary: &Value) -> Vec<Value> {
    let n = |key: &str| summary[key].as_u64().unwrap_or(0);
    let compactions = &summary["compactions"];
    let mut out = vec![
        json!({ "type": "metric-strip", "data": { "items": [
            { "label": "Requests", "value": count(n("requests")) },
            { "label": "Sessions", "value": count(n("sessions")) },
            { "label": "Input", "value": tokens(n("input")), "unit": "tokens" },
            { "label": "Cache read", "value": format!("{:.0}", summary["cache_read_pct"].as_f64().unwrap_or(0.0)), "unit": "%" },
        ] } }),
        json!({ "type": "key-value-list", "data": { "items": [
            { "key": "Output", "value": format!("{} tokens, {} compactions (auto {}, manual {})",
                tokens(n("output")), compactions["total"], compactions["auto"], compactions["manual"]) },
        ] } }),
    ];
    let days: Vec<Value> = summary["days"]
        .as_array()
        .map(|days| {
            days.iter()
                .map(|d| json!({ "label": d["date"], "value": (d["input"].as_u64().unwrap_or(0) as f64 / 1e6).round() }))
                .collect()
        })
        .unwrap_or_default();
    if days.len() > 1 {
        out.push(json!({ "type": "chart", "data": {
            "title": "Input per day (M tokens)", "chart_type": "bar",
            "series": [{ "name": "Input", "data": days }] } }));
    }
    out
}

fn request_projects(projects: &[Value]) -> Value {
    let rows: Vec<Value> = projects
        .iter()
        .map(|p| {
            json!([
                p["project"],
                count(p["sessions"].as_u64().unwrap_or(0)),
                count(p["requests"].as_u64().unwrap_or(0)),
                format!("{:.0} %", p["input_share_pct"].as_f64().unwrap_or(0.0)),
                format!("{:.0} %", p["cache_read_pct"].as_f64().unwrap_or(0.0)),
            ])
        })
        .collect();
    json!({ "type": "audit-table", "data": {
        "title": "Projects by input",
        "columns": [
            { "header": "Project" },
            { "header": "Sessions", "align": "right" },
            { "header": "Requests", "align": "right" },
            { "header": "Input share", "align": "right" },
            { "header": "Cache read", "align": "right" } ],
        "rows": rows } })
}

/// A finding is a `lever` (medium), a `look` (low) or `fine` (info), as its conclusion says.
fn request_findings(findings: &[Value], rules: &Value) -> Vec<Value> {
    let mut out = vec![json!({ "type": "section", "data": { "title": "Findings", "level": 2 } })];
    for f in findings {
        let severity = match f["conclusion"]["kind"].as_str() {
            Some("lever") => "medium",
            Some("look") => "low",
            _ => "info",
        };
        out.push(json!({ "type": "finding", "data": {
            "title": format!("{}: {}", f["rule"].as_str().unwrap_or(""), f["message"].as_str().unwrap_or("")),
            "severity": severity,
            "description": f["conclusion"]["text"],
            "recommendation": f["next_step"] }}));
    }
    let none: Vec<Value> = rules
        .as_array()
        .map(|rules| {
            rules
                .iter()
                .filter(|r| r["status"] != "observed")
                .map(|r| {
                    let why = match r["status"].as_str() {
                        Some("not_measurable") => {
                            format!("not measurable: {}", r["reason"].as_str().unwrap_or(""))
                        }
                        _ => "nothing found".to_owned(),
                    };
                    json!({ "content": format!("{}: {why}", r["rule"].as_str().unwrap_or("")) })
                })
                .collect()
        })
        .unwrap_or_default();
    if !none.is_empty() {
        out.push(json!({ "type": "list", "data": { "title": "Rules without a finding", "items": none } }));
    }
    out
}

fn request_quality(q: &Value) -> Value {
    let n = |key: &str| q[key].as_u64().unwrap_or(0);
    json!({ "type": "key-value-list", "data": { "title": "Data quality", "items": [
        { "key": "Observed", "value": format!("{} to {}, {} requests in all",
            q["observed_from"].as_str().map_or("", |t| &t[..t.len().min(10)]),
            q["observed_to"].as_str().map_or("", |t| &t[..t.len().min(10)]),
            count(n("requests"))) },
        { "key": "Read", "value": format!("{} files, {} lines, {} skipped", count(n("files")), count(n("lines")), count(n("skipped_lines"))) },
    ] } })
}

/// `--ai-report` alone: only the compact reports, one per source, in one line of JSON.
pub fn ai_report_json(reports: &[Report]) -> String {
    let sources: Vec<Value> = reports
        .iter()
        .map(|r| json!({ "tool": r.tool, "ai_report": r.ai_report }))
        .collect();
    serde_json::to_string(&json!({ "schema_version": SCHEMA_VERSION, "sources": sources }))
        .expect("serialisable")
}

/// Version of the JSON layout documented in `docs/reference/json.md`. Any change to it is a
/// changelog entry.
pub const SCHEMA_VERSION: u32 = 1;

/// Result of `--check data-quality` as text: one line per source, reasons below.
pub fn check_text(results: &[(&crate::Source, Vec<String>)]) -> String {
    let mut out = String::new();
    for (source, reasons) in results {
        if reasons.is_empty() {
            out += &format!("{}: data quality ok\n", source.label);
        } else {
            out += &format!("{}: data quality check failed\n", source.label);
            for reason in reasons {
                out += &format!("  {reason}\n");
            }
        }
    }
    out
}

/// Result of `--check data-quality` as JSON.
pub fn check_json(results: &[(&crate::Source, Vec<String>)]) -> String {
    let sources: Vec<Value> = results
        .iter()
        .map(|(source, reasons)| {
            json!({ "tool": source.tool, "passed": reasons.is_empty(), "reasons": reasons })
        })
        .collect();
    let passed = results.iter().all(|(_, reasons)| reasons.is_empty());
    serde_json::to_string_pretty(&json!({
        "schema_version": SCHEMA_VERSION,
        "check": "data-quality",
        "passed": passed,
        "sources": sources,
    }))
    .expect("serialisable")
}

fn json_source(report: &Report) -> Value {
    let mut root = json!({
        "tool": report.tool,
        "period": report.period,
        "project": report.project,
        "data_quality": report.quality,
    });
    let map = root.as_object_mut().expect("object literal");
    let mut put = |key: &str, value: Value| {
        map.insert(key.to_owned(), value);
    };
    if let Some(v) = report.summary {
        put("summary", json!(v));
    }
    if let Some(v) = report.sessions {
        put("sessions", json!(v));
    }
    if let Some(v) = report.projects {
        put("projects", json!(v));
    }
    if let Some(v) = report.probe {
        put("probe", json!(v));
    }
    if let Some(v) = report.instructions {
        put("instructions", json!(v));
    }
    if let Some(v) = report.tool_calls {
        put("tool_calls", json!(v));
    }
    if let Some(v) = report.transitions {
        put("transitions", json!(v));
    }
    if let Some(v) = report.compare {
        put("compare", json!(v));
    }
    if let Some(v) = report.subagents {
        put("subagents", json!(v));
    }
    if let Some(v) = report.skills {
        put("skills", json!(v));
    }
    if let Some(v) = report.compaction_causes {
        put("compaction_causes", json!(v));
    }
    if let Some(v) = report.before_after {
        put("before_after", json!(v));
    }
    if let Some(v) = report.retention {
        put("retention", json!(v));
    }
    if let Some(v) = report.budget {
        put("budget", json!(v));
    }
    if let Some(v) = report.economics {
        put("economics", json!(v));
    }
    if let Some(v) = report.scenario {
        put("scenario", json!(v));
    }
    if let Some(v) = report.ai_report {
        put("ai_report", json!(v));
    }
    if let Some(v) = report.tasks {
        put("tasks", json!(v));
    }
    if let Some(v) = report.findings {
        put("verdict", json!(v.verdict));
        put("findings", json!(v.findings));
        put("rules", json!(v.rules));
    }
    root
}

/// `--compare-captures`: the two captures side by side, or why they cannot be compared.
pub fn capture_comparison_text(
    c: &agentmeter_core::capture::CaptureComparison,
    style: Style,
) -> String {
    let mut out = heading(style, "CAPTURE COMPARISON");
    for (name, r) in [("earlier", &c.earlier), ("later  ", &c.later)] {
        let label = r
            .label
            .as_ref()
            .map_or(String::new(), |l| format!(" ({l})"));
        out += &wrap(
            style,
            &format!("{}{label} · made {}", r.name, r.created),
            &format!("  {name}    "),
            "             ",
            13,
        );
    }
    match (&c.comparison, &c.reason) {
        (Some(comparison), _) => out += &compare_body(comparison, style),
        (None, reason) => {
            out += "\n";
            out += &wrap(
                style,
                &format!(
                    "not comparable: {}",
                    reason.as_deref().unwrap_or("unknown reason")
                ),
                "  note  ",
                "        ",
                8,
            );
        }
    }
    out
}

/// `--task-list`: one line per task in the task file.
pub fn task_list_text(file: &str, tasks: &[agentmeter_core::tasks::Task], style: Style) -> String {
    use agentmeter_core::time::format_iso;
    let mut out = heading(style, "TASKS (experimental)");
    out += &wrap(style, file, "  stored in  ", "             ", 13);
    if tasks.is_empty() {
        out += "  none\n";
    }
    for t in tasks {
        let variant = t
            .variant
            .as_ref()
            .map_or(String::new(), |v| format!(" · variant {v}"));
        let window = match t.end_ms {
            Some(end) => format!("{} to {}", format_iso(t.start_ms), format_iso(end)),
            None => format!("{} · open", format_iso(t.start_ms)),
        };
        let outcome = t
            .outcome
            .as_ref()
            .map_or(String::new(), |o| format!(" · {o}"));
        let rating = t.rating.map_or(String::new(), |r| format!(" · rating {r}"));
        out += &wrap(
            style,
            &format!(
                "{} `{}` · {}{variant} · {window}{outcome}{rating}",
                t.id, t.label, t.project
            ),
            "  ",
            "    ",
            2,
        );
    }
    out
}

/// A session id short enough for a line.
fn short_session(id: &str) -> &str {
    id.get(..8).unwrap_or(id)
}

/// `--tasks`: per closed task its window, figures and the sessions around it; open tasks; the
/// variants side by side.
fn tasks_text(r: &agentmeter_core::tasks::TasksReport, style: Style) -> String {
    use agentmeter_core::tasks::Spread;
    let mut out = heading(
        style,
        "TASKS (experimental: windows you set; outcome and rating self-reported)",
    );
    let row =
        |label: &str, text: &str| wrap(style, text, &format!("  {label:<16}"), &" ".repeat(18), 18);
    out += &row("note", r.notice);
    out += &row("attribution", r.attribution);
    out += &row(
        "prices",
        &match &r.prices {
            Some(p) => format!(
                "{} as of {} · {}{} · {}",
                p.snapshot_id
                    .as_ref()
                    .map_or("table of agentmeter.toml".to_owned(), |id| format!(
                        "snapshot {id}"
                    )),
                p.retrieved_at,
                p.currency,
                if p.currency == "EUR" {
                    ""
                } else {
                    ", amounts in EUR at its exchange rate"
                },
                p.source
            ),
            None => "none: tokens only, no cost (give --prices or a price table)".to_owned(),
        },
    );
    if r.tasks.is_empty() && r.open.is_empty() {
        out += &row("tasks", "none marked in this period");
    }
    for t in &r.tasks {
        let variant = t
            .variant
            .as_ref()
            .map_or(String::new(), |v| format!(" · variant {v}"));
        out += &format!(
            "\n{}\n",
            style.bold(&format!("  {} {}{variant} · {}", t.id, t.label, t.project))
        );
        out += &row(
            "window",
            &format!("{} to {} ({})", t.from, t.to, duration(t.duration_ms)),
        );
        out += &row(
            "requests",
            &format!(
                "{} ({} main, {} sub-agent) in {} session(s)",
                count(t.requests),
                count(t.main_requests),
                count(t.sub_requests),
                t.sessions.len()
            ),
        );
        let k = &t.tokens;
        out += &row(
            "tokens",
            &format!(
                "{} · fresh {} · cache read {} · cache write 5m {} · 1h {} · output {}",
                tokens(t.total_tokens),
                tokens(k.fresh),
                tokens(k.cache_read),
                tokens(k.cache_write_5m),
                tokens(k.cache_write_1h),
                tokens(k.output)
            ),
        );
        if !t.models.is_empty() {
            let models: Vec<String> = t
                .models
                .iter()
                .map(|m| format!("{} ({})", m.model, count(m.requests)))
                .collect();
            out += &row("models", &models.join(", "));
        }
        out += &row(
            "cost",
            &match &t.cost {
                _ if t.requests == 0 => "none: no request of the project in the window".to_owned(),
                Some(a) => amount_text(a),
                None => "no price (tokens only)".to_owned(),
            },
        );
        for u in &t.unpriced {
            out += &row(
                "",
                &format!(
                    "  {}: {} request(s), {}",
                    u.model,
                    count(u.requests),
                    u.reason
                ),
            );
        }
        let rating = t
            .rating
            .map_or("no rating".to_owned(), |r| format!("rating {r}"));
        out += &row(
            "outcome",
            &format!("{} · {rating} (self-reported)", t.outcome),
        );
        let partial: Vec<String> = t
            .sessions
            .iter()
            .filter(|s| s.started_before || s.continued_after)
            .map(|s| {
                let side = match (s.started_before, s.continued_after) {
                    (true, true) => "before and after",
                    (true, false) => "before",
                    _ => "after",
                };
                format!("{} (also {side})", short_session(&s.session))
            })
            .collect();
        if !partial.is_empty() {
            out += &row(
                "partly counted",
                &format!(
                    "{} session(s) with requests outside the window: {}",
                    partial.len(),
                    partial.join(", ")
                ),
            );
        }
        if !t.parallel.is_empty() {
            let mut projects: Vec<(String, usize, u64)> = Vec::new();
            for p in &t.parallel {
                match projects.iter_mut().find(|(name, _, _)| *name == p.project) {
                    Some(e) => {
                        e.1 += 1;
                        e.2 += p.requests;
                    }
                    None => projects.push((p.project.clone(), 1, p.requests)),
                }
            }
            let named: Vec<String> = if style.explain {
                t.parallel
                    .iter()
                    .map(|p| {
                        format!(
                            "{} {} ({} requests)",
                            p.project,
                            short_session(&p.session),
                            count(p.requests)
                        )
                    })
                    .collect()
            } else {
                projects
                    .iter()
                    .map(|(p, n, req)| format!("{p} ({n} session(s), {} requests)", count(*req)))
                    .collect()
            };
            out += &row("parallel", &format!("not counted: {}", named.join(", ")));
        }
    }
    if !r.open.is_empty() {
        out += &format!("\n{}\n", style.bold("  Open (not costed until ended)"));
        for o in &r.open {
            let variant = o
                .variant
                .as_ref()
                .map_or(String::new(), |v| format!(" · variant {v}"));
            out += &row(
                &o.id,
                &format!("{}{variant} · {} · since {}", o.label, o.project, o.from),
            );
        }
    }
    let c = &r.comparison;
    out += &format!("\n{}\n", style.bold("  Variants"));
    let range = |s: &Spread, f: &dyn Fn(f64) -> String| {
        format!("median {} ({} to {})", f(s.median), f(s.min), f(s.max))
    };
    for g in &c.groups {
        let cost = g.cost_eur.as_ref().map_or_else(
            || {
                if r.prices.is_some() {
                    "cost not complete".to_owned()
                } else {
                    "no price".to_owned()
                }
            },
            |s| format!("cost {}", range(s, &eur)),
        );
        let o = &g.outcome_pct;
        let rating = g.rating_median.map_or("no rating".to_owned(), |m| {
            format!("rating median {m} ({} rated)", g.rated)
        });
        out += &row(
            &g.variant,
            &format!(
                "n = {} · {cost} · tokens {} · duration median {} · requests median {} · \
                 done {}%, failed {}%, abandoned {}%, unknown {}% · {rating}",
                g.n,
                range(&g.total_tokens, &|v| tokens(v.round() as u64)),
                duration(g.duration_ms.median.round() as i64),
                g.requests.median,
                o.done,
                o.failed,
                o.abandoned,
                o.unknown
            ),
        );
    }
    if c.without_variant > 0 {
        out += &row(
            "no variant",
            &format!("{} closed task(s), not grouped", c.without_variant),
        );
    }
    out += &row("statement", &c.statement);
    for d in &c.differences {
        let show = |v: f64| match d.metric {
            "cost_eur" => eur(v.abs()),
            "total_tokens" => tokens(v.abs().round() as u64),
            "duration_ms" => duration(v.abs().round() as i64),
            _ => format!("{}", (v.abs() * 100.0).round() / 100.0),
        };
        let sign = if d.difference < 0.0 { "-" } else { "+" };
        out += &row(
            "difference",
            &format!(
                "{} median: {} {} against {} {} ({sign}{})",
                match d.metric {
                    "cost_eur" => "cost",
                    "total_tokens" => "tokens",
                    "duration_ms" => "duration",
                    other => other,
                },
                d.variant,
                show(d.median),
                d.reference,
                show(d.reference_median),
                show(d.difference)
            ),
        );
    }
    for x in &c.confounders {
        out += &row("confounder", x);
    }
    if style.explain {
        out += &row("hypothesis", &c.hypothesis.statement);
        out += &row("test", &c.hypothesis.test);
        out += &row("refuted if", &c.hypothesis.falsified_if);
    }
    out += &format!("\n{}\n", style.bold("  Not determinable"));
    for n in &r.not_determinable {
        out += &wrap(
            style,
            &n.reason,
            &format!("    {}: ", n.topic),
            "      ",
            6 + n.topic.chars().count() + 2,
        );
    }
    if !style.explain {
        out += &explain_hint(style);
    }
    out
}

/// `--captures`: one line per stored capture, and files that could not be read.
pub fn captures_text(
    dir: &str,
    captures: &[agentmeter_core::capture::Capture],
    unreadable: &[(String, String)],
    style: Style,
) -> String {
    let mut out = heading(style, "CAPTURES");
    out += &wrap(style, dir, "  stored in  ", "             ", 13);
    if captures.is_empty() && unreadable.is_empty() {
        out += "  none\n";
    }
    for c in captures {
        let label = c
            .label
            .as_ref()
            .map_or(String::new(), |l| format!(" ({l})"));
        out += &wrap(
            style,
            &format!(
                "{}{label} · {} · {} to {} · {} requests",
                c.name,
                c.tool,
                &c.facts.from[..10],
                &c.facts.to[..10],
                count(c.facts.requests)
            ),
            "  ",
            "    ",
            2,
        );
    }
    for (name, reason) in unreadable {
        out += &wrap(
            style,
            &format!("{name}: not read, {reason}"),
            "  ",
            "    ",
            2,
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str =
        "-Users-me-GitHub-ai-agent-config/76c6c7ec-4dbe-4027-b596-a6e9912d95e2.jsonl";

    #[test]
    fn unknown_types_show_counts_and_the_three_most_frequent() {
        let types: std::collections::BTreeMap<String, u64> =
            [("a", 5), ("b", 1_200), ("c", 7), ("d", 300), ("e", 7)]
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v))
                .collect();
        assert_eq!(
            unknown_types_text(&types),
            "unknown entry types: 5 types in 1,519 lines; most frequent b (1,200), d (300), c (7) +2 more (--json lists all)"
        );
        let one = [("x".to_owned(), 1)].into_iter().collect();
        assert_eq!(
            unknown_types_text(&one),
            "unknown entry types: 1 type in 1 line; x (1)"
        );
    }

    #[test]
    fn day_rows_sum_to_months_with_the_cache_share_weighted_by_input() {
        let day = |date: &str, requests, input, pct, compactions| agentmeter_core::report::DayRow {
            date: date.to_owned(),
            requests,
            input,
            cache_read_pct: pct,
            compactions,
        };
        let rows = month_rows(&[
            day("2026-01-30", 2, 100, 50.0, 1),
            day("2026-01-31", 3, 300, 90.0, 0),
            day("2026-03-01", 1, 10, 0.0, 2),
        ]);
        let got: Vec<(&str, u64, u64, u64)> = rows
            .iter()
            .map(|r| (r.label.as_str(), r.requests, r.input, r.compactions))
            .collect();
        assert_eq!(got, [("2026-01", 5, 400, 1), ("2026-03", 1, 10, 2)]);
        // (50 + 270) of 400 tokens read from the cache.
        assert!((rows[0].cache_read_pct - 80.0).abs() < 1e-9);
        assert_eq!(rows[1].cache_read_pct, 0.0);
    }

    #[test]
    fn evidence_breaks_after_a_slash_and_before_the_event() {
        let style = Style::new(false, None);
        assert_eq!(
            evidence_text(style, &[], FILE, "msg_01S8BuvoxgQfkPcmJczZ5xH1"),
            "    evidence  -Users-me-GitHub-ai-agent-config/\n\
             \x20             76c6c7ec-4dbe-4027-b596-a6e9912d95e2.jsonl · msg_01S8BuvoxgQfkPcmJczZ5xH1\n"
        );
        assert_eq!(
            evidence_text(style, &[], "a/b.jsonl", "line:3"),
            "    evidence  a/b.jsonl · line:3\n"
        );
    }

    #[test]
    fn evidence_links_a_file_that_is_there_and_only_with_colour() {
        let root = std::env::temp_dir().join(format!("agentmeter-link-{}", std::process::id()));
        std::fs::create_dir_all(root.join("my project")).unwrap();
        std::fs::write(root.join("my project/a.jsonl"), "").unwrap();
        let roots = [root.clone()];
        let linked = evidence_text(
            Style::new(true, None),
            &roots,
            "my project/a.jsonl",
            "line:3",
        );
        assert!(linked.contains("\x1b]8;;file:///"), "{linked:?}");
        assert!(
            linked.contains("my%20project/a.jsonl\x1b\\my project/"),
            "{linked:?}"
        );
        assert!(linked.ends_with("\x1b]8;;\x1b\\ · line:3\n"), "{linked:?}");
        let plain = evidence_text(
            Style::new(false, None),
            &roots,
            "my project/a.jsonl",
            "line:3",
        );
        assert_eq!(plain, "    evidence  my project/a.jsonl · line:3\n");
        let missing = evidence_text(Style::new(true, None), &roots, "gone.jsonl", "line:3");
        assert_eq!(missing, "    evidence  gone.jsonl · line:3\n");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn dimmed_evidence_of_a_finding_keeps_its_link() {
        let root = std::env::temp_dir().join(format!("agentmeter-dim-{}", std::process::id()));
        std::fs::create_dir_all(root.join("p")).unwrap();
        std::fs::write(root.join("p/a.jsonl"), "").unwrap();
        let roots = [root.clone()];
        let dimmed = dim_evidence(Style::new(true, None), &roots, "p/a.jsonl", "line:3");
        assert!(!dimmed.contains("^["), "{dimmed:?}");
        assert!(
            dimmed.starts_with("\x1b[2m    evidence  \x1b]8;;file:///"),
            "{dimmed:?}"
        );
        assert!(
            dimmed.ends_with("p/a.jsonl\x1b\\p/a.jsonl\x1b]8;;\x1b\\ · line:3\x1b[0m\n"),
            "{dimmed:?}"
        );
        // Every line of a wrapped one is dimmed on its own.
        let wrapped = dim_evidence(Style::new(true, None), &[], FILE, "line:3");
        assert_eq!(wrapped.lines().count(), 2);
        for line in wrapped.lines() {
            assert!(line.starts_with("\x1b[2m") && line.ends_with("\x1b[0m"));
        }
        let plain = dim_evidence(Style::new(false, None), &roots, "p/a.jsonl", "line:3");
        assert_eq!(plain, "    evidence  p/a.jsonl · line:3\n");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_narrow_terminal_shrinks_lines_and_a_wide_one_stays_at_88() {
        assert_eq!(Style::new(false, Some(200)).width, WIDTH);
        assert_eq!(Style::new(false, Some(40)).width, MIN_WIDTH);
        for columns in [80, 84, 88] {
            let style = Style::new(false, Some(columns));
            let text = evidence_text(style, &[], FILE, "msg_01S8BuvoxgQfkPcmJczZ5xH1")
                + &wrap(style, &"word ".repeat(40), "  ", "  ", 2)
                + &wrap(
                    style,
                    &format!("from /{}", "directory/".repeat(12)),
                    "  ",
                    "    ",
                    2,
                )
                + &bar(style, Tone::Info, 1, 2, style.bar_width());
            for line in text.lines() {
                assert!(line.chars().count() <= columns, "{columns}: {line}");
            }
        }
    }
}
