---
title: Economics
description: What a month of usage costs per token class, what it is worth against the plan you declared, and how far it can be trusted. Local, deterministic, no verdicts.
order: 6
---

`agentmeter --economics` reads the local logs of one calendar month (UTC; `--month 2026-10` for
another) and prices every request with a [price snapshot](../prices/) or the table in your
`agentmeter.toml`. It adds what `--budget` leaves out: the cost per token class, your plan history,
a break-even against API list prices with a range, cache what-if scenarios, the cost of model
switches and a check against Claude Code's own cost estimate. It uses no network, ships no prices
and gives no scores, rankings or recommendations.

It is a separate flag, not an extension of `--budget`: it prices request by request from the logs
(the tier and the price modifiers differ per request), reads your plan history, and has seven
sections where `--budget` has one. It shares `--month`, `--config` and `--prices` with it. The
daily file is not read; days without requests in the logs show as such.

```text
agentmeter --economics                         # this month, price table of agentmeter.toml
agentmeter --economics --prices <id>           # priced with a snapshot
agentmeter --economics --cache-hit 40,80,95    # your own hit rate levels for the what-if
agentmeter --economics --explain               # with assumptions and the reading of each section
agentmeter --economics --tool claude --json
```

## Every value says what it is

| `kind` | Meaning |
| --- | --- |
| `reconstructed` | tokens in the logs times the prices of your book; not a bill |
| `list_price_equivalent` | what the tokens on plan days are worth at API list prices; not what you paid and not a saving |
| `declared` | what you state you pay, from `[[plan]]` and `[[plan_extra]]`; not read from a bill |
| `scenario` | a calculation with stated assumptions, not a forecast |
| `tool_estimated` | Claude Code's own estimate (`cost-state`), shown apart, never added to any of the above |

`completeness` is `exact`, `lower_bound` (some usage has no price) or `unknown` (the amount is
`null`). A price that is missing never turns into 0. Each section ends with its reading in three
parts that stay apart: **observation** (what the logs show), **interpretation** (what that means
and does not mean) and **hypothesis** (a statement with the test that would refute it).

## Short text and `--explain`

The text output shows each section's figures with the kind of every amount, and leaves out the
assumption lists and the readings; its last line points to `--explain`. With `--explain` the text
holds them all, and five outliers of the cost-state check become ten. Always shown: the note at the
top, the price snapshot with its hash and validity, the quota note (once) and what cannot be
determined. `--explain` works the same for `--scenario` (assumption lines, caveats, sub-agent
hypotheses) and `--actuals` (the test and refutation of each possible cause). `--json` holds
everything either way.

## Cost components

The five token classes (fresh input, cache read, cache write 5 min, cache write 1 h, output), each
in EUR with its share. Their sum is the total (the difference is below 1e-6; the program refuses to
print an output where it is not). Thinking tokens are part of the output, priced at the output rate
and shown as a part, never added; the figure is a lower bound when not every request records them.
Per model the same split follows. Usage of a model without a price is listed under `unpriced` and
makes the total a lower bound.

## Plans: `[[plan]]` and `[[plan_extra]]`

```toml
[[plan]]
tool = "claude"            # claude or codex
name = "pro"
monthly_price = 20         # what you pay per month
currency = "EUR"           # default EUR; any other needs fx_rate (EUR per unit)
from = 2026-09-10
to = 2026-11-14            # optional; open means: until further notice

[[plan]]
tool = "claude"
name = "max"
monthly_price = 90
from = 2026-11-15

[[plan_extra]]             # a one-off purchase, e.g. extra usage
tool = "claude"
label = "top-up"
date = 2026-11-20
price = 20
currency = "USD"
fx_rate = 0.92
```

A day costs the monthly price of the plan declared for it divided by the days of that calendar
month, so a plan change in the middle of a month is prorated by day: in a 30-day month 14 days at
30 EUR and 16 days at 90 EUR declare 14 + 48 = 62 EUR. Plans of one tool must not overlap. The
output keeps two amounts apart: `declared` (what you state you pay) and the **API list-price
equivalent** of the usage on the days a plan holds. The equivalent is a value at list prices; it
is neither what you paid nor a saving.

## Break-even

The equivalent per plan day against the plan's cost: the share of the declared cost, the active
days a month and the million tokens a month at which the equivalent would reach it, each with a
**range** (low, high) over the observed cache hit rate and your hit rate levels, and a list of
**assumptions**. Every break-even output, text and JSON, carries the sentence:

> Quota not local: what a plan allows (its usage limits) is not stored in the logs, so nothing here
> says whether the plan's limits were or would be reached.

An output without range, assumptions or that sentence is an error, not an output. Without a
declared plan for the month there is no break-even figure, and the sentence and the assumptions
are shown anyway.

## Cache what-if

The total at other cache hit rates (`--cache-hit`, default 50, 70, 90, 95). Every request keeps its
prompt size and output; only the split of the prompt between cache reads and the rest changes, the
rest staying split between fresh input and the two write lifetimes as observed for that model and
day. Rows are `scenario`s: calculations, not predictions.

## Model switches

Where one model follows another inside a log file, the first request afterwards writes the context
to the new model's cache. The section prices those first writes per model pair, and apart those of
100,000 tokens or more. This is the cost of the writes, not the value of the switch, and an upper
reading, since part of the written context would have been written anyway.

## Against the tool's own estimate

Claude Code writes a cumulative `cost-state` per session, with a cost and token counts per model.
It is shown only as **estimated by the tool**. For each session the reconstruction is compared with
it over the models both sides hold, in USD and so only with a book in USD.

The entry counts one run of the program, not the whole session: from its `startTime` (a resumed
session starts a new count) to the moment it was written, at the end of a run. It has no timestamp
of its own, so the end is the last line before the latest entry. Only requests inside this window
are compared; the ones outside are counted (`requests_outside_window`), and a session with none
inside is not comparable. Tolerance is 2 %; the
hypothesis is that at least 95 % of the compared sessions are within it. The output gives the
share, the sessions where the token counts agree (a deviation there is a price difference), the
tool's cost of models the logs hold no request for (background calls the transcript does not
store), the deviation of the totals, and the ten largest outliers with a cause class:
`tool_price_unknown`, `unlogged_side_requests`, `tool_counts_more_tokens`,
`logs_hold_more_tokens`, `fast_or_region`, `prompt_tier` or `price_differs`.
`unlogged_side_requests` means the tool counted more tokens and at least 90 % of the difference
(uncalibrated) is cache reads: requests on the conversation's cache that the transcript does not
store. On one author's logs (2026-12) they came to about one per user prompt, with a few hundred
fresh tokens each; the tool bills them, so for these sessions the reconstruction is a lower bound.
The output counts them apart and gives the share of sessions that agree or differ only by them. Sessions that cannot be compared are counted by reason. The
result is reported, not assumed: on a log set where fewer sessions agree, the output says
"not confirmed".

## Not determinable

A list of what cannot be said because the data is not there: the plan's quota, what you paid (no
invoice is read), discounts and contracts, whether a request ran under a subscription or with an
API key (the cache lifetime differs), the price on the day of use when a price has no validity
window, thinking tokens a log does not record, and days without requests in the logs.

## Limits

- Prices are those of your book per class and request; batch, priority and enterprise prices are
  not modelled.
- The break-even assumes every active day looks like the average active day observed.
- No comparison between providers or models (see [Scenarios](../scenarios/)) and no invoice import.
- The JSON is described in the [JSON reference](../json/).
