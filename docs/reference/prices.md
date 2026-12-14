---
title: Price snapshots
description: Importing prices from a file you downloaded into an unchangeable local snapshot, and how every report names the prices it used.
order: 5
---

`agentmeter --budget` and the cache estimate of the `cache-rebuild` finding take their prices from
one place: a **price book**. It is either the price table of your `agentmeter.toml` (see
[Budget](../budget/)) or a **price snapshot**, a local file you create with `--prices-import` and
select with `--prices`. agentmeter itself never fetches a price: the program that reads your logs
has no network code and no HTTP or TLS dependency. You download the file; agentmeter reads it.

## Get a file, import it

Two sources can be imported without any account or key. Download one yourself, for example with
`curl`, and keep the date you did it:

```sh
curl -sSf https://openrouter.ai/api/v1/models -o openrouter-models.json
curl -sSf https://raw.githubusercontent.com/BerriAI/litellm/main/model_prices_and_context_window.json -o litellm-prices.json
```

Then write a snapshot (nothing else writes one):

```sh
agentmeter --prices-import openrouter-models.json --format openrouter \
  --retrieved-at 2026-12-14 --fx-rate 0.92 --fx-date 2026-12-14 --fx-source "my bank"
```

It prints the `snapshot_id`, the SHA-256, how many models were taken and why others were left
out, and writes `<data dir>/prices/<snapshot_id>.json` (the data dir is `$AGENTMETER_DATA_DIR`,
else `$XDG_DATA_HOME/agentmeter`, else `~/.local/share/agentmeter`). The same content gives the
same file again; a snapshot is never replaced.

- `--format openrouter`: the model list of OpenRouter (`GET /api/v1/models`). Prices are those
  OpenRouter shows, `quality: aggregator`: they can differ from the provider's own.
- `--format litellm`: the LiteLLM price file. `quality: aggregator` as well.
- `--format agentmeter`: a snapshot you wrote by hand (below). The dates, source and exchange rate
  are in the file; `snapshot_id`, `sha256` and `created_at` are added.
- `--retrieved-at <date>` is the day you downloaded the file; the default is today. `--source
  <text>` and `--source-url <url>` say where it is from.
- Both imported formats are in USD. `--fx-rate` (EUR for one dollar) with `--fx-date` and
  `--fx-source` stores your exchange rate in the snapshot; without it `--budget` cannot show euros
  and says so. The three come together, because a rate that cannot be checked later is not stored.

What an import takes, and what it leaves out:

