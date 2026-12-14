//! `--prices`, `--prices-import` and `--prices-diff`: the only places that read or write price
//! snapshots. A snapshot is written only by `--prices-import`, from a file the user gives; nothing
//! here uses the network.

use crate::captures;
use crate::cli::Options;
use agentmeter_core::price_snapshot::{self, Format, ImportOptions, Snapshot};
use agentmeter_core::prices::{Fx, PriceBook};
use agentmeter_core::time::{format_day, parse_date_ms};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::OnceLock;

/// The book every report of this run reads its prices from: the snapshot of `--prices`, else the
/// built-in cache ratios (which price no tokens, only the ratio-based estimate of the findings).
static BOOK: OnceLock<PriceBook> = OnceLock::new();

pub fn dir() -> Option<PathBuf> {
    captures::data_dir().map(|d| d.join("prices"))
}

/// A snapshot by file, or by id from the snapshot directory.
pub fn load(spec: &str) -> Result<Snapshot, String> {
    let as_file =
        spec.contains(['/', '\\']) || spec.ends_with(".json") || Path::new(spec).is_file();
    let path = if as_file {
        PathBuf::from(spec)
    } else {
        dir()
            .ok_or("no place for snapshots: set AGENTMETER_DATA_DIR")?
            .join(format!("{spec}.json"))
    };
    let text = std::fs::read_to_string(&path)
        .map_err(|e| format!("could not read the snapshot {}: {e}", path.display()))?;
    Snapshot::parse(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Reads the snapshot of `--prices`, if given. A wrong one is an error before any log is read.
pub fn init(options: &Options) -> Result<(), String> {
    if let Some(spec) = &options.prices {
        let book = load(spec)?.book();
        let _ = BOOK.set(book);
    }
    Ok(())
}

/// The price book of this run; see [`BOOK`].
pub fn active() -> &'static PriceBook {
    BOOK.get_or_init(PriceBook::builtin_ratios)
}

/// The snapshot of `--prices`; `None` without one (the built-in ratios price nothing).
pub fn given() -> Option<&'static PriceBook> {
    BOOK.get().filter(|b| b.snapshot_id.is_some())
}

/// `--prices-import` and `--prices-diff`; `None` for any other run.
pub fn action(options: &Options, now_ms: i64) -> Option<ExitCode> {
    let result = if options.import.file.is_some() {
        import(options, now_ms)
    } else if let Some((a, b)) = &options.prices_diff {
        diff(a, b, options.json)
    } else {
        return None;
    };
    Some(match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("agentmeter: {e}");
            ExitCode::FAILURE
        }
    })
}

