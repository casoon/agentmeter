//! Price snapshots: an unchangeable local file of prices with its hash.
//!
//! A snapshot is written once, by an explicit import, and never changed: its `snapshot_id` is the
//! start of the SHA-256 of its canonical content, checked on every read, so a report that names
//! the id can be reproduced and a changed file is noticed. Importing reads a file the user fetched
//! (an OpenRouter model list, a LiteLLM price file, or a hand-written snapshot); nothing here
//! touches the network or the disk.

use crate::prices::{CacheFactors, Entry, Fx, Modifier, PriceBook, Rates, Tier, validate_entry};
use crate::time::parse_date_ms;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

pub const SCHEMA_VERSION: u32 = 1;
/// Characters of the SHA-256 that make the `snapshot_id`.
pub const ID_LENGTH: usize = 16;

/// What the hash covers: the prices and where they are from, not when the file was written.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Body {
    pub schema_version: u32,
    /// The day the table was read from its source (`YYYY-MM-DD`).
    pub retrieved_at: String,
    /// Where the table is from, in words.
    pub source: String,
    /// The currency of all rates, e.g. `USD`.
    pub currency: String,
    /// How to turn `currency` into EUR, or `null` for a snapshot in EUR or without a rate.
    #[serde(default)]
    pub fx: Option<Fx>,
    pub entries: Vec<Entry>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    pub snapshot_id: String,
    pub sha256: String,
    pub created_at: String,
    pub body: Body,
}

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// SHA-256 of `data` as 64 hex digits (FIPS 180-4). Written out here so the hash of a snapshot
/// needs no dependency.
pub fn sha256_hex(data: &[u8]) -> String {
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut message = data.to_vec();
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for block in message.chunks(64) {
        let mut w = [0u32; 64];
        for (i, word) in block.chunks(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let mut v = h;
        for i in 0..64 {
            let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
            let ch = (v[4] & v[5]) ^ (!v[4] & v[6]);
            let t1 = v[7]
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
            let maj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
            let t2 = s0.wrapping_add(maj);
            v = [
                t1.wrapping_add(t2),
                v[0],
                v[1],
                v[2],
                v[3].wrapping_add(t1),
                v[4],
                v[5],
                v[6],
            ];
        }
        for (a, b) in h.iter_mut().zip(v) {
            *a = a.wrapping_add(b);
        }
    }
    h.iter().map(|x| format!("{x:08x}")).collect()
}

/// The JSON of `value` with every object's keys in sorted order and no spaces: the same bytes
/// for the same content.
fn canonical(value: &Value, out: &mut String) {
    match value {
        Value::Object(map) => {
            out.push('{');
            let sorted: BTreeMap<&String, &Value> = map.iter().collect();
            for (i, (k, v)) in sorted.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&Value::String(k.clone()).to_string());
                out.push(':');
                canonical(v, out);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (i, v) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                canonical(v, out);
            }
            out.push(']');
        }
        other => out.push_str(&other.to_string()),
    }
}

fn body_value(body: &Body) -> Value {
    serde_json::to_value(body).expect("a body serialises")
}

fn hash_of(body: &Value) -> String {
    let mut text = String::new();
    canonical(body, &mut text);
    sha256_hex(text.as_bytes())
}

