//! Plan history: the subscriptions the user declares in `agentmeter.toml`, with the days they
//! held, and the declared cost prorated per day.
//!
//! Nothing here is read from a log or a bill: the user states the plan, its price and from when to
//! when. A change in the middle of a month is two entries; each day of the month costs the
//! monthly price of the plan that holds that day divided by the days of that calendar month
//! (UTC). The quota of a plan is not stored locally and is not part of the declaration.
//!
//! This module has no I/O.

use crate::budget::{check_keys, date, number, required, text};
use crate::minitoml::{Document, Table};
use crate::time::{DAY_MS, format_day, parse_date_ms};

/// Tools a plan can be declared for.
pub const TOOLS: [&str; 2] = ["claude", "codex"];

/// One subscription period as the user declares it.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub tool: String,
    /// The user's name for the plan; free text.
    pub name: Option<String>,
    /// Price per month in `currency`.
    pub monthly_price: f64,
    pub currency: String,
    /// The price in EUR: `monthly_price` times `fx_rate` outside EUR.
    pub monthly_eur: f64,
    pub fx_rate: Option<f64>,
    /// First day the plan holds (`YYYY-MM-DD`, inclusive).
    pub from: String,
    /// Last day it holds (inclusive); `None` while it still runs.
    pub to: Option<String>,
}

/// An additional purchase for one day (extra usage, a one-off top-up), counted fully on that day.
#[derive(Debug, Clone, PartialEq)]
pub struct Extra {
    pub tool: String,
    pub label: Option<String>,
    pub date: String,
    pub price: f64,
    pub currency: String,
    pub eur: f64,
}

#[derive(Debug, Default, Clone)]
pub struct Declarations {
    pub plans: Vec<Plan>,
    pub extras: Vec<Extra>,
}

fn tool(table: &Table, place: &str) -> Result<String, String> {
    let tool = required(text(table, "tool", place)?, "tool", place)?;
    if TOOLS.contains(&tool.as_str()) {
        Ok(tool)
    } else {
        Err(format!("{place}: `tool` must be claude or codex"))
    }
}

/// The currency and the EUR amount of `price`; outside EUR the rate is required.
fn money(table: &Table, key: &str, place: &str) -> Result<(f64, String, f64, Option<f64>), String> {
    let price = required(number(table, key, place)?, key, place)?;
    if price <= 0.0 {
        return Err(format!("{place}: `{key}` must be above 0"));
    }
    let currency = text(table, "currency", place)?.unwrap_or_else(|| "EUR".to_owned());
    if currency.len() != 3 || !currency.chars().all(|c| c.is_ascii_uppercase()) {
        return Err(format!(
            "{place}: `currency` = `{currency}` is not three capital letters like EUR"
        ));
    }
    let rate = number(table, "fx_rate", place)?;
    match (currency.as_str(), rate) {
        ("EUR", None) => Ok((price, currency, price, None)),
        ("EUR", Some(_)) => Err(format!(
            "{place}: `fx_rate` is for a currency other than EUR"
        )),
        (_, Some(r)) if r > 0.0 => Ok((price, currency, price * r, Some(r))),
        (_, _) => Err(format!(
            "{place}: a price in {currency} needs `fx_rate` above 0 (EUR for one {currency}); \
             agentmeter does not guess an exchange rate"
        )),
    }
}

/// Reads `[[plan]]` and `[[plan_extra]]` of the document.
pub fn parse(doc: &Document) -> Result<Declarations, String> {
    let mut out = Declarations::default();
    for table in doc.arrays.get("plan").into_iter().flatten() {
        let place = "[[plan]]";
        check_keys(
            table,
            &[
                "tool",
                "name",
                "monthly_price",
                "currency",
                "fx_rate",
                "from",
                "to",
            ],
            place,
        )?;
        let tool = tool(table, place)?;
        let place = format!("[[plan]] {tool}");
        let (monthly_price, currency, monthly_eur, fx_rate) =
            money(table, "monthly_price", &place)?;
        let from = required(date(table, "from", &place)?, "from", &place)?;
        let to = date(table, "to", &place)?;
        if to.as_ref().is_some_and(|t| *t < from) {
            return Err(format!("{place}: `to` is before `from`"));
        }
        out.plans.push(Plan {
            tool,
            name: text(table, "name", &place)?,
            monthly_price,
            currency,
            monthly_eur,
            fx_rate,
            from,
            to,
        });
    }
    // Two plans of one tool on the same day would count that day twice.
    for tool in TOOLS {
        let mut of_tool: Vec<&Plan> = out.plans.iter().filter(|p| p.tool == tool).collect();
        of_tool.sort_by(|a, b| a.from.cmp(&b.from));
        for pair in of_tool.windows(2) {
            let ends = pair[0].to.as_deref().unwrap_or("9999-12-31");
            if pair[1].from.as_str() <= ends {
                return Err(format!(
                    "[[plan]] {tool}: the plans from {} and from {} overlap; end the first one the day before the second begins",
                    pair[0].from, pair[1].from
                ));
            }
        }
    }
    for table in doc.arrays.get("plan_extra").into_iter().flatten() {
        let place = "[[plan_extra]]";
        check_keys(
            table,
            &["tool", "label", "date", "price", "currency", "fx_rate"],
            place,
        )?;
        let tool = tool(table, place)?;
        let place = format!("[[plan_extra]] {tool}");
        let (price, currency, eur, _) = money(table, "price", &place)?;
        out.extras.push(Extra {
            tool,
            label: text(table, "label", &place)?,
            date: required(date(table, "date", &place)?, "date", &place)?,
            price,
            currency,
            eur,
        });
    }
    Ok(out)
}

