# agentmeter

Explains coding-agent usage. agentmeter reads the session logs that **Claude Code** already
writes to your disk, and the ones **Codex CLI** writes, and reports observations from your own
usage, each with the evidence behind it, how sure it is and one concrete thing to check next.

> **Status:** early development (0.x). Output, JSON shape and rule definitions may change
> between minor versions; the changelog lists every change.

<p align="center">
  <img src=".github/readme/demo.svg" alt="Terminal recording of agentmeter --tool claude --report overview --probe: a status block of what was read, the summary with days and models, a cache-rebuild finding marked as a lever with its breakdown bars and the 1 h estimate, a baseline-load finding that splits the median session start into configuration and the rest, the rules that found nothing, and the projects. The logs are small synthetic sample data, not real usage." width="900">
</p>

<p align="center"><sub>Recorded output of <code>agentmeter --report overview --probe</code> on synthetic sample logs from <code>examples/demo-logs</code>.</sub></p>

## Install

Install a prebuilt binary on macOS or Linux (arm64 and x86_64):

```sh
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/casoon/agentmeter/releases/latest/download/agentmeter-installer.sh | sh
```

The installer checks the SHA-256 checksum and puts `agentmeter` into `~/.local/bin` (or
`$XDG_BIN_HOME`), adding that directory to `PATH` if it is missing. Set
`AGENTMETER_UNMANAGED_INSTALL=<dir>` to install into another directory without touching `PATH`.
To pin a release, replace `latest/download` with `download/vX.Y.Z`. The Linux binaries are
static musl builds, so the distribution does not matter. There is no Windows build yet: the log
readers find `~/.claude` and `~/.codex` through `HOME`, which Windows does not set.

From crates.io instead, which builds it here (Rust 1.88 or newer):

```sh
cargo install agentmeter
```

Official binaries come only from the GitHub releases of `casoon/agentmeter`, built there by the
release workflow, never on a developer machine. To verify a download by hand, check the hash and
the signed build provenance:

```sh
shasum -a 256 -c agentmeter-<target>.tar.gz.sha256
gh attestation verify agentmeter-<target>.tar.gz --repo casoon/agentmeter
```

The binaries are built with `cargo auditable`, so `cargo audit bin agentmeter` can check a
downloaded one for known vulnerabilities.

Run `agentmeter` in a terminal: it opens a menu of reports, each a question answered by
several analyses at once, plus the data quality per source. `S` switches the source, `P` the
period, `/` searches.

```
agentmeter  Claude Code · Codex CLI · last 7 days

REPORTS
› Overview              claude 30,955 · codex 2,959 requests
  What changed?         last 7 days next to the 7 before
  Where is waste?       repeated tool calls, compactions, sub-agents · reads tool calls
  What loads at start?  instruction files here, skills · reads tool calls, runs claude for /context
  Report for an AI      findings as compact JSON · reads tool calls
DATA
  Data · Claude Code    30,955 requests · 2 notes
  …
```

