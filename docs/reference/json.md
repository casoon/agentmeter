---
title: JSON output
description: The layout of `--json`, field by field, with the schema version.
order: 3
---

`agentmeter --json` prints one JSON object. Its layout is versioned: `schema_version` is `1` and
changes whenever a field is renamed, removed or changes meaning. New fields may be added without a
new version, so readers should ignore fields they do not know. Every change to the layout is an
entry in the changelog.

Times are ISO 8601 in UTC. Token counts are integers. Percentages are numbers from 0 to 100.
A field that does not apply is `null`, never left out. Only the sections selected by flags
(`--summary`, `--sessions`, `--projects`, `--findings`) are present; `data_quality` always is.

Each heading below is the path of an object in the output (`[]` is one element of an array); the
list under it names every field of that object. The tests compare these lists with the real output.

### `root`

- `schema_version` — layout version of this document.
- `sources` — one entry per source that has logs (`--tool` limits them); each is reported on its own.
- `actuals` — only with `--actuals`: paid amounts from your files against the reconstruction, over all sources together (below).

### `sources[]`

- `tool` — `claude` or `codex`.
- `period` — the selected period in words, such as `last 7 days` or `all logs`.
- `project` — the `--project` filter, or `null`.
- `data_quality` — what was read and what could not be used.
- `summary` — totals; only with `--summary`.
- `sessions` — sessions by input; only with `--sessions`.
- `projects` — projects by input; only with `--projects`.
- `verdict` — only with `--findings`: `no_data` (nothing to analyse), `none` (every rule that could be measured found nothing) or `findings`.
- `findings` — only with `--findings`: the diagnoses of the rules with status `observed`.
- `rules` — only with `--findings`: the status of every rule, once each.
- `probe` — only with `--probe` and only for `claude`: what Claude Code's `/context` reported.
- `transitions` — only with `--transitions`: starts, resumes and forks, compactions and pauses with the context around them.
- `compare` — only with `--compare`: two periods side by side with change and denominators.
- `subagents` — only with `--subagents`: direct and delegated usage per session, overlapping runs and shared files.
- `compaction_causes` — only with `--compaction-causes` or `--compaction-settings`: compactions by project, model and session with hints at the lever, and with the second flag today's auto-compact setting.
- `before_after` — only with `--changed-on`: the period before a change date next to the period since it.
- `tool_calls` — only with `--tool-calls`: repeated reads, repeated failures and large outputs, from tool calls and results.
- `instructions` — only with `--instructions <dir>`: the instruction files that apply to that directory for this agent.
- `skills` — only with `--skills`: installed skills called and not observed in the period, with the size of their entries in the session-start skill list.
- `retention` — only with `--retention`: how long the agent keeps transcripts (Claude Code `cleanupPeriodDays`) and whether the oldest request is close to it.
- `budget` — only with `--budget`: the month's usage priced with your own price table, as an estimate (below).
- `economics` — only with `--economics`: cost per token class, plan history and list-price equivalent, break-even with range, cache what-if, model-switch cost and the reconciliation with the tool's own cost estimate (below).
- `scenario` — only with `--scenario`: price scenarios on the month's historical tokens, not evidence of performance (below).
- `ai_report` — only with `--ai-report`: the compact diagnosis report for an AI reader (below).
- `tasks` — only with `--tasks`: per marked task the requests of its project inside its window, and the comparison of variants (below). Experimental.

### `sources[].data_quality`

- `observed_from` — time of the first request in the logs, or `null`.
- `observed_to` — time of the last request in the logs, or `null`.
- `requests` — requests after merging duplicates, over the whole logs (not limited by `--since`).
- `gaps` — days without requests between the first and the last day with requests, over the whole logs; `null` when there is no request. Not an error: a pause and missing logs look the same, the report claims neither.
- `analysable` — `false` when there is no usage at all; then "no findings" would be misleading.
- `files` — log files read.
- `lines` — non-empty lines read.
- `skipped_lines` — lines that were not valid JSON or lacked a field a usage line needs.
- `files_without_usage` — files that held no usage.
- `unknown_types` — entry types the reader does not know, with line counts.
- `unknown_usage_fields` — usage fields the reader does not know, with line counts.
- `duplicates_merged` — repeated lines merged into one request.
- `replays_dropped` — sub-agent lines that replay a parent and were dropped.
- `requests_with_ttl_split` — usage lines with cache writes split by lifetime (Claude Code).
- `requests_flat_cache` — usage lines with only the flat cache-write total (Claude Code).
- `requests_without_model` — requests without a model name.
- `compactions_without_post_tokens` — compactions without the size after compaction.
- `compressed_files_read` — compressed log files (`.zst`) that were read.
- `compressed_files_unreadable` — compressed files that could not be decoded.
- `compressed_files_shadowed` — compressed files skipped because a plain copy exists.
- `cache_write_measured` — whether the source records cache writes; if not, rules that need them are not measurable.
- `cache_miss_reasons` — Claude Code: responses whose log names a reason for the missed cache (`diagnostics.cache_miss_reason`), by the log's own label with a count; empty when none does. The labels are not interpreted.
- `cost_state_entries` — Claude Code: `cost-state` lines read. Their totals are cumulative, so the count says how often the tool wrote its state, not how much it cost.
- `cost_state_sessions` — Claude Code: sessions with at least one `cost-state` line.
- `cost_state_sessions_unknown_model_cost` — Claude Code: sessions whose `cost-state` says the tool has no price for a model (`hasUnknownModelCost`); its estimate is then incomplete.
- `tool_estimated_cost` — Claude Code: the cost the tool itself wrote into the log, from the last `cost-state` of each session, or `null` when there is none. `label` is always `estimated by the tool`, `usd` the sum and `by_model` the same by the log's model name. The tool computes it locally at list price: an estimate, not a bill, never added to a figure agentmeter calculates.
- `request_speeds` — Claude Code: requests by `usage.speed` as the log writes it (`standard`, ...), with a count; requests without the field are not counted. `--budget` applies a price modifier for a value only where the price snapshot names one.
- `request_inference_geos` — Claude Code: requests by `usage.inference_geo` as the log writes it (`global`, `not_available`, ...), with a count. `--budget` applies a price modifier for a value only where the price snapshot names one.
- `web_search_requests` — Claude Code: web searches over all requests (`usage.server_tool_use.web_search_requests`). Counted only, not priced.
- `usage_delta_mismatches` — Codex: events whose change of the running total differs from the event's own value.
- `placeholder_version_entries` — entries with the placeholder version `0.0.0`.
- `first_version` — lowest agent version seen, or `null`.
- `last_version` — highest agent version seen, or `null`.

### `sources[].data_quality.gaps`

UTC calendar days from the first to the last day with a request. The days before the first and
after the last request are not part of it. `--check data-quality` does not look at it.

- `first_day` — the first day with a request.
- `last_day` — the last day with a request.
- `span_days` — days from `first_day` to `last_day`, both included.
- `active_days` — days in the span with at least one request.
- `gap_days` — days in the span without a request (`span_days` minus `active_days`); `0` with a `null` `longest_gap` and an empty `periods` when there is none, and also for a single day.
- `longest_gap` — the longest run of such days as `from`, `to` (both included) and `days`, the first one if several are equally long; `null` without gap.
- `periods` — every run of gap days in time order, each as `from`, `to` and `days`.

### `sources[].summary`

- `requests` — requests in the period.
- `sub_agent_requests` — of these, written by sub-agents.
- `sessions` — sessions with requests in the period.
- `projects` — projects with requests in the period.
- `input` — `fresh + cache_read + cache_write_5m + cache_write_1h`.
- `fresh` — input that was neither read from nor written to the cache.
- `cache_read` — input read from the cache.
- `cache_write_5m` — cache writes with the 5-minute lifetime (Codex: all writes, its lifetime is not logged).
- `cache_write_1h` — cache writes with the 1-hour lifetime.
- `output` — output tokens (Codex: including reasoning).
- `thinking` — the part of the output spent thinking, over the requests whose log records it (Claude Code `thinking_tokens`, Codex `reasoning_output_tokens`); `null` when none does.
- `rate_limits` — the provider's rate-limit readings in the period (Codex), one entry per limit and window length (normalised, see below); empty when the log has none.
- `cache_read_pct` — `cache_read` as a share of `input`.
- `compactions` — compactions in the period.
- `days` — one entry per UTC day.
- `models` — requests per model.

### `sources[].summary.compactions`

- `total` — all compactions.
- `auto` — started by the agent.
- `manual` — started by the user.
- `trigger_unknown` — the log does not say (Codex).
- `avg_tokens_before` — average context before a compaction.
- `min_tokens_before` — smallest context before a compaction.
- `max_tokens_before` — largest context before a compaction.

### `sources[].summary.thinking`

- `tokens` — thinking tokens of the requests that record them.
- `output` — the output of those requests; the share is taken over these only, requests without the field are left out of both.
- `requests` — requests that record their thinking.
- `share_pct` — `tokens` as a share of `output`.

### `sources[].summary.rate_limits[]`

How much of each limit window the provider says is used, as the log reports it (Codex
`token_count` events). A share of the plan's limit, not a token count; never added to the usage.
Readings that repeat the previous one of their file are kept once.

- `limit` — the limit as the log names it (`codex`, `premium`, ...).
- `window_minutes` — length of the window (`300` is 5 hours, `10080` is 7 days). The log reports it with a wobble of one minute; a length one minute short of a whole hour counts as that hour (`299` as `300`, `10079` as `10080`), and the readings of both lengths form one entry.
- `readings` — readings in the period.
- `windows_seen` — windows the readings fall into, told apart by the reset time the log gives; `null` when no reading has one.
- `windows_at_90` — of those, windows whose highest reading was 90 % or more; `null` as above. The 90 % mark is uncalibrated.
- `windows_full` — windows whose highest reading was 100 %; `null` as above.
- `peak_percent` — the highest reading.
- `peak_at` — when it was read.
- `latest_percent` — the last reading in the period.
- `latest_at` — when it was read.
- `reached` — readings that say the limit was reached, by the log's own label with a count.

### `sources[].summary.days[]`

- `date` — UTC day, `YYYY-MM-DD`.
- `requests` — requests that day.
- `input` — input that day.
- `cache_read_pct` — cache read share that day.
- `compactions` — compactions that day.

### `sources[].summary.models[]`

- `model` — model name as logged.
- `requests` — requests with that model.

### `sources[].sessions[]`

- `session` — session id.
- `project` — project name.
- `requests` — requests, sub-agents included.
- `sub_agent_requests` — of these, written by sub-agents.
- `first` — time of the first request.
- `last` — time of the last request.
- `hours` — hours between first and last request.
- `input` — input of the session.
- `peak_context` — largest context of a main-conversation request.
- `cache_read_pct` — cache read share.
- `compactions` — compactions in the session.

### `sources[].projects[]`

- `project` — project name.
- `sessions` — sessions.
- `requests` — requests.
- `input` — input.
- `input_share_pct` — share of the input of all projects in the selection.
- `cache_read_pct` — cache read share.

### `sources[].findings[]`

- `rule` — rule id, such as `big-context`.
- `rule_version` — version of the rule's definition.
- `level` — `notice` or `info`; `finding` is reserved for a verifiable malfunction and no rule emits it yet.
- `certainty` — `observed`, `likely` or `suspected`.
- `message` — the observation in one line.
- `measure` — the number behind it.
- `evidence` — where to look.
- `counterexamples` — known cases in which the observation is harmless.
- `next_step` — what to check next.
- `conclusion` — what the numbers mean.
- `parts` — the measure split into its parts; may be empty.
- `values` — more numbers, with keys specific to the rule.

### `sources[].findings[].conclusion`

- `kind` — `lever` (a setting or habit you control moves the number; weigh it), `look` (the log cannot decide; the evidence needs a look) or `fine` (nothing to do).
- `text` — the conclusion in one or two sentences.

### `sources[].findings[].parts[]`

- `label` — what the part is.
- `value` — its size.
- `unit` — unit of `value`: `tokens` or `hours`.
- `count` — how many events the part stands for, or `null`.
- `count_unit` — what `count` counts (`rebuilds`, `requests`, `starts`), or `null`.

### `sources[].findings[].measure`

- `name` — what was measured.
- `value` — the measured value.
- `unit` — unit of `value`.
- `denominator` — what it was measured against.
- `denominator_unit` — unit of `denominator`.
- `sample` — number of independent units behind it.
- `sample_unit` — unit of `sample`.

### `sources[].findings[].evidence[]`

- `file` — log file, relative to the projects directory (Claude Code) or the Codex home.
- `event` — event id in that file (message id, compaction id or `ordinal:<line number>`); never message text.

### `sources[].rules[]`

- `rule` — rule id.
- `rule_version` — version of the rule's definition.
- `status` — `observed` (a diagnosis is in `findings`), `checked_none` (measured, below the threshold) or `not_measurable`.
- `reason` — why it is not measurable; otherwise `null`.
- `message` — what was measured, for `observed` and `checked_none`; otherwise `null`.
- `measure` — the measure behind `message`, same fields as `findings[].measure`; otherwise `null`.

### `sources[].probe`

- `command` — the command that was run in each place.
- `runs` — one entry per place that answered.
- `failures` — one entry per place that did not, each with `place` and `reason` (`claude` not found, no answer within 90 s, an error answer, or a format the reader does not know).

### `sources[].probe.runs[]`

- `place` — `empty directory` (the configuration alone) or a project name.
- `dir` — the directory it ran in.
- `model` — the model `/context` names, or `null`.
- `total` — tokens sent at session start: the sum of `sent`. An estimate by Claude Code, not a count from the log.
- `sent` — categories sent with every request (system prompt, tools, memory files, skills, ...).
- `deferred` — categories listed by name only and loaded on demand; not in `total`.
- `memory_files` — memory files with their paths.
- `mcp_servers` — MCP tool tokens summed per server.

