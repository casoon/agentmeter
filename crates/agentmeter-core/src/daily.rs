//! Daily aggregates: the token counts of each UTC day by model, kept so a month's figures
//! survive the deletion of old logs (Claude Code's `cleanupPeriodDays`). Numbers only: no
//! project, session, prompt, path or configuration text. Written only on request.
//!
//! This module has no I/O.

use crate::model::Request;
use crate::time::{format_day, format_iso};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Version of the file format; a file with another number is not read.
pub const SCHEMA_VERSION: u32 = 1;

/// Summed usage of the requests of one model on one day.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tokens {
    pub requests: u64,
    pub fresh: u64,
    pub cache_read: u64,
    pub cache_write_5m: u64,
    pub cache_write_1h: u64,
    pub output: u64,
}

impl Tokens {
    pub fn add(&mut self, other: &Tokens) {
        self.requests += other.requests;
        self.fresh += other.fresh;
        self.cache_read += other.cache_read;
        self.cache_write_5m += other.cache_write_5m;
        self.cache_write_1h += other.cache_write_1h;
        self.output += other.output;
    }

    /// Everything the requests sent and received.
    pub fn total(&self) -> u64 {
        self.fresh + self.cache_read + self.cache_write_5m + self.cache_write_1h + self.output
    }
}

/// UTC day (`YYYY-MM-DD`) to model (empty when the log names none) to usage.
pub type Days = BTreeMap<String, BTreeMap<String, Tokens>>;

/// Requests of a day, all models.
pub fn day_requests(day: &BTreeMap<String, Tokens>) -> u64 {
    day.values().map(|t| t.requests).sum()
}

/// The requests grouped by UTC day and model.
pub fn aggregate<'a>(requests: impl IntoIterator<Item = &'a Request>) -> Days {
    let mut days = Days::new();
    for r in requests {
        let t = days
            .entry(format_day(r.time_ms))
            .or_default()
            .entry(r.model.clone())
            .or_default();
        t.add(&Tokens {
            requests: 1,
            fresh: r.fresh,
            cache_read: r.cache_read,
            cache_write_5m: r.cache_write_5m,
            cache_write_1h: r.cache_write_1h,
            output: r.output,
        });
    }
    days
}

/// What a merge did, in days.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Merged {
    pub added: u64,
    pub updated: u64,
    /// Days the stored version keeps because it has at least as many requests (the logs of that
    /// day are partly or wholly gone).
    pub kept: u64,
}

/// Takes the days of `fresh` into `stored`. Per day the version with more requests wins, so a
/// day whose log was partly deleted never shrinks the stored figures; a day still running grows.
pub fn merge(stored: &mut Days, fresh: &Days) -> Merged {
    let mut merged = Merged::default();
    for (day, models) in fresh {
        match stored.get(day) {
            None => {
                stored.insert(day.clone(), models.clone());
                merged.added += 1;
            }
            Some(old) if day_requests(models) > day_requests(old) => {
                stored.insert(day.clone(), models.clone());
                merged.updated += 1;
            }
            Some(_) => merged.kept += 1,
        }
    }
    merged
}

#[derive(Debug, Serialize, Deserialize)]
pub struct DailyFile {
    pub schema_version: u32,
    /// `claude` or `codex`.
    pub tool: String,
    pub updated: String,
    pub days: Days,
}

pub fn file(tool: &str, days: Days, now_ms: i64) -> DailyFile {
    DailyFile {
        schema_version: SCHEMA_VERSION,
        tool: tool.to_owned(),
        updated: format_iso(now_ms),
        days,
    }
}

/// Reads a daily file of `tool`; a damaged file, another schema version or another tool is an
/// error with the reason.
pub fn parse(text: &str, tool: &str) -> Result<DailyFile, String> {
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("not valid JSON: {e}"))?;
    match value.get("schema_version").and_then(|v| v.as_u64()) {
        Some(v) if v == u64::from(SCHEMA_VERSION) => {}
        other => {
            return Err(format!(
                "schema version {} is not the supported {SCHEMA_VERSION}",
                other.map_or("missing".to_owned(), |v| v.to_string())
            ));
        }
    }
    let file: DailyFile = serde_json::from_value(value).map_err(|e| e.to_string())?;
    if file.tool != tool {
        return Err(format!("the file is for `{}`, not `{tool}`", file.tool));
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(requests: u64) -> BTreeMap<String, Tokens> {
        BTreeMap::from([(
            "m".to_owned(),
            Tokens {
                requests,
                output: requests * 10,
                ..Tokens::default()
            },
        )])
    }

    #[test]
    fn the_day_with_more_requests_wins_and_a_shrunken_log_never_overwrites() {
        let mut stored = Days::from([
            ("2026-10-01".to_owned(), day(5)),
            ("2026-10-02".to_owned(), day(2)),
        ]);
        let fresh = Days::from([
            ("2026-10-02".to_owned(), day(3)),
            ("2026-10-01".to_owned(), day(1)),
            ("2026-10-03".to_owned(), day(4)),
        ]);
        let merged = merge(&mut stored, &fresh);
        assert_eq!(
            merged,
            Merged {
                added: 1,
                updated: 1,
                kept: 1
            }
        );
        assert_eq!(day_requests(&stored["2026-10-01"]), 5);
        assert_eq!(day_requests(&stored["2026-10-02"]), 3);
        assert_eq!(day_requests(&stored["2026-10-03"]), 4);
    }

    #[test]
    fn parse_refuses_other_versions_and_other_tools() {
        let ok = serde_json::to_string(&file("claude", Days::new(), 0)).unwrap();
        assert!(parse(&ok, "claude").is_ok());
        assert!(parse(&ok, "codex").unwrap_err().contains("claude"));
        assert!(
            parse(
                &ok.replace("\"schema_version\":1", "\"schema_version\":2"),
                "claude"
            )
            .is_err()
        );
        assert!(parse("{", "claude").is_err());
    }
}
