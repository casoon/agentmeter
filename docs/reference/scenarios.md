---
title: Scenarios
description: What the same tokens of a month would cost at other prices, models or cache hit rates. A price scenario, not evidence of performance.
order: 7
---

`agentmeter --scenario` takes the tokens of one calendar month (UTC; `--month 2026-10` for another)
from the local logs and prices them again: at the prices of another snapshot, as another model, at
another cache hit rate, or with more tokens. It answers one question, **what would the same tokens
cost at other prices**. It does not say that another model or provider would do the same work, as
well, or with the same tokens; it ranks nothing, scores nothing and recommends nothing. It uses no
network and ships no prices.

It is a separate flag from `--economics`: the scenarios compare several price books, and every
amount of them is a `scenario` that is never added to a reconstruction. It shares `--month`,
`--config`, `--prices` and `--cache-hit` with it, and needs at least one thing to change.

```text
agentmeter --scenario --prices <a> --scenario-prices <b>              # the same models at b's prices
agentmeter --scenario --prices <a> --scenario-model claude-haiku-5-5   # all tokens as another model
agentmeter --scenario --prices <a> --scenario-model m1,m2 --scenario-prices <b>,<c>
agentmeter --scenario --prices <a> --cache-hit 70,95                   # other hit rates
agentmeter --scenario --prices <a> --scenario-model m1 --token-factor 1.3
agentmeter --scenario --prices <a> --scenario-model m1 --json
```

The baseline is what `--prices` (a snapshot) or the price table of your `agentmeter.toml` gives:
the requests as they ran, priced request by request. `--scenario-prices` adds more snapshots (ids
or files, in the order you give them: `alt-1`, `alt-2`); `--scenario-model` names the models the
tokens are priced as. Each row is one model in one book.

## What is compared

| Row (`change`) | What is priced |
| --- | --- |
| `same_models_other_prices` | every request as the model that ran it, with the prices of one book: the same model at another provider or snapshot, or at the baseline with another cache hit rate or token factor |
| `other_model` | every request as the named model, in one book: another model at the identical token volume |

`--cache-hit 50,90` adds the same row at those hit rates (`by_hit_rate`): every request keeps its
prompt size and output, only the split of the prompt between cache reads and the rest changes, as
in [Economics](../economics/). `--token-factor <x>` (0.1 to 10, default 1 = as logged) multiplies
every token class of the scenario rows, for the case that another model counts more tokens for the
same text; the baseline stays as logged. The factor is yours: the logs do not say which one is
right for a model. Prompt-size tiers apply per request at the prompt size of the row.

A request priced as the model that ran it keeps its logged `speed` and region; priced as another
model it is priced at the standard rates, and the row counts how many requests that concerns.

Models are matched by name against the entries of the book (exact, or the longest `prefix*`). A
local model has a price only if you write one: give it a cost rate in a snapshot (hand-written,
`--prices-import --format agentmeter`, see [Price snapshots](../prices/)) or, without `--prices`,
in the `[prices]` table of `agentmeter.toml`. Mark it `quality = "assumed"`; a model with no price
in a book is not comparable there.

## Sub-agents as another model

The second section prices only the requests of sub-agents (the requests a log writes for
delegated agents) as each model of `--scenario-model`. It is a **hypothesis**, never advice:
every row has a `hypothesis` object with a statement, the test that would check it and what would
refute it (`falsified_if`). The test names a group of at least five comparable tasks per model and
compares accepted results, rework and tokens per task, not the price. The section lists the
disadvantages that the price does not show:

- quality and reliability are not claimed to be equal;
- another model counts other tokens for the same text and may think or write more or less;
- the prompt cache does not carry over between models, so a switch writes the context again at
  the new model's write price, and the hit rate may differ;
- only the sub-agent requests are priced, the main session is unchanged.

Without `--scenario-model` this section is not available and says so.

## Every output states its assumptions

An `assumptions` block is part of every output (and the program refuses to print one without it):

- the price books with `snapshot_id`, hash, the day they were read, age, currency and exchange
  rate, and whether a price names no validity window (then it is the price of the day it was read,
  not necessarily of the day of use);
- that the token volume is the logged one (or the logged one times your factor), with the note that
  another tokenizer counts other tokens;
- the cache treatment, the handling of speed and region, and how each amount reaches EUR (the rate
  stored in its own book; books may carry rates of different days), or that the amounts stay in
  the price currency all books share (see below).

Each price used is listed per row (`prices_used`) with its `origin`, `quality`, `retrieved_at` and
validity window.

## Missing prices

A price that is missing is never 0. A row with a priced part and an unpriced part is a
`lower_bound`; a row with nothing priced has `eur: null` and `completeness: unknown`. The
difference to the baseline (`delta_vs_baseline_eur`) is given **only if both sides are completely
priced**. Otherwise the row is `comparable: false` and `not_comparable_reason` names the models and
what is missing, on the baseline side or on the scenario side. A book without an exchange rate
gives no EUR amount.

## Books in one currency without a rate

When every book lists its prices in the same currency (for example USD) and one of them has no
exchange rate to EUR, the scenario compares in that currency: every amount, the baseline and the
differences are shown in it, unconverted, and the `currency` line says so. One book's rate is never
used for another. Books in different currencies, one of them without a rate, stay not comparable.

## What a scenario cannot say

`not_determinable` lists it: quality and reliability, the tokens, thinking and turns another model
would need, discounts, contracts, quotas and rate limits, and, where it applies, the price on the
day of use. Cache semantics that differ between providers (a write premium, a storage fee per
token-hour) are only priced where a book lists a rate for them. Batch, priority and time-of-day
prices are not modelled. A row is a calculation on past usage, not a forecast.

The JSON is described in the [JSON reference](../json/).
