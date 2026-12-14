//! Weakly typed first stage for Codex rollout lines.

use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::value::RawValue;
use std::collections::HashMap;

#[derive(Deserialize)]
pub struct RawLine<'a> {
    #[serde(rename = "type", default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub timestamp: Option<String>,
    #[serde(default)]
    pub ordinal: Option<u64>,
    /// Kept unparsed; only the payloads that carry usage or session facts are opened.
    #[serde(default, borrow)]
    pub payload: Option<&'a RawValue>,
}

#[derive(Deserialize)]
pub struct RawMeta {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub cli_version: Option<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub thread_source: Option<String>,
    #[serde(default)]
    pub forked_from_id: Option<String>,
    #[serde(default)]
    pub originator: Option<String>,
    /// A string for most sessions; for a sub-agent an object that names the parent thread.
    #[serde(default)]
    pub source: Option<serde_json::Value>,
}

#[derive(Deserialize)]
pub struct RawTurnContext {
    #[serde(default)]
    pub model: Option<String>,
}

#[derive(Deserialize)]
pub struct RawEvent {
    #[serde(rename = "type", default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub info: Option<RawInfo>,
    #[serde(default)]
    pub rate_limits: Option<RawRateLimits>,
}

/// The provider's rate-limit state in a `token_count` event; credit and plan fields are not read.
#[derive(Deserialize)]
pub struct RawRateLimits {
    #[serde(default)]
    pub limit_id: Option<String>,
    #[serde(default)]
    pub primary: Option<RawLimitWindow>,
    #[serde(default)]
    pub secondary: Option<RawLimitWindow>,
    #[serde(default)]
    pub rate_limit_reached_type: Option<String>,
}

#[derive(Deserialize)]
pub struct RawLimitWindow {
    #[serde(default)]
    pub used_percent: Option<f64>,
    #[serde(default)]
    pub window_minutes: Option<u64>,
    /// Seconds since the Unix epoch.
    #[serde(default)]
    pub resets_at: Option<i64>,
}

#[derive(Deserialize)]
pub struct RawInfo {
    #[serde(default)]
    pub total_token_usage: Option<RawTokens>,
    #[serde(default)]
    pub last_token_usage: Option<RawTokens>,
    #[serde(default)]
    pub model_context_window: Option<u64>,
}

#[derive(Deserialize, Default)]
pub struct RawTokens {
    #[serde(default)]
    pub input_tokens: Option<u64>,
    #[serde(default)]
    pub cached_input_tokens: Option<u64>,
    #[serde(default)]
    pub cache_write_input_tokens: Option<u64>,
    #[serde(default)]
    pub output_tokens: Option<u64>,
    #[serde(default)]
    pub reasoning_output_tokens: Option<u64>,
    /// Every other field, by name only (`total_tokens` is known).
    #[serde(flatten)]
    pub rest: HashMap<String, IgnoredAny>,
}

#[derive(Deserialize)]
pub struct RawCompacted {
    #[serde(default)]
    pub compaction_response_id: Option<String>,
}

/// A `response_item` payload, opened only for `--tool-calls`: calls and their outputs by id.
#[derive(Deserialize)]
pub struct RawItem {
    #[serde(rename = "type", default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub call_id: Option<String>,
    #[serde(default)]
    pub output: Option<RawOutput>,
}

/// An output is text or a list of text parts.
#[derive(Deserialize)]
#[serde(untagged)]
pub enum RawOutput {
    Text(String),
    Parts(Vec<RawPart>),
    Other(IgnoredAny),
}

#[derive(Deserialize)]
pub struct RawPart {
    #[serde(default)]
    pub text: Option<String>,
}

impl RawOutput {
    pub fn text_bytes(&self) -> u64 {
        match self {
            RawOutput::Text(t) => t.len() as u64,
            RawOutput::Parts(p) => p
                .iter()
                .map(|p| p.text.as_deref().map_or(0, str::len) as u64)
                .sum(),
            RawOutput::Other(_) => 0,
        }
    }
}