- A model needs a name the logs use. An OpenRouter id `anthropic/claude-opus-5.5` becomes
  `claude-opus-5-5` (the dots of Anthropic versions turn into dashes, the log's spelling); other
  providers keep the part after the slash. Ids with a variant (`:free`, `:batch`), a router prefix
  (`~`) or a second slash have no name in the logs and are left out; so are several ids that give
  the same name, since agentmeter does not choose between them. LiteLLM keys with a `/` are routes
  and are left out.
- A model whose price depends on the time of day, or whose price override names no prompt size, is
  left out: a wrong price would be worse than none.
- Cache write prices are taken for Anthropic models only (5-minute writes, and 1-hour writes where
  the source gives them). For other providers the source does not say how long the cache lives, so
  those writes stay unpriced.
- Names are matched exactly. A dated name in your logs (`claude-haiku-4-5-20251001`) matches only
  an entry with that name, or one written as a prefix (`claude-haiku-4-5*`) in a hand-written
  snapshot. A model without a match is listed as unpriced, never priced at a guess.

## Use it

```sh
agentmeter --budget --prices 3f2a9c41d07be655          # by id
agentmeter --budget --prices ./openrouter-2026-12.json  # or by file
agentmeter --findings --prices 3f2a9c41d07be655         # the cache estimate with its cache prices
```

`--prices` replaces the `[prices]` table of `agentmeter.toml`; the file is then only needed for
`[budget.<tool>]`, and may be absent. The report names `prices.snapshot_id` and `prices.sha256`,
so a figure can be reproduced later: **the same logs and the same snapshot give the same JSON, byte
for byte.** The id is the first 16 characters of the SHA-256 of the snapshot's content. It is
checked on every read; a snapshot that was edited by hand is refused.

`agentmeter --prices-diff <a> <b>` (ids or files) names both snapshots with id and SHA-256 and lists
each difference: a changed price, a model that is only in one of them, another source or exchange
rate. Changing a single price makes another snapshot.

## What every price carries

Each price in a report shows where it comes from and what the source says about when it holds:

| Field | Meaning |
|---|---|
| `origin` | `manual`, `provider_page`, `openrouter_api`, `litellm_json` or `derived` |
| `quality` | `listed` (as the source lists it), `aggregator` (a third party), `derived` (computed from a factor) or `assumed` (your own assumption) |
| `retrieved_at` | the day the price was read from its source |
| `valid_from`, `valid_to` | first and last day the source says the price holds; `null` is **unknown**, not unlimited |
| `valid_status` | `in_window` (the day of use is inside the window) or `unknown` (no window: it is the price of the day it was read) |

A price with a window applies to the days inside it. A model whose entries do not cover a day of
use is unpriced for that day. A price without a window is used for every day, and the report says
that it is the price of the day it was read.

## The snapshot file

`--format agentmeter` reads the same layout, without `snapshot_id`, `sha256` and `created_at`. The
numbers below are made up to show the shape, they are not prices.

```json
{
  "schema_version": 1,
  "retrieved_at": "2026-12-01",
  "source": "provider pricing page, read by hand",
  "currency": "USD",
  "fx": { "from": "USD", "to": "EUR", "rate": 0.92, "date": "2026-12-01", "source": "my bank", "kind": "user" },
  "entries": [
    {
      "model": "example-small",
      "origin": "manual",
      "quality": "listed",
      "source": "https://example.invalid/pricing",
      "retrieved_at": "2026-12-01",
      "valid_from": null,
      "valid_to": null,
      "rates": { "input": 1.0, "output": 5.0 },
      "cache_factors": { "cache_read": 0.1, "cache_write_5m": 1.25, "cache_write_1h": 2.0 },
      "tiers": [ { "min_prompt_tokens": 100000, "rates": { "input": 5.0, "output": 25.0 } } ],
      "modifiers": [ { "speed": "fast", "multiplier": 2.0 }, { "geo": "us", "multiplier": 1.1 } ]
    }
  ]
}
```

- `currency` is the currency of every rate, three capital letters. `fx` turns it into EUR (`rate`
  is EUR for one unit; `kind` is `user` or `ecb_reference`); a snapshot in EUR has `null`. The
  native currency stays in the file, and the report shows the amount before and after.
- `rates` are per million tokens: `input`, `output`, `cache_read`, `cache_write_5m`,
  `cache_write_1h`. A class that has no rate is unpriced. Nothing is read as 0.
- `cache_factors` give a cache class without its own rate as a multiple of the `input` rate in
  force, so a tier with a higher input rate raises its cache prices with it.
- `tiers`: for a request with at least `min_prompt_tokens` tokens of prompt (fresh input plus
  cache reads and writes), the rates the tier names replace the base rates; those it omits stay.
  The boundary is inclusive: with `100000`, a prompt of 99,999 tokens is the base price and one of
  100,000 the tier's. Imported sources that say "more than N" are stored as N + 1.
- `modifiers`: a multiplier on all rates for requests whose log says this `speed` and/or
  `inference_geo`. Matching modifiers multiply (fast and `us`: 2 x 1.1). A `speed` other than
  `standard`, or a region other than `global` and `not_available`, with no modifier for it is
  priced at the standard rates and makes the figure a lower bound; the report names it.
- A model name is exact, or ends in `*` to match every name that starts with it; an exact name
  beats a prefix, and the longest prefix wins. Two entries of one model must not have overlapping
  windows.

## Prompt sizes and the daily file

Tier prices need the prompt size of each request. `--budget` reads it from the logs. The daily
file (`--save-daily`) keeps it too, since version 2: per day, model, `speed` and region, the
counts are split by prompt size at 100,000, 200,000 and 272,000 tokens, the sizes at which
providers change their price. A threshold of a snapshot that is not one of these is still exact for
days read from the logs; for a day read from the file, a range the threshold cuts in two has no
single price, so the base rates are used and the figure is a lower bound. Daily files of version 1
have no prompt sizes: they stay readable, their days are "prompt size unknown", and a model with
tiers is a lower bound for those days. Run `--save-daily` while the logs of the day still exist and
the day is upgraded.

## `[prices]` in `agentmeter.toml`

The table keeps working as before and needs no migration. Its entries are `manual` and `listed`,
EUR per million tokens, with no validity window, and show up in the report with those labels. Use a
snapshot when you want the source, the hash and the dates of the prices in a report; the toml
table has none of these beyond `as_of` and `source`.

`--economics` uses the same snapshots and price table, see [Economics](../economics/).