/// Checks a body: dates, currency, exchange rate, entries and that no model has two entries with
/// the same window or windows that overlap.
pub fn validate(body: &Body) -> Result<(), String> {
    if body.schema_version != SCHEMA_VERSION {
        return Err(format!(
            "schema version {} is not the supported {SCHEMA_VERSION}",
            body.schema_version
        ));
    }
    if parse_date_ms(&body.retrieved_at).is_none() {
        return Err(format!(
            "retrieved_at `{}` is not a date like 2026-12-01",
            body.retrieved_at
        ));
    }
    if body.source.trim().is_empty() {
        return Err("`source` must say where the table is from".to_owned());
    }
    let currency_ok = |c: &str| c.len() == 3 && c.chars().all(|ch| ch.is_ascii_uppercase());
    if !currency_ok(&body.currency) {
        return Err(format!(
            "currency `{}` is not a three-letter code like USD",
            body.currency
        ));
    }
    if let Some(fx) = &body.fx {
        if fx.from != body.currency || fx.to != "EUR" || body.currency == "EUR" {
            return Err(format!(
                "fx must turn the snapshot currency ({}) into EUR, and is not needed for EUR",
                body.currency
            ));
        }
        if !fx.rate.is_finite() || fx.rate <= 0.0 {
            return Err("fx rate must be above 0".to_owned());
        }
        if parse_date_ms(&fx.date).is_none() {
            return Err(format!(
                "fx date `{}` is not a date like 2026-12-01",
                fx.date
            ));
        }
        if fx.source.trim().is_empty() {
            return Err("fx needs a source".to_owned());
        }
        if !["user", "ecb_reference"].contains(&fx.kind.as_str()) {
            return Err(format!(
                "fx kind `{}` is not `user` or `ecb_reference`",
                fx.kind
            ));
        }
    }
    let mut windows: BTreeMap<&str, Vec<(&str, &str)>> = BTreeMap::new();
    for e in &body.entries {
        validate_entry(e)?;
        let list = windows.entry(&e.model).or_default();
        let (from, to) = (
            e.valid_from.as_deref().unwrap_or(""),
            e.valid_to.as_deref().unwrap_or("9999-12-31"),
        );
        if list.iter().any(|(f, t)| from <= *t && *f <= to) {
            return Err(format!(
                "model `{}` has two entries whose validity windows overlap (or that both have none)",
                e.model
            ));
        }
        list.push((from, to));
    }
    Ok(())
}

impl Snapshot {
    /// Seals a body: validates it, hashes it and stamps the creation time.
    pub fn seal(body: Body, created_at: String) -> Result<Snapshot, String> {
        validate(&body)?;
        let sha256 = hash_of(&body_value(&body));
        Ok(Snapshot {
            snapshot_id: sha256[..ID_LENGTH].to_owned(),
            sha256,
            created_at,
            body,
        })
    }

    /// Reads a snapshot file. The id and hash must match the content: a changed file is an error.
    pub fn parse(text: &str) -> Result<Snapshot, String> {
        let mut map = match serde_json::from_str::<Value>(text) {
            Ok(Value::Object(map)) => map,
            Ok(_) => return Err("not a snapshot: the top level is not an object".to_owned()),
            Err(e) => return Err(format!("not valid JSON: {e}")),
        };
        let mut take = |key: &str| match map.remove(key) {
            Some(Value::String(s)) => Ok(s),
            _ => Err(format!("`{key}` is missing")),
        };
        let (snapshot_id, sha256, created_at) =
            (take("snapshot_id")?, take("sha256")?, take("created_at")?);
        let value = Value::Object(map);
        let body: Body = serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
        validate(&body)?;
        let actual = hash_of(&body_value(&body));
        if actual != sha256 || snapshot_id != sha256[..ID_LENGTH.min(sha256.len())] {
            return Err(format!(
                "the content does not match its hash (sha256 says {sha256}, the content gives {actual}): \
                 the file was changed after it was written; snapshots are never edited, import again"
            ));
        }
        Ok(Snapshot {
            snapshot_id,
            sha256,
            created_at,
            body,
        })
    }

    /// The file as written.
    pub fn to_json(&self) -> String {
        let mut map: Map<String, Value> = match body_value(&self.body) {
            Value::Object(map) => map,
            _ => Map::new(),
        };
        map.insert("snapshot_id".into(), self.snapshot_id.clone().into());
        map.insert("sha256".into(), self.sha256.clone().into());
        map.insert("created_at".into(), self.created_at.clone().into());
        serde_json::to_string_pretty(&Value::Object(map)).unwrap_or_default() + "\n"
    }

