---
title: Tasks
description: Cost per task from windows you mark, and a comparison of named variants. Experimental; outcome and rating are self-reported.
order: 9
---

The logs have no task boundaries: a session holds several tasks, and a task can run over several
sessions. So you mark them. A task is a label, the project it ran in and a window from a start to
an end, with an optional variant name (for an A/B comparison), an outcome and a rating.
`agentmeter --tasks` then shows what the requests of that project inside that window consumed, and
compares variants once there are enough tasks. This is **experimental**: the figures are an
attribution by window, and whether a task went well is only what you say.

## Marking tasks

```text
agentmeter --task-start "fix the parser" --variant plan-first   # opens a task now
agentmeter --task-end --outcome done --rating 4                  # closes it now
agentmeter --task-add "port the tests" --from 2026-12-14T09:00:00Z --to 2026-12-14T11:30:00Z \
           --variant plan-first --outcome failed
agentmeter --task-list
agentmeter --task-delete t3
```

- `--task-start <label>` opens a task at the current time in the project of the working directory.
  The project is named the way the Claude Code logs name it: the directory Claude Code stores the
  logs under (`~/GitHub/demo-app` is `demo-app`, a worktree folds into its project). The Codex logs
  name a project by the last part of the directory; outside a `GitHub` directory the two names
  differ, the task counts the Claude Code name and agentmeter says so. `--project <name>` names the
  project directly (exactly, not a part of it). One task per project can be open; a second
  `--task-start` there is an error and closes nothing.
- `--task-end` closes the open task of the project at the current time. `--outcome` is `done`,
  `failed` or `abandoned`; without it the outcome is `unknown`. `--rating` is 1 to 5.
- `--task-add <label> --from <time> --to <time>` adds a closed task afterwards. Times are
  `2026-12-14T09:30:00Z` (an offset like `+01:00` works too) or a date: `--from 2026-12-14` is
  00:00 UTC of that day, `--to 2026-12-14` the end of it. Without `--project` the project of the
  working directory applies.
- `--task-list` lists the tasks; `--task-delete <id>` removes one. Ids are `t1`, `t2`, … and are
  never given twice, also after a delete.

These actions read and write only the task file; they read no logs and use no network. With
`--json` they print the task as stored (`started`, `ended`, `added`, `deleted`) or the list
(`tasks`), with `schema_version` and `file`.

### The task file

`<data dir>/tasks.json`: `$AGENTMETER_DATA_DIR`, else `$XDG_DATA_HOME/agentmeter`, else
`~/.local/share/agentmeter`. It is written only by the actions above, to a temporary file that
then replaces the old one. It holds `schema_version` (`1`), `next_id` and `tasks`; each task has
exactly `id`, `label`, `variant`, `project`, `start`, `end` (`null` while open), `outcome` (`null`
while open) and `rating`. Times are whole seconds, ISO 8601 UTC. Nothing else is stored: no
prompt, no path beyond the project name, no session or message content. A file with another field
or another `schema_version` is refused, not guessed at.

## What `--tasks` attributes

```text
agentmeter --tasks
agentmeter --tasks --prices <snapshot> --since 2026-12-01
agentmeter --tasks --json
```

For each closed task, per source (Claude Code and Codex CLI are reported on their own):

- **Requests** of the task's project whose time is at or after the start and before the end:
  main-session and sub-agent requests, with tokens by class (fresh input, cache read, cache write
  5 min and 1 h, output) and the models that ran. These figures are exactly the sum of those
  requests; nothing is estimated or spread.
- **Sessions** of the project with requests in the window. A session that also has requests before
  the start or after the end is marked: only its part inside the window counts.
- **Parallel sessions**: sessions of other projects with requests in the same window. They are
  named and not counted. If you worked on two things in one project at once, the window cannot
  tell them apart.
- **Cost**: with `--prices` (a [price snapshot](../prices/)) or the price table of your
  `agentmeter.toml` (the one `--economics` reads; `--config` names another), the requests are
  priced one by one at the price valid on their day, as a `reconstructed` amount in EUR. A model
  without a price makes the amount a lower bound (`at least`) and is listed; nothing priced is
  `unknown`. Without a price book there is no cost, only tokens. A missing price is never 0.
- **Outcome and rating** as you gave them, marked self-reported.

Open tasks are listed with their start and are not costed: their window has no end yet, and a
figure up to now would change with every run. `--since` selects tasks by their start. `--tool`
chooses the source. `--project` does not combine with `--tasks`: each task names its project, and
the other projects are needed to name parallel sessions.

## Comparing variants

Closed tasks with a variant are grouped by it; tasks without one are counted and not grouped. Per
group: `n`, the median and range of the cost (only when every task of the group has a complete
price, else `null`) and of the tokens, the median duration and number of requests, the share of
each outcome, and the median rating with the number of rated tasks.

- With fewer than **5** closed tasks in any compared group, the figures are shown and the
  statement is *too few tasks to compare (n < 5)*. No difference is given.
- With at least 5 in each of two or more groups, the differences of the medians against the first
  group (by name) are given, and nothing more: no significance test, no ranking, no "better".
- Every comparison carries a `hypothesis` (statement, test, refuted if) and `n`. Under 5 tasks it
  says what a comparison would test; with enough tasks it states that the observed difference
  comes from the variant and how to refute that.
- Confounders the data shows are named: the groups ran in different projects, on different models
  or in different months.

The text shows the hypothesis with `--explain`; `--json` always holds it.

## What is not determinable

- **Task boundaries** are yours. Work outside the window, in another tool or without an agent is
  not in the figures.
- **The quality of the result** is not in the logs. agentmeter reads no lines of code, no commits
  and computes no productivity score.
- **Outcome and rating** are self-reported.

The JSON layout is under [JSON output](../json/#tasks).