/// Days of the calendar month.
pub fn days_in_month(year: i64, month: i64) -> u64 {
    let start = |y: i64, m: i64| parse_date_ms(&format!("{y:04}-{m:02}-01")).expect("a month");
    let (ny, nm) = if month == 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    };
    ((start(ny, nm) - start(year, month)) / DAY_MS) as u64
}

/// The days of one month that one plan held, with what they cost prorated.
#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    /// Index into [`Declarations::plans`].
    pub plan: usize,
    /// First and last day of the segment inside the month (`YYYY-MM-DD`).
    pub from: String,
    pub to: String,
    pub days: u64,
    /// `days` times the plan's monthly price in EUR divided by the days of the month.
    pub declared_eur: f64,
}

/// The segments of `tool` in the month, for its first `elapsed_days` days (all of them for a
/// finished month). Days no plan holds are in no segment.
pub fn segments(
    d: &Declarations,
    tool: &str,
    year: i64,
    month: i64,
    elapsed_days: u64,
) -> Vec<Segment> {
    let start = parse_date_ms(&format!("{year:04}-{month:02}-01")).expect("a month");
    let in_month = days_in_month(year, month) as f64;
    let mut out: Vec<Segment> = Vec::new();
    // The plan of the day before; a day without a plan ends the segment.
    let mut before: Option<usize> = None;
    for i in 0..elapsed_days {
        let day = format_day(start + i as i64 * DAY_MS);
        let held = d.plans.iter().position(|p| {
            p.tool == tool && p.from <= day && p.to.as_ref().is_none_or(|t| day <= *t)
        });
        match (held, before, out.last_mut()) {
            (Some(index), Some(prev), Some(last)) if index == prev => {
                last.to = day;
                last.days += 1;
            }
            (Some(index), _, _) => out.push(Segment {
                plan: index,
                from: day.clone(),
                to: day,
                days: 1,
                declared_eur: 0.0,
            }),
            (None, _, _) => {}
        }
        before = held;
    }
    for s in &mut out {
        s.declared_eur = s.days as f64 * d.plans[s.plan].monthly_eur / in_month;
    }
    out
}

/// The extras of `tool` that fall into the first `elapsed_days` of the month.
pub fn extras_in<'a>(
    d: &'a Declarations,
    tool: &str,
    year: i64,
    month: i64,
    elapsed_days: u64,
) -> Vec<&'a Extra> {
    let start = parse_date_ms(&format!("{year:04}-{month:02}-01")).expect("a month");
    let (from, to) = (
        format_day(start),
        format_day(start + (elapsed_days as i64 - 1).max(0) * DAY_MS),
    );
    d.extras
        .iter()
        .filter(|e| elapsed_days > 0 && e.tool == tool && from <= e.date && e.date <= to)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::minitoml;

    fn declarations(text: &str) -> Result<Declarations, String> {
        parse(&minitoml::parse(text).unwrap())
    }

    const CHANGE_MID_MONTH: &str = r#"
[[plan]]
tool = "claude"
name = "small"
monthly_price = 30
from = 2026-09-10
to = 2026-11-14

[[plan]]
tool = "claude"
name = "large"
monthly_price = 90
from = 2026-11-15