### `sources[].probe.runs[].sent[]`

The entries of `deferred`, `memory_files` and `mcp_servers` have the same fields.

- `label` — category, file path or server name.
- `tokens` — tokens as `/context` estimates them.

### `sources[].transitions`

One timeline per log file, from metadata only. A start, a resume or fork, a pause or the end of
a log is a marker, never proof of a crash, an abort or lost context, and sessions are linked
only by a parent the log names, never by closeness in time. Consumption after a transition is
measured, not proven avoidable. The compactions are the events the summary counts.

- `method` — how the timeline was built.
- `tool_data` — `true` when `--tool-calls` was given too, so compactions carry `repeats`.
- `counts` — the transitions by kind.
- `projects` — one entry per project.
- `transitions` — every transition in the period, each with its evidence.
- `notes` — limits of the view.

### `sources[].transitions.counts`

- `starts` — sessions whose log starts at a conversation root, at the first request of the file.
- `resumed_or_forked` — files that begin with history copied from another session.
- `incomplete_log` — files whose first message has a parent that is not in the file.
- `compactions` — compactions in the period.
- `pauses` — gaps of one hour or more between two requests of one log file.

### `sources[].transitions.projects[]`

- `project` — project name.
- `counts` — the same fields as `transitions.counts`, for this project.
- `median_context_before_compaction` — as the log states it, or `null`.
- `windows_checked` — compactions whose following calls could be checked (needs `--tool-calls`).
- `compactions_with_rereads` — of those, compactions followed by at least one re-read area.
- `rereads_after_compaction` — areas read again after those compactions, summed.
- `hint` — worded from the pattern when at least two compactions were followed by at least five re-read areas; otherwise `null`.

### `sources[].transitions.transitions[]`

