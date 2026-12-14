//! Daily aggregates: the token counts of each UTC day by model, kept so a month's figures
//! survive the deletion of old logs (Claude Code's `cleanupPeriodDays`). Numbers only: no
//! project, session, prompt, path or configuration text. Written only on request.
//!
//! This module has no I/O.

use crate::model::Request;
use crate::time::{format_day, format_iso};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Version of the file format written. Version 1 (usage by day and model only) is still read;
/// its days have no prompt size, speed or region and are kept as "stage unknown".
pub const SCHEMA_VERSION: u32 = 2;

/// Prompt sizes at which a day's usage is split in a daily file: the thresholds at which a
/// provider's price changes today (Anthropic Haiku 100k, Gemini Pro 200k, OpenAI 272k).
pub const LADDER: [u64; 3] = [100_000, 200_000, 272_000];

/// Summed usage of the requests of one bucket on one day.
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

/// The prompt-size range a bucket covers: `from` (inclusive) up to `below` (exclusive, `None`
/// = no upper end). The prompt is fresh input plus cache reads and writes of one request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Stage {
    pub from: u64,
    pub below: Option<u64>,
}

/// What a day's usage is grouped by: the model, the `speed` and `inference_geo` of the log
/// (`None` = the log says nothing) and the prompt-size range (`None` = unknown, a day from a
/// version 1 file).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Bucket {
    pub model: String,
    pub speed: Option<String>,
    pub geo: Option<String>,
    pub stage: Option<Stage>,
}

/// UTC day (`YYYY-MM-DD`) to bucket to usage.
pub type Days = BTreeMap<String, BTreeMap<Bucket, Tokens>>;

/// Requests of a day, all buckets.
pub fn day_requests(day: &BTreeMap<Bucket, Tokens>) -> u64 {
    day.values().map(|t| t.requests).sum()
}

/// The range of `prompt` among `boundaries` (sorted, no 0).
fn stage_of(prompt: u64, boundaries: &[u64]) -> Stage {
    Stage {
        from: boundaries
            .iter()
            .rev()
            .find(|b| **b <= prompt)
            .copied()
            .unwrap_or(0),
        below: boundaries.iter().find(|b| **b > prompt).copied(),
    }
}

/// The requests grouped by UTC day, model, speed, region and prompt-size range of [`LADDER`].
pub fn aggregate<'a>(requests: impl IntoIterator<Item = &'a Request>) -> Days {
    aggregate_with(requests, &[])
}

