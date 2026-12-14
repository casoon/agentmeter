//! Weakly typed first stage: only the fields the second stage needs, everything else ignored.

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
    #[serde(rename = "sessionId", default)]
    pub session_id: Option<String>,
    #[serde(rename = "requestId", default)]
    pub request_id: Option<String>,
    #[serde(rename = "isSidechain", default)]
    pub is_sidechain: Option<bool>,
    #[serde(default)]
    pub uuid: Option<String>,
    #[serde(rename = "parentUuid", default)]
    pub parent_uuid: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub entrypoint: Option<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    /// Kept unparsed; message content is never looked at, and only assistant lines are opened.
    #[serde(default, borrow)]
    pub message: Option<&'a RawValue>,
    #[serde(rename = "compactMetadata", default, borrow)]
    pub compact_metadata: Option<&'a RawValue>,
    /// Structured result of a tool call on a user line; only the run figures of an agent are read.
    #[serde(rename = "toolUseResult", default, borrow)]
    pub tool_use_result: Option<&'a RawValue>,
    #[serde(default, borrow)]
    pub attachment: Option<&'a RawValue>,
    /// `cost-state` lines: the tool's own cost per model, cumulative over the session.
    #[serde(rename = "modelUsage", default)]
    pub model_usage: Option<HashMap<String, RawModelCost>>,
    #[serde(rename = "hasUnknownModelCost", default)]
    pub has_unknown_model_cost: Option<bool>,
    /// `cost-state` lines: when the process whose usage the entry counts started (ms since the
    /// epoch). Kept loose, since other entry types may use the name differently.
    #[serde(rename = "startTime", default)]
    pub start_time: Option<serde_json::Value>,
}

/// One model's entry of a `cost-state` line: the cost and the tokens it was computed from.
#[derive(Deserialize)]
pub struct RawModelCost {
    #[serde(rename = "costUSD", default)]
    pub cost_usd: Option<f64>,
    #[serde(rename = "inputTokens", default)]
    pub input: Option<u64>,
    #[serde(rename = "outputTokens", default)]
    pub output: Option<u64>,
    #[serde(rename = "cacheReadInputTokens", default)]
    pub cache_read: Option<u64>,
    #[serde(rename = "cacheCreationInputTokens", default)]
    pub cache_creation: Option<u64>,
    #[serde(rename = "cacheCreationEphemeral5mInputTokens", default)]
    pub cache_creation_5m: Option<u64>,
    #[serde(rename = "cacheCreationEphemeral1hInputTokens", default)]
    pub cache_creation_1h: Option<u64>,
}

/// The run figures in the result of a delegated agent that ran in the foreground.
#[derive(Deserialize)]
pub struct RawAgentResult {
    #[serde(rename = "agentId", default)]
    pub agent_id: Option<String>,
    #[serde(rename = "totalDurationMs", default)]
    pub total_duration_ms: Option<u64>,
}

/// An attachment line; of interest is the notice that a background agent finished.
#[derive(Deserialize)]
pub struct RawAttachment<'a> {
    #[serde(rename = "type", default)]
    pub kind: Option<String>,
    #[serde(rename = "commandMode", default)]
    pub command_mode: Option<String>,
    #[serde(default)]
    pub timestamp: Option<String>,
    #[serde(default)]
    pub usage: Option<RawRunUsage>,
    /// The notice text, kept unparsed; only the task id in it is looked for, and only when tool
    /// calls are read.
    #[serde(default, borrow)]
    pub prompt: Option<&'a RawValue>,
}

#[derive(Deserialize)]
pub struct RawRunUsage {
    #[serde(rename = "durationMs", default)]
    pub duration_ms: Option<u64>,
}

#[derive(Deserialize)]
pub struct RawMessage {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub usage: Option<RawUsage>,
    #[serde(default)]
    pub diagnostics: Option<RawDiagnostics>,
}

/// `diagnostics` of a response; only the reason of a cache miss is read.
#[derive(Deserialize)]
pub struct RawDiagnostics {
    #[serde(default)]
    pub cache_miss_reason: Option<RawCacheMiss>,
}

