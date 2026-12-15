import { ansiToHtml, escapeAnsi } from '@casoon/pages-theme/ansi';
import type { ShowcaseExample } from '@casoon/pages-theme/showcase';

const files = import.meta.glob<string>('../../examples/*.ansi', {
  query: '?raw',
  import: 'default',
  eager: true,
});

const examples_ = [
  {
    slug: 'summary',
    title: 'Summary',
    file: 'summary.ansi',
    tags: ['usage', 'projects'],
    description: 'Requests, input, cache share and compactions over a period, plus the projects that drive the input.',
  },
  {
    slug: 'findings',
    title: 'Findings',
    file: 'findings.ansi',
    tags: ['diagnosis', 'tips'],
    description: 'Rules over the same data: each finding carries a number and a tip.',
  },
  {
    slug: 'probe',
    title: 'Session start with --probe',
    file: 'probe.ansi',
    tags: ['diagnosis', 'session start'],
    description: 'Findings on the synthetic sample logs with `--probe`: the median session start split into today\'s configuration, the fixed rest and what varies per session.',
  },
  {
    slug: 'economics',
    title: 'Cost with --economics',
    file: 'economics.ansi',
    tags: ['cost', 'cache'],
    description: 'The synthetic sample logs priced with made-up prices (`examples/demo-prices.json`): cost per token class, plan comparison, cache what-if and what cannot be determined. Every amount names its kind.',
  },
  {
    slug: 'tasks',
    title: 'Cost per task with --tasks',
    file: 'tasks.ansi',
    tags: ['cost', 'tasks', 'experimental'],
    description: 'Six tasks marked on the synthetic sample logs in two variants, priced with made-up prices: requests, tokens and cost per window, and a variant comparison that declines below five tasks each.',
  },
];

export const examples: ShowcaseExample[] = examples_.map(({ file, ...meta }) => {
  const source = files[`../../examples/${file}`];
  return {
    ...meta,
    file: `examples/${file}`,
    input: { code: escapeAnsi(source) },
    output: { html: ansiToHtml(source), kind: 'terminal' },
  };
});