    pub fn book(&self) -> PriceBook {
        PriceBook {
            snapshot_id: Some(self.snapshot_id.clone()),
            sha256: Some(self.sha256.clone()),
            retrieved_at: self.body.retrieved_at.clone(),
            source: self.body.source.clone(),
            currency: self.body.currency.clone(),
            fx: self.body.fx.clone(),
            entries: self.body.entries.clone(),
        }
    }
}

/// A hand-written snapshot: the same file without `snapshot_id`, `sha256` and `created_at`
/// (they are ignored when present).
pub fn parse_draft(text: &str) -> Result<Body, String> {
    let mut map = match serde_json::from_str::<Value>(text) {
        Ok(Value::Object(map)) => map,
        Ok(_) => return Err("not a snapshot: the top level is not an object".to_owned()),
        Err(e) => return Err(format!("not valid JSON: {e}")),
    };
    for key in ["snapshot_id", "sha256", "created_at"] {
        map.remove(key);
    }
    let body: Body = serde_json::from_value(Value::Object(map)).map_err(|e| e.to_string())?;
    validate(&body)?;
    Ok(body)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    OpenRouter,
    LiteLlm,
}

pub struct ImportOptions {
    pub retrieved_at: String,
    /// Where the table is from, in words; a default names the format.
    pub source: Option<String>,
    /// Stored as the `source` of every entry.
    pub source_url: Option<String>,
    pub fx: Option<Fx>,
}

/// What an import took and what it left out, by reason.
#[derive(Debug, Default, Serialize)]
pub struct ImportReport {
    pub entries: usize,
    pub skipped: BTreeMap<String, u64>,
    /// Cache-write prices not taken, because the source does not say for which lifetime they are.
    pub cache_write_not_mapped: u64,
}

/// Dollars per token as the sources write them to dollars per million tokens, without the noise
/// of the multiplication.
fn per_million(per_token: f64) -> f64 {
    (per_token * 1e6 * 1e9).round() / 1e9
}

fn number(value: Option<&Value>) -> Option<f64> {
    match value? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
    .filter(|v| v.is_finite())
}

struct Draft {
    rates: Rates,
    tiers: Vec<Tier>,
}

fn finish(
    model: String,
    draft: Draft,
    origin: &str,
    quality: &str,
    options: &ImportOptions,
) -> Entry {
    Entry {
        model,
        origin: origin.to_owned(),
        quality: quality.to_owned(),
        source: options.source_url.clone(),
        retrieved_at: options.retrieved_at.clone(),
        valid_from: None,
        valid_to: None,
        rates: draft.rates,
        cache_factors: CacheFactors::default(),
        tiers: draft.tiers,
        modifiers: Vec::<Modifier>::new(),
    }
}

fn skip(report: &mut ImportReport, reason: &str) {
    *report.skipped.entry(reason.to_owned()).or_default() += 1;
}

/// The model name the logs use for an OpenRouter id: the part after the provider, and for
/// Anthropic models the dots of the version as dashes (`claude-opus-5.5` is `claude-opus-5-5`).
/// Ids with a variant (`:free`, `:batch`), a router prefix (`~`) or more than one `/` have no
/// name in the logs and are not taken.
fn openrouter_name(id: &str) -> Option<String> {
    if id.contains(':') || id.contains('~') {
        return None;
    }
    let (provider, name) = id.split_once('/')?;
    if name.contains('/') || name.is_empty() {
        return None;
    }
    Some(if provider == "anthropic" {
        name.replace('.', "-")
    } else {
        name.to_owned()
    })
}

