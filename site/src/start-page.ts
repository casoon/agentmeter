// Shared by the English and the German start page: figures and example excerpts come from one source.
import { readFile } from 'node:fs/promises';
import config from 'virtual:casoon-pages/config';
import { parseChangelog } from '@casoon/pages-theme/lib/changelog';
import findings from '../../examples/findings.ansi?raw';
import probe from '../../examples/probe.ansi?raw';
import summaryAnsi from '../../examples/summary.ansi?raw';
import economics from '../../examples/economics.ansi?raw';
import tasks from '../../examples/tasks.ansi?raw';

// Skip "Unreleased": it has no version to show as "New in v…" yet.
export const latestRelease = config.changelog
  ? parseChangelog(await readFile(config.changelog, 'utf8')).find(
      (r) => r.version.toLowerCase() !== 'unreleased'
    )
  : undefined;

const plain = (line: string) => line.replace(/\x1b\[[0-9;]*m|\x1b\]8;;[^\x1b]*\x1b\\/g, '');

/** Lines from the first one matching `from` up to (not including) the first after it matching `to`. */
function excerpt(source: string, from: RegExp, to: RegExp): string {
  const lines = source.split('\n');
  const start = lines.findIndex((line) => from.test(plain(line)));
  if (start < 0) throw new Error(`excerpt: no line matches ${from}`);
  const rest = lines.slice(start + 1).findIndex((line) => to.test(plain(line)));
  if (rest < 0) throw new Error(`excerpt: no line after ${from} matches ${to}`);
  return lines
    .slice(start, start + 1 + rest)
    .join('\n')
    .trimEnd();
}

// First finding of the real findings example: header, conclusion and the measured breakdown.
export const findingExcerpt = excerpt(findings, /^[➜ℹ] [a-z-]+ /, /^\s+measured\s/);
// The --probe split of the session start in the synthetic sample logs.
export const probeExcerpt = excerpt(probe, /^ℹ baseline-load /, /^\s+measured\s/);
export const summary = summaryAnsi;
// --economics on the synthetic sample logs with made-up prices (examples/demo-prices.json).
export const costExcerpt = excerpt(economics, /^\s+Cost components/, /^\s+Plan history/);
export const whatIfExcerpt = excerpt(economics, /^\s+Cache what-if/, /^\s+Model switches/);
// --tasks on the synthetic sample logs: six marked tasks in two variants, made-up prices.
export const taskExcerpt = excerpt(tasks, /^\s+t1 task 1 /, /^\s+t2 task 2 /);
export const variantExcerpt = excerpt(tasks, /^\s+Variants$/, /^\s+Not determinable/);

export const stats = { sources: '2', rules: '14', reports: '5', requests: '0' };

export const install = [
  {
    label: 'macOS / Linux',
    command:
      "curl --proto '=https' --tlsv1.2 -LsSf https://github.com/casoon/agentmeter/releases/latest/download/agentmeter-installer.sh | sh",
  },
  { label: 'cargo', command: 'cargo install agentmeter' },
];