fn import(options: &Options, now_ms: i64) -> Result<(), String> {
    let i = &options.import;
    let file = i.file.as_deref().unwrap_or_default();
    let text = std::fs::read_to_string(file).map_err(|e| format!("could not read {file}: {e}"))?;
    let created = agentmeter_core::time::format_iso(now_ms);
    let (body, report) = match i.format.as_deref() {
        Some("agentmeter") => (
            price_snapshot::parse_draft(&text).map_err(|e| format!("{file}: {e}"))?,
            None,
        ),
        format => {
            let retrieved_at = i.retrieved_at.clone().unwrap_or_else(|| format_day(now_ms));
            if parse_date_ms(&retrieved_at).is_none() {
                return Err(format!(
                    "--retrieved-at `{retrieved_at}` is not a date like 2026-12-14"
                ));
            }
            let fx = match (&i.fx_rate, &i.fx_date, &i.fx_source) {
                (Some(rate), Some(date), Some(source)) => Some(Fx {
                    from: "USD".to_owned(),
                    to: "EUR".to_owned(),
                    rate: rate
                        .parse::<f64>()
                        .map_err(|_| format!("--fx-rate `{rate}` is not a number"))?,
                    date: date.clone(),
                    source: source.clone(),
                    kind: "user".to_owned(),
                }),
                _ => None,
            };
            let options = ImportOptions {
                retrieved_at,
                source: i.source.clone(),
                source_url: i.source_url.clone(),
                fx,
            };
            let kind = if format == Some("litellm") {
                Format::LiteLlm
            } else {
                Format::OpenRouter
            };
            let (body, report) = price_snapshot::import(kind, &text, &options)
                .map_err(|e| format!("{file}: {e}"))?;
            (body, Some(report))
        }
    };
    let snapshot = Snapshot::seal(body, created).map_err(|e| format!("{file}: {e}"))?;
    let dir = dir().ok_or("no place for snapshots: set AGENTMETER_DATA_DIR")?;
    let path = dir.join(format!("{}.json", snapshot.snapshot_id));
    // The id is the hash of the content: a file with this name holds these prices already.
    let written = if path.is_file() {
        let stored = std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|t| Snapshot::parse(&t))
            .map_err(|e| {
                format!(
                    "{} exists and is not usable ({e}); delete it first",
                    path.display()
                )
            })?;
        if stored.sha256 != snapshot.sha256 {
            return Err(format!("{} exists with other content", path.display()));
        }
        false
    } else {
        std::fs::create_dir_all(&dir)
            .and_then(|()| {
                let temp = path.with_extension("json.tmp");
                std::fs::write(&temp, snapshot.to_json())
                    .and_then(|()| std::fs::rename(&temp, &path))
            })
            .map_err(|e| format!("could not write {}: {e}", path.display()))?;
        true
    };
    let skipped = report
        .as_ref()
        .map(|r| r.skipped.clone())
        .unwrap_or_default();
    if options.json {
        println!(
            "{}",
            serde_json::json!({
                "schema_version": 1,
                "prices_import": {
                    "snapshot_id": snapshot.snapshot_id,
                    "sha256": snapshot.sha256,
                    "file": path.display().to_string(),
                    "written": written,
                    "entries": snapshot.body.entries.len(),
                    "currency": snapshot.body.currency,
                    "skipped": skipped,
                    "cache_write_not_mapped": report.as_ref().map_or(0, |r| r.cache_write_not_mapped),
                },
            })
        );
        return Ok(());
    }
    println!(
        "snapshot {} ({} entries, {}) {} {}",
        snapshot.snapshot_id,
        snapshot.body.entries.len(),
        snapshot.body.currency,
        if written {
            "written to"
        } else {
            "was already stored in"
        },
        path.display()
    );
    println!("sha256 {}", snapshot.sha256);
    for (reason, n) in &skipped {
        println!("left out: {n} x {reason}");
    }
    if let Some(r) = &report
        && r.cache_write_not_mapped > 0
    {
        println!(
            "cache write prices not taken for {} models: the source does not say for which lifetime",
            r.cache_write_not_mapped
        );
    }
    if snapshot.body.currency != "EUR" && snapshot.body.fx.is_none() {
        println!(
            "no exchange rate stored: --budget cannot turn {} into EUR with this snapshot (import again with --fx-rate, --fx-date and --fx-source)",
            snapshot.body.currency
        );
    }
    Ok(())
}

fn diff(a: &str, b: &str, json: bool) -> Result<(), String> {
    let (a, b) = (load(a)?, load(b)?);
    let d = price_snapshot::diff(&a, &b);
    if json {
        println!(
            "{}",
            serde_json::json!({"schema_version": 1, "prices_diff": d})
        );
        return Ok(());
    }
    println!("a  {}  sha256 {}", d.a.snapshot_id, d.a.sha256);
    println!("b  {}  sha256 {}", d.b.snapshot_id, d.b.sha256);
    if d.identical {
        println!("identical");
        return Ok(());
    }
    for c in &d.changes {
        let show = |v: &serde_json::Value| {
            if v.is_null() {
                "-".to_owned()
            } else {
                v.to_string()
            }
        };
        println!(
            "{}  {}: {} -> {}",
            c.entry,
            c.field,
            show(&c.from),
            show(&c.to)
        );
    }
    Ok(())
}
