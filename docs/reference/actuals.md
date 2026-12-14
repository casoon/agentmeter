---
title: Paid amounts
description: What you paid, read from a file you give, set beside the reconstruction from the logs. Never added, never mixed.
order: 8
---

`agentmeter --actuals <file>[,<file>...]` reads files of **what you paid** and sets each month and
provider beside what the logs reconstruct for the same models. It answers one question: **how far
is the reconstruction from what was charged, and what could explain the gap**. It does not correct
the reconstruction, does not say which side is right and gives no tax or accounting advice.

The files are only read. agentmeter fetches nothing: no HTTP code, no key, no account. You get the
file yourself (a `curl` call below, or by writing down an invoice), and every paid amount in the
output names that file and its SHA-256. It shares `--month`, `--config` and `--prices` with
`--economics` (the price book is needed for the reconstruction); `--month` limits the months shown,
without it every month of the files is shown.

```text
agentmeter --actuals november.json --prices <id>
agentmeter --actuals november.json,cost-report.json --prices <id> --json
agentmeter --actuals invoices.json --month 2026-11 --config agentmeter.toml
```

## Three kinds, side by side

| Kind | What it is | Where it comes from |
| --- | --- | --- |
| `paid` | what the file states was paid | your file, with its name and SHA-256; never computed |
| `reconstructed` | the tokens in the logs times your price book | logs and prices, as in `--economics` |
| `declared`, `list_price_equivalent` | your plan price and the list-price value of the usage on plan days | `--economics`, shown under "plan figures" |

They stand next to each other and are never added or mixed: the output has no total across kinds.
The reconstruction is never changed towards the paid amount.

## Formats read

Only formats whose schema is documented by the provider, plus one of our own.

| Format | Status |
| --- | --- |
| `agentmeter-actuals` (own, below) | read |
| Anthropic cost report, `GET /v1/organizations/cost_report` | read |
| OpenAI `GET /v1/organization/costs` | **not read**: the documentation does not state the unit of `amount.value`; recognised and refused with that reason. Write the figures into the own format. |
| OpenRouter activity export (CSV) | **not read**: only offered through the web interface, no schema in the documentation. Write the figures into the own format. |
| Invoices and statements (PDF, CSV) | **not read**: no common format; write them into the own format |

### The own format

```json
{
  "format": "agentmeter-actuals",
  "version": 1,
  "source": "Anthropic Console, invoice 2026-11, typed in by hand",
  "currency": "USD",
  "fx": { "from": "USD", "to": "EUR", "rate": 0.92, "date": "2026-12-01",
          "source": "rate on the invoice", "kind": "user" },
  "entries": [
    { "kind": "paid", "month": "2026-11", "provider": "anthropic",
      "total": 119.00, "usage": 100.00, "discount": 0, "fees": 0, "tax": 19.00,
      "models": ["claude-opus-5-5", "claude-sonnet-5-5"],
      "note": "optional free text" }
  ]
}
```

Required: `format`, `version` (1), `source` (where the figures come from), and per entry `kind`
(only `paid`; an estimate is refused), `month`, `provider`, `total` and a `currency` (in the entry
or the file). Unknown fields are refused. Optional per entry: `usage`, `discount`, `fees`, `tax`
(numbers, 0 or more; if all four are given, `usage - discount + fees + tax` must equal `total`),
`models` (names or `prefix*` patterns: which requests of the logs the entry covers), `lines`
(`[{ "model": ..., "cost_type": ..., "amount": ... }]`, usage lines before tax; lines that name a
model set the basis and also scope the models) and `note`. Entries of the same month, provider and
currency are added up; an item counts as stated only if every entry states it. The same entry in
two files, or twice, is refused.

The optional file-level `fx` block (`from`, `to`, `rate`, `date`, `source`, `kind` `user` or
`ecb_reference`) converts between the currency of the price book and the paid currency, in either
direction. Without it the rate of the price book is used (book currency to EUR), else the amount is
not determinable.

### The Anthropic cost report

The Usage and Cost API is a legacy API for Console organisations and needs an Admin API key; the
Console of an individual account and the Team plan have none. Fetch it yourself, grouped by
`description` so that every line names its model:

```text
curl "https://api.anthropic.com/v1/organizations/cost_report?starting_at=2026-11-01T00:00:00Z&ending_at=2026-12-01T00:00:00Z&limit=31&group_by[]=description" \
  -H "anthropic-version: 2026-10-21" -H "x-api-key: $ANTHROPIC_ADMIN_KEY" > cost-report.json
```

Schema as documented (checked 2026-12-14): `data[]` daily UTC buckets (`starting_at`, `ending_at`,
`results[]`); each result has `amount`, a decimal **string in the lowest unit (cents)**, `currency`
(`USD`), and, when grouped by `description`, `cost_type` and `model`. Read as: one entry per month,
provider `anthropic`, `lines` from the results, and the days of the buckets as the covered period,
so the reconstruction counts **only those days**. Results without a model (web search, code
execution) are in the paid amount, listed as not reconstructed and not in the comparison basis.
Ungrouped reports have no model: the row says the reconstruction is not determinable. Pages
(`next_page`) are separate files; a day in two files is refused as an overlap.

A cost report is not an invoice. It states no tax, credit or discount and leaves out Priority Tier
costs, so those items are `not_determinable`, and the origin says `api_cost_report`. The newer
Usage and Cost Analytics API is not read: its schema was not checked.

## The deviation

The paid **basis** is what the reconstruction is set against, in the paid currency:

1. the sum of the lines that name a model, if there are any (`lines_with_model`), else
2. `usage`, if the file states it, else
3. `total` less the stated `tax` and `fees` plus a stated `discount` (`total_less_stated_items`);
   items that are not stated are listed as unknown, and the basis may still hold them.

The deviation is `(reconstructed - basis) / basis`, in percent, and the difference in the paid
currency; negative means the reconstruction is lower. It is only given where both sides exist:
without models (the file does not say which requests belong to it), without a price, or without an
exchange rate the row says "not determinable" and shows no figure. A missing price makes the
reconstruction a lower bound, and the deviation says so. Within 2 % (uncalibrated) nothing needs
explaining and no cause is named.

## Possible causes are hypotheses

Outside the tolerance, `possible_causes` lists what could explain the gap, each with a statement,
a **test** and what would show it **wrong** (`falsified_if`); none is a finding. Which ones appear
depends on the direction and the file: `tax` and `credit_fee` only where the file does not state
them, `missing_prices` where a price is missing, `logs_incomplete` (other machines, accounts,
calls the agent does not log, removed logs), `discount_or_credits`, `batch_or_service_tier` and
`price_book_too_high` where the reconstruction is higher, always `timezone` (the provider may cut
months in another zone than UTC) and `other_account`, plus `exchange_rate` and `month_in_progress`
where they apply. Each row also lists the file, format and hash it rests on.

## Tax, fees, currency

Tax, fees and discount are their own items (`paid_items`) as far as the file states them; otherwise
`not_determinable`, never 0. agentmeter computes no tax and applies no tax logic: the basis only
removes what the file states. Currency is the file's; the reconstruction is converted with the rate
block named in the row, never silently.

## What it cannot say

Whether a discount, a credit, another account or missing logs explains a gap; what a plan's quota
allows; what a provider charges outside the formats above. The plan figures of `--economics`
(declared price, list-price equivalent) are shown for each month under the rows and are not part
of any paid amount. The JSON is described in the [JSON reference](../json/).