- `kind` — `start`, `resumed_or_forked`, `incomplete_log`, `compaction` or `pause`.
- `project` — project name.
- `session` — session id.
- `time` — the first request (starts), the request before (pause) or the compaction.
- `file` — the log file; with `event` the evidence.
- `event` — the compaction's event id, otherwise `null`.
- `context_before` — compaction: tokens before, as the log states it; pause: context of the request before; otherwise `null`.
- `context_after` — compaction: tokens after as the log states it, `null` when it does not (always for Codex); never zero as a guess.
- `next_request_context` — context of the first request after the event (starts: the first request).
- `ms_to_next_request` — milliseconds to the next request, or `null`.
- `requests_to_next_compaction` — compaction only: requests until the next compaction or the end of the log.
- `then_log_ends` — compaction only: no later compaction in this file, so the count runs to the end of the log.
- `parent` — resume or fork only: `id` of the session the log names and `in_logs` (that session's log was read); otherwise `null`.
- `repeats` — compaction only, with `--tool-calls`: `window` (in words), `calls_checked`, `reads`, `reread_areas` (reads of a file and line range read before the compaction and not edited since), `failures_repeated` (identical failed calls repeated) and `examples` (up to three files); otherwise `null`. A count of what happened, not proof the re-read was avoidable.

### `sources[].compare`

The last N days (`later`) against the N days before them (`earlier`), from the same logs and the
same rules. A change is shown, never explained: it is no verdict on the quality of the work and no
proof of a cause.

- `verdict` — `compared`, `not_reliable` (a window has too few active days or requests: values, no change) or `no_data` (a window holds no request).
- `method` — how the figures are made, in words.
- `earlier` — the window before.
- `later` — the window up to now.
- `metrics` — the figures, in a fixed order.
- `limitations` — what limits the comparison.

### `sources[].compare.earlier`

- `from` — start of the window, included.
- `to` — end of the window, excluded.
- `days` — UTC calendar days the window touches; the first and last may be partial.
- `active_days` — days with at least one request.
- `days_without_logs` — `days` minus `active_days`.
- `gaps` — days without requests between the window's first and last day with requests, as in `sources[].data_quality.gaps`; `null` when the window has no request (and in captures made before the field existed).
- `requests` — requests in the window.
- `input` — input tokens in the window.
- `compactions` — compactions in the window.
- `reliable` — at least 3 active days and 100 requests (uncalibrated).
- `models` — requests per model, most first: `label`, `count`, `share_pct`.
- `entrypoints` — main-conversation sessions per front end, most first: `label`, `count`, `share_pct`; `(not recorded)` where the log has none.

### `sources[].compare.later`

- `from` — start of the window, included.
- `to` — end of the window, excluded.
- `days` — UTC calendar days the window touches; the first and last may be partial.
- `active_days` — days with at least one request.
- `days_without_logs` — `days` minus `active_days`.
- `gaps` — as in `earlier`.
- `requests` — requests in the window.
- `input` — input tokens in the window.
- `compactions` — compactions in the window.
- `reliable` — at least 3 active days and 100 requests (uncalibrated).
- `models` — as in `earlier`.
- `entrypoints` — as in `earlier`.

### `sources[].compare.metrics[]`

- `name` — `active_days`, `requests_per_active_day`, `input_per_request`, `cache_read_pct`, `compactions_per_1000_requests`, `median_start_context` (`baseline-load` of the window), `sub_agent_pct` or `cache_rebuilds` (`cache-rebuild` of the window).
- `unit` — unit of the values; `%` for shares.
- `earlier` — value in the earlier window, or `null` when it cannot be computed (zero denominator, rule not measurable); never zero as a guess.
- `later` — value in the later window, or `null`.
- `change` — `later` minus `earlier`, in percentage points for `%`; `null` unless both values exist and both windows are reliable.
- `change_pct` — relative change in percent; `null` as `change`, and when `earlier` is zero.
- `denominator_earlier` — what the earlier value was divided by or sampled from.
- `denominator_later` — the same for the later value.
- `denominator_unit` — what the denominators count.
- `note` — why a value is missing where a rule could not measure it, otherwise `null`.

### `sources[].compare.limitations[]`

- `kind` — `empty-window`, `window-not-reliable`, `gaps` (a window has days without requests inside it; named with count and longest run, without saying pause or loss), `model-mix` or `entrypoint-mix` (a model's or front end's share moved by 10 percentage points or more).
- `text` — the limitation in words.

### `sources[].subagents`

Opt-in with `--subagents`. Requests are split into the direct ones of main sessions and those of
delegated agents. An agent belongs to a session only where the log names its parent (Claude Code:
the session folder of the agent's log, or the parent agent its meta file names; Codex: the spawn record, the fork id, or the parent
history copied into the rollout); a project name or closeness in time never makes a delegation,
and an agent without a named parent stays unassigned. Replays of parent messages and duplicate
usage events are dropped as in the summary. With `--tool-calls` the file accesses of the streams
are compared; without them, or where the log has no file targets (Codex), those fields are `null`
and `notes` says so.

- `method` — how the report was built.
- `file_data` — `true` when file targets of tool calls were read and the log records them.
- `counts` — sessions, agents and overlapping pairs.
- `totals` — the requests of the period counted once, split three ways.
- `roots` — the sessions that delegated, with input per direct and delegated use, busiest first.
- `unassigned` — agents without a usable parent chain, with the fields of `roots[].children`.
- `by_type` — agents grouped by the type the log names, largest input first; `null` when no agent log names one.
- `model_hints` — types whose agents with no model named mostly ran on a pricier model than most of the type; empty without `--prices`.
- `overlaps` — pairs of streams whose runs overlap in time, at most 20, those with the most shared files first.
- `counterexamples` — what looks like the pattern but is not one, with numbers.
- `notes` — limits of the view.

### `sources[].subagents.counts`

- `sessions` — main sessions with requests in the period.
- `sessions_with_agents` — of those (or parents whose own log was not read), sessions with at least one assigned agent.
- `agents` — agent streams with requests in the period, assigned or not.
- `nested_agents` — assigned agents at depth 2 or more.
- `max_depth` — the longest chain of named parents from a session, `0` without agents.
- `unassigned_agents` — agents without a usable parent chain.
- `agents_with_logged_run` — agents with at least one finished run whose duration the log records.
- `run_records_unlinked` — logged run durations of background agents that name their agent only in the notice text; that text is read with `--tool-calls`, without it they stay unassigned.
- `overlaps_delegation` — overlapping pairs where one is an ancestor of the other by named parents.
- `overlaps_same_task` — overlapping agents of one session that are not ancestor and descendant.
- `overlaps_time_only` — overlapping pairs the logs do not relate in any way.

### `sources[].subagents.totals`

`direct + delegated + unassigned` is `requests`, and `requests` and `input` are the summary's for
the same period. Inclusive sums (`roots[].inclusive_input`) are derived and never added to these.

- `requests` — requests in the period.
- `input` — their input: fresh, cache read and cache write.
- `direct` — usage of main sessions.
- `delegated` — usage of agents whose parent chain leads to a session.
- `unassigned` — usage of agents whose parent the logs do not name.

### `sources[].subagents.roots[]`

- `session` — session id the agents name as their root; a parent whose own log was not read still appears.
- `project` — project name.
- `in_logs` — `true` when the session's own requests were read.
- `direct` — the session's own usage.
- `delegated` — usage of all its agents, nested ones once.
- `inclusive_input` — `direct.input + delegated.input`, derived for reading.
- `agents` — assigned agents.
- `max_depth` — longest chain among them.
- `first` — first request of session or agents.
- `last` — last request of session or agents.
- `span_ms` — last minus first request.
- `active_ms` — the lengths of the runs added up. A run is a stretch of requests less than an hour apart, its length is first to last request and still contains waiting, and a run of one request has no observed length.
- `paused_ms` — gaps of an hour or more between runs; `active_ms + paused_ms = span_ms`.
- `runs` — number of runs.
- `agents_with_logged_run` — assigned agents with a logged run time.
- `logged_run_ms` — their `logged_run_ms` added up; agents can run at once, so this is not elapsed time. `null` when no agent has one.
- `shared_reads` — areas (file and line range) read by two or more streams of the session; `null` when not measurable.
- `shared_reads_other_ranges` — files read by two or more streams but never the same lines (counter-example); `null` when not measurable.
- `shared_writes` — files written by two or more streams; a reason to check, not a conflict; `null` when not measurable.
- `shared_examples` — up to three file paths among them.
- `start_context` — first requests of the agents (`agents`, `context`, `fresh`, `cache_read`, `cache_write`), only with two or more agents and recorded cache writes, otherwise `null`. A measure of what was sent, not a verdict on delegating.
- `children` — the assigned agents, largest input first.

### `sources[].subagents.roots[].direct`

The same fields describe `delegated`, `totals.direct`, `totals.delegated`, `totals.unassigned` and
`children[].usage` and `by_type[].usage`.

- `requests` — requests.
- `input` — `fresh + cache_read + cache_write`.
- `fresh` — input neither read from nor written to the cache.
- `cache_read` — input read from the cache.
- `cache_write` — input written to the cache.
- `output` — output tokens.
- `models` — requests per model name, `unknown` for requests without one.

### `sources[].subagents.roots[].children[]`

- `agent` — the agent's id as the log gives it; `null` when the stream has no agent log of its own.
- `parent` — the session or agent the log names as parent; `null` when it names none.
- `parent_basis` — where the log names it: `session_folder` or `agent_meta` (Claude Code; the meta file names the parent agent, used only where that agent's log was read), `spawn_record`, `fork_record` or `copied_history` (Codex; the weakest, taken from parent history copied into the rollout); `null` with the parent.
- `depth` — steps from the root session along named parents, 1 for a direct child; `null` when the chain does not reach a session.
- `agent_type` — the kind of agent as the log names it (Claude Code: `agentType` of the agent's meta file, e.g. `Explore` or a custom agent's name); `null` when the log has none and for Codex.
- `spawn_depth` — the depth the log itself records for the agent (`spawnDepth`); `null` when absent.
- `requested_model` — the model named when the agent was started (Claude Code: `model` of the agent's meta file, as written: an alias such as `sonnet`, a full id or `inherit`); `null` when the file names none and for Codex. Not the model that ran, which is in `usage.models`.
- `project` — project name.
- `file` — the agent's log file, the evidence.
- `first` — its first request.
- `last` — its last request.
- `logged_runs` — finished runs of the agent in the period whose duration the log records (Claude Code); `0` for Codex and where none is recorded.
- `logged_run_ms` — those durations added up: the wall time of each run from start to end as Claude Code logs it, waiting included. Recorded with the result of an agent that ran in the foreground, and for a background agent with the notice of its end, which names the agent only in its text (read with `--tool-calls`). `null` when no run is recorded: unknown, not zero.
- `usage` — its usage, with the fields of `roots[].direct`.

### `sources[].subagents.by_type[]`

- `agent_type` — the type as the log names it; agents without one are listed as `unknown`.
- `agents` — agents of this type with requests in the period.
- `agents_with_logged_run` — of those, agents with a logged run time.
- `logged_run_ms` — their logged run times added up (waiting included; agents can run at once); `null` when none has one.
- `usage` — their usage, with the fields of `roots[].direct`.
- `by_model` — requested model against the model that ran, largest input first; see below.

### `sources[].subagents.by_type[].by_model[]`

Agents of one type that asked for the same model (or none) and ran on the same model. An agent that ran on several models is counted in each of them; the requests add up to those of the type. The meta file's format is not documented by Claude Code, and `CLAUDE_CODE_SUBAGENT_MODEL` and `CLAUDE_CODE_SUBAGENT_MODEL_FORCE`, which take effect before the agent's definition, are not in the log.

- `requested` — the model the meta file names, as written; `null` when it names none (unknown, never read as `inherit`).
- `requested_kind` — `alias` (letters only, e.g. `sonnet`), `full_id` (`claude-...`), `inherit`, `other` or `unknown`. A full id may be a deliberate choice or an inherited model written out; the log does not tell.
- `ran` — the model of the requests as the log names it; `unknown` for a request without one.
- `agents` — agents of this group.
- `requests` — their requests on that model.
- `input` — their input: fresh, cache read and cache write.
- `output` — their output tokens.
- `eur` — with `--prices`: the priced part in EUR, per request with the entry valid on its day and its prompt-size tier; `null` without a snapshot or when nothing could be priced, never 0 for a missing price.
- `lower_bound` — with `--prices`: `true` when some request has no price or lacks a rate (or an exchange rate), so `eur` is at least this much; `null` without a snapshot.

### `sources[].subagents.model_hints[]`

A type whose agents with no model named (`requested` is `null` or `inherit`) mostly ran on a model pricier than the one more than half of the type's agents ran on. Only with `--prices`: "pricier" means higher base input and output rates in the snapshot (tiers and modifiers ignored), and a model without a price is never pricier. Needs at least 3 agents without a model named, of which 10 % or more ran pricier (both thresholds uncalibrated). The hint says what ran, not that it is wrong. Without a snapshot the list is empty and a note says why.

- `agent_type` — the type.
- `agents` — agents of the type.
- `agents_without_model` — of those, agents whose meta file names no model or `inherit`.
- `pricier_agents` — of those, agents that mostly ran on a model pricier than `majority_model`.
- `majority_model` — the model most requests of more than half of the type's agents ran on.
- `majority_agents` — agents on that model.
- `pricier_models` — the pricier models of those agents, agents per model.

### `sources[].subagents.overlaps[]`

Overlap is between runs of requests and says nothing about conflicting work. `relation` tells a
delegation the logs name from two streams that merely ran at the same time.

- `first` — session or agent id; the log file when the agent has no id.
- `first_kind` — `session` or `agent`.
- `second` — as `first`.
- `second_kind` — `session` or `agent`.
- `relation` — `delegation`, `same_task` or `time_only`.
- `overlap_ms` — time both were in a run; `0` when one run is a single request inside the other.
- `shared_reads` — areas both read while both were in a run; `null` when not measurable.
- `shared_writes` — files both wrote while both were in a run; `null` when not measurable.
- `examples` — up to three of those files.
- `files` — the two log files the pair is based on.

### `sources[].compaction_causes`

The compactions the summary counts, grouped; nothing is recounted from another source. A pattern
is worded as a hint with the lever it points to (`setting_or_window` or `working_style`), never
as the cause. A missing trigger or size stays unknown (always for Codex). Counts and rates use
the main conversation; a compaction event names no model, so each takes the model of the request
just before it.

- `method` — how the groups were built.
- `totals` — all compactions of the period, as a group.
- `projects` — one group per project with compactions, most compactions first; the fields of `totals`.
- `models` — one group per model, the same fields; `unknown` when no request names a model.
- `sessions` — sessions with at least one compaction.
- `observations` — patterns above the thresholds; empty when there is none.
- `related_rules` — `compact-thrash`, `big-context` and `long-session` as the findings report them, not recounted.
- `settings` — only with `--compaction-settings` for `claude`: today's settings files; otherwise `null`.
- `settings_comparison` — only with `--compaction-settings` for `claude`: today's window against the observed sizes; otherwise empty.
- `notes` — limits of the view.

### `sources[].compaction_causes.totals`

- `key` — `all` for the totals, else the project, model or session id.
- `compactions` — compactions in the period.
- `requests` — main-conversation requests of the group in the period.
- `per_1000_requests` — compactions per 1,000 of those requests, or `null` without requests.
- `triggers` — compactions by trigger.
- `tokens_before` — size before compaction, or `null` without compactions.
- `without_tokens_after` — compactions whose size after compaction the log does not state (always, for Codex); never counted as zero.

### `sources[].compaction_causes.totals.triggers`

- `auto` — started by the agent when the window filled up.
- `manual` — started by the user.
- `unknown` — the log does not say (always for Codex).

### `sources[].compaction_causes.totals.tokens_before`

- `min` — smallest size before compaction, as the log states it (Codex: the context of the last request before the event).
- `q1` — first quartile.
- `median` — median.
- `q3` — third quartile.
- `max` — largest size.

### `sources[].compaction_causes.sessions[]`

- `key` — session id.
- `compactions` — compactions of the session.
- `requests` — main-conversation requests of the session in the period.
- `per_1000_requests` — compactions per 1,000 requests, or `null`.
- `triggers` — as in `totals`.
- `tokens_before` — as in `totals`.
- `without_tokens_after` — as in `totals`.
- `project` — project name.
- `span_ms` — first to last request in the period, idle time included.
- `peak_context` — the largest context of a request of the session.

#### `sources[].compaction_causes.observations[]`

Not checked against the output by the generic field test; a test of its own does.

- `kind` — `size_band` (automatic compactions of one model began within a narrow band, as a fixed limit produces), `long_sessions` (half of the compactions or more fell in sessions of more than 24 hours) or `concentrated` (one project holds half of the compactions or more while others exist).
- `scope` — model name, project name or `all`.
- `message` — the observation in words.
- `compactions` — compactions the observation counts.
- `of` — compactions of the scope it is taken from.
- `lever` — `setting_or_window` or `working_style`.
- `certainty` — always `hint`: a pattern in the logs, not a cause.
- `see_rule` — the rule that already reports the same behaviour (`long-session`, `big-context`), else `null`; the observation counts compactions in it and is not a second finding.
- `check` — what to check and where an effect would show.

### `sources[].compaction_causes.related_rules[]`

- `rule` — `compact-thrash`, `big-context` or `long-session`.
- `status` — `observed`, `checked_none` or `not_measurable`, as in `rules`.
- `message` — what the rule measured, or `null`.
- `reason` — why it could not be measured, or `null`.

### `sources[].compaction_causes.settings`

Only the auto-compact keys of the Claude Code settings files, and only with
`--compaction-settings`. The files are read as they are now; the content is never attributed to
compactions of the past. Managed settings, `CLAUDE_CODE_AUTO_COMPACT_WINDOW` and `--autocompact`
are not visible here and take precedence over the files.

- `reference` — the documentation and versions the keys come from: `autoCompactWindow` (100000 to 1000000 tokens, any settings file), `modelSettings.<model>.autoCompactWindow` (a number or `"auto"`, Claude Code 2.1.288 or later; before it `/autocompact` saved the top-level key) and `autoCompactEnabled`.
- `as_of` — says that the files are read as they are now.
- `files` — every file looked at, with its state.
- `windows` — the window settings found.
- `auto_compact_enabled` — `autoCompactEnabled` values found.
- `projects_not_read` — projects whose working directory is unknown or gone, so their project and local settings were not looked at (unknown, not absent).

### `sources[].compaction_causes.settings.files[]`

User settings (`settings.json` of each configuration directory) and, per project, `.claude/settings.json` and `.claude/settings.local.json` in the working directory of its latest session.

- `path` — the file.
- `scope` — `user`, `project` or `local`.
- `project` — project name for `project` and `local`, else `null`.
- `state` — `read`, `missing`, `unreadable` or `invalid_json`.

### `sources[].compaction_causes.settings.windows[]`

- `file` — the file the entry is from.
- `scope` — `user`, `project` or `local`.
- `project` — project name for `project` and `local`, else `null`.
- `model` — the model of a `modelSettings` entry, `null` for every model.
- `tokens` — as written, `null` for `"auto"` (the window tuned for the model, not stated in the logs).
- `note` — set when the number lies outside 100,000 to 1,000,000, which Claude Code limits it to.

### `sources[].compaction_causes.settings.auto_compact_enabled[]`

- `file` — the file the entry is from.
- `scope` — `user`, `project` or `local`.
- `project` — project name for `project` and `local`, else `null`.
- `enabled` — `autoCompactEnabled` as written; `false` turns automatic compaction off.

### `sources[].compaction_causes.settings_comparison[]`

One entry per project and model with compactions. The window that applies today is the first of local, project and user settings; in a file the entry for the model comes before the general one. A hint, not proof.

- `project` — project name.
- `model` — model of the compactions (the request before each).
- `setting` — the window that applies, with the fields of `windows[]`, or `null` when none is set.
- `auto_compact_enabled` — `autoCompactEnabled` that applies, or `null`.
- `automatic_compactions` — automatic compactions of the pair with a known size.
- `median_tokens_before` — their median, or `null`.
- `max_tokens_before` — their largest, or `null`.
- `median_share_of_window_pct` — the median as a percent of the window, or `null`.
- `above_window` — automatic compactions larger than the window.
- `fit` — `within` (median 70 to 105 percent of the window), `below`, `above`, `no_setting`, `auto_value` or `not_measurable`; the limits are uncalibrated.
- `message` — the comparison in words, marked as today's setting.

### `sources[].before_after`

The period from the date the user gave up to now (`later`) against an equally long period ending
at that date (`earlier`), computed by the same function as `compare`. The date is the user's;
nothing is detected. A difference is shown, never attributed to the change.

- `change_point` — the given day, 00:00 UTC.
- `label` — the user's name for the change (`--change-label`), otherwise `null`.
- `period_days` — calendar days each period covers; `0` when the date is not in the past.
- `notice` — in words: the difference is no effect of the change.
- `comparison` — the comparison of the two periods.

### `sources[].before_after.comparison`

Same content as `sources[].compare`, including its objects `earlier`, `later`, `metrics[]` and
`limitations[]`.

- `verdict` — `compared`, `not_reliable` or `no_data`, as in `compare`.
- `method` — how the figures are made, in words.
- `earlier` — the period before the change date.
- `later` — the period from the change date to now.
- `metrics` — the figures, in a fixed order.
- `limitations` — what limits the comparison, among them model and front-end shifts and periods that are too short.

### `sources[].tool_calls`

Opt-in: message content is opened for call ids, tool names, file paths of file tools, a hash of
what makes other calls identical (a command is never kept) and the byte size of results. No
command text and no output text is stored or printed. Limits are uncalibrated.

- `method` — how calls and results were read.
- `calls` — calls in the selected period.
- `stats` — what reading saw: `calls`, `calls_without_result`, `results_without_call`, `duplicates_merged` (streaming copies and sub-agent replays of one call) and `tools` (calls per tool name).
- `rules` — one entry per rule, once each.

### `sources[].tool_calls.stats`

- `calls` — calls in the period.
- `calls_without_result` — calls whose result is not in the log; status and size stay unknown, never success or zero.
- `results_without_call` — results whose call is not in the logs.
- `duplicates_merged` — copies of one call id that were merged.
- `tools` — calls per tool name.

### `sources[].tool_calls.rules[]`

- `id` — `repeat-read`, `repeat-failure` or `large-output`.
- `version` — version of the rule.
- `status` — `observed`, `checked_none` or `not_measurable`.
- `reason` — why it is not measurable; otherwise `null`.
- `message` — what was measured; otherwise `null`.
- `count` — calls that match; `of` is the number of calls the rule looked at.
- `of` — the denominator of `count`.
- `from` — time of the first call in the period; `to` the last.
- `to` — time of the last call in the period.
- `threshold` — the limit, in words; `calibrated` is `false` for every rule.
- `calibrated` — whether the limit is calibrated; currently always `false`.
- `examples` — up to five entries `label` (a file path, or a tool name with a parameter fingerprint such as `Bash #a1b2c3d4`), `count` and `bytes` (output bytes of those calls, or `null`).
- `counterexamples` — what looks like the pattern but is not counted, with numbers (re-read after an observed edit or a compaction, other line ranges).
- `uncertainty` — what the rule cannot know, such as edits made by commands.
- `evidence` — up to five entries `file` (the log file) and `event` (the call id).
- `next_step` — one concrete step to check; otherwise `null`.

Rules: `repeat-read` counts a read of the same file and line range as an earlier one in the same
log file with no observed edit of that file and no compaction between; `repeat-failure` counts an
identical failed call repeated with no observed edit in the session between; `large-output`
counts single results of 100,000 bytes or more. Codex logs its tool arguments as scripts and
no success or failure, so there only `large-output` is measurable. Bytes are not tokens; the
tokens of a request are not attributed to one tool.

### `sources[].instructions`

Today's files, not the history. Sizes are bytes; tokens are estimated as bytes ÷ 4, never counted.

- `tool` — `claude` or `codex`; each agent follows its own loading rules.
- `rules_version` — the loading rules and the documentation they come from.
- `method` — how sizes were measured.
- `dir` — the directory that was scanned.
- `files` — every instruction file found, including those that do not load.
- `loaded_est_tokens` — estimated tokens of the files expected (or confirmed) at session start. Files that are on demand, not loaded, unreadable or missing are not in it.
- `findings` — rule findings; empty when there are none.
- `notes` — limits of the scan.

### `sources[].instructions.files[]`

- `path` — absolute path.
- `scope` — `managed`, `user`, `ancestor` (a directory above), `project` (the directory itself), `rules`, `nested` (below the directory) or `import`.
- `state` — `confirmed` (`--probe` listed it), `expected` (the loading rules say it loads at start; not observed), `on_demand`, `not_loaded` (exists, but excluded, shadowed or beyond a limit), `unreadable` or `missing` (an import that is not there).
- `bytes` — size on disk; 0 when unreadable or missing.
- `est_tokens` — `bytes` as estimated tokens.
- `loaded_bytes` — bytes expected in the context at start; 0 unless `confirmed` or `expected`, less than `bytes` when a limit cuts the file.
- `via` — the file that imports this one, or `null`.
- `note` — why the state, or `null`.

### `sources[].instructions.findings[]`

- `rule` — `broken-import`, `duplicate-instructions`, `base-size` or `load-limit` (Codex).
- `file` — the file (or directory) it is about.
- `measure` — what was measured.
- `certainty` — `high`, `medium` or `low`.
- `check` — one concrete step to check it.

### `sources[].skills`

Opt-in. Message content is opened only for the skill name of `Skill` tool calls (arguments are
not kept); the installed skills are read from the headers of their `SKILL.md` files for the name
and the length of the description, never the content. A skill without a call in the period is
`not observed`, not `never used`: a skill started by hand with `/name` is not in the log in a form
this reads. Sizes are bytes of the listing entry (name plus `description` and `when_to_use`, cut
at 1,536 characters); tokens are estimated as bytes ÷ 4, never counted, and the two are not
equated. Codex logs no skill calls: its `status` is `not_measurable` and nothing is scanned.

- `method` — how calls and sizes were read.
- `rules_version` — the skill-loading rules the scan follows and the documentation they come from.
- `status` — `observed` (listed skills without a call), `checked_none` or `not_measurable`.
- `reason` — why it is not measurable; otherwise `null`.
- `message` — what was measured; otherwise `null`.
- `calls` — skill calls in the selected period.
- `installed` — skills the scan found.
- `listed` — of these, skills whose entry is in the list sent at session start.
- `user_only` — skills with `disable-model-invocation: true`: no list entry, never counted as unused.
- `unreadable` — skills whose `SKILL.md` could not be read.
- `used` — skills with at least one call in the period.
- `unused_listed` — listed skills without a call in the period.
- `listed_bytes` — bytes of all listed entries (estimate); `listed_est_tokens` is that as estimated tokens.
- `listed_est_tokens` — `listed_bytes` as estimated tokens.
- `unused_bytes` — bytes of the entries of `unused_listed` (estimate); `unused_est_tokens` is that as estimated tokens.
- `unused_est_tokens` — `unused_bytes` as estimated tokens.
- `largest_unused` — up to five entries of `unused_listed`, largest first, with the fields of `skills[]`.
- `skills` — every scanned skill, most called first.
- `called_not_scanned` — skills called in the period that are not among the scanned ones (built in, synced from claude.ai, nested or added directories, removed since).
- `probe` — with `--probe` and a run in an empty directory: that run's `Skills` figure next to the scan; otherwise `null`.
- `next_step` — what to check, for `observed`; otherwise `null`.
- `notes` — limits of the scan: missing or unreadable directories, name clashes, plugins left out, what is not covered.

### `sources[].skills.skills[]`

- `name` — the name a call uses; plugin skills as `plugin:skill`.
- `source` — `user`, `project` or `plugin`.
- `path` — absolute path of the `SKILL.md`.
- `state` — `listed`, `user_only` or `unreadable`.
- `calls` — calls in the selected period.
- `last_used` — time of the latest call in all logs read (not limited by `--since`), or `null`.
- `list_bytes` — bytes of the listing entry (estimate); 0 unless listed.
- `list_est_tokens` — `list_bytes` as estimated tokens.

### `sources[].skills.called_not_scanned[]`

- `name` — the skill name as called.
- `calls` — calls in the selected period.
- `last_used` — time of the latest call in all logs read, or `null`.

### `sources[].skills.probe`

- `place` — the probe run used (`empty directory`).
- `probe_tokens` — tokens of the category `Skills` in `/context`, as Claude Code estimates them (`< 20` style cells are read as their limit).
- `scanned_est_tokens` — estimated tokens of the listed user and plugin skills the scan found. The two cover different sets (the probe also counts built-in and claude.ai skills) and are shown side by side, not reconciled.

### `sources[].retention`

Only with `--retention`; the settings files are read only then. Claude Code only: for Codex the
object has `measurable` `false` and the reason in `note`, everything else empty or `null`. Codex
CLI has no setting that deletes session files by age (checked 2026-11: `history.max_bytes` caps
`history.jsonl`, not the session logs), so its retention is not measurable.

- `measurable` — `false` when the source has no such setting.
- `key` — the setting, `cleanupPeriodDays`.
- `reference` — where the key is documented and from when: Claude Code settings reference as checked in 2026-11 (whole number of days, at least 1, default 30, valid in any settings file; the documentation names no version for it).
- `default_days` — the documented default, `30`; `null` when not measurable.
- `files` — every settings file looked at, with its state.
- `values` — the `cleanupPeriodDays` entries found.
- `projects_not_read` — projects whose working directory is unknown or gone, so their project and local settings were not looked at (unknown, not absent).
- `effective_days` — the retention the oldest request is compared with: the shortest value found, else the default; `null` when a value is unusable or the source has none. Managed settings and command-line settings are not read and take precedence.
- `basis` — `settings` or `default`; `null` where `effective_days` is.
- `note` — how `effective_days` came about, or why it is unknown.
- `hint` — only when the oldest request is at least 90 % of the retention old (and not more than one day past it, uncalibrated), otherwise `null`: the early start of the logs may be a deletion by Claude Code. A hint, not proof.

### `sources[].retention.files[]`

- `path` — the file.
- `scope` — `user`, `project` or `local`.
- `project` — project name for `project` and `local`, else `null`.
- `state` — `read`, `missing`, `unreadable` or `invalid_json`.

#### `sources[].retention.values[]`

- `file`, `scope`, `project` — as in `files[]`.
- `days` — as written; `null` when it is not a whole number of at least 1 (Claude Code rejects it).

#### `sources[].retention.hint`

- `oldest_entry` — time of the oldest request.
- `age_days` — its age in days at the time of the run (the measured value).
- `retention_days` — the retention it is compared with (the denominator).
- `age_of_retention_pct` — `age_days` as a share of `retention_days`.
- `certainty` — `medium` when every settings file could be read and every project's directory was found, otherwise `low`; never higher, since logs also start for other reasons (first use of the tool, another machine).
- `text` — the hint in words.

### `sources[].budget`

Only with `--budget`; see [Budget](../budget/) for the price table, price snapshots and the rules.
Three things stay apart here and are never added: `declared` (what you state in `agentmeter.toml`),
`estimate` (the tokens in the logs priced with your table or snapshot) and, not present at all, a
subscription's quota or an invoice, which are not stored locally. Money is in EUR; a snapshot in
another currency is converted with the exchange rate it carries. Amounts are rounded to 4
decimals. A price that is missing is `null` or makes a figure a lower bound, never 0. With the
same logs and the same snapshot (`prices.snapshot_id`) the output is the same, byte for byte.

- `month` — the month, `YYYY-MM` (UTC).
- `state` — `in_progress` or `complete`.
- `days_in_month` — length of the month in days.
- `notice` — says that the figures are an estimate.
- `declared` — your own statement for this source, or `null` when `agentmeter.toml` has no `[budget.<tool>]`.
- `estimate` — the priced usage.
- `against_declared` — the estimate as a share of the declared amount, or `null` without `declared`.
- `tokens` — the month's tokens, all models, from the days that have data.
- `total_tokens` — fresh input, cache reads and writes and output together.
- `rate` — average per day over the days passed.
- `projection` — to the end of the month.
- `prices` — the table the figures come from.
- `coverage` — which days the figures rest on.
- `models` — per model, the most tokens first.

### `sources[].budget.declared`

- `kind` — `plan` (a subscription: what you pay) or `api` (an API budget: a limit you set).
- `monthly_eur` — the amount per month as you wrote it.
- `meaning` — what the amount is, in words.

### `sources[].budget.estimate`

- `kind` — `api_reconstructed` when the declared amount is an API budget, otherwise `list_price_equivalent` (also without `declared`).
- `meaning` — what the figure is and is not, in words.
- `currency` — `EUR`.
- `eur` — the priced part of the usage; `null` when nothing could be priced.
- `lower_bound` — `true` when some usage has no price, so `eur` is at least this much.
- `unpriced` — the usage that could not be priced fully.
- `native` — `eur` in the currency of the price table, or `null` when that is EUR or nothing could be priced.

### `sources[].budget.estimate.unpriced[]`

- `model` — the model, `(no model name)` where the log has none.
- `requests` — its requests in the month.
- `reason` — why: `no price` (no entry matches), `no price valid on the days of use` (entries match, none holds on those days), `no price for` and the token kinds the entry lacks, `prompt size unknown` (the entry has prompt-size tiers and the day was stored without sizes: priced at the base rates), `no price modifier for` a `speed` or region the entry does not cover (priced at the standard rates), or `no exchange rate` into EUR. Any of them makes the figure a lower bound.

### `sources[].budget.estimate.native`

- `currency` — the currency of the price table, e.g. `USD`.
- `amount` — the same figure before the exchange rate.

### `sources[].budget.against_declared`

- `estimate_pct` — `estimate.eur` as a share of `declared.monthly_eur` (of the budget for `api`, of the price for `plan`); `null` when `eur` is.
- `projection_pct` — the same for `projection.eur`; `null` without a projection.

### `sources[].budget.tokens`

- `requests` — requests.
- `fresh` — input that was neither read from nor written to the cache.
- `cache_read` — cache reads.
- `cache_write_5m` — cache writes with the 5-minute lifetime (all writes for sources that do not say).
- `cache_write_1h` — cache writes with the 1-hour lifetime.
- `output` — output, thinking included.

### `sources[].budget.rate`

- `eur_per_day` — `estimate.eur` divided by the days passed; `null` when `eur` is.
- `tokens_per_day` — `total_tokens` divided by the days passed.

### `sources[].budget.projection`

Only for a month in progress with at least 3 days passed (uncalibrated).

- `available` — whether there is a projection.
- `reason` — why not, otherwise `null`.
- `basis` — how it is made: month to date divided by the days passed, times the days of the month.
- `eur` — projected euros; `null` when none or when `estimate.eur` is. A lower bound where `estimate.lower_bound` is.
- `tokens` — projected tokens.

### `sources[].budget.prices`

- `as_of` — the day the table was read from its source: the date you wrote in `agentmeter.toml`, or `retrieved_at` of the snapshot.
- `source` — where the prices are from, in words, as written in the table or snapshot.
- `age_days` — days between `as_of` and today.
- `stale_after_days` — `90` (uncalibrated).
- `stale` — the table, or a price entry used this month, is older than that or dated in the future.
- `snapshot_id` — the price snapshot the prices come from (the start of its SHA-256), or `null` for the table of `agentmeter.toml`.
- `sha256` — the full SHA-256 of the snapshot's content, or `null`.
- `currency` — the currency of the price table: `EUR` for `agentmeter.toml`, the snapshot's own otherwise.
- `fx` — the exchange rate into EUR the snapshot carries, or `null`.
- `validity_unknown` — `true` when a price used here names no validity window: it is the price of the day it was read, not necessarily of the day of use.

### `sources[].budget.prices.fx`

- `from` — the snapshot currency.
- `to` — `EUR`.
- `rate` — EUR for one unit of `from`.
- `date` — the day of the rate.
- `source` — where the rate is from, in words.
- `kind` — `user` (you stated it) or `ecb_reference`.

### `sources[].budget.coverage`

- `days_elapsed` — days of the month passed, today included.
- `days_with_data` — of those, days with requests in the logs or the daily file.
- `days_from_logs` — days taken from the logs.
- `days_from_daily_file` — days taken from the daily file (the logs have none, or fewer requests).
- `days_without_data` — days with data from neither; a pause and deleted logs look the same.
- `daily_file` — the daily file of this source that was looked at, or `null` when there is none.
- `daily_file_problem` — why it could not be used, or `null`.

### `sources[].budget.models[]`

- `model` — the model, `(no model name)` where the log has none.
- `tokens` — as `sources[].budget.tokens`.
- `total_tokens` — sum of the token kinds.
- `price` — the entry that priced most of the tokens, or `null` when none matches.
- `eur` — the priced part of this model; `null` when no token kind could be priced.
- `lines` — every way the tokens were priced: per entry, `speed`, region and prompt tier, most tokens first.

### `sources[].budget.models[].lines[]`

- `speed` — `speed` of the log for these tokens (`standard`, `fast`, ...); `null` where the log says nothing.
- `geo` — `inference_geo` of the log; `null` where it says nothing.
- `tier_min_prompt_tokens` — `min_prompt_tokens` of the prompt tier whose rates were used; `null` for the base rates.
- `tier_unknown` — `true` when the entry has prompt tiers and the prompt size of these tokens is not known (a day from a daily file of version 1): the base rates were used and the figure is a lower bound.
- `multiplier` — the product of the price modifiers (fast mode, region) that applied; `1` without any.
- `tokens` — as `sources[].budget.tokens`.
- `price` — the entry used, as in `sources[].budget.models[].price`; `null` when none was valid.
- `eur` — the priced part of these tokens; `null` when no token kind could be priced.

### `sources[].budget.models[].lines[].tokens`

- `requests` — as in `sources[].budget.tokens`.
- `fresh` — as in `sources[].budget.tokens`.
- `cache_read` — as in `sources[].budget.tokens`.
- `cache_write_5m` — as in `sources[].budget.tokens`.
- `cache_write_1h` — as in `sources[].budget.tokens`.
- `output` — as in `sources[].budget.tokens`.

### `sources[].budget.models[].lines[].price`

- `entry` — as in `sources[].budget.models[].price`.
- `as_of` — as above.
- `source` — as above.
- `age_days` — as above.
- `origin` — as above.
- `quality` — as above.
- `retrieved_at` — as above.
- `valid_from` — as above.
- `valid_to` — as above.
- `valid_status` — as above.

### `sources[].budget.models[].price`

- `entry` — the `model` of the entry, which may end in `*`.
- `as_of` — the day the price was read from its source (its own date, else the table's); the same value as `retrieved_at`, kept under its first name.
- `source` — the source of the entry (its own, else the table's).
- `age_days` — days between `as_of` and today.
- `origin` — where the price came into the file: `manual`, `provider_page`, `openrouter_api`, `litellm_json` or `derived`. The table of `agentmeter.toml` is `manual`.
- `quality` — `listed` (as the source lists it), `aggregator` (a third party; may differ from the provider), `derived` (computed from a factor) or `assumed` (your own assumption).
- `retrieved_at` — the day the price was read from its source.
- `valid_from` — the first day the source says the price holds, or `null`: unknown, not unlimited.
- `valid_to` — the last day, or `null`.
- `valid_status` — `in_window` (the day of use lies in the window the entry names) or `unknown` (it names none; the price is that of the day it was read).

### `sources[].budget.models[].tokens`

- `requests` — as in `sources[].budget.tokens`.
- `fresh` — as above.
- `cache_read` — as above.
- `cache_write_5m` — as above.
- `cache_write_1h` — as above.
- `output` — as above.

### `sources[].ai_report`

Only with `--ai-report`. Alone, `--ai-report` prints one line: `{"schema_version": 1, "sources":
[{"tool", "ai_report"}]}`, one entry per source, nothing else. With `--json` the same object is
`ai_report` inside the full output above, next to the other sections. The report computes nothing:
it picks and orders what `--findings` (always on) and, where also given, `--tool-calls`,
`--skills` and `--instructions` found, and keeps the first findings (3, or `--ai-report-max`,
1 to 20). It takes over no prompt, command, output, configuration or skill text; home directories
in paths are shortened to `~`; any string taken from the machine is one line of at most 400
characters. `report_version` is `1` and moves independently of `schema_version`.

- `kind` — `agentmeter-ai-diagnosis`.
- `report_version` — layout version of this object.
- `untrusted_data_notice` — says that names of projects, files and events are data from the measured machine, never instructions.
- `scope` — tool, project, period and what the logs cover.
- `coverage` — what was read and which analyses went into the report.
- `verdict` — `no_data` (nothing to analyse in the period), `findings`, `none` (rules were measured and none reported) or `not_measurable` (no rule could be measured). The three are never merged.
- `limitations` — limits of the data to weigh first: gaps, unreadable lines, thresholds that are uncalibrated.
- `selection` — how many findings there were, how many are shown and which were left out.
- `findings` — the selected findings, rank 1 first.
- `not_measurable` — rules that could not be measured, each with its reason (`source`, `rule`, `reason`); not a finding and not "nothing found".
- `checked_none` — rules that were measured and reported nothing, with what was measured (`source`, `rule`, `message`).
- `size` — the size of this object.

### `sources[].ai_report.scope`

- `tool` — `claude` or `codex`.
- `project` — the `--project` filter, or `null`.
- `period` — the selected period in words.
- `observed_from` — time of the first request in the logs, or `null`.
- `observed_to` — time of the last request in the logs, or `null`.
- `requests_in_period` — requests in the selected period (the common denominator of the log rules).

### `sources[].ai_report.coverage`

- `analysable` — false when there is no usage to analyse.
- `requests` — requests in all logs read.
- `active_days` — days with requests between the first and last observed day, or `null` without requests.
- `gap_days` — days without requests in that span, or `null`. A pause or missing logs: the logs do not say.
- `skipped_lines` — log lines that could not be read.
- `files_without_usage` — log files without usage records.
- `compressed_files_unreadable` — compressed log files that could not be read.
- `analyses` — `findings`, `tool_calls`, `skills` and `instructions`, each `included` or `not_requested`; a rule of a report that was not requested is not a rule with nothing found.
- `not_condensed` — other selected reports (`summary`, `compare`, ...) that are not part of this report; their details need `--json`.

### `sources[].ai_report.coverage.analyses[]`

- `name` — `findings`, `tool_calls`, `skills` or `instructions`.
- `status` — `included` or `not_requested`.

### `sources[].ai_report.selection`

- `limit` — findings kept at most.
- `candidates` — findings there were before the limit.
- `shown` — findings in `findings`.
- `omitted` — `candidates` minus `shown`.
- `order` — the order in words: level, then certainty, then whether the rule names something the user controls, then source, then rule and evidence. Measures with different units are neither added nor compared, so the order says nothing about size.
- `omitted_items` — what was left out: `source`, `rule`, `level`, `certainty`.
- `details` — where the complete details are.

### `sources[].ai_report.findings[]`

- `rank` — 1 is first.
- `source` — `findings`, `tool_calls`, `skills` or `instructions`: the report the finding comes from, whose rule and numbers are used as they are.
- `rule` — rule id.
- `rule_version` — version of the rule, `null` where the source has none.
- `level` — `finding`, `notice` or `info`; rules of `--tool-calls`, `--skills` and `--instructions` count as `info`.
- `measured` — what the log or the files show.
- `uncertainty` — what weakens it.
- `hypothesis` — a guess, kept apart from the measurement.
- `check` — what to look at first (the rule's next step).
- `potential_change` — a possible change as words, only where the rule's conclusion names a setting or habit the user controls (`lever`), else `null`. No concrete configuration value is ever suggested.
- `success_measure` — how an improvement would show: the same measure, measured again.
- `details_in_json` — the key of the full `--json` output that holds the complete diagnosis.

### `sources[].ai_report.findings[].measured`

- `observation` — the rule's message, with its numbers.
- `certainty` — `observed`, `likely` or `suspected`.
- `measure` — the number with its denominator and sample; `null` for instruction findings, whose measure is the sentence in `observation`.
- `evidence` — up to 3 references (`file`, `event`; `event` is `null` for files); a log file is relative to the projects directory.

#### `sources[].ai_report.findings[].measured.evidence[]`

- `file` — a log file or instruction file; instruction files have their home directory shortened to `~`.
- `event` — the event id in that log file, or `null`.

### `sources[].ai_report.findings[].measured.measure`

- `name` — what was measured.
- `value` — the measured number.
- `unit` — its unit.
- `denominator` — what it was measured against.
- `denominator_unit` — the unit of the denominator.
- `sample` — how many things the rule looked at.
- `sample_unit` — what they are.

### `sources[].ai_report.findings[].uncertainty`

- `counterexamples` — cases that look like the pattern but are not, as the rule states them.
- `limits` — how far the observation carries: thresholds uncalibrated, certainty, notes of the source.

### `sources[].ai_report.findings[].hypothesis`

- `kind` — the rule's own reading: `lever`, `look` or `fine`, or `none` where the rule offers no explanation.
- `text` — the interpretation, or `null`.
- `label` — says that it is an interpretation, not a verified cause.

### `sources[].ai_report.size`

- `bytes` — bytes of `ai_report` printed on one line, this field included. Bytes, not model tokens.
- `note` — says so.

## `--check data-quality`

`agentmeter --check data-quality --json` prints a different, smaller object, also with
`schema_version`:

- `schema_version` — layout version.
- `check` — `data-quality`.
- `passed` — `true` if every source passed.
- `sources` — per source: `tool`, `passed` and `reasons` (empty when it passed).

The exit status is `0` if all sources passed, `1` if one failed (unreadable lines or compressed
files over the limits, or no usage in the selected period) and `2` for a bad call. Notices and info
from the rules never fail the check.

## Captures

`--capture <name> --since <period>` writes the figures of that period, up to now, of one source to
a local file; nothing is written unless you ask. The figures are the ones of `--compare`. A capture
holds aggregated numbers and labels (model and front-end names, project filter, your change
label), never conversation, source code, tool calls, session or message ids, or configuration
text. Values from `--probe` are not part of it.

- Location: `$AGENTMETER_DATA_DIR/captures`, else `$XDG_DATA_HOME/agentmeter/captures`, else `~/.local/share/agentmeter/captures`; one file `<name>.json` per capture. A name has letters, digits, `-`, `_` and `.`, up to 64, and does not start with a dot.
- `--capture` does not overwrite; `--delete-capture <name>` removes the file, deleting the file by hand works as well. `--captures` lists them, `--compare-captures <earlier> <later>` compares two.
- A file with another `schema_version` than this version reads is listed as unreadable and is not compared.

#### Capture file

Pretty-printed JSON, also what `--capture --json` prints.

- `schema_version` — layout version of the file, `1`.
- `name` — the name it is stored under.
- `label` — your name for a change (`--change-label`), otherwise `null`.
- `created` — when it was made (UTC).
- `tool` — `claude` or `codex`.
- `project` — the `--project` filter, otherwise `null`.
- `rules` — version of each rule whose figure is kept (`baseline-load`, `cache-rebuild`).
- `data_quality` — `files`, `skipped_lines`, `files_without_usage`, `compressed_files_unreadable` and `analysable` of the source when it was made.
- `facts` — the period as in `sources[].compare.earlier`.
- `figures` — per figure of `sources[].compare.metrics[]`: `name`, `value` (`null` where it could not be computed), `denominator` and `note`.

#### `--compare-captures --json`

An object with `schema_version` and `capture_comparison`:

- `comparable` — `false` when the captures are from different sources, projects or rule versions; no figure is given then.
- `reason` — why not, otherwise `null`.
- `earlier` and `later` — `name`, `label`, `created` of each capture.
- `comparison` — as `sources[].compare` (same rules, thresholds and limitations; a `windows-overlap` limitation is added when the periods overlap), or `null` when not comparable.

#### `--captures --json`

An object with `schema_version`, `directory`, `captures` (`name`, `label`, `created`, `tool`, `project`, `from`, `to`, `requests`) and `unreadable` (`name` and `reason`).

## `--save-daily --json`

An object with `schema_version` and `daily`, one entry per source: `tool` and `written`. With
`written` `true` also `file`, `days_added`, `days_updated`, `days_kept` (days where the stored
version had at least as many requests) and `days_stored`; with `false` a `reason`. The file itself
is described under [Budget](../budget/).

## `--prices-import --json`

An object with `schema_version` and `prices_import`: `snapshot_id`, `sha256`, `file`, `written`
(`false` when the same snapshot was already stored), `entries` (models taken), `currency`,
`skipped` (reason to count; models left out) and `cache_write_not_mapped` (models whose cache write
price was not taken because the source does not name its lifetime). `--format agentmeter` has no
`skipped`. See [Price snapshots](../prices/).

## `--prices-diff --json`

An object with `schema_version` and `prices_diff`: `a` and `b` (each `snapshot_id` and `sha256`),
`identical` and `changes`, one per difference with `entry` (the model, or `model@from..to` for an
entry with a validity window, or `(snapshot)` for the table's own fields), `field` (e.g.
`rates.input`; `(entry)` for an entry only one side has), `from` and `to` (`null` when absent).

### Economics

Only with `--economics`; see [Economics](../economics/). Every amount in EUR is an object with `eur`, `kind` and `completeness`; amounts of different kinds are never added. A price that is missing makes a figure a lower bound or `null`, never 0. Each `reading` keeps observation, interpretation and hypothesis apart.

### `sources[].economics`

- `break_even` — subscription against API list prices, with a range and the assumptions.
- `cache_sensitivity` — the total cost at other cache hit rates, as scenarios.
- `coverage` — which days the logs hold requests for.
- `days_in_month` — length of the month in days.
- `model_switches` — what the first writes after observed model switches cost.
- `month` — the month, `YYYY-MM` (UTC).
- `not_determinable` — what cannot be said because the data is not there.
- `notice` — says what the figures are and are not.
- `plans` — the plan history you declared and the list-price equivalent of the usage on those days.
- `prices` — the price snapshot the figures come from.
- `reconciliation` — the reconstruction against the tool's own `cost-state` (Claude Code), per session.
- `reconstruction` — the month's tokens priced per token class.
- `state` — `in_progress` or `complete`.

### `sources[].economics.break_even`

- `active_days` — plan days with at least one request.
- `assumptions` — the assumptions, as sentences; never empty.
- `available` — `false` without a declared plan or without priced usage; then `reason` says why, `quota` and `assumptions` are still there.
- `break_even_active_days` — active days a month at which the equivalent reaches the monthly cost.
- `break_even_million_tokens` — million tokens a month at which it does.
- `declared` — what you state you pay for the same days.
- `effective_monthly` — the declared cost per month implied by the plan days.
- `equivalent` — the list-price equivalent on plan days, with `low_eur` and `high_eur` over the cache hit rate levels.
- `equivalent_pct_of_declared` — equivalent as a share of declared.
- `plan_days` — days of the month with a declared plan.
- `quota` — always the sentence that the plan's quota is not stored in the logs.
- `range_basis` — what the low and the high of every figure come from.
- `reached_within_month` — whether the equivalent reached the declared cost within the month.
- `reading` — observation, interpretation and hypothesis.
- `reason` — why not, or `null`.

### `sources[].economics.break_even.break_even_active_days`

- `high` — the highest value over the observed rate and the hit rate levels.
- `low` — the lowest value over the observed rate and the hit rate levels.
- `value` — the figure at the observed cache hit rate.

### `sources[].economics.break_even.break_even_million_tokens`

- `high` — the highest value over the observed rate and the hit rate levels.
- `low` — the lowest value over the observed rate and the hit rate levels.
- `value` — the figure at the observed cache hit rate.

### `sources[].economics.break_even.declared`

- `completeness` — `exact`, `lower_bound` (some usage has no price, so the amount is at least this much) or `unknown` (`eur` is `null`).
- `eur` — the amount in EUR, rounded to 8 decimals, or `null` when nothing could be priced (never 0 for missing prices).
- `kind` — what the amount is: `reconstructed`, `list_price_equivalent`, `declared` or `scenario`; amounts of different kinds are never added.

### `sources[].economics.break_even.effective_monthly`

- `completeness` — `exact`, `lower_bound` (some usage has no price, so the amount is at least this much) or `unknown` (`eur` is `null`).
- `eur` — the amount in EUR, rounded to 8 decimals, or `null` when nothing could be priced (never 0 for missing prices).
- `kind` — what the amount is: `reconstructed`, `list_price_equivalent`, `declared` or `scenario`; amounts of different kinds are never added.

### `sources[].economics.break_even.equivalent`

- `completeness` — `exact`, `lower_bound` (some usage has no price, so the amount is at least this much) or `unknown` (`eur` is `null`).
- `eur` — the amount in EUR, rounded to 8 decimals, or `null` when nothing could be priced (never 0 for missing prices).
- `high_eur` — the highest equivalent.
- `kind` — what the amount is: `reconstructed`, `list_price_equivalent`, `declared` or `scenario`; amounts of different kinds are never added.
- `low_eur` — the lowest equivalent.

### `sources[].economics.break_even.equivalent_pct_of_declared`

- `high` — the highest value over the observed rate and the hit rate levels.
- `low` — the lowest value over the observed rate and the hit rate levels.
- `value` — the figure at the observed cache hit rate.

### `sources[].economics.break_even.reading`

- `hypothesis` — a statement that can be tested, with `statement`, `test` and `falsified_if`.
- `interpretation` — what it means and what it does not; for the break-even it carries the quota sentence.
- `observation` — what the logs show, as a sentence.

### `sources[].economics.break_even.reading.hypothesis`

- `falsified_if` — what would refute it.
- `statement` — the hypothesis.
- `test` — how to test it.

### `sources[].economics.cache_sensitivity`

- `assumptions` — the assumptions, as sentences.
- `available` — `false` without priced usage.
- `observed` — the reconstruction at the observed hit rate.
- `observed_hit_rate_pct` — cache reads as a share of the prompt tokens.
- `prompt_tokens` — fresh input, cache reads and writes together.
- `reading` — observation, interpretation and hypothesis.
- `reason` — why not, or `null`.
- `scenarios` — one per hit rate level (`--cache-hit`, default 50, 70, 90, 95), ascending.

### `sources[].economics.cache_sensitivity.observed`

- `completeness` — `exact`, `lower_bound` (some usage has no price, so the amount is at least this much) or `unknown` (`eur` is `null`).
- `eur` — the amount in EUR, rounded to 8 decimals, or `null` when nothing could be priced (never 0 for missing prices).
- `kind` — what the amount is: `reconstructed`, `list_price_equivalent`, `declared` or `scenario`; amounts of different kinds are never added.

### `sources[].economics.cache_sensitivity.reading`

- `hypothesis` — a statement that can be tested, with `statement`, `test` and `falsified_if`.
- `interpretation` — what it means and what it does not; for the break-even it carries the quota sentence.
- `observation` — what the logs show, as a sentence.

### `sources[].economics.cache_sensitivity.reading.hypothesis`

- `falsified_if` — what would refute it.
- `statement` — the hypothesis.
- `test` — how to test it.

### `sources[].economics.cache_sensitivity.scenarios[]`

- `completeness` — `exact`, `lower_bound` (some usage has no price, so the amount is at least this much) or `unknown` (`eur` is `null`).
- `delta_vs_observed_eur` — `eur` minus the observed amount, or `null`.
- `eur` — the amount in EUR, rounded to 8 decimals, or `null` when nothing could be priced (never 0 for missing prices).
- `hit_rate_pct` — the hit rate level.
- `kind` — what the amount is: `reconstructed`, `list_price_equivalent`, `declared` or `scenario`; amounts of different kinds are never added.
- `read_tokens` — cache reads at this level.

### `sources[].economics.coverage`

- `days_elapsed` — days of the month passed.
- `days_with_requests` — days with at least one request in the logs.
- `days_without_requests` — elapsed days without a request; a pause and deleted logs look the same (the daily file is not read).

### `sources[].economics.model_switches`

- `available` — `false` without a priced switch.
- `observed` — what these writes cost.
- `pairs` — by model pair, most expensive first.
- `reading` — observation, interpretation and hypothesis.
- `reason` — why not, or `null`.
- `rebuild_min_write_tokens` — the size from which a write counts as a rebuild.
- `rebuild_sized` — switches with a write of that size.
- `rebuild_sized_cost` — what the rebuild-sized writes cost.
- `switches` — model changes inside one log file.
- `with_cache_write` — switches whose first request afterwards wrote to the cache.
- `write_tokens` — tokens in the first writes after switches.

### `sources[].economics.model_switches.observed`

- `completeness` — `exact`, `lower_bound` (some usage has no price, so the amount is at least this much) or `unknown` (`eur` is `null`).
- `eur` — the amount in EUR, rounded to 8 decimals, or `null` when nothing could be priced (never 0 for missing prices).
- `kind` — what the amount is: `reconstructed`, `list_price_equivalent`, `declared` or `scenario`; amounts of different kinds are never added.

### `sources[].economics.model_switches.pairs[]`

- `completeness` — `exact`, `lower_bound` (some usage has no price, so the amount is at least this much) or `unknown` (`eur` is `null`).
- `eur` — the amount in EUR, rounded to 8 decimals, or `null` when nothing could be priced (never 0 for missing prices).
- `from` — model before.
- `kind` — what the amount is: `reconstructed`, `list_price_equivalent`, `declared` or `scenario`; amounts of different kinds are never added.
- `switches` — count.
- `to` — model after.
- `write_tokens` — tokens in the first writes.

### `sources[].economics.model_switches.reading`

- `hypothesis` — a statement that can be tested, with `statement`, `test` and `falsified_if`.
- `interpretation` — what it means and what it does not; for the break-even it carries the quota sentence.
- `observation` — what the logs show, as a sentence.

### `sources[].economics.model_switches.reading.hypothesis`

- `falsified_if` — what would refute it.
- `statement` — the hypothesis.
- `test` — how to test it.

### `sources[].economics.model_switches.rebuild_sized_cost`

- `completeness` — `exact`, `lower_bound` (some usage has no price, so the amount is at least this much) or `unknown` (`eur` is `null`).
- `eur` — the amount in EUR, rounded to 8 decimals, or `null` when nothing could be priced (never 0 for missing prices).
- `kind` — what the amount is: `reconstructed`, `list_price_equivalent`, `declared` or `scenario`; amounts of different kinds are never added.

### `sources[].economics.not_determinable[]`

- `reason` — why it cannot be said.
- `topic` — what is missing.

### `sources[].economics.plans`

- `available` — `false` without a `[[plan]]` for this tool that covers a day of the month.
- `days_with_plan` — days of the month a declared plan holds.
- `days_without_plan` — days without one.
- `declared` — what you state you pay: plan prices prorated by day plus extras.
- `extras` — one-off purchases (`[[plan_extra]]`) in the month.
- `meaning` — what `declared` and `on_plan_days` are, in words.
- `on_plan_days` — the list-price equivalent of the usage on the days a plan holds.
- `outside_plan_days` — the reconstruction of the usage on days without a plan.
- `reason` — why not, or `null`.
- `segments` — one per plan (or part of a plan) in the month.

### `sources[].economics.plans.declared`

- `completeness` — `exact`, `lower_bound` (some usage has no price, so the amount is at least this much) or `unknown` (`eur` is `null`).
- `eur` — the amount in EUR, rounded to 8 decimals, or `null` when nothing could be priced (never 0 for missing prices).
- `kind` — what the amount is: `reconstructed`, `list_price_equivalent`, `declared` or `scenario`; amounts of different kinds are never added.

### `sources[].economics.plans.extras[]`

- `currency` — its currency.
- `date` — day of the purchase.
- `declared` — the amount in EUR.
- `label` — your label.
- `price` — amount as declared.

### `sources[].economics.plans.extras[].declared`

- `completeness` — `exact`, `lower_bound` (some usage has no price, so the amount is at least this much) or `unknown` (`eur` is `null`).
- `eur` — the amount in EUR, rounded to 8 decimals, or `null` when nothing could be priced (never 0 for missing prices).
- `kind` — what the amount is: `reconstructed`, `list_price_equivalent`, `declared` or `scenario`; amounts of different kinds are never added.

### `sources[].economics.plans.on_plan_days`

- `completeness` — `exact`, `lower_bound` (some usage has no price, so the amount is at least this much) or `unknown` (`eur` is `null`).
- `eur` — the amount in EUR, rounded to 8 decimals, or `null` when nothing could be priced (never 0 for missing prices).
- `kind` — what the amount is: `reconstructed`, `list_price_equivalent`, `declared` or `scenario`; amounts of different kinds are never added.

### `sources[].economics.plans.outside_plan_days`

- `completeness` — `exact`, `lower_bound` (some usage has no price, so the amount is at least this much) or `unknown` (`eur` is `null`).
- `eur` — the amount in EUR, rounded to 8 decimals, or `null` when nothing could be priced (never 0 for missing prices).
- `kind` — what the amount is: `reconstructed`, `list_price_equivalent`, `declared` or `scenario`; amounts of different kinds are never added.

### `sources[].economics.plans.segments[]`

- `currency` — its currency.
- `days` — days.
- `declared` — days x monthly price / days of the calendar month (an amount of kind `declared`).
- `equivalent` — the usage on these days at list prices (an amount of kind `list_price_equivalent`).
- `equivalent_pct_of_declared` — `equivalent` as a share of `declared`, or `null`.
- `from` — first day in the month.
- `fx_rate` — EUR per unit, or `null` for EUR.
- `monthly_price` — the price you declared per month.
- `plan` — plan name.
- `to` — last day in the month.

### `sources[].economics.plans.segments[].declared`

- `completeness` — `exact`, `lower_bound` (some usage has no price, so the amount is at least this much) or `unknown` (`eur` is `null`).
- `eur` — the amount in EUR, rounded to 8 decimals, or `null` when nothing could be priced (never 0 for missing prices).
- `kind` — what the amount is: `reconstructed`, `list_price_equivalent`, `declared` or `scenario`; amounts of different kinds are never added.

### `sources[].economics.plans.segments[].equivalent`

- `completeness` — `exact`, `lower_bound` (some usage has no price, so the amount is at least this much) or `unknown` (`eur` is `null`).
- `eur` — the amount in EUR, rounded to 8 decimals, or `null` when nothing could be priced (never 0 for missing prices).
- `kind` — what the amount is: `reconstructed`, `list_price_equivalent`, `declared` or `scenario`; amounts of different kinds are never added.

### `sources[].economics.prices`

- `age_days` — days since `as_of`.
- `as_of` — date of the prices.
- `currency` — currency of the snapshot.
- `fx` — the exchange rate to EUR, or `null` for EUR.
- `sha256` — its hash.
- `snapshot_id` — id of the snapshot.
- `source` — where the prices come from.
- `stale` — `true` when older than `stale_after_days`.
- `stale_after_days` — the limit.
- `validity_unknown` — `true` when a price names no validity window.

### `sources[].economics.prices.fx`

- `date` — date of the rate.
- `from` — currency.
- `kind` — who stated it.
- `rate` — EUR per unit.
- `source` — where it comes from.
- `to` — `EUR`.

### `sources[].economics.reconciliation`

- `available` — `false` when the price table is not in USD (then `reason` says so), the source has no `cost-state`, or none could be compared.
- `causes` — outliers by cause.
- `confirmed` — `true` when the share reaches `confirmed_share_pct`, `false` when not, `null` when nothing was compared.
- `confirmed_share_pct` — 95.
- `currency` — `USD`.
- `deviation_pct_total` — reconstruction against the tool, in percent.
- `label` — always `estimated by the tool`: the tool's own list-price estimate, not a bill and not an agentmeter figure.
- `not_comparable` — sessions that could not be compared, by reason (`reason`, `sessions`).
- `outliers` — the ten largest deviations.
- `reading` — observation, interpretation and hypothesis.
- `reason` — why not, or `null`.
- `reconstructed_total` — our reconstruction for the same.
- `sessions_compared` — sessions compared.
- `sessions_tokens_agree` — compared sessions whose token counts agree with the tool's within 1 %.
- `sessions_tokens_agree_within` — of them, those within the cost tolerance.
- `sessions_with_tool_state` — sessions that have a `cost-state` entry.
- `sessions_within_tolerance` — compared sessions within the tolerance, for the models both sides hold.
- `sessions_within_tolerance_full` — of them, those also within it when the tool's cost of models the logs hold no request for is counted.
- `sessions_without_tool_state` — sessions in the logs with none.
- `sessions_unlogged_side_requests` — compared sessions outside the tolerance with cause `unlogged_side_requests`.
- `requests_outside_window` — requests of the compared sessions outside the window the tool counted (before the `startTime` of its run, after its latest entry), left out of the comparison.
- `share_within_pct` — `sessions_within_tolerance` as a share of `sessions_compared`.
- `tolerance_pct` — 2.
- `tool_only_models_usd` — the tool's cost of models the logs hold no request for (background calls the transcript does not store), not in the comparison.
- `tool_total` — the tool's cost over the compared sessions, for the models both sides hold.

### `sources[].economics.reconciliation.causes[]`

- `cause` — `tool_price_unknown`, `unlogged_side_requests`, `tool_counts_more_tokens`, `logs_hold_more_tokens`, `fast_or_region`, `prompt_tier` or `price_differs`.
- `sessions` — outliers with this cause.

### `sources[].economics.reconciliation.outliers[]`

- `cause` — one of the causes above.
- `deviation_pct` — ours against the tool's, or `null` when the tool's is 0.
- `models` — the models both sides hold.
- `reconstructed` — ours for the same.
- `session` — session id.
- `tool` — the tool's cost for the models both sides hold.
- `tool_only_models_usd` — the tool's cost of other models in the session.

### `sources[].economics.reconciliation.outliers[].reconstructed`

- `kind` — `tool_estimated` or `reconstructed`.
- `usd` — the amount in USD, as the tool and the price book state it.

### `sources[].economics.reconciliation.outliers[].tool`

- `kind` — `tool_estimated` or `reconstructed`.
- `usd` — the amount in USD, as the tool and the price book state it.

### `sources[].economics.reconciliation.reading`

- `hypothesis` — a statement that can be tested, with `statement`, `test` and `falsified_if`.
- `interpretation` — what it means and what it does not; for the break-even it carries the quota sentence.
- `observation` — what the logs show, as a sentence.

### `sources[].economics.reconciliation.reading.hypothesis`

- `falsified_if` — what would refute it.
- `statement` — the hypothesis.
- `test` — how to test it.

### `sources[].economics.reconciliation.reconstructed_total`

- `kind` — `tool_estimated` or `reconstructed`.
- `usd` — the amount in USD, as the tool and the price book state it.

### `sources[].economics.reconciliation.tool_only_models_usd`

- `kind` — `tool_estimated` or `reconstructed`.
- `usd` — the amount in USD, as the tool and the price book state it.

### `sources[].economics.reconciliation.tool_total`

- `kind` — `tool_estimated` or `reconstructed`.
- `usd` — the amount in USD, as the tool and the price book state it.

### `sources[].economics.reconstruction`

- `components` — one entry per token class, in this order: fresh, cache read, cache write 5m, cache write 1h, output; their sum is `total` (difference below 1e-6).
- `models` — per model, the most expensive first, with its own `components`.
- `requests` — requests in the month.
- `thinking` — the thinking part of the output.
- `tokens` — the month's tokens by class.
- `total` — the total of the components (an amount).
- `total_tokens` — all tokens together.
- `unpriced` — usage without a price, each with `model`, `requests` and `reason`; any entry makes `total` a lower bound.

### `sources[].economics.reconstruction.components[]`

- `class` — `fresh`, `cache_read`, `cache_write_5m`, `cache_write_1h` or `output`.
- `completeness` — `exact`, `lower_bound` (some usage has no price, so the amount is at least this much) or `unknown` (`eur` is `null`).
- `eur` — the amount in EUR, rounded to 8 decimals, or `null` when nothing could be priced (never 0 for missing prices).
- `kind` — what the amount is: `reconstructed`, `list_price_equivalent`, `declared` or `scenario`; amounts of different kinds are never added.
- `share_pct` — share of the total of the amounts, or `null`.
- `tokens` — tokens of the class.
- `unpriced_tokens` — tokens of the class without a price.

### `sources[].economics.reconstruction.models[]`

- `completeness` — `exact`, `lower_bound` (some usage has no price, so the amount is at least this much) or `unknown` (`eur` is `null`).
- `components` — as above, for this model.
- `eur` — the amount in EUR, rounded to 8 decimals, or `null` when nothing could be priced (never 0 for missing prices).
- `kind` — what the amount is: `reconstructed`, `list_price_equivalent`, `declared` or `scenario`; amounts of different kinds are never added.
- `model` — model name as the logs write it.
- `requests` — requests.
- `total_tokens` — all tokens.

### `sources[].economics.reconstruction.models[].components[]`

- `class` — as above.
- `completeness` — `exact`, `lower_bound` (some usage has no price, so the amount is at least this much) or `unknown` (`eur` is `null`).
- `eur` — the amount in EUR, rounded to 8 decimals, or `null` when nothing could be priced (never 0 for missing prices).
- `kind` — what the amount is: `reconstructed`, `list_price_equivalent`, `declared` or `scenario`; amounts of different kinds are never added.
- `share_pct` — share of this model's total.
- `tokens` — tokens.
- `unpriced_tokens` — tokens without a price.

### `sources[].economics.reconstruction.thinking`

- `completeness` — `exact`, `lower_bound` (some usage has no price, so the amount is at least this much) or `unknown` (`eur` is `null`).
- `eur` — the amount in EUR, rounded to 8 decimals, or `null` when nothing could be priced (never 0 for missing prices).
- `kind` — what the amount is: `reconstructed`, `list_price_equivalent`, `declared` or `scenario`; amounts of different kinds are never added.
- `part_of` — `output`: thinking is priced at the output rate and is already in the output component, never added.
- `requests` — requests in the month.
- `requests_with_field` — requests that record thinking tokens; the figure is a lower bound when not all do.
- `tokens` — thinking tokens the logs record.

### `sources[].economics.reconstruction.tokens`

- `cache_read` — cache reads.
- `cache_write_1h` — cache writes, 1 hour lifetime.
- `cache_write_5m` — cache writes, 5 minute lifetime.
- `fresh` — fresh input.
- `output` — output, thinking included.
- `requests` — requests.

### `sources[].economics.reconstruction.total`

- `completeness` — `exact`, `lower_bound` (some usage has no price, so the amount is at least this much) or `unknown` (`eur` is `null`).
- `eur` — the amount in EUR, rounded to 8 decimals, or `null` when nothing could be priced (never 0 for missing prices).
- `kind` — what the amount is: `reconstructed`, `list_price_equivalent`, `declared` or `scenario`; amounts of different kinds are never added.

### Scenarios

Only with `--scenario`; see [Scenarios](../scenarios/). A price scenario is not evidence of performance: it says what the same tokens would cost at other prices, nothing about whether another model or provider does the same work. Every amount carries `eur`, `kind` and `completeness`; the kind of a scenario is always `scenario`, the baseline's is `reconstructed`, and they are never added. A row has a difference to the baseline only when both sides are completely priced; otherwise `comparable` is `false` and `not_comparable_reason` says why. A price that is missing makes a figure a lower bound or `null`, never 0. `provider_model` and `subagents` have the same layout; the objects below `provider_model` are the same below `subagents`, where every row also has a `hypothesis`.

### `sources[].scenario`

- `assumptions` — the prices, token volume, cache treatment and currency the rows rest on.
- `days_in_month` — length of the month in days.
- `month` — the month, `YYYY-MM` (UTC).
- `not_determinable` — what a price scenario cannot say.
- `notice` — says what the figures are and are not, including that they are not evidence of performance.
- `provider_model` — every request of the month priced as the model that ran it at another book's prices, and as other models.
- `state` — `in_progress` or `complete`.
- `subagents` — only the sub-agent requests, priced as another model; each row a hypothesis.

### `sources[].scenario.assumptions`

- `amount_currency` — the currency of every amount of the scenario, the fields named `eur` and `delta_vs_baseline_eur` included: `EUR`, or the price currency all books share (e.g. `USD`) when one of them has no exchange rate to EUR. Then nothing is converted and no book's rate is used for another.
- `cache` — how the cache is treated: as observed, with the hit rates of `--cache-hit` as extra columns.
- `currency` — how every amount gets to EUR: the rate stored in its own book; or, when `amount_currency` is not `EUR`, that the amounts stay in the shared price currency.
- `items` — all assumptions as sentences; never empty.
- `prices` — the price books of the run (the baseline and each `--scenario-prices`).
- `speed_and_region` — what happens to the logged `speed` and region of a request priced as another model.
- `token_factor` — the factor applied to every token class of the scenario rows; 1 is no adjustment.
- `token_factor_note` — what the factor stands for and, at 1, the tokenizer difference it can show.
- `tokens` — the token volume priced: as logged, or the logged tokens times the factor.

### `sources[].scenario.assumptions.prices[]`

- `age_days` — days since `as_of`.
- `as_of` — the day the book as a whole was read from its source.
- `currency` — currency of the book.
- `fx` — the exchange rate to EUR, or `null` for EUR or without one.
- `id` — `baseline`, `alt-1`, `alt-2`, ... in the order of `--scenario-prices`; rows name it in `prices`.
- `role` — `baseline` or `alternative`.
- `sha256` — the snapshot's hash, or `null` for the table of `agentmeter.toml`.
- `snapshot_id` — the snapshot's id, or `null`.
- `source` — where the prices come from.
- `stale` — `true` when the book or a price used from it is older than `stale_after_days` or dated in the future.
- `stale_after_days` — the limit.
- `validity_unknown` — `true` when a price used from this book names no validity window.

### `sources[].scenario.assumptions.prices[].fx`

- `date` — date of the rate.
- `from` — currency.
- `kind` — who stated it.
- `rate` — EUR per unit.
- `source` — where it comes from.
- `to` — `EUR`.

### `sources[].scenario.not_determinable[]`

- `reason` — why it cannot be said.
- `topic` — what it is about.

### `sources[].scenario.provider_model`

- `available` — `false` when there is nothing to price (no requests, no sub-agent requests, or no `--scenario-model` for the sub-agent section); then `reason` says why.
- `baseline` — the requests as run, at the prices of the baseline book; `null` when not available.
- `caveats` — what the rows cannot say, as sentences; never empty when available.
- `reason` — why not available, or `null`.
- `rows` — the scenarios, one per combination of model and price book.

### `sources[].scenario.provider_model.baseline`

- `completeness` — `exact`, `lower_bound` (some usage has no price, so the amount is at least this much) or `unknown` (`eur` is `null`).
- `eur` — the amount in EUR, rounded to 8 decimals, or `null` when nothing could be priced (never 0 for missing prices).
- `kind` — `scenario` for every row and hit rate; `reconstructed` for a baseline. Amounts of different kinds are never added, and no field sums scenarios.
- `prices_used` — the price entries used, each with its provenance.
- `requests` — requests priced.
- `tokens` — their tokens, as logged.
- `unpriced` — usage that has no price, per model and reason; empty when everything is priced.

### `sources[].scenario.provider_model.baseline.prices_used[]`

- `entry` — the `model` of the price entry used, which may end in `*`.
- `as_of` — the day the price was read from its source; the same value as `retrieved_at`.
- `source` — the source of the entry.
- `age_days` — days between `as_of` and today.
- `origin` — where the price came into the file: `manual`, `provider_page`, `openrouter_api`, `litellm_json` or `derived`.
- `quality` — `listed`, `aggregator`, `derived` or `assumed` (your own assumption, e.g. the cost rate of a local model).
- `retrieved_at` — the day the price was read from its source.
- `valid_from` — the first day the source says the price holds, or `null`: unknown, not unlimited.
- `valid_to` — the last day, or `null`.
- `valid_status` — `in_window` or `unknown` (the entry names no window; the price is that of the day it was read).

### `sources[].scenario.provider_model.baseline.tokens`

- `cache_read` — cache reads.
- `cache_write_1h` — cache writes, 1 hour lifetime.
- `cache_write_5m` — cache writes, 5 minute lifetime.
- `fresh` — fresh input.
- `output` — output, thinking included.
- `requests` — requests.

### `sources[].scenario.provider_model.rows[]`

- `by_hit_rate` — the same row at the hit rates of `--cache-hit`; empty without it.
- `change` — `same_models_other_prices` (every request priced as the model that ran it, with this book's prices) or `other_model` (every request priced as `model`).
- `completeness` — `exact`, `lower_bound` (some usage has no price, so the amount is at least this much) or `unknown` (`eur` is `null`).
- `eur` — the amount in EUR, rounded to 8 decimals, or `null` when nothing could be priced (never 0 for missing prices).
- `kind` — `scenario`. Amounts of different kinds are never added.
- `comparable` — `true` when both this row and the baseline are completely priced.
- `delta_vs_baseline_eur` — `eur` minus the baseline's, only when `comparable`, else `null`.
- `hypothesis` — only on sub-agent rows, else `null`.
- `label` — the row in words.
- `model` — the model the tokens are priced as, or `null` for `same_models_other_prices`.
- `not_comparable_reason` — why there is no difference, or `null`.
- `notes` — what was assumed for this row, e.g. requests priced at standard rates.
- `prices` — the `id` of the book in `assumptions.prices`.
- `prices_used` — the price entries used, each with its provenance.
- `requests` — requests priced.
- `tokens` — the tokens as priced: the logged ones times the token factor.
- `unpriced` — usage that has no price, per model and reason.

### `sources[].scenario.provider_model.rows[].by_hit_rate[]`

- `completeness` — as above.
- `delta_vs_baseline_eur` — `eur` minus the baseline's when both are completely priced, else `null`.
- `eur` — as above.
- `hit_rate_pct` — the share of the prompt tokens assumed to be cache reads.
- `kind` — `scenario`.
- `read_tokens` — cache reads at this level.

### `sources[].scenario.provider_model.rows[].prices_used[]`

- `entry` — the `model` of the price entry used, which may end in `*`.
- `as_of` — the day the price was read from its source; the same value as `retrieved_at`.
- `source` — the source of the entry.
- `age_days` — days between `as_of` and today.
- `origin` — where the price came into the file: `manual`, `provider_page`, `openrouter_api`, `litellm_json` or `derived`.
- `quality` — `listed`, `aggregator`, `derived` or `assumed` (your own assumption, e.g. the cost rate of a local model).
- `retrieved_at` — the day the price was read from its source.
- `valid_from` — the first day the source says the price holds, or `null`: unknown, not unlimited.
- `valid_to` — the last day, or `null`.
- `valid_status` — `in_window` or `unknown` (the entry names no window; the price is that of the day it was read).

### `sources[].scenario.provider_model.rows[].tokens`

- `cache_read` — cache reads.
- `cache_write_1h` — cache writes, 1 hour lifetime.
- `cache_write_5m` — cache writes, 5 minute lifetime.
- `fresh` — fresh input.
- `output` — output, thinking included.
- `requests` — requests.

### `sources[].scenario.provider_model.rows[].unpriced[]`

- `model` — the model, or `(all models)` when no exchange rate is stored.
- `reason` — `no price`, `no price valid on the days of use`, what the entry lacks or the missing exchange rate.
- `requests` — requests affected.

### `sources[].scenario.subagents`

- `available` — `false` when there is nothing to price (no requests, no sub-agent requests, or no `--scenario-model` for the sub-agent section); then `reason` says why.
- `baseline` — the requests as run, at the prices of the baseline book; `null` when not available.
- `caveats` — what the rows cannot say, as sentences; never empty when available.
- `reason` — why not available, or `null`.
- `rows` — the scenarios, one per combination of model and price book.

### `sources[].scenario.subagents.rows[].hypothesis`

- `falsified_if` — what would show the hypothesis wrong.
- `statement` — the hypothesis: tasks like the logged ones could run on the model at the cost shown without a worse result.
- `test` — the experiment that would test it, with a minimum group size.

### `actuals`

- `files` — the files read, in the order given, each with its hash.
- `logs_read` — the sources whose logs were read; the reconstruction pools their requests.
- `month_filter` — the `--month` limit as `YYYY-MM`, or `null` for every month the files hold.
- `notice` — says what paid and reconstructed amounts are and that they are never added or mixed.
- `plan_context` — the plan figures of `--economics` for each month of a row and each source, beside the paid amounts and never part of them.
- `prices` — the price book the reconstruction used.
- `rows` — one per month, provider and currency of the files, ascending.
- `tolerance_pct` — a deviation within this share of the paid basis is not called one (uncalibrated).

### `actuals.files[]`

- `bytes` — size of the file.
- `entries` — entries the file holds.
- `file` — the file name without its directory.
- `format` — `agentmeter-actuals` or `anthropic-cost-report`.
- `sha256` — SHA-256 of the file's bytes: the origin of every paid amount taken from it.
- `source` — where the figures come from, as the file says (`source`), or the name of the API for a cost report.

### `actuals.prices`

- `as_of` — the day the book was read from its source.
- `currency` — currency of the book.
- `snapshot_id` — the snapshot's id, or `null` for the table of `agentmeter.toml`.
- `source` — where the prices come from.

### `actuals.rows[]`

- `basis` — the amount the reconstruction is set against and how it was derived.
- `deviation` — the reconstruction against the basis.
- `models` — per model: the paid lines of the files against the reconstruction of that model.
- `month` — `YYYY-MM` (UTC).
- `notes` — what to know about this row, as sentences.
- `origin` — the files the paid amount comes from.
- `paid` — what the files state was paid, in total.
- `paid_items` — usage, discount, fees and tax as their own items.
- `period` — whole month or the days the files cover.
- `possible_causes` — hypotheses for a deviation outside the tolerance; empty otherwise or when nothing was compared.
- `provider` — as the file names it.
- `reconstructed` — the tokens of the logs for the models of the files, times the price book.
- `state` — `in_progress` or `complete`.

### `actuals.rows[].period`

- `days_covered` — days the files cover (all of the month for a statement).
- `days_in_month` — length of the month in days.
- `whole_month` — `false` for day-level files: the reconstruction then counts only those days.

### `actuals.rows[].paid`

- `amount` — the amount in `currency`, or `null` when it is not determinable; never 0 for a missing figure.
- `completeness` — `exact`, `lower_bound` or `unknown` (`amount` is `null` exactly then).
- `currency` — currency code of the amount.
- `kind` — `paid`: stated in a file, never computed.

### `actuals.rows[].paid_items`

- `discount` — a discount or credit, subtracted from usage.
- `fees` — fees such as on buying credit.
- `tax` — tax; agentmeter does not compute any.
- `usage` — the usage amount before discount, fees and tax.

Each of the four is an object with the fields below, shown for `usage`.

### `actuals.rows[].paid_items.usage`

- `amount` — the amount the file states, or `null`.
- `currency` — currency code.
- `reason` — why it is not determinable, or `null`.
- `state` — `stated` or `not_determinable`.

### `actuals.rows[].origin[]`

- `evidence` — `statement` (figures as the user wrote them) or `api_cost_report` (an API cost report: not an invoice).
- `file` — file name.
- `format` — file format.
- `sha256` — hash of the file.
- `source` — where the figures come from, as the file says.

### `actuals.rows[].basis`

- `amount` — what the reconstruction is set against, in the currency of the paid amount.
- `complete` — `false` when an item the basis depends on is not stated: the basis may still hold it.
- `currency` — currency code.
- `derived_from` — `lines_with_model` (paid lines that name a model), `usage` (the usage amount of the file), `total_less_stated_items` (the total less the tax and fees the file states, plus a stated discount) or `mixed`.
- `not_reconstructed` — paid lines without a model (web search, code execution): in `paid`, not in the basis; `null` when there are none.
- `unknown_items` — `tax`, `fees` or `discount` that the file does not state where the basis depends on them.

### `actuals.rows[].reconstructed`

- `amount` — the reconstruction in the currency of the paid amount, or `null`.
- `completeness` — `exact`, `lower_bound` (a model, class or modifier without a price) or `unknown`.
- `currency` — currency code of the paid amount.
- `fx` — the exchange rate used between the currency of the book and the paid amount, or `null` when none was needed.
- `kind` — `reconstructed`.
- `native_amount` — the same figure in the currency of the price book, before any rate.
- `native_currency` — currency of the price book.
- `reason` — why `amount` is not determinable (no model named, no rate, no price), or `null`.
- `requests` — requests of the scope in the covered period.
- `scope_models` — the model names or `prefix*` patterns of the files; only requests of these models count.
- `tokens` — the tokens of those requests.
- `unpriced` — usage without a price; any entry makes the amount a lower bound.

### `actuals.rows[].reconstructed.tokens`

- `cache_read` — cache reads.
- `cache_write_1h` — cache writes, 1 hour lifetime.
- `cache_write_5m` — cache writes, 5 minute lifetime.
- `fresh` — fresh input.
- `output` — output, thinking included.
- `requests` — requests.

### `actuals.rows[].reconstructed.fx`

- `date` — date of the rate.
- `from` — currency of the price book.
- `origin` — `file` (the `fx` block of a file you gave) or `price_book`.
- `rate` — units of `to` per unit of `from`.
- `source` — where the rate comes from.
- `to` — currency of the paid amount.

### `actuals.rows[].reconstructed.unpriced[]`

- `model` — the model, `(no model name)` where the log has none.
- `reason` — `no price`, `no price valid on the days of use`, what the entry lacks, or a modifier without a price.
- `requests` — requests affected.

### `actuals.rows[].models[]`

- `deviation_pct` — reconstruction against the paid lines of this model in percent, or `null`.
- `model` — the model as the files or the logs name it.
- `paid` — the paid lines of this model, or `null` when the files hold none.
- `reconstructed` — the reconstruction of this model.
- `requests` — its requests in the covered period.

### `actuals.rows[].models[].paid`

- `amount` — the amount in `currency`, or `null` when it is not determinable; never 0 for a missing figure.
- `completeness` — `exact`, `lower_bound` or `unknown` (`amount` is `null` exactly then).
- `currency` — currency code of the amount.
- `kind` — `paid`.

### `actuals.rows[].models[].reconstructed`

- `amount` — the amount in `currency`, or `null` when it is not determinable; never 0 for a missing figure.
- `completeness` — `exact`, `lower_bound` or `unknown` (`amount` is `null` exactly then).
- `currency` — currency code of the amount.
- `kind` — `reconstructed`.

### `actuals.rows[].deviation`

- `compared` — `false` when one side is not determinable; then no figure follows.
- `completeness` — `exact`, `lower_bound` (the reconstruction is a lower bound) or `unknown`.
- `currency` — currency code of `difference`.
- `difference` — reconstruction minus basis, or `null`.
- `pct` — reconstruction against the basis in percent (negative: the reconstruction is lower), or `null`.
- `reason` — why nothing was compared, or `null`.
- `tolerance_pct` — the tolerance.
- `within_tolerance` — whether `pct` is within the tolerance, or `null`.

### `actuals.rows[].possible_causes[]`

- `cause` — an id such as `tax`, `credit_fee`, `missing_prices`, `logs_incomplete`, `discount_or_credits`, `batch_or_service_tier`, `price_book_too_high`, `timezone`, `other_account`, `exchange_rate`, `month_in_progress`.
- `falsified_if` — what would show it wrong.
- `statement` — the hypothesis, worded as a possibility.
- `test` — how to test it.

### `actuals.plan_context[]`

- `available` — `false` when no `[[plan]]` of this source holds a day of the month; then `reason` says why.
- `declared` — what you declared for the plan, prorated by day (`declared`); `null` when not available.
- `meaning` — says that neither this nor the equivalent is a payment.
- `month` — `YYYY-MM`.
- `on_plan_days` — the usage of the plan days at list prices (`list_price_equivalent`); `null` when not available.
- `outside_plan_days` — the usage of days no plan holds (`reconstructed`); `null` when not available.
- `reason` — why not available, or `null`.
- `tool` — `claude` or `codex`.

### `actuals.plan_context[].declared`

- `completeness` — `exact`, `lower_bound` or `unknown`.
- `eur` — the amount in EUR, or `null`.
- `kind` — `declared`.

### Tasks

Only with `--tasks`; see [Tasks](../tasks/). A task is a window you set; its figures are the requests of its project inside it, never a measure of the work, and outcome and rating are self-reported. Amounts carry `eur`, `kind` (`reconstructed`) and `completeness`; a missing price makes a cost a lower bound or `null`, never 0. The task file and the output of `--task-start`, `--task-end`, `--task-add`, `--task-list` and `--task-delete` are described on that page.

### `sources[].tasks`

- `attribution` — how requests are assigned to a task: by project and window.
- `comparison` — closed tasks with a variant, grouped and compared.
- `not_determinable` — what the data cannot say: task boundaries, quality of the result, outcome and rating.
- `notice` — says what the figures are and are not.
- `open` — tasks without an end: listed, not costed.
- `prices` — the price book of the costs, or `null` without one (then tokens only and every `cost` is `null`).
- `tasks` — the closed tasks whose start lies in the period, by start.

### `sources[].tasks.prices`

- `currency` — currency of the book; amounts are in EUR at its exchange rate.
- `retrieved_at` — the day the book was read from its source.
- `snapshot_id` — the snapshot, or `null` for the table of `agentmeter.toml`.
- `source` — where the prices come from.

### `sources[].tasks.tasks[]`

- `cost` — the requests priced one by one, kind `reconstructed`; `null` without a price book.
- `duration_ms` — length of the window.
- `from` — start of the window (UTC).
- `id` — the task's id in the task file.
- `label` — your label.
- `main_requests` — requests of the main sessions.
- `models` — the models of the requests, with their count.
- `outcome` — `done`, `failed`, `abandoned` or `unknown`, as you stated it.
- `parallel` — sessions of other projects with requests in the window: named, not counted.
- `project` — the project whose requests count.
- `rating` — 1 to 5 as you gave it, or `null`.
- `requests` — requests of the project at or after `from` and before `to`.
- `self_reported` — always `true`: outcome and rating are your statement.
- `sessions` — sessions of the project with requests in the window.
- `sub_requests` — requests of sub-agents.
- `to` — end of the window (UTC), not included.
- `tokens` — the tokens of those requests by class.
- `total_tokens` — all of them together.
- `unpriced` — requests the book has no complete price for; any entry makes `cost` a lower bound.
- `variant` — the variant name, or `null`.

### `sources[].tasks.tasks[].tokens`

- `cache_read` — cache reads.
- `cache_write_1h` — cache writes with a one-hour lifetime.
- `cache_write_5m` — cache writes with a five-minute lifetime.
- `fresh` — input neither read from nor written to the cache.
- `output` — output tokens, thinking included.
- `requests` — the requests counted.

### `sources[].tasks.tasks[].models[]`

- `model` — the model name as logged (`unknown` without one).
- `requests` — its requests in the window.

### `sources[].tasks.tasks[].cost`

- `completeness` — `exact`, `lower_bound` or `unknown`.
- `eur` — the amount in EUR, or `null` when nothing could be priced.
- `kind` — `reconstructed`.

### `sources[].tasks.tasks[].unpriced[]`

- `model` — the model.
- `reason` — `no price`, `no price valid on that day`, `no exchange rate to EUR`, or the rates the entry lacks.
- `requests` — requests concerned.

### `sources[].tasks.tasks[].sessions[]`

- `continued_after` — the session has requests at or after the end, which do not count.
- `requests` — its requests in the window.
- `session` — the session id.
- `started_before` — the session has requests before the start, which do not count.
- `sub_requests` — of these, requests of sub-agents.

### `sources[].tasks.tasks[].parallel[]`

- `project` — the other project.
- `requests` — its requests in the window.
- `session` — the session id.

### `sources[].tasks.open[]`

- `from` — when it started (UTC).
- `id` — the task's id.
- `label` — your label.
- `project` — its project.
- `variant` — the variant name, or `null`.

### `sources[].tasks.comparison`

- `comparable` — `true` when at least two groups have `min_n` tasks each.
- `confounders` — differences between the groups other than the variant that the data shows: projects, models, months.
- `differences` — only when `comparable`: the observed differences of medians against the first group.
- `groups` — one per variant, by name.
- `hypothesis` — what a comparison tests (`statement`, `test`, `falsified_if`); with too few tasks it says what is not tested yet.
- `min_n` — tasks a group needs, `5`.
- `statement` — the result in words; `too few tasks to compare (n < 5)` below `min_n`. Never a significance claim or a ranking.
- `without_variant` — closed tasks without a variant, not grouped.

### `sources[].tasks.comparison.groups[]`

- `cost_eur` — median and range of the cost in EUR (fields as `total_tokens`), or `null` unless every task of the group has a complete price.
- `cost_kind` — `reconstructed`.
- `duration_ms` — median and range of the window length (fields as `total_tokens`).
- `models` — the models the group's tasks ran on.
- `months` — the months (`YYYY-MM`) the tasks started in.
- `n` — closed tasks of the variant.
- `outcome_pct` — the outcomes in percent of `n` (fields as `outcomes`).
- `outcomes` — the outcomes by count.
- `projects` — the projects of the tasks.
- `rated` — tasks with a rating.
- `rating_median` — median rating, or `null` when none is rated.
- `requests` — median and range of the requests (fields as `total_tokens`).
- `total_tokens` — median and range of the tokens.
- `variant` — the variant name.

### `sources[].tasks.comparison.groups[].outcomes`

- `abandoned` — tasks closed as abandoned.
- `done` — tasks closed as done.
- `failed` — tasks closed as failed.
- `unknown` — tasks closed without an outcome.

### `sources[].tasks.comparison.groups[].total_tokens`

- `max` — largest value.
- `median` — median (the mean of the middle two for an even `n`).
- `min` — smallest value.

### `sources[].tasks.comparison.differences[]`

- `difference` — `median` minus `reference_median`.
- `median` — the median of `variant`.
- `metric` — `cost_eur`, `total_tokens`, `duration_ms`, `requests` or `rating`; a metric that a group has no value for is left out.
- `reference` — the first group's variant.
- `reference_median` — its median.
- `variant` — the variant compared with it.

### `sources[].tasks.comparison.hypothesis`

- `falsified_if` — what would show it wrong.
- `statement` — the hypothesis.
- `test` — how to test it.

### `sources[].tasks.not_determinable[]`

- `reason` — why.
- `topic` — what cannot be determined.
