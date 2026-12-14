//! Rate-limit readings of the provider (Codex `token_count` events): how much of each limit
//! window the provider says was used. A share of the plan's limit as the provider counts it, not
//! a token count, so it is shown next to the summary and never added to it.

use crate::model::RateLimitSample;
use crate::time::format_iso;
use serde::Serialize;
use std::collections::BTreeMap;

/// A window counts as nearly used up from this share on.
const HIGH_PERCENT: f64 = 90.0;
/// Reset times of one window differ by a few seconds between readings; a bigger step is the next
/// window.
const SAME_WINDOW_MS: i64 = 10 * 60 * 1000;

#[derive(Debug, Clone, Serialize)]
pub struct RateWindow {
    /// The limit as the log names it (`codex`, `premium`, ...).
    pub limit: String,
    pub window_minutes: u64,
    pub readings: u64,
    /// Windows (by reset time) the readings fall into; `null` when no reading has a reset time.
    pub windows_seen: Option<u64>,
    /// Of those, windows whose highest reading was 90 % or more.
    pub windows_at_90: Option<u64>,
    /// Windows whose highest reading was 100 %.
    pub windows_full: Option<u64>,
    pub peak_percent: f64,
    pub peak_at: String,
    pub latest_percent: f64,
    pub latest_at: String,
    /// Readings that say the limit was reached, by the log's own label.
    pub reached: BTreeMap<String, u64>,
}

/// One row per (limit, window length) with readings at or after `since_ms`, the shorter window
/// first.
pub fn windows(samples: &[RateLimitSample], since_ms: Option<i64>) -> Vec<RateWindow> {
    let mut groups: BTreeMap<(&str, u64), Vec<&RateLimitSample>> = BTreeMap::new();
    for s in samples
        .iter()
        .filter(|s| since_ms.is_none_or(|since| s.time_ms >= since))
    {
        groups
            .entry((s.limit.as_str(), s.window_minutes))
            .or_default()
            .push(s);
    }
    let mut rows: Vec<RateWindow> = groups
        .into_iter()
        .map(|((limit, window_minutes), mut readings)| {
            readings.sort_by_key(|s| s.time_ms);
            // Highest reading per window, windows told apart by their reset time.
            let mut resets: Vec<(i64, f64)> = readings
                .iter()
                .filter_map(|s| Some((s.resets_at_ms?, s.used_percent)))
                .collect();
            resets.sort_by_key(|(at, _)| *at);
            let mut peaks: Vec<(i64, f64)> = Vec::new();
            for (at, used) in resets {
                match peaks.last_mut() {
                    Some((last, peak)) if at - *last < SAME_WINDOW_MS => {
                        *last = at;
                        *peak = peak.max(used);
                    }
                    _ => peaks.push((at, used)),
                }
            }
            let known = !peaks.is_empty();
            let peak = readings
                .iter()
                .max_by(|a, b| a.used_percent.total_cmp(&b.used_percent))
                .expect("a group has a reading");
            let latest = readings[readings.len() - 1];
            let mut reached: BTreeMap<String, u64> = BTreeMap::new();
            for s in &readings {
                if let Some(label) = &s.reached {
                    *reached.entry(label.clone()).or_default() += 1;
                }
            }
            RateWindow {
                limit: limit.to_owned(),
                window_minutes,
                readings: readings.len() as u64,
                windows_seen: known.then_some(peaks.len() as u64),
                windows_at_90: known
                    .then(|| peaks.iter().filter(|(_, p)| *p >= HIGH_PERCENT).count() as u64),
                windows_full: known
                    .then(|| peaks.iter().filter(|(_, p)| *p >= 100.0).count() as u64),
                peak_percent: peak.used_percent,
                peak_at: format_iso(peak.time_ms),
                latest_percent: latest.used_percent,
                latest_at: format_iso(latest.time_ms),
                reached,
            }
        })
        .collect();
    rows.sort_by(|a, b| (a.window_minutes, &a.limit).cmp(&(b.window_minutes, &b.limit)));
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(time_ms: i64, minutes: u64, used: f64, resets_s: Option<i64>) -> RateLimitSample {
        RateLimitSample {
            source: 0,
            time_ms,
            limit: "codex".into(),
            window_minutes: minutes,
            used_percent: used,
            resets_at_ms: resets_s.map(|s| s * 1000),
            reached: None,
        }
    }

    #[test]
    fn windows_are_told_apart_by_reset_time_with_jitter() {
        let samples = vec![
            sample(1_000, 300, 20.0, Some(10_000)),
            sample(2_000, 300, 95.0, Some(10_001)),
            sample(3_000, 300, 100.0, Some(50_000)),
            sample(4_000, 300, 10.0, Some(90_000)),
            sample(5_000, 10080, 40.0, Some(900_000)),
        ];
        let rows = windows(&samples, None);
        assert_eq!(rows.len(), 2);
        let short = &rows[0];
        assert_eq!(short.window_minutes, 300);
        assert_eq!(short.readings, 4);
        assert_eq!(short.windows_seen, Some(3));
        assert_eq!(short.windows_at_90, Some(2));
        assert_eq!(short.windows_full, Some(1));
        assert_eq!(short.peak_percent, 100.0);
        assert_eq!(short.latest_percent, 10.0);
        assert_eq!(rows[1].windows_seen, Some(1));
        assert_eq!(rows[1].windows_at_90, Some(0));
    }

    #[test]
    fn without_reset_times_windows_are_not_counted_and_since_filters() {
        let samples = vec![
            sample(1_000, 300, 90.0, None),
            sample(9_000_000, 300, 30.0, None),
        ];
        let all = windows(&samples, None);
        assert_eq!(all[0].windows_seen, None);
        assert_eq!(all[0].peak_percent, 90.0);
        let late = windows(&samples, Some(5_000_000));
        assert_eq!((late[0].readings, late[0].peak_percent), (1, 30.0));
        assert!(windows(&samples, Some(99_000_000)).is_empty());
    }
}
