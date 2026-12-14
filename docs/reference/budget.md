---
title: Budge
description: Pricing a month of usage with your own price table or snapshot, and keeping the numbers when old logs are deleted.
order: 4
---

`agentmeter --budget` prices the usage of one calendar month (UTC) with a price table you write
yourself, or with a [price snapshot](../prices/) you imported from a file, and shows the daily rate
and a projection to the end of the month. It is an **estimate**: tokens from the local logs times
the prices of your table. It uses no network and ships no prices; a bundled list would go out of
date without anyone noticing, so the table or snapshot, its source and its date are yours.

## Three things, never mixed

- **What you declare.** Your subscription price (`monthly_plan_eur`) or your API budge
  (`monthly_api_eur`), as you wrote it. agentmeter does not read it from any bill or account.
- **The estimate.** What the logs' tokens would cost at your table. With an API budget it is
  called a *reconstructed API price* (cache reads and writes as the API bills them). Without one,
  or with a subscription price, it is a *list-price equivalent*: what the tokens would cost a
  list prices, not what you pay and not what you owe.
- **Not available.** The remaining quota of a subscription and the actual API invoice are no
  stored locally, so they are never shown. The estimate is not a remaining quota.

A model without a price is never counted as 0: the figure becomes "at least" (`lower_bound`), the
model is listed as unpriced, and if nothing could be priced the figure is unknown (`null`).
Every price shows where it comes from (`origin`, `quality`), the day it was read and what its
source says about the days it holds; a price older than 90 days (or dated in the future) is
flagged. With `--prices <id>` the report names the snapshot, so the figure can be reproduced.

## `agentmeter.toml`

Read from `--config <file>`, else `./agentmeter.toml`, else
`$XDG_CONFIG_HOME/agentmeter/agentmeter.toml`, else `~/.config/agentmeter/agentmeter.toml`.
Unknown tables and keys are errors, so a typo cannot silently switch a price off. Only a small
part of TOML is understood (tables, arrays of tables, strings, numbers, booleans and bare dates);
anything else is reported with its line number.

The numbers below are made up to show the layout. They are not prices; copy the real ones from
your provider and note where you got them.

```toml
[prices]
as_of = 2026-12-01                     # when you checked the prices (required)
source = "provider pricing page, EUR at 1 USD = 0.90"   # where they are from (required)
cache_read_factor = 0.1                # optional: cache price as a multiple of `input`
cache_write_5m_factor = 1.25
cache_write_1h_factor = 2.0

[[prices.model]]
model = "example-model"                # exact log name, or a prefix ending in *
input = 3.0                            # EUR per million tokens
output = 15.0
# Optional per entry: cache_read, cache_write_5m, cache_write_1h (EUR per million tokens,
# override the factors), as_of and source (override the table's).

[budget.claude]                        # one of the two per tool, [budget.codex] likewise
monthly_api_eur = 100                  # or: monthly_plan_eur = 90
```

- Prices are EUR per million tokens. Convert from another currency yourself and say how in
  `source`, or use a snapshot, which keeps the native currency and an exchange rate of its own.
- The table is read as a price book: every entry is `manual` and `listed`, valid for no stated
  window. Prompt-size tiers, fast mode and region prices need a [snapshot](../prices/).
- A model matches by its exact name first, else by the longest entry ending in `*`
  (`example-model*` covers dated variants). Nothing is matched by guessing.
- A cache price comes from the entry, else from the table's factor times `input`. If neither
  exists, usage of that kind is unpriced; it is never priced at 0.
- `[budget.<tool>]` is optional. Without it the estimate is shown as a list-price equivalent with
  no comparison.

Plan history for `--economics` (`[[plan]]`, `[[plan_extra]]`, with prorating for a change in the
middle of a month) is described in [Economics](../economics/); `--budget` ignores those tables.

## What `--budget` shows

For each source: the month, the estimate with its meaning, the estimate as a share of what you
declared, the average rate per day, the projection, the table with its date and source, which
days the figures rest on, and per model the tokens, the price entry used and its source.

- `--month <YYYY-MM>` picks another month (not a future one); the default is the current one.
  `--since` and `--project` do not apply: the budget covers all projects of the month.
- The projection is the month to date divided by the days passed, times the days of the month. I
  assumes the rest of the month looks like the days so far, and it is made only after 3 days
  (uncalibrated). A finished month has no projection; its total is the figure.
- Days with no data in the logs or the daily file are counted and shown. A pause and deleted
  logs look the same.

The fields of `--json` are in the [JSON reference](../json/).

## The daily file: `--save-daily`

Claude Code deletes transcripts after `cleanupPeriodDays` (30 by default, see `--retention`).
Numbers for a month that started before that would shrink. `agentmeter --save-daily` keeps them:
it writes the token counts per UTC day and model of every source to
`<data dir>/daily/<tool>.json`.

- Written only when you run `--save-daily`, never by another option. `--budget` only reads the
  file, and says how many days came from it. Run it now and then, at least once within the
  retention period.
- The data dir is `$AGENTMETER_DATA_DIR`, else `$XDG_DATA_HOME/agentmeter`, else
  `~/.local/share/agentmeter` (the same place as the captures).
- It holds numbers only: per day, model name, `speed`, `inference_geo` and prompt-size range
  (`prompt_from`, `prompt_below`; the ranges are cut at 100,000, 200,000 and 272,000 tokens),
  `requests`, `fresh`, `cache_read`, `cache_write_5m`, `cache_write_1h` and `output`. No project,
  session, message, path, prompt or configuration text. This is `schema_version` 2; files of
  version 1 (no `speed`, region or prompt size) are still read, their days count as "prompt size
  unknown", and `--save-daily` writes them back as version 2 with that gap, or replaces such a day
  where the logs still hold it with as many requests.
- Merging is per day: the version with more requests wins. A day whose logs are partly deleted
  never shrinks the stored figures; a day still running grows. A stored day is used when the
  logs have fewer requests for it.
- A damaged file or one with a `schema_version` other than 1 or 2 is not used, and `--save-daily` refuses to
  overwrite it.
- Delete it by hand to forget it. Only `--budget` uses it; the other reports read the logs.

## Limits

- It cannot show what you have left of a subscription, and it cannot see discounts, batch or
  priority tiers or requests the logs do not hold.
- The table of `agentmeter.toml` has one price per model. A model that charges more for long
  prompts (Haiku 5.5 above 100,000 tokens of prompt), for fast mode or for a region is priced at
  its one price, and the report cannot tell. A [snapshot](../prices/) with `tiers` and
  `modifiers` is priced per request class, and where the log does not allow it (an unknown prompt
  size, a mode without a modifier) the figure is a lower bound.
- Web searches are counted in the data quality block, not priced.
- Tokens are priced as logged. Thinking tokens are part of the output tokens.
- Prices, factors and the 90-day and 3-day thresholds are yours or uncalibrated; check the table
  before relying on a figure.