fn import_openrouter(
    text: &str,
    options: &ImportOptions,
) -> Result<(Vec<Entry>, ImportReport), String> {
    let value: Value = serde_json::from_str(text).map_err(|e| format!("not valid JSON: {e}"))?;
    let list = value
        .get("data")
        .and_then(Value::as_array)
        .ok_or("no `data` list: this is not an OpenRouter model list (GET /api/v1/models)")?;
    let mut report = ImportReport::default();
    let mut found: BTreeMap<String, Vec<Entry>> = BTreeMap::new();
    for model in list {
        let Some(id) = model.get("id").and_then(Value::as_str) else {
            skip(&mut report, "no id");
            continue;
        };
        let Some(name) = openrouter_name(id) else {
            skip(
                &mut report,
                "no model name in the logs (variant, router or nested id)",
            );
            continue;
        };
        let pricing = model.get("pricing").unwrap_or(&Value::Null);
        let rate = |key: &str| number(pricing.get(key)).map(per_million);
        if pricing
            .as_object()
            .is_some_and(|p| p.values().any(|v| number(Some(v)).is_some_and(|n| n < 0.0)))
        {
            skip(
                &mut report,
                "negative price (priced per request by the router)",
            );
            continue;
        }
        let (Some(input), Some(output)) = (rate("prompt"), rate("completion")) else {
            skip(&mut report, "no prompt or completion price");
            continue;
        };
        // Only Anthropic's cache writes have a known lifetime (5 minutes, or 1 hour on top).
        let anthropic = id.starts_with("anthropic/");
        let write_5m = rate("input_cache_write");
        let write_1h = rate("input_cache_write_1h");
        if !anthropic && (write_5m.is_some() || write_1h.is_some()) {
            report.cache_write_not_mapped += 1;
        }
        let base = Rates {
            input: Some(input),
            output: Some(output),
            cache_read: rate("input_cache_read"),
            cache_write_5m: write_5m.filter(|_| anthropic),
            cache_write_1h: write_1h.filter(|_| anthropic),
        };
        let mut tiers = Vec::new();
        let mut usable = true;
        for over in pricing
            .get("overrides")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let timed = ["utc_start", "utc_end", "utc_days"]
                .iter()
                .any(|k| over.get(k).is_some());
            let min = over.get("min_prompt_tokens").and_then(Value::as_u64);
            let (false, Some(min)) = (timed, min) else {
                usable = false;
                break;
            };
            let r = |key: &str| number(over.get(key)).map(per_million);
            let own = Rates {
                input: r("prompt"),
                output: r("completion"),
                cache_read: r("input_cache_read"),
                cache_write_5m: r("input_cache_write").filter(|_| anthropic),
                cache_write_1h: r("input_cache_write_1h").filter(|_| anthropic),
            };
            // The source says "strictly more than `min` prompt tokens"; the snapshot says "at
            // least", hence one more.
            tiers.push(Tier {
                min_prompt_tokens: min + 1,
                rates: Rates {
                    input: own.input.or(base.input),
                    output: own.output.or(base.output),
                    cache_read: own.cache_read.or(base.cache_read),
                    cache_write_5m: own.cache_write_5m.or(base.cache_write_5m),
                    cache_write_1h: own.cache_write_1h.or(base.cache_write_1h),
                },
            });
        }
        if !usable {
            skip(
                &mut report,
                "price depends on the time of day or has no prompt-size condition",
            );
            continue;
        }
        tiers.sort_by_key(|t| t.min_prompt_tokens);
        let draft = Draft { rates: base, tiers };
        found.entry(name.clone()).or_default().push(finish(
            name,
            draft,
            "openrouter_api",
            "aggregator",
            options,
        ));
    }
    let mut entries = Vec::new();
    for (_, mut list) in found {
        if list.len() == 1 {
            entries.extend(list.pop());
        } else {
            *report
                .skipped
                .entry("several ids give the same model name".to_owned())
                .or_default() += list.len() as u64;
        }
    }
    report.entries = entries.len();
    Ok((entries, report))
}

