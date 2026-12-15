---
title: Log formats
description: Which log fields agentmeter reads for Claude Code and Codex CLI, and what is assumed.
order: 2
---

Both formats are not documented officially and change between versions. Parsers skip unknown
fields and lines and count what could not be read.

## Claude Code

Location: `~/.claude/projects/<project>/<session>.jsonl`, sub-agents in `subagents/`.

- Assistant entries carry `usage` with fresh input, output, cache reads and cache writes.
- The same response can appear more than once, so entries are deduplicated by message id and
  request id.
- Compactions are `system` entries with `compactMetadata` (trigger and tokens before).
- Entries marked as sidechain belong to a sub-agent. With `--subagents`, the folder name before
  `subagents/` is the agent's named parent; an agent log outside a session folder has none.
- `<agent>.meta.json` beside an agent's log: `agentType` (`Explore`, `general-purpose`, custom
  names), `spawnDepth`, for an agent another agent started `parentAgentId`, and `model`, the model
  named when the agent was started (an alias such as `sonnet`, a full id, `inherit`, or absent). The
  format is not documented by Claude Code. Only these four are read; the file's `description` is
  skipped. The meta file's parent is used when that agent's
  log was read, else the session folder stays the parent. Checked on one author's logs on
  2026-12-14 (3,581 meta files, Claude Code 2.1.3xx): `agentType` in all, `parentAgentId` in the
  143 of depth 2, each naming a log that exists.
- `usage.output_tokens_details.thinking_tokens` is the part of `output_tokens` spent thinking;
  present on nearly all lines of recent versions, absent on older ones (then no share is shown).
- `diagnostics.cache_miss_reason` on some responses (about 1 %): `type` (`messages_changed`,
  `model_changed`, `system_changed`, `tools_changed`, `previous_message_not_found`,
  `unavailable`) and sometimes `cache_missed_input_tokens`. Kept with the log's own labels in the
  JSON (`data_quality.cache_miss_reasons`); `cache-rebuild` lists them next to a rebuild's cause
  without changing it.
- `usage.speed` (`standard`), `usage.inference_geo` (`global`, `not_available`) and
  `usage.server_tool_use.web_search_requests` are read and counted per request, as the log writes
  them; `--budget` applies a price modifier for `speed` or `inference_geo` only where the price
  snapshot names one for that label (`web_search_requests` is not priced). Checked on one author's logs on 2026-12-14 (781,894 usage
  lines): `speed` and `inference_geo` on about 90 %, only `standard` and `global` or
  `not_available`; `web_search_requests` always 0. Fast mode and regional inference therefore have
  not been seen in a real log, and what their values look like there is not verified. The text
  lists the labels only when one other than these occurs; the JSON always holds them.
- `cost-state` entries (`type: "cost-state"`, no timestamp): `sessionId`, `totalCostUSD`,
  `hasUnknownModelCost` and `modelUsage.<model>` with token counts and `costUSD`. Only the cost
  per model and the flag are read. The values are cumulative for the session: on the same logs
  (2,004 entries in 1,053 files, one session per file, one to 31 entries per file) the total never
  fell between two entries, the last entry held the highest value, and `totalCostUSD` equalled the
  sum over the models in every entry. The last entry of a session is therefore its state; entries
  are never added up. Claude Code computes the value locally at list price, so it is an estimate of
  the tool, not a bill, and is shown apart from agentmeter's own figures.
- With `--tool-calls` only: `tool_use` blocks of assistant messages (id, name, file path or a
  hash of the command) and `tool_result` blocks of user messages (id, `is_error`, size of the
  text). Streaming copies and sub-agent replays repeat a call id and are merged.
- With `--skills` the same blocks are read, and for the tool `Skill` the `skill` field of the
  input is kept as the skill name (checked on one author's logs on 2026-11-09, current
  Claude Code 2.1.316: `{"skill":"name"}`, sometimes with `args`, which is not kept). Plugin skills are `plugin:skill`
  in Claude Code's own listing; no plugin skill call occurs in those logs, so the name a log
  shows for one is not verified. A skill the user starts with `/name` appears as a command tag
  in the prompt text, which is not read, so it is not counted.

### Read cache

Log files are read on several threads. What a read takes from each file (the metadata above:
ids, timestamps, models, token counts, session ids, working directory, entrypoint, version,
compaction sizes, `cost-state` figures, never prompt, response or tool text) is kept per log file
in `<data dir>/cache/claude/<hash of the log path>.json`, data dir as for captures. An entry is
used only while agentmeter's version, the log's path, length and modification time match;
otherwise the log is read again and the entry rewritten, and entries of logs that no longer exist
are removed after a read. A damaged entry is read again, never an error, and the result is the
same with or without the cache. `.meta.json` files are always read afresh. `--tool-calls` and
`--skills` read every log afresh and neither use nor write the cache; `--no-cache` does the same
for any report. Deleting the directory is safe. The logs are only read; Codex logs are not cached.

## Codex CLI

Location: `~/.codex/sessions/` and `~/.codex/archived_sessions/`.

- `token_count` events carry cumulative totals and the last call, plus the model's context
  window.
- `reasoning_output_tokens` is the reasoning part of `output_tokens`; it is shown as the thinking
  share where the event carries it.
- `rate_limits` of the same events: `primary` and `secondary` windows (`used_percent`,
  `window_minutes` 300 and 10080 on the checked logs, `resets_at` in seconds) per `limit_id`, and
  `rate_limit_reached_type`. The share is the provider's own figure for the plan, not tokens.
  Readings that repeat the previous one are kept once; credit and plan fields are not read. A
  reading with a reached label but no windows (seen 7 times on the checked logs) is not used.
- Input includes cached input; output includes reasoning. Checked on one author's rollouts
  (3,453 events, versions 0.130 to 0.165): `total_tokens` is always input plus output, and cached
  input is never larger than input.
- Repeated events with unchanged totals occur, so deltas of the cumulative total are used.
  Summing the last call instead would count them twice.
- Replayed parent history in sub-agent rollouts is not counted twice.
- With `--subagents`, a sub-agent's parent is the `parent_thread_id` of `source.subagent.thread_spawn`
  (read from the format as expected, not yet checked against a live log), else `forked_from_id`,
  else the first other thread id in a copied `session_meta`; the report names which one was used.
- Cache writes are read only where the field exists (newer versions) and carries a value above 0;
  otherwise they are "not measured", never zero. The log does not name a lifetime for them; internally
  they are filed under the 5 min write field, which is a placeholder, not a finding (OpenAI also
  knows longer retention).
- Compactions appear as `compacted` entries with a response id. The trigger and the size after
  compaction are not logged, so rules that need them report "not measurable".
- Older rollouts have no `token_count` events and are reported as files without usage.
- Compressed rollouts (`.jsonl.zst`) are read as a stream; damaged files are counted and reported.
- With `--tool-calls` only: `response_item` entries of type `function_call`, `custom_tool_call`
  and their `*_output` by `call_id`: tool name and the size of the output. The arguments of
  current tools are free-form scripts, so no file or command is read from them.
- The version in `session_meta` is shown but not used to pick a format, because a resumed session
  keeps the original value.

## Alternative source

Both agents can export OpenTelemetry data, which is the only documented and stable interface.
Reading it is a possible later addition.