(Shortened, figures from one author's logs.) The first two reports read usage metadata only. A
row that reads tool calls or starts `claude` says so; choosing it is the consent, and nothing of
that kind happens before. The same reports are on the command line as `--report <name>`.

## What it does

Existing tools add up tokens and cost. agentmeter looks at how usage came about:

- how large the first request of a session is, and how that changes over time
- how much of your input comes from very large contexts, next to the cache share
- large cache writes after pauses, with the cause marked *unknown* when the logs do not show it
- sessions that span many hours or days
- which sessions and projects account for the input
- what the usage is worth at list prices, split by token class, next to the plan you declare,
  at other cache hit rates or other prices, and next to what you paid (on request, with a price
  file you downloaded yourself)

Amounts of different kinds are never added or mixed: **paid** (from a file you give),
**reconstructed** (logged tokens times a price), **list-price equivalent** of a subscription,
**scenario** and **estimated by the tool** (Claude Code's own `cost-state`). Each says which it is
and how complete it is; a model without a price makes a figure a lower bound, never 0, and every
price names its source and date.

Each finding opens with a conclusion: **lever** (a setting or habit you control moves the
number; weigh it), **look at it** (the logs cannot decide; the evidence needs a look) or **fine**.
Bars show what the number is made of, and a block at the top shows what was read, how well, and
which rules could be measured.

High usage does not prove waste, and usage logs do not show the quality of a result. Every rule
therefore states what it measured, its denominator and sample size, known counter-examples and
what it does *not* conclude. "No findings" and "not enough data" are reported separately, and the
report lists data gaps: observed period, files without usage, unreadable entries, unknown models
and entry types.

```
READ
  ✔ logs      1,299 files, 855,776 lines from ~/.claude/projects
  ✔ probe     /context in 4 of 4 places; answered locally, no model request

FINDINGS   ℹ 3 to look at   ✔ 1 fine   ✔ 1 nothing found

ℹ cache-rebuild                                      look at it · notice · observed · v1
  ⇒ 202 rebuilds (60.1 M) are in sub-agent files, which wrote 100 % of their caches with
    5 min while the main conversation wrote 100 % with 1 h; …

    pause over 1 h                 █████████████████·······  42.4 M  147 rebuilds
    5 min expired, main session    ························       0  0 rebuilds
    5 min expired, sub-agents      ████████████████████████  60.1 M  202 rebuilds

ℹ baseline-load                                      look at it · notice · observed · v1
  ⇒ today's configuration is 34k of the median start 79k (43 %); 34k more is in every
    start (front end, project instructions, a short first prompt) and 11k varies per
    session; 146 of 146 starts came from claude-desktop, …

    median start, split            ██████████████▓▓▓▓▓▓▓▓▓▓▓▓▓▓░░░░     79k
```

(Shortened; figures from one author's logs. The full output is `agentmeter --findings --probe`.)

## Usage

```sh
agentmeter                     # on a terminal: menu; otherwise the summary of every source with logs
agentmeter --report overview   # totals, findings and projects in one
agentmeter --report changes    # the last 7 days next to the 7 before (--compare 7d)
agentmeter --report waste      # repeated tool calls, compactions, sub-agents; reads tool calls
agentmeter --report start      # instruction files of this directory and skills; reads tool calls
agentmeter --report ai         # the findings as compact JSON for an AI; reads tool calls
agentmeter --summary           # totals, days and compactions
agentmeter --sessions          # sessions by input
agentmeter --projects          # projects by input
agentmeter --findings          # rules with conclusion, measure, evidence and next step
agentmeter --probe             # also ask Claude Code what a session start holds (see below)
agentmeter --compare 7d         # the last 7 days next to the 7 days before (see below)
agentmeter --since 14d --capture before  # save the figures of a period (see below)
agentmeter --changed-on 2026-10-01  # the period before a change date next to the one since (see below)
agentmeter --transitions        # starts, resumes, compactions, pauses as a timeline (see below)
agentmeter --subagents         # direct vs delegated usage, overlapping runs, shared files (see below)
agentmeter --compaction-causes  # compactions by project, model, session; hints at the lever (see below)
agentmeter --compaction-settings # also compare today's autoCompactWindow with them (reads settings files)
agentmeter --retention         # also read cleanupPeriodDays and compare it with the oldest request (see below)
agentmeter --budget            # the month priced with your own price table: estimate, rate, projection (see below)
agentmeter --economics         # cost per token class, plan history, break-even range, cache what-if (see below)
agentmeter --scenario --scenario-model <m> --prices <id>  # the month's tokens at other prices, models or hit rates (see below)
agentmeter --actuals nov.json --prices <id>  # what you paid, from a file, beside the reconstruction (see below)
agentmeter --economics --explain  # the cost reports with assumptions, hypotheses and how to test them
agentmeter --task-start "fix parser" --variant a  # mark a task; --task-end closes it (see below)
agentmeter --tasks --prices <id>  # per marked task its requests and cost; variants compared (see below)
agentmeter --save-daily        # keep token counts per day, so they outlive the deleted logs (see below)
agentmeter --prices-import models.json --format openrouter  # a downloaded price file into a snapshot (see below)
agentmeter --budget --prices <id>  # the month priced with that snapshot, which the report names
agentmeter --tool-calls        # also read tool calls: repeated reads/failures, large outputs (see below)
agentmeter --instructions .  # the instruction files that apply to a directory (see below)
agentmeter --skills            # skills called and not observed, with their share of the skill list (see below)
agentmeter --ai-report         # a compact diagnosis as JSON for an AI to evaluate (see below)
agentmeter --tool codex        # claude, codex or all (default)
agentmeter --since 7d          # 7d, 30d or a date such as 2026-10-01
agentmeter --project <name>    # one project
agentmeter --json              # the same data as JSON, one entry per source (docs/reference/json.md)
agentmeter --renderreport | renderreport render - -o usage.pdf  # the report as a PDF (needs renderreport)
agentmeter --check data-quality # exit 1 if a source has unreadable data or none to analyse
```

It reads `~/.claude/projects` (or `$CLAUDE_CONFIG_DIR`) and `~/.codex/sessions` plus
`archived_sessions` (or `$CODEX_HOME`), including compressed rollouts. Rules that a source cannot
support, for example cache rebuilds without cache-write data, are reported as "not measurable". Colour is used only on a terminal and
not when `NO_COLOR` is set.

A report only switches on the single options named in `agentmeter --help`; they combine with
each other and with `--since`, `--tool`, `--project` and `--json` (`--report changes` sets its
own periods, like `--compare`). `--report start` adds the probe only together with `--probe`.

## Asking Claude Code: `--probe`

The logs show how large the first request of a session is, not what it is made of. `--probe` asks
Claude Code itself: it runs `claude -p /context --no-session-persistence --output-format json` in
an empty directory and in the three busiest projects of the period, and splits the median session
start into today's configuration (system prompt, tools, skills, memory files, MCP servers), the
rest of the smallest start and what varies per session. Tools loaded on demand are listed apart,
because they are not sent at the start.

`/context` is answered locally: no model request, no cost, no session file. Starting `claude`
does load the configuration of each directory, including its MCP servers and hooks, which is why
the probe only runs when asked for (`--probe`, or *What loads at start?* in the menu). It measures
today's configuration, not the one the period ran with, and it measures the command-line
`claude`: the report names the front end that wrote the sessions, since a desktop app or IDE adds
instructions and tools of its own.

## Transitions: `--transitions`

A timeline of session starts, resumes and forks, compactions and pauses of an hour or more, one
per log file, from metadata only. Each compaction shows the context before, after (only where the
log records it; never a guess) and at the next request, the time until it and the requests until
the next compaction, with file and event id as evidence. A resume or fork names its parent only
where the log does; sessions are never linked by time, and a pause or a new chat is a marker, not
a loss of context. With `--tool-calls` each compaction also counts the areas read again in the
next 30 calls that were read before it and not edited since, and a project hint appears when this
repeats; consumption after a transition is measured, not proven avoidable.

## Comparing periods: `--compare <Nd>`

Puts the last N days next to the N days before them, from the same logs and with the same rules
as the other views. Each figure shows both values, the absolute and relative change and what it
was divided by: requests per active day, input per request, cache share, compactions per 1,000
requests, median start context with its sample, sub-agent share and cache rebuilds. Days without
logs are counted and figures are per active day or per request, not per calendar day. A window
with fewer than 3 active days or 100 requests is shown without a change, and a shift in the models
or front ends between the windows is listed as a limitation. A figure the logs cannot give stays
unknown. A change is shown, not explained, and less or more input is not better or worse work.
`--project` and `--tool` apply; `--since` does not combine with it.

## Subagents: `--subagents`

Splits the usage of each session into its own requests and those of the agents it delegated to
(fresh, cached and written input and the model mix, apart), including chains of agents. An agent
is assigned only where the log names its parent: Claude Code by the session folder of the agent's
log or, for an agent another agent started, by the parent agent its meta file names; Codex by the spawn record, the fork id or the parent history copied into the rollout (the
weakest, marked as such). Project name and closeness in time never link; an agent without a named
parent is listed apart and added to no session. The parts add up to the requests and input of the
summary, and the input "with agents" is derived, never added again.

Where Claude Code's meta file beside an agent's log names its type (`Explore`, `general-purpose`,
a custom agent), the report groups the agents by it with their usage; that file's description is
not read. Per type it splits the requests by the model the meta file names (`model`: an alias, a
full id, `inherit`, or none, which stays unknown) against the model that ran, with requests, input
and output; with `--prices` also the amount per row (a missing price makes it a lower bound, never
0). If agents with no model named run on a model the snapshot prices higher than the one most agents
of their type run on, a hint says so, without judging it (thresholds uncalibrated). The format of
the meta file is not documented; a full id may be a choice or a written-out `inherit`; and
`CLAUDE_CODE_SUBAGENT_MODEL` and its `_FORCE` variant act before the agent's definition and are not
in the log.

It also lists pairs of streams that were active at once, told apart as delegation, agents of one
session, or time only (two independent chats). A run is a stretch of requests less than an hour
apart, its length still contains waiting, and a run of one request has no observed length.

Claude Code logs how long a finished run of an agent took, and the report shows it per agent and
added up per session: wall time from start to end of each run, waiting included, so a sum over
agents that ran at once is not elapsed time. The log gives it with the result of an agent that ran
in the foreground; for a background agent it stands in the notice of its end, which names the agent
only in its text, so those are assigned with `--tool-calls` and counted as unassigned without it.
An agent without a recorded run stays unknown, as does every Codex agent.

With `--tool-calls` it adds files that several agents read or wrote, during
the overlap too, with other line ranges as counter-example (Codex logs no file targets, so there it
says so). An overlap or a shared file is a reason to look, not a conflict, and nothing here
promises time saved by running agents in parallel or calls delegation inefficient.

## Compaction causes: `--compaction-causes`

Compactions by project, model and session: count, size before the compaction (minimum,
quartiles, maximum), automatic, manual and unknown trigger, and compactions per 1,000 requests.
A missing trigger or size stays unknown (always for Codex). Patterns are worded as hints with the
lever they point to, never as the cause: sizes in a narrow band (a limit: the model's window or
a setting), most compactions in sessions of more than 24 hours or in one project (the way of
working). `compact-thrash`, `long-session` and `big-context` are shown as they report; the hints
only count compactions in the same places.

`--compaction-settings` also reads the auto-compact keys of the Claude Code settings files:
`autoCompactWindow`, `modelSettings.<model>.autoCompactWindow` (Claude Code 2.1.288 or later) and
`autoCompactEnabled`, from `settings.json` of the configuration directory and from
`.claude/settings.json` and `.claude/settings.local.json` in each project's latest working
directory. Without this flag no file outside the logs is read. The value is today's, never
assigned to compactions of the past; a window that does not show in the observed sizes is a
hint, not proof. Managed settings, the environment variable and the command-line flag are not
visible and take precedence.

## Gaps and retention

The READ block names days without requests between the first and the last day with requests of a
source (count, longest run, periods); no gap, no line. A gap can be a pause or missing logs and is
reported as neither; `--check data-quality` ignores it. `--compare`, `--changed-on` and captures
list the gaps inside each period as a limitation.

`--retention` also reads `cleanupPeriodDays` (default 30 days, any Claude Code settings file; as
documented in 2026-11, no version stated) from the same settings files as `--compaction-settings`
and compares it with the age of the oldest request. Close to the retention, the report says
earlier logs may have been deleted, with measured age, retention and certainty: a hint, not proof.
Codex has no such setting (not measurable). Without the flag no settings file is read.

## Budget: `--budget`, `--save-daily`

`--budget` prices the current month (UTC; `--month 2026-10` for another) with the price table in
your `agentmeter.toml` and shows an estimate, the average rate per day and a projection to the end
of the month. There is no network and no bundled price list: the table, where its prices come from
and from when are yours, and a price older than 90 days is flagged. Three things stay apart: what
you declare (your subscription price or API budget), the estimate (a reconstructed API price with an
API budget, otherwise a list-price equivalent) and what is not available locally (a subscription's
quota, an invoice). A model without a price is never counted as 0: the figure becomes "at least" or
unknown. The file format is in [docs/reference/budget.md](docs/reference/budget.md).

Prices can also come from a **price snapshot**: `--prices-import <file> --format openrouter|litellm|agentmeter`
reads a model list or price file you downloaded yourself (two `curl` lines in
[docs/reference/prices.md](docs/reference/prices.md)) and writes an unchangeable snapshot named by
the start of its SHA-256; `--budget --prices <id>` then prices the month with it, per prompt-size
tier (Haiku 5.5 above 100,000 tokens), fast mode and region where the snapshot says so. Every price
in the report carries its origin, quality, retrieval date and validity window (`null` is unknown, a
price without a window is the price of the day it was read), and the same logs with the same
snapshot give the same JSON. The program has no network code; `--prices-diff <a> <b>` names the
hashes of two snapshots and what differs.

Claude Code deletes old transcripts, which would shrink a month that began before that.
`--save-daily` writes the token counts per UTC day, model, speed, region and prompt-size range
(numbers only: no project, session or text) to `<data dir>/daily/<tool>.json`, merged per day; only it writes, `--budget` reads and says
how many days came from the file.

## Economics: `--economics`

`--economics` reads the logs of one month (`--month`) and prices every request with your price table
or a snapshot. It shows the cost per token class with its share (the sum is the total; thinking is
a part of the output), your plan history from `[[plan]]` tables in `agentmeter.toml` (a plan change
in the middle of a month is prorated by day) with the **API list-price equivalent** of the usage
next to what you declared you pay, a break-even of subscription against list prices with a range
and its assumptions, the total at other cache hit rates (`--cache-hit 50,90`, scenarios), the
cost of the cache writes after model switches, and a per-session check against Claude Code's own
cost estimate (`cost-state`, shown as "estimated by the tool"). Every amount says whether it is
reconstructed, a list-price equivalent, declared or a scenario, and how complete it is; a missing
price is never 0. A subscription's quota is not stored locally, and every break-even output says
so. The text shows the figures; `--explain` adds the assumptions and each section's reading
(observed, interpreted, hypothesis, test), which `--json` always holds. No network, no scores, no
recommendations. Details: [docs/reference/economics.md](docs/reference/economics.md).

## Scenarios: `--scenario`

`--scenario` takes the tokens of one month (`--month`) and prices them again: the same models at
the prices of other snapshots (`--scenario-prices <id>,...`), all tokens as other models
(`--scenario-model m1,m2`), at other cache hit rates (`--cache-hit 70,95`) or with a token factor
(`--token-factor 1.3`). Sub-agent requests priced as another model are a hypothesis with a test and
what would refute it, listed with their disadvantages (quality, other token counts, cache that
does not carry over). It is a price scenario, **not evidence of performance**: nothing says another
model or provider does the same work. Every amount is a `scenario`, every output states its
assumptions (prices per snapshot and day, identical tokens, cache, currency and rate), a missing
price makes a row a lower bound or "not comparable" and is never 0. No ranking, no score, no
network. Details: [docs/reference/scenarios.md](docs/reference/scenarios.md).

## Paid amounts: `--actuals`

`--actuals <file>[,<file>]` reads what you paid from files you give: a file in the agentmeter format
(month, provider, currency, total, optional usage, discount, fees, tax, models) or the JSON of
Anthropic's cost report that you fetched yourself with `curl`. For each month and provider it
shows the paid amount (`paid`, with the file name and SHA-256) **next to** the reconstruction of the
same models (`reconstructed`) and your plan figures, never added or mixed, and the deviation in
percent. Possible causes (tax, fees, discount, missing prices, other account, time zone) are
hypotheses with a test and what would refute them. Tax, fees and discount are their own items, "not
determinable" where the file does not state them; a missing price is never 0 and the reconstruction
is never corrected. Files are only read; no network. Other exports (OpenAI costs, invoices as PDF)
are not read because their schema is not documented well enough; write them into the own format.
Details: [docs/reference/actuals.md](docs/reference/actuals.md).

## Cost per task: `--task-start`, `--tasks` (experimental)

The logs have no task boundaries, so you mark them: `--task-start "<label>" [--variant <name>]` and
`--task-end [--outcome done|failed|abandoned] [--rating 1-5]` in the project directory, or
`--task-add "<label>" --from <time> --to <time>` afterwards. The marks go to `tasks.json` in the
data directory: id, label, variant, project name, start, end, outcome and rating, nothing else.
`--tasks` then shows per task the requests of its project inside the window (main and sub-agent),
tokens by class, models and, with `--prices` or the price table of `agentmeter.toml`, the
reconstructed cost; without a price, tokens only, never 0. It is an attribution by window: sessions
of other projects in the same window are named and not counted, sessions that began earlier count
only with their part inside. Tasks with a variant are grouped (n, medians and ranges, outcomes,
rating); under 5 tasks per group there is no statement, with more only the differences of the
medians, a hypothesis to test and the confounders the data shows (projects, models, months), never
a significance claim or a ranking. Outcome and rating are self-reported; the quality of the result
is not in the logs, and no lines of code, commits or productivity score are read. Details:
[docs/reference/tasks.md](docs/reference/tasks.md).

## Before and after a change: `--changed-on <date>`

Shows the figures of `--compare` for the period before a date you give and an equally long period
from that date to now. Name the change with `--change-label "<text>"` if you like; Agent Meter does
not know what changed on that day and never guesses it. A difference between the periods is not an
effect of the change: other tasks, a different model or front end and short periods change the
numbers too, and these are listed as limitations. Less or more input is not better or worse work.
Nothing is stored. `--project` and `--tool` apply; it does not combine with `--since`.

## Captures: `--capture`, `--captures`, `--compare-captures`, `--delete-capture`

`agentmeter --tool claude --since 14d --capture before-rules --change-label "new CLAUDE.md"` saves
the figures of `--compare` for that period, up to now, in a local file. Later, make another capture
and run `agentmeter --compare-captures before-rules after-rules` to see both values, the change
and what it was divided by. A capture is made only when you ask and holds numbers, no conversation,
code or configuration text; it never overwrites, and `--delete-capture <name>` removes it.
Captures from other sources, projects or rule versions are reported as not comparable. Files live
in `$AGENTMETER_DATA_DIR/captures`, else `$XDG_DATA_HOME/agentmeter/captures`, else
`~/.local/share/agentmeter/captures`. As with `--compare`, a change is shown, not explained.

## Tool calls: `--tool-calls`

The default mode reads usage metadata only. `--tool-calls` is an explicit extension: it also opens
the message content for tool calls and their results and reports three rules, each with period,
sample, counter-examples, evidence and a next step:

- `repeat-read`: the same file and line range read again with no observed edit of that file and no
  compaction in between. Other line ranges are separate areas.
- `repeat-failure`: an identical failed call repeated with no observed edit in the session
  between the attempts (a retest after a fix does not count).
- `large-output`: single results of 100,000 bytes or more.

What is kept: call ids, tool names, file paths of file tools, a hash of what makes other calls
identical (a command is shown as `Bash #a1b2c3d4`, never as text) and the byte size of results.
No command text and no output text is stored or printed. Edits made by commands are not observed,
so the rules name that uncertainty; limits are uncalibrated; bytes are not tokens, and the tokens
of a request are not attributed to one tool. Calls without a result stay unknown, not successful.
Codex logs its tool arguments as scripts, so only `large-output` is measurable there; the other
rules say "not measurable". Details: [Findings](docs/reference/findings.md).

## Instruction files: `--instructions <dir>`

Shows which instruction files apply to one directory, where each comes from, how large it is and
whether the agent's loading rules put it into the context at session start. The files are only
read, no agent is started. Each agent follows its own rules and the output names the version of
the documentation they come from:

- **Claude Code:** `CLAUDE.md`, `.claude/CLAUDE.md` and `CLAUDE.local.md` in the directory and
  every directory above it, `~/.claude/CLAUDE.md`, rules in `.claude/rules/` (with `paths:`
  frontmatter: on demand), `@path` imports up to four hops, `claudeMdExcludes`, `AGENTS.md` only
  when no `CLAUDE.md` exists. Files in subdirectories load on demand.
- **Codex CLI:** `AGENTS.override.md` or `AGENTS.md` in the Codex home, then from the `.git`
  root down to the directory one file per directory, cut at `project_doc_max_bytes` (default
  32 KiB).

Every file has a state: `expected` (the rules say it loads), `confirmed` (with `--probe`, Claude
Code lists it), `on demand`, `not loaded` (excluded, shadowed, beyond a limit), `unreadable` or
`missing`. Only expected and confirmed files count towards the size at start; tokens are
estimated as bytes ÷ 4. Findings (`broken-import`, `duplicate-instructions`, `base-size`,
`load-limit`) carry file, measure, certainty and a step to check; a large file alone is none.
This is today's configuration, separate from the log history. Worktrees are separate paths:
scan the worktree to see its files. Rules in [Findings](docs/reference/findings.md).

## Skills: `--skills`

Claude Code sends the name and description of every model-invocable skill with each session
start. `--skills` shows which installed skills were called in the period, which were not
observed, and how much of that list the unused entries take. It opens message content only for
the skill name of `Skill` tool calls, and reads the `SKILL.md` headers of user, plugin and
project skills (the project skills of the sessions' working directories) for the name and the
length of the description; no skill content, argument or prompt text is kept or printed.

Per skill: calls in the period, the latest call in the logs, and the size of its list entry in
bytes and estimated tokens (bytes ÷ 4, not counted: Claude Code does not document the list's
format). The finding names the largest unused entries and what to check: disable a plugin, shorten
a description, keep a skill in the one project that needs it. A skill without a call is "not
observed in the period", never "never used", and a rarely used skill can still matter. A skill
you start by hand with `/name` is not counted, since the log records it only in the prompt text,
and built-in, enterprise, nested and claude.ai skills are not scanned (a call to one is listed
apart). `disable-model-invocation: true` skills have no list entry and are not counted as unused.
With `--probe`, Claude Code's own `Skills` figure is shown next to the scan; the two cover
different sets. Codex logs no skill calls, so there it is "not measurable". Rules followed:
Claude Code skills documentation, 2026-11, checked with Claude Code 2.1.316
([Findings](docs/reference/findings.md)).

## For an AI to evaluate: `--ai-report`

`agentmeter --ai-report --since 7d` prints one line of JSON meant to be handed to an AI that
helps interpret the results. It computes nothing new: it picks the findings of `--findings`
(always on) and, if you also give `--tool-calls`, `--skills` or `--instructions <dir>`, those
reports' findings, orders them the same way every time (level, certainty, whether the rule names
something you control, source, rule) and keeps the first three (`--ai-report-max <n>`, 1 to 20).
The rest is counted and named, and the full details stay in `--json`.

Per finding it separates what was measured (message, measure with denominator and sample,
certainty, evidence references), what is uncertain (counter-examples, limits), what is only a
guess (the rule's interpretation, labelled as such), what to check first, a possible change where
the rule names a lever, and how an improvement would show (the same measure, measured again).
Before the findings come the scope, the data coverage, the limitations (gaps, unreadable lines,
uncalibrated thresholds), and the rules that were not measurable or measured and found nothing,
so "no data", "nothing found" and "not measurable" stay apart. It takes over no prompt, command,
output, configuration or skill text; home directories in paths become `~`, strings from the
machine are one line of at most 400 characters, and the report tells the reader to treat them as
data, never as instructions. It calls no model and changes nothing; the size is in
`ai_report.size.bytes` (bytes, not model tokens). Layout:
[JSON output](docs/reference/json.md).

## Privacy

Read-only apart from what you ask to be written (`--capture`, `--save-daily`, `--prices-import`) and the read cache (below), no network, no telemetry; `--tool-calls` and `--skills` open message content for call ids, paths, command fingerprints, skill names and result sizes (see above); `--probe` is the one exception that starts another program
(`claude`, see above). The log files contain prompt and tool text, so they are
read in full, but agentmeter extracts only usage metadata (token counts, timestamps, model,
session and project ids, compaction events, the thinking tokens of a response, the reason the log
gives for a cache miss, the speed, inference region and web-search count of a response, the
tool's own cost estimate (`cost-state`, shown apart from any figure agentmeter calculates), and
the rate-limit readings Codex logs). An agent's `.meta.json` is opened for
its type, depth, requested model and parent only. Prompt and tool text is not analysed, stored or
printed; evidence points to a file and an event id, never to text. With `--probe` the report also
shows what `/context` lists: category sizes, paths of memory files and names of MCP servers.

To read Claude Code logs faster, the metadata taken from each log file is kept in
`<data dir>/cache/claude/` (no prompt, response or tool text) and used while the log is unchanged;
`--tool-calls` and `--skills` never use it, `--no-cache` reads without it, and deleting the
directory is safe. Details: [Log formats](docs/reference/log-formats.md#read-cache).

## Limits

- Subscription quotas are not stored locally, so remaining quota cannot be shown; `--budget` is
  an estimate from your own price table, not a quota and not a bill.
- Prices are never fetched: without a price file or `[prices]` table the cost reports stop and
  say so. Discounts, batch and priority prices are not modelled.
- The reconstruction is a lower bound where Claude Code makes requests its transcript does not
  store (about one per prompt, on the conversation's cache; on one author's logs about 5 % of the
  tool's own estimate). `--economics` compares every session with Claude Code's `cost-state` and
  names these and the other differences.
- The log formats are not official and change between versions; unknown fields and entries are
  counted and reported, not guessed.
- Thresholds are uncalibrated. Hints are never errors.
- Tokens are not comparable across vendors.

## Documentation

The project page is built from [`site/`](site/) and [`docs/`](docs/) and published at
<https://casoon.github.io/agentmeter/>.

## Development

```sh
cargo test --workspace
```

Fixtures are synthetic, one per log-format epoch. A test against your own logs runs only with
`AGENTMETER_REAL_LOGS=1`.

## Author

Built and maintained by [Jörn Seidel](https://www.casoon.de/joern-seidel/) ([CASOON](https://www.casoon.de/)). The project is discussed in an article on Insights (in German): [Claude Code: Auto-Compact, Sub-Agents und Memory als feste Arbeitsregel](https://insights.casoon.de/artikel/claude-code-kontext-einstellungen-memory-delegation/).

## License

MIT — see [LICENSE](LICENSE).