fn import_litellm(
    text: &str,
    options: &ImportOptions,
) -> Result<(Vec<Entry>, ImportReport), String> {
    let value: Value = serde_json::from_str(text).map_err(|e| format!("not valid JSON: {e}"))?;
    let map = value
        .as_object()
        .ok_or("this is not a LiteLLM price file: the top level is not an object")?;
    let mut report = ImportReport::default();
    let mut entries = Vec::new();
    for (name, spec) in map {
        if name == "sample_spec" {
            continue;
        }
        if name.contains('/') {
            skip(
                &mut report,
                "provider-prefixed key (a route, not a model name in the logs)",
            );
            continue;
        }
        let Some(spec) = spec.as_object() else {
            skip(&mut report, "not an object");
            continue;
        };
        let rate = |key: &str| number(spec.get(key)).map(per_million);
        let (Some(input), Some(output)) =
            (rate("input_cost_per_token"), rate("output_cost_per_token"))
        else {
            skip(&mut report, "no input or output price per token");
            continue;
        };
        let anthropic = spec.get("litellm_provider").and_then(Value::as_str) == Some("anthropic");
        let write_5m = rate("cache_creation_input_token_cost");
        let write_1h = rate("cache_creation_input_token_cost_above_1hr");
        if !anthropic && (write_5m.is_some() || write_1h.is_some()) {
            report.cache_write_not_mapped += 1;
        }
        let base = Rates {
            input: Some(input),
            output: Some(output),
            cache_read: rate("cache_read_input_token_cost"),
            cache_write_5m: write_5m.filter(|_| anthropic),
            cache_write_1h: write_1h.filter(|_| anthropic),
        };
        // `<key>_above_<N>k_tokens`: the price for prompts above N thousand tokens.
        let mut tiers: BTreeMap<u64, Rates> = BTreeMap::new();
        for (key, v) in spec {
            let Some((base_key, tail)) = key.rsplit_once("_above_") else {
                continue;
            };
            let Some(thousands) = tail
                .strip_suffix("k_tokens")
                .and_then(|n| n.parse::<u64>().ok())
            else {
                continue;
            };
            let Some(price) = number(Some(v)).map(per_million) else {
                continue;
            };
            let tier = tiers
                .entry(thousands * 1000 + 1)
                .or_insert_with(|| base.clone());
            match base_key {
                "input_cost_per_token" => tier.input = Some(price),
                "output_cost_per_token" => tier.output = Some(price),
                "cache_read_input_token_cost" => tier.cache_read = Some(price),
                "cache_creation_input_token_cost" if anthropic => tier.cache_write_5m = Some(price),
                _ => {}
            }
        }
        let tiers = tiers
            .into_iter()
            .map(|(min_prompt_tokens, rates)| Tier {
                min_prompt_tokens,
                rates,
            })
            .collect();
        entries.push(finish(
            name.clone(),
            Draft { rates: base, tiers },
            "litellm_json",
            "aggregator",
            options,
        ));
    }
    report.entries = entries.len();
    Ok((entries, report))
}

/// Turns a model list or price file into the body of a snapshot.
pub fn import(
    format: Format,
    text: &str,
    options: &ImportOptions,
) -> Result<(Body, ImportReport), String> {
    let (mut entries, report) = match format {
        Format::OpenRouter => import_openrouter(text, options)?,
        Format::LiteLlm => import_litellm(text, options)?,
    };
    entries.sort_by(|a, b| a.model.cmp(&b.model));
    if entries.is_empty() {
        return Err("no model with a price could be taken from the file".to_owned());
    }
    let default_source = match format {
        Format::OpenRouter => "OpenRouter model list (file)",
        Format::LiteLlm => "LiteLLM price file (file)",
    };
    let body = Body {
        schema_version: SCHEMA_VERSION,
        retrieved_at: options.retrieved_at.clone(),
        source: options
            .source
            .clone()
            .unwrap_or_else(|| default_source.to_owned()),
        currency: "USD".to_owned(),
        fx: options.fx.clone(),
        entries,
    };
    validate(&body)?;
    Ok((body, report))
}

/// One difference between two snapshots.
#[derive(Debug, Serialize, PartialEq)]
pub struct Change {
    /// `model`, or `model@valid_from..valid_to` for an entry with a window.
    pub entry: String,
    /// The field that differs, e.g. `rates.input`; `(entry)` for an entry only one side has.
    pub field: String,
    pub from: Value,
    pub to: Value,
}

#[derive(Debug, Serialize)]
pub struct Side {
    pub snapshot_id: String,
    pub sha256: String,
}