/// As [`aggregate`], with more prompt-size boundaries (the tier thresholds of a price book), so
/// that no range holds requests on both sides of a price change.
pub fn aggregate_with<'a>(requests: impl IntoIterator<Item = &'a Request>, extra: &[u64]) -> Days {
    let mut boundaries: Vec<u64> = LADDER
        .iter()
        .chain(extra)
        .copied()
        .filter(|b| *b > 0)
        .collect();
    boundaries.sort_unstable();
    boundaries.dedup();
    let mut days = Days::new();
    for r in requests {
        let bucket = Bucket {
            model: r.model.clone(),
            speed: r.speed.clone(),
            geo: r.inference_geo.clone(),
            stage: Some(stage_of(r.context(), &boundaries)),
        };
        days.entry(format_day(r.time_ms))
            .or_default()
            .entry(bucket)
            .or_default()
            .add(&Tokens {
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

fn stage_unknown(day: &BTreeMap<Bucket, Tokens>) -> bool {
    day.keys().any(|b| b.stage.is_none())
}

/// Takes the days of `fresh` into `stored`. Per day the version with more requests wins, so a
/// day whose log was partly deleted never shrinks the stored figures; a day still running grows.
/// With as many requests, the fresh version wins over a stored one whose prompt sizes are
/// unknown (a version 1 day): the logs still hold what the old file never recorded.
pub fn merge(stored: &mut Days, fresh: &Days) -> Merged {
    let mut merged = Merged::default();
    for (day, buckets) in fresh {
        match stored.get(day) {
            None => {
                stored.insert(day.clone(), buckets.clone());
                merged.added += 1;
            }
            Some(old)
                if day_requests(buckets) > day_requests(old)
                    || (day_requests(buckets) == day_requests(old)
                        && stage_unknown(old)
                        && !stage_unknown(buckets)) =>
            {
                stored.insert(day.clone(), buckets.clone());
                merged.updated += 1;
            }
            Some(_) => merged.kept += 1,
        }
    }
    merged
}

#[derive(Debug)]
pub struct DailyFile {
    pub schema_version: u32,
    /// `claude` or `codex`.
    pub tool: String,
    pub updated: String,
    pub days: Days,
}

/// One bucket of a day as it is written.
#[derive(Serialize, Deserialize)]
struct Row {
    model: String,
    speed: Option<String>,
    geo: Option<String>,
    prompt_from: Option<u64>,
    prompt_below: Option<u64>,
    #[serde(flatten)]
    tokens: Tokens,
}

#[derive(Serialize, Deserialize)]
struct Wire {
    schema_version: u32,
    tool: String,
    updated: String,
    days: serde_json::Value,
}

pub fn file(tool: &str, days: Days, now_ms: i64) -> DailyFile {
    DailyFile {
        schema_version: SCHEMA_VERSION,
        tool: tool.to_owned(),
        updated: format_iso(now_ms),
        days,
    }
}

impl DailyFile {
    /// The file as written: version 2, one row per bucket and day.
    pub fn to_json(&self) -> String {
        let days: BTreeMap<&String, Vec<Row>> = self
            .days
            .iter()
            .map(|(day, buckets)| {
                let rows = buckets
                    .iter()
                    .map(|(b, t)| Row {
                        model: b.model.clone(),
                        speed: b.speed.clone(),
                        geo: b.geo.clone(),
                        prompt_from: b.stage.map(|s| s.from),
                        prompt_below: b.stage.and_then(|s| s.below),
                        tokens: t.clone(),
                    })
                    .collect();
                (day, rows)
            })
            .collect();
        let wire = serde_json::json!({
            "schema_version": self.schema_version,
            "tool": self.tool,
            "updated": self.updated,
            "days": days,
        });
        serde_json::to_string_pretty(&wire).unwrap_or_default() + "\n"
    }
}

/// Reads a daily file of `tool`, version 1 or 2; a damaged file, another schema version or
/// another tool is an error with the reason. Version 1 days get no speed, region or prompt size.
pub fn parse(text: &str, tool: &str) -> Result<DailyFile, String> {
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("not valid JSON: {e}"))?;
    let version = match value.get("schema_version").and_then(|v| v.as_u64()) {
        Some(v @ (1 | 2)) => v,
        other => {
            return Err(format!(
                "schema version {} is not one of the supported 1, {SCHEMA_VERSION}",
                other.map_or("missing".to_owned(), |v| v.to_string())
            ));
        }
    };
    let wire: Wire = serde_json::from_value(value).map_err(|e| e.to_string())?;
    if wire.tool != tool {
        return Err(format!("the file is for `{}`, not `{tool}`", wire.tool));
    }
    let mut days = Days::new();
    if version == 1 {
        let old: BTreeMap<String, BTreeMap<String, Tokens>> =
            serde_json::from_value(wire.days).map_err(|e| e.to_string())?;
        for (day, models) in old {
            let buckets = models
                .into_iter()
                .map(|(model, t)| {
                    let bucket = Bucket {
                        model,
                        speed: None,
                        geo: None,
                        stage: None,
                    };
                    (bucket, t)
                })
                .collect();
            days.insert(day, buckets);
        }
    } else {
        let rows: BTreeMap<String, Vec<Row>> =
            serde_json::from_value(wire.days).map_err(|e| e.to_string())?;
        for (day, rows) in rows {
            let buckets = days.entry(day).or_default();
            for r in rows {
                let stage = r.prompt_from.map(|from| Stage {
                    from,
                    below: r.prompt_below,
                });
                let bucket = Bucket {
                    model: r.model,
                    speed: r.speed,
                    geo: r.geo,
                    stage,
                };
                buckets.entry(bucket).or_default().add(&r.tokens);
            }
        }
    }
    Ok(DailyFile {
        schema_version: SCHEMA_VERSION,
        tool: wire.tool,
        updated: wire.updated,
        days,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bucket(stage: Option<Stage>) -> Bucket {
        Bucket {
            model: "m".to_owned(),
            speed: None,
            geo: None,
            stage,
        }
    }

    fn day_with(requests: u64, stage: Option<Stage>) -> BTreeMap<Bucket, Tokens> {
        BTreeMap::from([(
            bucket(stage),
            Tokens {
                requests,
                output: requests * 10,
                ..Tokens::default()
            },
        )])
    }

    fn day(requests: u64) -> BTreeMap<Bucket, Tokens> {
        day_with(
            requests,
            Some(Stage {
                from: 0,
                below: None,
            }),
        )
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
    fn a_day_of_a_version_1_file_gives_way_to_the_same_day_with_prompt_sizes() {
        let mut stored = Days::from([("2026-10-01".to_owned(), day_with(2, None))]);
        let fresh = Days::from([("2026-10-01".to_owned(), day(2))]);
        assert_eq!(merge(&mut stored, &fresh).updated, 1);
        assert!(!stage_unknown(&stored["2026-10-01"]));
        // The other way round nothing is lost: the known version is kept.
        let mut stored = Days::from([("2026-10-01".to_owned(), day(2))]);
        let fresh = Days::from([("2026-10-01".to_owned(), day_with(2, None))]);
        assert_eq!(merge(&mut stored, &fresh).kept, 1);
    }

    #[test]
    fn requests_are_split_at_the_ladder_and_at_extra_boundaries() {
        let request = |context: u64| Request {
            session: "s".into(),
            project: "p".into(),
            source: 0,
            message_id: String::new(),
            time_ms: 0,
            model: "m".into(),
            sub: false,
            fresh: context,
            cache_read: 0,
            cache_write_5m: 0,
            cache_write_1h: 0,
            output: 1,
            window: None,
            thinking: None,
            speed: Some("fast".into()),
            inference_geo: None,
            web_search: 0,
        };
        let requests = [
            request(99_999),
            request(100_000),
            request(100_001),
            request(150_000),
        ];
        let stages = |extra: &[u64]| -> Vec<(u64, Option<u64>, u64)> {
            aggregate_with(requests.iter(), extra)["1970-01-01"]
                .iter()
                .map(|(b, t)| {
                    let s = b.stage.unwrap();
                    (s.from, s.below, t.requests)
                })
                .collect()
        };
        assert_eq!(
            stages(&[]),
            [(0, Some(100_000), 1), (100_000, Some(200_000), 3)]
        );
        assert_eq!(
            stages(&[150_000]),
            [
                (0, Some(100_000), 1),
                (100_000, Some(150_000), 2),
                (150_000, Some(200_000), 1)
            ]
        );
        // Speed is part of the key.
        assert!(
            aggregate(requests.iter())["1970-01-01"]
                .keys()
                .all(|b| b.speed.as_deref() == Some("fast"))
        );
    }

    #[test]
    fn files_round_trip_and_version_1_stays_readable_with_unknown_stage() {
        let days = Days::from([("2026-10-01".to_owned(), day(2))]);
        let text = file("claude", days.clone(), 0).to_json();
        let back = parse(&text, "claude").unwrap();
        assert_eq!(back.days, days);
        assert!(text.contains("\"schema_version\": 2"));
        let v1 = r#"{"schema_version":1,"tool":"claude","updated":"x","days":{"2026-10-01":{"m":
            {"requests":2,"fresh":0,"cache_read":0,"cache_write_5m":0,"cache_write_1h":0,"output":20}}}}"#;
        let old = parse(v1, "claude").unwrap();
        assert_eq!(old.days["2026-10-01"], day_with(2, None));
        // Writing it again makes it a version 2 file that still says "unknown".
        let again = parse(&old.to_json(), "claude").unwrap();
        assert!(stage_unknown(&again.days["2026-10-01"]));
    }

    #[test]
    fn parse_refuses_other_versions_and_other_tools() {
        let ok = file("claude", Days::new(), 0).to_json();
        assert!(parse(&ok, "claude").is_ok());
        assert!(parse(&ok, "codex").unwrap_err().contains("claude"));
        assert!(
            parse(
                &ok.replace("\"schema_version\": 2", "\"schema_version\": 3"),
                "claude"
            )
            .is_err()
        );
        assert!(parse("{", "claude").is_err());
    }
}
