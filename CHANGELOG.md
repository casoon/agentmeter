# Changelog

All notable changes to agentmeter are listed here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project follows
[Semantic Versioning](https://semver.org/): while the version is 0.x, minor releases may change
behaviour.

## [Unreleased]

### Changed

- **Pages:** the project site uses the current shared theme (0.30.2).


## [0.7.1] - 2026-12-15

### Changed

- **Install:** each release ships an installer for macOS and Linux, `agentmeter-installer.sh`, which checks the SHA-256 and installs into `~/.local/bin`. Release archives are named `agentmeter-<target>.tar.gz` without the version, and the combined checksum file is `sha256.sum`. Details: [README](https://github.com/casoon/agentmeter#install).

## [0.7.0] - 2026-12-15

### Added

- **CLI:** cost per task (experimental): `--task-start`, `--task-end`, `--task-add`, `--task-list` and `--task-delete` mark tasks as windows in a project; `--tasks` shows the requests, tokens and cost inside each window, names parallel sessions of other projects and compares named variants by medians once each has 5 tasks. Details: [Tasks](https://casoon.github.io/agentmeter/docs/reference/tasks/).
- **CLI:** `--explain` shows the cost reports (`--economics`, `--scenario`, `--actuals`) in text with their assumptions, caveats and evidence blocks; without it the text keeps the figures, their kinds, the price snapshot, the quota note and what cannot be determined. Details: [Economics](https://casoon.github.io/agentmeter/docs/reference/economics/#short-text-and---explain).

### Changed

- **CLI:** the data-quality block is shorter: unknown entry types as counts with the three most frequent, the log's speed and region labels only when one is not the default, the cost-state line without its per-model list, and no cache-miss reasons; the JSON keeps all of it.
- **CLI:** the summary shows months instead of days when the period has more than 31 days with data; `--since 31d` lists them by day.
- **CLI:** the cost-state check of `--economics` lists five outliers in text, ten with `--explain`.

### Fixed

- **CLI:** `--scenario` compares books that list prices in the same currency, one of them without an exchange rate, in that currency instead of marking every row not comparable. Details: [Scenarios](https://casoon.github.io/agentmeter/docs/reference/scenarios/#books-in-one-currency-without-a-rate).
- **Codex:** rate-limit windows logged one minute short of a whole hour (299 minutes, 10079 minutes) count as that window and are merged with it, in the text and the JSON. Details: [JSON reference](https://casoon.github.io/agentmeter/docs/reference/json/).

## [0.6.0] - 2026-12-15

### Added

- **Claude Code:** the metadata read from each log is cached in `<data dir>/cache/claude/` and reused while the log is unchanged; `--no-cache` reads without it. Details: [Log formats](https://casoon.github.io/agentmeter/docs/reference/log-formats/#read-cache).

### Changed

- **Claude Code:** log files are read on several threads and applied in file order, so reading many logs takes a fraction of the time; the result is the same as before.

## [0.5.0] - 2026-12-14

### Added

- **CLI:** `--subagents` groups agents by the type their log names (`agentType` of the agent's meta file) and shows type and recorded depth per agent; an agent another agent started is assigned to that parent where its log was read. Details: [JSON reference](https://casoon.github.io/agentmeter/docs/reference/json/).
- **CLI:** `--subagents` splits each agent type by the model its meta file asked for (alias, full id, `inherit`, none: unknown) and the model that ran, with an amount per row under `--prices` and a hint when agents with no model named run on a pricier model than most of their type. Details: [JSON reference](https://casoon.github.io/agentmeter/docs/reference/json/).
- **CLI:** the summary shows the thinking share of the output where the log records it (Claude Code and Codex), and for Codex the rate-limit readings the log carries: peak and latest share per window, and how many windows reached 90 % and 100 %.
- **CLI:** `cache-rebuild` and the data-quality block list the reason the Claude Code log gives for a missed cache, in the log's own labels; the cause of a rebuild is not changed by it.

- **CLI:** `--budget` prices a month (`--month`) with a price table in your `agentmeter.toml` and shows an estimate, the daily rate and a projection. Declared amount and estimate stay apart, a missing price is never 0, no network, no bundled prices. Details: [Budget](https://casoon.github.io/agentmeter/docs/reference/budget/).
- **CLI:** `--save-daily` writes token counts per day and model to `<data dir>/daily/<tool>.json`, so `--budget` survives the deletion of old logs; only on request, numbers only.
- **CLI:** `--prices-import <file> --format openrouter|litellm|agentmeter` turns a price file you downloaded into an unchangeable snapshot named by its hash; `--prices <id|file>` prices `--budget` and the cache estimate with it, `--prices-diff <a> <b>` compares two. No network code. Details: [Price snapshots](https://casoon.github.io/agentmeter/docs/reference/prices/).
- **CLI:** `--budget` prices prompt-size tiers (Haiku 5.5 above 100,000 tokens), fast mode and region where the snapshot names them, and every price in the report carries `origin`, `quality`, `retrieved_at` and its validity window; a missing class, tier, modifier or exchange rate makes the figure a lower bound, never 0.
- **CLI:** the data-quality block shows Claude Code's own cost estimate (`cost-state`), marked as estimated by the tool, apart from agentmeter's figures, plus counts of `speed`, `inference_geo` and web searches; no price changes. Details: [JSON reference](https://casoon.github.io/agentmeter/docs/reference/json/).
- **CLI:** `--economics` shows a month's cost per token class, your plan history (`[[plan]]` in `agentmeter.toml`, prorated by day) with the API list-price equivalent apart from what you declared, a break-even with range and assumptions (the quota is not local), cache hit rate scenarios, model-switch cost and a comparison with Claude Code's own `cost-state` estimate over the window it counted, with the requests its transcript does not store named apart. Every amount carries its kind and completeness. Details: [Economics](https://casoon.github.io/agentmeter/docs/reference/economics/).
- **CLI:** `--scenario` prices a month's tokens again at other snapshots' prices, as other models, at other cache hit rates or with a token factor, and sub-agent requests as another model as a hypothesis. A price scenario, not evidence of performance; a missing price is never 0. Details: [Scenarios](https://casoon.github.io/agentmeter/docs/reference/scenarios/).
- **CLI:** `--actuals <file>` reads what you paid (own format, or Anthropic's cost report that you fetched yourself) and sets each month and provider beside the reconstruction and the plan figures, never added; deviation in percent with possible causes as hypotheses, tax, fees and discount as their own items. Files are only read, no network. Details: [Paid amounts](https://casoon.github.io/agentmeter/docs/reference/actuals/).

### Changed

- **CLI:** the daily file written by `--save-daily` is `schema_version` 2 and also splits by `speed`, region and prompt size; files of version 1 stay readable, their days count as "prompt size unknown". Details: [Budget](https://casoon.github.io/agentmeter/docs/reference/budget/).
- **CLI:** `sources[].budget` gains `lines`, `native`, `prices.snapshot_id` and price provenance fields; existing fields and the `[prices]` table of `agentmeter.toml` work as before.
- **Core:** `PriceBook` is the one source of prices; `cache-rebuild` no longer holds price constants (`evaluate_with` takes a book), `Config::price_for` is replaced by `Config::price_book`, and `daily::Days` is keyed by bucket.
- **Pages:** the project site uses the current shared theme (0.27.0).
- **Pages:** the footer links the matching CASOON service page.
- **Pages:** the start page is also available in German at [`/de/`](https://casoon.github.io/agentmeter/de/), with a language switch in the header; documentation and examples stay English.
- **Pages:** the start page shows one finding in the hero instead of the full output, followed by the way from the logs to a finding, the session start with `--probe`, the reports, what is read and the limits; the examples gain the `--probe` output on the sample logs.
- **Pages:** the README demo and the findings example show the output of 0.4.1, with the file links of the evidence lines; the link targets name `/Users/me` instead of the author's home directory.

### Fixed

- **CLI:** the 1 h estimate of `cache-rebuild` prices cache reads per model (0.05× for Opus 5.5 and Sonnet 5.5, 0.025× for Fable and Mythos, 0.1× otherwise) instead of 0.1× for all; the verdict "lever" or "5 min fits" can change for those models.

## [0.4.1] - 2026-12-10

### Changed

- **Pages:** the examples and the README demo show the output of 0.4.0: the demo runs `--report overview --probe` on the synthetic sample logs, and the summary and findings examples come from one author's logs with the project names replaced.

### Fixed

- **CLI:** the evidence lines of a finding link their log file again on a terminal with colour. Since 0.3.1 the link showed up there as text (`^[]8;;file:///…`) and broke the line; the other reports were not affected.

## [0.4.0] - 2026-12-09

### Added

- **CLI:** `--renderreport` prints the summary, projects and findings as a request for [renderreport](https://github.com/casoon/renderreport) instead of text, so `agentmeter --renderreport | renderreport render - -o usage.pdf` makes a PDF. agentmeter itself gets no new dependency.

### Changed

- **Pages:** the project site uses the current shared theme (0.23.2).

## [0.3.1] - 2026-11-10

### Changed

- **CLI:** reading the logs shows a progress bar on stderr per source once it takes longer than a second, so the menu and the reports no longer wait on an empty screen with large logs. Nothing is shown when stderr is not a terminal.
- **CLI:** the text output marks every state with one set of symbols: `➜` for a lever or an observed rule, `ℹ` to look at, `✔` fine or nothing to report, `⊝` not measurable, and `⚠` / `✖` for notes and problems while reading. They replace `◆`, `?`, `✓`, `·`, `!` and `✗`; the JSON output is unchanged.
- **CLI:** on a terminal the log file of an evidence line is a link that opens the file. Pipes and `NO_COLOR` get the plain path as before.
- **CLI:** compressed Codex rollouts are decompressed on several threads, so reading large Codex logs takes a fraction of the time. The figures are unchanged.

## [0.3.0] - 2026-11-10

### Added

- **CLI:** `--report overview|changes|waste|start|ai` answers one question with several analyses at once, so the single options need not be known; `--help` lists the reports first. Details: [Usage](https://github.com/casoon/agentmeter#usage).
- **CLI:** `--subagents` shows the run time Claude Code logs for a finished agent run, per agent and added up per session (JSON `logged_runs`, `logged_run_ms`). It is wall time with waiting; background agents are assigned with `--tool-calls`, and an agent without a record stays unknown. Details: [Subagents](https://github.com/casoon/agentmeter#subagents---subagents).

### Changed

- **CLI:** the menu offers these five reports instead of one row per view and rule. A row that reads tool calls or starts `claude` says so before it is chosen; the overview and the comparison still read usage metadata only.
- **Pages:** the overview and the home page describe the released state and the analyses added in 0.2.0, and the privacy text names what `--tool-calls` and `--skills` read.

## [0.2.0] - 2026-11-10

### Added

- **CLI:** `--instructions <dir>` lists the instruction files that apply to a directory by each agent's own loading rules, with source, size, estimated tokens and load state, and reports `broken-import`, `duplicate-instructions`, `base-size` and `load-limit`. JSON key `instructions` ([#12](https://github.com/casoon/agentmeter/issues/12)).
- **CLI:** `--tool-calls` also reads tool calls and results and reports `repeat-read`, `repeat-failure` and `large-output` with sample, counter-examples and next step. Only ids, tool names, file paths, command fingerprints and result sizes are kept; Codex measures `large-output` only. JSON key `tool_calls` ([#13](https://github.com/casoon/agentmeter/issues/13)).
- **CLI:** `--transitions` prints a timeline per log file of session starts, resumes and forks, compactions and pauses with the context around each; with `--tool-calls` also the areas read again after a compaction. A pause or a new chat is a marker, never a verdict. JSON key `transitions` ([#14](https://github.com/casoon/agentmeter/issues/14)).
- **CLI:** `--subagents` splits each session's usage into its own requests and those of the agents it delegated to, assigning an agent only where the log names its parent, and lists overlapping runs. JSON key `subagents` ([#15](https://github.com/casoon/agentmeter/issues/15)).
- **CLI:** `--changed-on <date>` (optional `--change-label`) puts the period before a change date you give next to the equally long period since it. The date is never guessed and a difference is not presented as an effect of the change. JSON key `before_after` ([#16](https://github.com/casoon/agentmeter/issues/16)).
- **CLI:** `--capture <name> --since <period>` saves the comparison figures of one source and period in a local JSON file (numbers only); `--captures` lists them, `--compare-captures <earlier> <later>` compares two and `--delete-capture <name>` removes one ([#16](https://github.com/casoon/agentmeter/issues/16)).
- **CLI:** `--ai-report` prints a compact diagnosis report as one line of JSON for an AI to evaluate: scope and limitations first, then the first findings (`--ai-report-max <n>`), each separating measurement, uncertainty and guess. No prompt, command, output or configuration text is taken over. JSON key `ai_report` ([#17](https://github.com/casoon/agentmeter/issues/17)).
- **CLI:** `--compare <Nd>` puts the last N days next to the N days before them, with both values, absolute and relative change and the denominators; too-short windows and model shifts are named as limitations. It shows changes, not causes. JSON key `compare` ([#18](https://github.com/casoon/agentmeter/issues/18)).
- **CLI:** `--skills` shows which installed Claude Code skills were called in the period and which were not observed, with the estimated size of each entry in the session-start skill list. No skill content or arguments are kept; Codex is "not measurable". JSON key `skills` ([#19](https://github.com/casoon/agentmeter/issues/19)).
- **CLI:** `--compaction-causes` groups the compactions by project, model and session and words patterns as hints, never as the cause; `--compaction-settings` also reads today's `autoCompactWindow` and `autoCompactEnabled` and compares them with the observed sizes. JSON key `compaction_causes` ([#20](https://github.com/casoon/agentmeter/issues/20)).
- **CLI:** the data quality names days without requests inside a source's period, as neither pause nor lost logs, and `--retention` reads `cleanupPeriodDays` and says when the oldest request is close to it. JSON fields `data_quality.gaps`, `compare.*.gaps` and `retention` ([#21](https://github.com/casoon/agentmeter/issues/21)).

### Changed

- **Pages:** the project site uses the current shared theme (0.12.6).

## [0.1.1] - 2026-10-31

### Fixed

- **CLI:** text output stays within the terminal width, at most 88 columns: evidence lines and long paths break after `/` and before ` · ` with an indent, and the sessions and projects tables shrink their bars instead of spilling over ([#2](https://github.com/casoon/agentmeter/issues/2)).

## [0.1.0] - 2026-10-30

### Added

- **CLI:** `agentmeter` reads Claude Code session logs (`~/.claude/projects`, `CLAUDE_CONFIG_DIR`) and prints a summary with days and compactions; `--sessions`, `--projects`, `--findings`, `--since <Nd|date>`, `--project <name>` and `--json` select and filter. Read-only, no network.
- **Adapter:** merges streaming duplicates and drops sub-agent replays, reads cache writes by lifetime (5 min / 1 h) from the nested `cache_creation` object, and counts unreadable lines, unknown entry types and unknown usage fields instead of failing.
- **Findings:** `baseline-load`, `cache-rebuild`, `compact-thrash`, `big-context` and `long-session` report an observation with rule version, measure, denominator, sample, evidence (file and event id), certainty, counterexamples and a next step. None is an error; thresholds are uncalibrated.
- **Data quality:** the report states the observed period, files without usage, unreadable entries and rules that could not be measured, and separates "no analysis possible" from "no findings".
- **Codex adapter:** reads Codex CLI rollouts (`$CODEX_HOME` or `~/.codex`) from the running `token_count` totals, ignoring repeated events and replayed parent history. Compressed `.jsonl.zst` files are streamed within limits; damaged ones are counted, never fatal. Rules that need cache writes or compaction sizes report "not measurable" instead of guessing.
- **CLI:** `--tool claude|codex|all` selects the source; by default every source that has logs is reported on its own, with its own data quality. `--json` now returns a `sources` array.
- **Findings:** every rule appears once per source as observed, checked with nothing to report (with its measure and sample) or not measurable (with the reason), in text and JSON. `big-context` uses 50 % of the logged context window where a window is recorded (Codex) and 500k otherwise.
- **CLI:** `agentmeter` without arguments on a terminal opens a menu (summary, sessions, projects, one row per rule with its status, data quality per source) with the source and the period selectable; in a pipe or with any flag it prints the text as before.
- **CLI:** `--check data-quality` exits 1 when a source has unreadable lines or compressed files over a limit or no usage in the period, 0 otherwise and 2 for a bad call. Notices and info never fail it.
- **JSON:** the output carries `schema_version` (1) and is documented field by field in [JSON output](https://casoon.github.io/agentmeter/docs/reference/json/).
- **CLI:** `--probe` asks Claude Code via `/context` (local, no model request) what a session start holds and splits the median start into configuration and the rest; also in the menu. Details: [Asking Claude Code](https://github.com/casoon/agentmeter#asking-claude-code---probe).
- **Findings:** every diagnosis opens with a conclusion (lever, look at it, fine) and splits its measure into parts; `conclusion` and `parts` are in the JSON. Details: [Conclusions](https://casoon.github.io/agentmeter/docs/reference/findings/#conclusions).
- **Findings:** `cache-rebuild` lists sub-agent files apart from the main conversation and, where writes are split by lifetime, compares a 1 h cache lifetime with 5 min at list-price ratios; `baseline-load` names the front end that wrote the session starts (`entrypoint`, Codex `originator`).
- **CLI:** the text output starts with a block of what was read and how well, and shows bars for days, models, sessions, projects and every breakdown.

- **Release:** binaries for macOS and Linux on the GitHub release with `.sha256`, `SHA256SUMS` and a signed build provenance attestation; the crates are on crates.io (`cargo install agentmeter`). Details: [Install](https://github.com/casoon/agentmeter#install).

### Fixed

- **Build:** the declared minimum Rust version is 1.88, the version the code and `ruzstd` need; 1.85 did not build.
- **CLI:** `--since` with a day count too large to compute is refused as a bad call instead of overflowing.
- **CLI:** `--project` that matches no project in any source exits 1 with a message instead of printing an empty summary.
- **CLI:** requests without a model name appear as `(unknown)` in the model table instead of a blank row.
- **Findings:** the `baseline-load` next step names `/context` as a Claude Code command instead of suggesting it for every source.