#[derive(Debug, Serialize)]
pub struct Diff {
    pub a: Side,
    pub b: Side,
    pub identical: bool,
    pub changes: Vec<Change>,
}

fn entry_key(e: &Entry) -> String {
    match (&e.valid_from, &e.valid_to) {
        (None, None) => e.model.clone(),
        (f, t) => format!(
            "{}@{}..{}",
            e.model,
            f.as_deref().unwrap_or(""),
            t.as_deref().unwrap_or("")
        ),
    }
}

fn diff_values(entry: &str, path: &str, a: &Value, b: &Value, out: &mut Vec<Change>) {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            let keys: BTreeSet<&String> = x.keys().chain(y.keys()).collect();
            for k in keys {
                let next = if path.is_empty() {
                    k.clone()
                } else {
                    format!("{path}.{k}")
                };
                diff_values(
                    entry,
                    &next,
                    x.get(k).unwrap_or(&Value::Null),
                    y.get(k).unwrap_or(&Value::Null),
                    out,
                );
            }
        }
        _ if a != b => out.push(Change {
            entry: entry.to_owned(),
            field: path.to_owned(),
            from: a.clone(),
            to: b.clone(),
        }),
        _ => {}
    }
}

/// What differs between two snapshots, both named by id and hash.
pub fn diff(a: &Snapshot, b: &Snapshot) -> Diff {
    let mut changes = Vec::new();
    let top = |s: &Snapshot| {
        let mut v = body_value(&s.body);
        if let Some(map) = v.as_object_mut() {
            map.remove("entries");
        }
        v
    };
    diff_values("(snapshot)", "", &top(a), &top(b), &mut changes);
    let index = |s: &Snapshot| -> BTreeMap<String, Value> {
        s.body
            .entries
            .iter()
            .map(|e| {
                (
                    entry_key(e),
                    serde_json::to_value(e).expect("an entry serialises"),
                )
            })
            .collect()
    };
    let (ia, ib) = (index(a), index(b));
    let keys: BTreeSet<&String> = ia.keys().chain(ib.keys()).collect();
    for key in keys {
        match (ia.get(key), ib.get(key)) {
            (Some(x), Some(y)) => diff_values(key, "", x, y, &mut changes),
            (x, y) => changes.push(Change {
                entry: key.clone(),
                field: "(entry)".to_owned(),
                from: x.map_or(Value::Null, |_| Value::String("present".into())),
                to: y.map_or(Value::Null, |_| Value::String("present".into())),
            }),
        }
    }
    Diff {
        a: Side {
            snapshot_id: a.snapshot_id.clone(),
            sha256: a.sha256.clone(),
        },
        b: Side {
            snapshot_id: b.snapshot_id.clone(),
            sha256: b.sha256.clone(),
        },
        identical: a.sha256 == b.sha256,
        changes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options() -> ImportOptions {
        ImportOptions {
            retrieved_at: "2026-12-14".into(),
            source: None,
            source_url: Some("https://example.invalid/models".into()),
            fx: None,
        }
    }

    const OPENROUTER: &str = r#"{"data":[
      {"id":"anthropic/claude-opus-5.5","pricing":{"prompt":"0.000005","completion":"0.000025",
        "input_cache_read":"0.0000005","input_cache_write":"0.00000625","input_cache_write_1h":"0.00001"}},
      {"id":"anthropic/claude-haiku-5.5","pricing":{"prompt":"0.000001","completion":"0.000005",
        "input_cache_read":"0.0000001","overrides":[{"min_prompt_tokens":99999,"prompt":"0.000005","completion":"0.000025"}]}},
      {"id":"openai/gpt-5.6","pricing":{"prompt":"0.000002","completion":"0.00001","input_cache_read":"0.0000002","input_cache_write":"0.0000025"}},
      {"id":"anthropic/claude-opus-5.5:batch","pricing":{"prompt":"0.0000025","completion":"0.0000125"}},
      {"id":"openrouter/auto","pricing":{"prompt":"-1","completion":"-1"}},
      {"id":"deepseek/deepseek-v4","pricing":{"prompt":"0.000001","completion":"0.000002",
        "overrides":[{"utc_start":30,"utc_end":1630,"prompt":"0.000002"}]}},
      {"id":"x/twin","pricing":{"prompt":"0.000001","completion":"0.000002"}},
      {"id":"y/twin","pricing":{"prompt":"0.000003","completion":"0.000004"}}
    ]}"#;

    #[test]
    fn sha256_matches_the_standard_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        // More than one 64-byte block.
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn openrouter_import_maps_names_tiers_and_leaves_out_what_it_cannot_price_right() {
        let (body, report) = import(Format::OpenRouter, OPENROUTER, &options()).unwrap();
        let names: Vec<&str> = body.entries.iter().map(|e| e.model.as_str()).collect();
        assert_eq!(names, ["claude-haiku-5-5", "claude-opus-5-5", "gpt-5.6"]);
        let opus = &body.entries[1];
        assert_eq!(opus.rates.input, Some(5.0));
        assert_eq!(opus.rates.cache_read, Some(0.5));
        assert_eq!(opus.rates.cache_write_5m, Some(6.25));
        assert_eq!(opus.rates.cache_write_1h, Some(10.0));
        assert_eq!(
            (opus.origin.as_str(), opus.quality.as_str()),
            ("openrouter_api", "aggregator")
        );
        // "More than 99,999" is "at least 100,000"; omitted rates are the base rates.
        let haiku = &body.entries[0];
        assert_eq!(haiku.tiers[0].min_prompt_tokens, 100_000);
        assert_eq!(haiku.tiers[0].rates.input, Some(5.0));
        assert_eq!(haiku.tiers[0].rates.cache_read, Some(0.1));
        // A cache write without a known lifetime is not taken.
        assert_eq!(body.entries[2].rates.cache_write_5m, None);
        assert_eq!(report.cache_write_not_mapped, 1);
        assert_eq!(report.skipped.values().sum::<u64>(), 5);
        assert_eq!(report.skipped["several ids give the same model name"], 2);
        assert!(body.fx.is_none() && body.currency == "USD");
    }

    #[test]
    fn litellm_import_reads_cache_lifetimes_and_tiers() {
        let text = r#"{"sample_spec":{"x":1},
          "claude-sonnet-5":{"litellm_provider":"anthropic","input_cost_per_token":3e-06,"output_cost_per_token":1.5e-05,
             "cache_read_input_token_cost":3e-07,"cache_creation_input_token_cost":3.75e-06,
             "cache_creation_input_token_cost_above_1hr":6e-06,
             "input_cost_per_token_above_200k_tokens":6e-06,"output_cost_per_token_above_200k_tokens":2.25e-05},
          "text-embedding":{"input_cost_per_token":1e-07},
          "bedrock/foo":{"input_cost_per_token":1e-07,"output_cost_per_token":1e-07}}"#;
        let (body, report) = import(Format::LiteLlm, text, &options()).unwrap();
        assert_eq!(body.entries.len(), 1);
        let e = &body.entries[0];
        assert_eq!(e.rates.cache_write_1h, Some(6.0));
        assert_eq!(e.tiers[0].min_prompt_tokens, 200_001);
        assert_eq!(e.tiers[0].rates.input, Some(6.0));
        assert_eq!(e.tiers[0].rates.cache_read, Some(0.3));
        assert_eq!(report.skipped.values().sum::<u64>(), 2);
        assert!(import(Format::LiteLlm, "[1]", &options()).is_err());
        assert!(import(Format::OpenRouter, "{}", &options()).is_err());
    }

    fn sealed(input: f64) -> Snapshot {
        let text = OPENROUTER.replace(
            "0.000005\",\"completion\":\"0.000025\"",
            &format!("{}\",\"completion\":\"0.000025\"", input / 1e6),
        );
        let (body, _) = import(Format::OpenRouter, &text, &options()).unwrap();
        Snapshot::seal(body, "2026-12-14T10:00:00Z".into()).unwrap()
    }

    #[test]
    fn the_hash_covers_the_prices_and_not_the_creation_time() {
        let a = sealed(5.0);
        let again = Snapshot::seal(a.body.clone(), "2027-01-01T00:00:00Z".into()).unwrap();
        assert_eq!(a.snapshot_id, again.snapshot_id);
        assert_eq!(a.sha256, again.sha256);
        // One price changes: another id.
        let b = sealed(5.5);
        assert_ne!(a.snapshot_id, b.snapshot_id);
        assert_eq!(a.snapshot_id.len(), ID_LENGTH);
        // The file reads back to the same snapshot and byte for byte.
        let back = Snapshot::parse(&a.to_json()).unwrap();
        assert_eq!(back, a);
        assert_eq!(back.to_json(), a.to_json());
        // A changed file is refused.
        let edited = a.to_json().replace("\"input\": 5.0", "\"input\": 4.0");
        assert_ne!(edited, a.to_json());
        assert!(
            Snapshot::parse(&edited)
                .unwrap_err()
                .contains("does not match its hash")
        );
    }

    #[test]
    fn diff_names_both_hashes_and_the_changed_price() {
        let (a, b) = (sealed(5.0), sealed(5.5));
        let d = diff(&a, &b);
        assert_eq!(
            (d.a.sha256.as_str(), d.b.sha256.as_str()),
            (a.sha256.as_str(), b.sha256.as_str())
        );
        assert!(!d.identical);
        let change = d.changes.iter().find(|c| c.field == "rates.input").unwrap();
        assert_eq!(change.entry, "claude-opus-5-5");
        assert_eq!(
            (change.from.as_f64(), change.to.as_f64()),
            (Some(5.0), Some(5.5))
        );
        let same = diff(&a, &a);
        assert!(same.identical && same.changes.is_empty());
    }

    #[test]
    fn a_hand_written_snapshot_is_checked_and_overlaps_are_refused() {
        let text = r#"{"schema_version":1,"retrieved_at":"2026-12-01","source":"my notes","currency":"EUR","fx":null,
          "entries":[{"model":"m","origin":"manual","quality":"assumed","retrieved_at":"2026-12-01",
            "valid_from":"2026-01-01","valid_to":"2026-06-30","rates":{"input":1.0,"output":2.0}},
            {"model":"m","origin":"manual","quality":"assumed","retrieved_at":"2026-12-01",
            "valid_from":"2026-07-01","valid_to":null,"rates":{"input":2.0,"output":4.0}}]}"#;
        let body = parse_draft(text).unwrap();
        assert_eq!(body.entries.len(), 2);
        assert!(Snapshot::seal(body, "t".into()).is_ok());
        let overlap = text.replace(
            "\"valid_from\":\"2026-07-01\"",
            "\"valid_from\":\"2026-06-30\"",
        );
        assert!(parse_draft(&overlap).unwrap_err().contains("overlap"));
        assert!(parse_draft(&text.replace("\"origin\":\"manual\"", "\"origin\":\"x\"")).is_err());
        assert!(
            parse_draft(&text.replace("\"currency\":\"EUR\"", "\"currency\":\"USD\",\"extra\":1"))
                .is_err()
        );
    }

    #[test]
    fn fx_must_turn_the_snapshot_currency_into_eur() {
        let (mut body, _) = import(Format::OpenRouter, OPENROUTER, &options()).unwrap();
        body.fx = Some(Fx {
            from: "USD".into(),
            to: "EUR".into(),
            rate: 0.9,
            date: "2026-12-14".into(),
            source: "my bank".into(),
            kind: "user".into(),
        });
        assert!(validate(&body).is_ok());
        assert_eq!(
            Snapshot::seal(body.clone(), "t".into())
                .unwrap()
                .book()
                .eur_factor(),
            Some(0.9)
        );
        body.fx.as_mut().unwrap().from = "GBP".into();
        assert!(validate(&body).is_err());
    }
}