[[plan_extra]]
tool = "claude"
label = "top-up"
date = 2026-11-20
price = 20
currency = "USD"
fx_rate = 0.5
"#;

    #[test]
    fn a_change_in_the_middle_of_a_month_is_prorated_per_day() {
        let d = declarations(CHANGE_MID_MONTH).unwrap();
        // November has 30 days: 14 days of the 30 EUR plan, 16 days of the 90 EUR plan.
        let s = segments(&d, "claude", 2026, 11, 30);
        assert_eq!(s.len(), 2);
        assert_eq!(
            (s[0].days, s[0].from.as_str(), s[0].to.as_str()),
            (14, "2026-11-01", "2026-11-14")
        );
        assert_eq!(
            (s[1].days, s[1].from.as_str(), s[1].to.as_str()),
            (16, "2026-11-15", "2026-11-30")
        );
        assert!((s[0].declared_eur - 14.0).abs() < 1e-12, "14 x 30 / 30");
        assert!((s[1].declared_eur - 48.0).abs() < 1e-12, "16 x 90 / 30");
        let total: f64 = s.iter().map(|s| s.declared_eur).sum();
        assert!((total - 62.0).abs() < 1e-12);
        // A 31-day month divides by 31: October holds only the small plan, 31 x 30 / 31.
        let s = segments(&d, "claude", 2026, 10, 31);
        assert_eq!(s.len(), 1);
        assert!((s[0].declared_eur - 30.0).abs() < 1e-12);
        // A month in progress counts the days that started; September starts on the 10th.
        let s = segments(&d, "claude", 2026, 9, 15);
        assert_eq!((s[0].days, s[0].from.as_str()), (6, "2026-09-10"));
        assert!((s[0].declared_eur - 6.0).abs() < 1e-12, "6 x 30 / 30");
        // Another tool has no plan; a month before any plan has no segment.
        assert!(segments(&d, "codex", 2026, 11, 30).is_empty());
        assert!(segments(&d, "claude", 2026, 8, 31).is_empty());
        // The leap day counts in February.
        let leap =
            declarations("[[plan]]\ntool = \"codex\"\nmonthly_price = 29\nfrom = 2028-01-01\n")
                .unwrap();
        let s = segments(&leap, "codex", 2028, 2, 29);
        assert_eq!(s[0].days, 29);
        assert!((s[0].declared_eur - 29.0).abs() < 1e-12);
    }

    #[test]
    fn extras_count_on_their_day_in_euros() {
        let d = declarations(CHANGE_MID_MONTH).unwrap();
        let e = extras_in(&d, "claude", 2026, 11, 30);
        assert_eq!(e.len(), 1);
        assert!((e[0].eur - 10.0).abs() < 1e-12, "20 USD at 0.5");
        // Not yet reached in a month that has run for 19 days.
        assert!(extras_in(&d, "claude", 2026, 11, 19).is_empty());
        assert!(extras_in(&d, "codex", 2026, 11, 30).is_empty());
    }

    #[test]
    fn wrong_declarations_are_errors_that_name_the_problem() {
        for (text, part) in [
            (
                "[[plan]]\ntool = \"x\"\nmonthly_price = 1\nfrom = 2026-01-01\n",
                "claude or codex",
            ),
            (
                "[[plan]]\ntool = \"claude\"\nfrom = 2026-01-01\n",
                "`monthly_price` is required",
            ),
            (
                "[[plan]]\ntool = \"claude\"\nmonthly_price = 0\nfrom = 2026-01-01\n",
                "above 0",
            ),
            (
                "[[plan]]\ntool = \"claude\"\nmonthly_price = 1\n",
                "`from` is required",
            ),
            (
                "[[plan]]\ntool = \"claude\"\nmonthly_price = 1\nfrom = 2026-02-01\nto = 2026-01-01\n",
                "before",
            ),
            (
                "[[plan]]\ntool = \"claude\"\nmonthly_price = 1\ncurrency = \"USD\"\nfrom = 2026-01-01\n",
                "fx_rate",
            ),
            (
                "[[plan]]\ntool = \"claude\"\nmonthly_price = 1\nfx_rate = 2\nfrom = 2026-01-01\n",
                "other than EUR",
            ),
            (
                "[[plan]]\ntool = \"claude\"\nmonthly_price = 1\nfrom = 2026-01-01\nprice = 1\n",
                "unknown key",
            ),
            (
                "[[plan]]\ntool = \"claude\"\nmonthly_price = 1\nfrom = 2026-01-01\nto = 2026-03-01\n[[plan]]\ntool = \"claude\"\nmonthly_price = 2\nfrom = 2026-03-01\n",
                "overlap",
            ),
            (
                "[[plan]]\ntool = \"claude\"\nmonthly_price = 1\nfrom = 2026-01-01\n[[plan]]\ntool = \"claude\"\nmonthly_price = 2\nfrom = 2026-03-01\n",
                "overlap",
            ),
        ] {
            let err = declarations(text).unwrap_err();
            assert!(err.contains(part), "{part} in {err}");
        }
        // The same days of two tools do not clash.
        assert!(
            declarations("[[plan]]\ntool = \"claude\"\nmonthly_price = 1\nfrom = 2026-01-01\n[[plan]]\ntool = \"codex\"\nmonthly_price = 2\nfrom = 2026-01-01\n").is_ok()
        );
    }
}
