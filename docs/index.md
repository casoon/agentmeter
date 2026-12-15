---
title: Overview
description: What agentmeter reads, what it reports and where it stops.
order: 0
---

agentmeter reads the session logs that coding agents already write to your disk and explains
your usage: numbers from your own logs, each with the evidence behind it and a concrete next
step to check. It targets **Claude Code** and **Codex CLI**.

**Status:** early development (0.x), released on crates.io and as signed binaries on the GitHub
releases. Output, JSON shape and rule definitions may change between minor versions; the
changelog lists every change.

## What it reports

- A summary of requests, input, cache share, output (with the thinking share where the log
  records it) and compactions over a period, per UTC day (per month when the period has more than
  31 days); for Codex also the rate-limit readings the log carries, as the provider's share of
  each window used.
- Sessions and projects that account for most of the input.
- [Findings](reference/findings/): observations and hints from rules over the same data, such as
  large contexts, cache rebuilds and the size of the first request. Each states how sure it is.
- A data-quality section: observed period, days without requests inside it, files without usage,
  unreadable entries, unknown models.

## Analyses you ask for

Each of these is a flag of its own; without it nothing of it is read or computed.

- `--compare <Nd>`, `--changed-on <date>` and captures (`--capture`, `--compare-captures`): two
  periods side by side with both values, the change and the denominators. Changes, not causes.
- `--transitions`: a timeline of session starts, resumes, compactions and pauses.
- `--subagents`: usage of a session's own requests next to that of the agents it delegated to, and per agent type the model asked for next to the model that ran.
- `--compaction-causes` and `--compaction-settings`: compactions by project, model and session,
  next to today's compaction settings.
- `--retention`: the age of the oldest request next to Claude Code's log retention.
- `--budget`, `--save-daily`: the month's usage priced with a price table you write
  (`agentmeter.toml`), as an estimate with rate and projection, and daily token counts kept so
  the figures survive the deletion of old logs. See [Budget](reference/budget/).
- `--prices-import`, `--prices`, `--prices-diff`: price snapshots from a file you downloaded, named
  by hash, so every price in a report shows its origin, date and validity. See
  [Price snapshots](reference/prices/).
- `--economics`: the month's cost per token class, your declared plans next to the list-price
  equivalent of the usage, a break-even range, cache what-ifs, the cost of model switches and a
  per-session check against Claude Code's own cost estimate. See [Economics](reference/economics/).
- `--scenario`: what the same tokens of a month would cost at the prices of other snapshots, as
  other models, at other cache hit rates or with more tokens; sub-agents as another model as a
  hypothesis. A price scenario, not evidence of performance. See [Scenarios](reference/scenarios/).
- `--actuals`: what you paid, from a file you give (your own format or an Anthropic cost report),
  beside the reconstruction of the same models and months; the deviation with possible causes as
  hypotheses, tax and fees as their own items. Read only, no network. See [Paid amounts](reference/actuals/).
- `--task-start`, `--task-end`, `--task-add` and `--tasks` (experimental): tasks you mark as a
  window in a project, with the requests, tokens and cost inside it, the sessions of other projects
  in the same window named, and named variants compared by medians once each has 5 tasks. Outcome
  and rating are self-reported. See [Tasks](reference/tasks/).
- `--explain`: the cost reports above in text with their assumptions, caveats and the reading of
  each section (observed, interpreted, hypothesis, test); without it the text shows the figures
  and their kinds. See [Economics](reference/economics/#short-text-and---explain).
- `--tool-calls`: repeated reads of the same file area, identical failed calls, very large outputs.
- `--instructions <dir>`: the instruction files that apply to a directory, with size and load state.
- `--skills`: installed Claude Code skills that were called, and those that were not observed.
- `--ai-report`: the findings condensed to one line of JSON for an AI to evaluate.

The fields of each are in the [JSON reference](reference/json/).

## Privacy

By default agentmeter extracts only usage fields: token counts (thinking tokens included),
timestamps, model, session and project ids, compaction events, the reason the log gives for a
cache miss, speed, inference region and web searches of a response, the tool's own cost estimate
(`cost-state`) and Codex's rate-limit readings; of an agent's `.meta.json` only its type, depth, requested model and
parent agent. `--tool-calls` and `--skills` also open message content, and
keep only call ids, tool and skill names, file paths, a fingerprint of commands and the size of
results. `--instructions`, `--skills`, `--compaction-settings` and `--retention` read
configuration files for sizes and settings; `--budget` reads your `agentmeter.toml`, and
`--save-daily` writes token counts per day and model, nothing else. No prompt, command, output or file text is kept or
printed. It does not touch the network and sends no telemetry; only `--probe` starts another
program, Claude Code itself.

## Where it stops

- It cannot show the remaining quota of a subscription, because that is not stored locally.
  `--budget` estimates the API-equivalent value of your usage with your own price table; it is
  an estimate, not a quota and not a bill.
- Log formats of both agents are not official. [Log formats](reference/log-formats/) lists what
  is read and where that is an assumption.
- Tokens are not comparable across vendors. Numbers are compared within one agent or in money.