#[derive(Deserialize)]
pub struct RawCacheMiss {
    #[serde(rename = "type", default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub cache_missed_input_tokens: Option<u64>,
}

/// `<agent>.meta.json` beside an agent's log. Only these four fields are read; the file's
/// `description` and the rest are skipped unread.
#[derive(Deserialize)]
pub struct RawAgentMeta {
    #[serde(rename = "agentType", default)]
    pub agent_type: Option<String>,
    #[serde(rename = "spawnDepth", default)]
    pub spawn_depth: Option<u64>,
    #[serde(rename = "parentAgentId", default)]
    pub parent_agent_id: Option<String>,
    /// The model named when the agent was started; kept as a JSON value so that a file of another
    /// shape does not hide the other fields.
    #[serde(default)]
    pub model: Option<serde_json::Value>,
}

#[derive(Deserialize)]
pub struct RawUsage {
    #[serde(default)]
    pub input_tokens: Option<u64>,
    #[serde(default)]
    pub output_tokens: Option<u64>,
    #[serde(default)]
    pub cache_read_input_tokens: Option<u64>,
    #[serde(default)]
    pub cache_creation_input_tokens: Option<u64>,
    #[serde(default)]
    pub cache_creation: Option<RawCacheCreation>,
    #[serde(default)]
    pub output_tokens_details: Option<RawOutputDetails>,
    #[serde(default)]
    pub speed: Option<String>,
    #[serde(default)]
    pub inference_geo: Option<String>,
    #[serde(default)]
    pub server_tool_use: Option<RawServerToolUse>,
    /// Every other field, by name only.
    #[serde(flatten)]
    pub rest: HashMap<String, IgnoredAny>,
}

#[derive(Deserialize)]
pub struct RawServerToolUse {
    #[serde(default)]
    pub web_search_requests: Option<u64>,
}

#[derive(Deserialize)]
pub struct RawCacheCreation {
    #[serde(rename = "ephemeral_5m_input_tokens", default)]
    pub five_minutes: Option<u64>,
    #[serde(rename = "ephemeral_1h_input_tokens", default)]
    pub one_hour: Option<u64>,
}

#[derive(Deserialize)]
pub struct RawOutputDetails {
    #[serde(default)]
    pub thinking_tokens: Option<u64>,
}

#[derive(Deserialize)]
pub struct RawCompact {
    #[serde(default)]
    pub trigger: Option<String>,
    #[serde(rename = "preTokens", default)]
    pub pre_tokens: Option<u64>,
    #[serde(rename = "postTokens", default)]
    pub post_tokens: Option<u64>,
}

/// Message content, opened only for `--tool-calls`.
#[derive(Deserialize)]
pub struct RawToolMessage {
    #[serde(default)]
    pub content: ToolContent,
}

/// A message's content is a string (plain text) or a list of blocks.
#[derive(Deserialize, Default)]
#[serde(untagged)]
pub enum ToolContent {
    Blocks(Vec<RawBlock>),
    #[default]
    Other,
}

#[derive(Deserialize)]
pub struct RawBlock {
    #[serde(rename = "type", default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    /// Parameters of a call; held in memory only while the line is read.
    #[serde(default)]
    pub input: Option<serde_json::Map<String, serde_json::Value>>,
    #[serde(default)]
    pub tool_use_id: Option<String>,
    #[serde(default)]
    pub is_error: Option<bool>,
    #[serde(default)]
    pub content: Option<ResultContent>,
}

/// A result's content: text or a list of blocks.
#[derive(Deserialize)]
#[serde(untagged)]
pub enum ResultContent {
    Text(String),
    Blocks(Vec<ResultBlock>),
    Other(IgnoredAny),
}

#[derive(Deserialize)]
pub struct ResultBlock {
    #[serde(default)]
    pub text: Option<String>,
}

impl ResultContent {
    /// Bytes of the text; images and other blocks add nothing.
    pub fn text_bytes(&self) -> u64 {
        match self {
            ResultContent::Other(_) => 0,
            ResultContent::Text(t) => t.len() as u64,
            ResultContent::Blocks(b) => b
                .iter()
                .map(|b| b.text.as_deref().map_or(0, str::len) as u64)
                .sum(),
        }
    }
}
