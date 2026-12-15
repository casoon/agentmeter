//! Command line parsing, by hand: the line is a handful of flags, no subcommands.

use agentmeter_core::time::{DAY_MS, parse_date_ms, parse_iso_ms};

/// Where the reported period starts.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Since {
    /// The last N days, counted back from now.
    Days(i64),
    /// 00:00 UTC of a date, in milliseconds since the epoch.
    Date(i64),
}

impl Since {
    pub fn start_ms(self, now_ms: i64) -> i64 {
        match self {
            Since::Days(days) => now_ms - days * DAY_MS,
            Since::Date(ms) => ms,
        }
    }
}

/// Which agent's logs to read.
#[derive(Debug, Default, PartialEq, Eq, Clone, Copy)]
pub enum Tool {
    /// Every source that has data.
    #[default]
    All,
    Claude,
    Codex,
}

/// What `--check` evaluates. Only conditions named here are checked.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Check {
    /// Unreadable data or no analysable data; never a rule.
    DataQuality,
}

/// Values `--check` accepts, for the error message.
const CHECKS: &str = "data-quality";
const CAPTURE_NAME: &str =
    "a capture name has letters, digits, - _ . only, up to 64, and does not start with a dot";

/// A report: several analyses under one question, so the single flags need not be known.
/// The menu offers the same ones.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Bundle {
    Overview,
    Changes,
    Waste,
    Start,
    Ai,
}

impl Bundle {
    pub const ALL: [Bundle; 5] = [
        Bundle::Overview,
        Bundle::Changes,
        Bundle::Waste,
        Bundle::Start,
        Bundle::Ai,
    ];

    /// The value `--report` takes.
    pub fn name(self) -> &'static str {
        match self {
            Bundle::Overview => "overview",
            Bundle::Changes => "changes",
            Bundle::Waste => "waste",
            Bundle::Start => "start",
            Bundle::Ai => "ai",
        }
    }

    /// The question it answers, as the menu words it.
    pub fn title(self) -> &'static str {
        match self {
            Bundle::Overview => "Overview",
            Bundle::Changes => "What changed?",
            Bundle::Waste => "Where is waste?",
            Bundle::Start => "What loads at start?",
            Bundle::Ai => "Report for an AI",
        }
    }

    /// What it shows and, where it opens message content or other files, that it does.
    pub fn about(self) -> &'static str {
        match self {
            Bundle::Overview => "totals, findings, projects",
            Bundle::Changes => "the last days next to the days before",
            Bundle::Waste => "repeated tool calls, compactions, sub-agents · reads tool calls",
            Bundle::Start => "instruction files here, skills · reads tool calls",
            Bundle::Ai => "findings as compact JSON · reads tool calls",
        }
    }

    /// Whether the report opens message content for tool calls or skill names.
    pub fn reads_tool_calls(self) -> bool {
        matches!(self, Bundle::Waste | Bundle::Start | Bundle::Ai)
    }

    /// Switches on the analyses of this report; what the line already set stays.
    pub fn apply(self, options: &mut Options) {
        match self {
            Bundle::Overview => {
                options.summary = true;
                options.findings = true;
                options.projects = true;
            }
            Bundle::Changes => {
                options.compare.get_or_insert(BUNDLE_COMPARE_DAYS);
            }
            Bundle::Waste => {
                options.tool_calls = true;
                options.compaction_causes = true;
                options.subagents = true;
            }
            Bundle::Start => {
                options.skills = true;
                options.instructions.get_or_insert_with(|| ".".to_owned());
            }
            Bundle::Ai => {
                options.ai_report = true;
                options.findings = true;
                options.tool_calls = true;
                options.skills = true;
            }
        }
    }
}

/// Days `--report changes` compares unless `--compare` says otherwise.
const BUNDLE_COMPARE_DAYS: i64 = 7;

/// Values `--report` accepts, for the error message.
const REPORTS: &str = "overview, changes, waste, start or ai";

#[derive(Debug, Default, PartialEq)]
pub struct Options {
    /// The report asked for with `--report`; its analyses are switched on in the fields below.
    pub report: Option<Bundle>,
    pub check: Option<Check>,
    pub tool: Tool,
    pub summary: bool,
    pub sessions: bool,
    pub projects: bool,
    pub findings: bool,
    pub since: Option<Since>,
    pub project: Option<String>,
    pub json: bool,
    /// Print a request for `renderreport render` instead of text; implies summary, projects and findings.
    pub renderreport: bool,
    /// Ask Claude Code (`claude -p /context`) what a session start holds; implies findings.
    pub probe: bool,
    /// Scan the instruction files that apply to this directory; implies nothing else.
    pub instructions: Option<String>,
    /// Also read tool calls and results (repeated reads and failures, large outputs).
    pub tool_calls: bool,
    /// Timeline of starts, resumes, compactions and pauses.
    pub transitions: bool,
    /// Compare the last N days with the N days before them.
    pub compare: Option<i64>,
    /// Consumption of main sessions and delegated agents, overlap, shared files.
    pub subagents: bool,
    /// Called and uncalled skills with their share of the session-start skill list.
    pub skills: bool,
    /// Compactions by project, model and session, with hints at what sets them off.
    pub compaction_causes: bool,
    /// Also read today's auto-compact settings files; implies `compaction_causes`.
    pub compaction_settings: bool,
    /// Also read the transcript retention (`cleanupPeriodDays`) from the Claude Code settings
    /// files and compare it with the oldest request; implies nothing else.
    pub retention: bool,
    /// Compare the period before a user-given change date with the one after it (00:00 UTC, ms).
    pub changed_on: Option<i64>,
    /// The user's name for that change.
    pub change_label: Option<String>,
    /// What to do with local captures.
    pub capture: Option<CaptureAction>,
    /// The month's usage priced with the user's own table (`agentmeter.toml`), as an estimate.
    pub budget: bool,
    /// What a month of usage is worth at list prices, in cost components, against the declared
    /// plan history, with cache what-ifs, model-switch cost and a check against `cost-state`.
    pub economics: bool,
    /// Cache hit rates in percent for the what-if of `--economics` and the rows of `--scenario`;
    /// empty = the default levels for `--economics`, none for `--scenario`.
    pub cache_hit: Vec<u32>,
    /// Price scenarios on the month's historical tokens: other models, other price books, other
    /// cache hit rates, a token factor. Not evidence of performance.
    pub scenario: bool,
    /// The models `--scenario` prices the tokens as.
    pub scenario_model: Vec<String>,
    /// More price snapshots (files or ids) `--scenario` prices the tokens with.
    pub scenario_prices: Vec<String>,
    /// Multiplies every token class of the scenario rows; `None` = 1, no adjustment.
    pub token_factor: Option<f64>,
    /// Files of paid amounts (invoice or usage exports) to set beside the reconstruction.
    pub actuals: Vec<String>,
    /// The cost reports in text with their assumptions, caveats and evidence blocks.
    pub explain: bool,
    /// The month `--budget`, `--economics` and `--scenario` cover (`YYYY-MM`); the current one
    /// when `None`.
    pub month: Option<(i64, i64)>,
    /// The `agentmeter.toml` to read instead of the default places.
    pub config: Option<String>,
    /// Write the daily aggregates of the logs to the local daily files.
    pub save_daily: bool,
    /// The price snapshot (file or id) that prices `--budget` and the cache prices of the
    /// findings, instead of the price table of `agentmeter.toml`.
    pub prices: Option<String>,
    /// Import a price file into a new snapshot.
    pub import: PriceImport,
    /// Compare two price snapshots (files or ids).
    pub prices_diff: Option<(String, String)>,
    /// Print the compact diagnosis report for an AI reader; implies findings.
    pub ai_report: bool,
    /// Read every Claude Code log afresh, without reading or writing the read cache.
    pub no_cache: bool,
    /// Findings the AI report keeps.
    pub ai_report_max: Option<usize>,
    /// Marking a task in the task file.
    pub task: Option<TaskAction>,
    /// Cost per marked task and the comparison of variants.
    pub tasks: bool,
    /// The variant of a task (`--task-start`, `--task-add`).
    pub variant: Option<String>,
    /// How a task ended, one of `done`, `failed`, `abandoned` (`--task-end`, `--task-add`).
    pub outcome: Option<String>,
    /// The user's rating of a task, 1 to 5.
    pub rating: Option<u8>,
    /// Start and end of a task given afterwards (`--task-add`), ms since the epoch.
    pub task_from: Option<i64>,
    pub task_to: Option<i64>,
}

/// What to do with the task file.
#[derive(Debug, PartialEq, Eq)]
pub enum TaskAction {
    /// Open a task with this label now.
    Start(String),
    /// Close the open task of the project now.
    End,
    /// Add a closed task with this label for `--from` to `--to`.
    Add(String),
    List,
    Delete(String),
}

/// What `--prices-import` and the options that belong to it say.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct PriceImport {
    pub file: Option<String>,
    /// `openrouter`, `litellm` or `agentmeter`.
    pub format: Option<String>,
    pub retrieved_at: Option<String>,
    pub source: Option<String>,
    pub source_url: Option<String>,
    pub fx_rate: Option<String>,
    pub fx_date: Option<String>,
    pub fx_source: Option<String>,
}

impl PriceImport {
    fn others_given(&self) -> bool {
        self.format.is_some()
            || self.retrieved_at.is_some()
            || self.source.is_some()
            || self.source_url.is_some()
            || self.fx_rate.is_some()
            || self.fx_date.is_some()
            || self.fx_source.is_some()
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum CaptureAction {
    /// Write the period since `--since` to a capture of this name.
    Save(String),
    List,
    /// Compare two stored captures, earlier first.
    Compare(String, String),
    Delete(String),
}

// One value per run: the size of the options does not matter.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, PartialEq)]
pub enum Invocation {
    Run(Options),
    Help,
    Version,
    /// Something the line got wrong; the text says what.
    Error(String),
}

/// `50,80,95` into ascending percentages of 0 to 100, each once.
fn parse_levels(value: &str) -> Option<Vec<u32>> {
    let mut levels: Vec<u32> = value
        .split(',')
        .map(|p| p.trim().parse::<u32>().ok().filter(|p| *p <= 100))
        .collect::<Option<_>>()?;
    levels.sort_unstable();
    levels.dedup();
    (!levels.is_empty()).then_some(levels)
}

/// A comma-separated list of names without blanks; `None` when empty or an item is empty.
fn parse_names(value: &str) -> Option<Vec<String>> {
    let names: Vec<String> = value.split(',').map(|n| n.trim().to_owned()).collect();
    (!names.is_empty() && names.iter().all(|n| !n.is_empty())).then_some(names)
}

/// A time for `--from` and `--to`: `YYYY-MM-DDTHH:MM:SS[Z|±HH:MM]`, or a date, which is 00:00 UTC
/// of that day for `--from` and the end of it for `--to`.
fn parse_time(value: &str, end: bool) -> Option<i64> {
    parse_iso_ms(value)
        .or_else(|| parse_date_ms(value).map(|ms| if end { ms + DAY_MS } else { ms }))
}

fn parse_since(value: &str) -> Option<Since> {
    if let Some(days) = value.strip_suffix('d') {
        // A day count whose milliseconds do not fit is no period either.
        return days
            .parse::<i64>()
            .ok()
            .filter(|d| *d > 0 && d.checked_mul(DAY_MS).is_some())
            .map(Since::Days);
    }
    parse_date_ms(value).map(Since::Date)
}

pub fn parse<I, S>(args: I) -> Invocation
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let mut args = args.into_iter().map(Into::into);
    let mut options = Options::default();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => return Invocation::Help,
            "-V" | "--version" => return Invocation::Version,
            "--report" => {
                let value = args.next();
                match Bundle::ALL
                    .into_iter()
                    .find(|b| Some(b.name()) == value.as_deref())
                {
                    Some(bundle) => options.report = Some(bundle),
                    None => return Invocation::Error(format!("--report needs {REPORTS}")),
                }
            }
            "--summary" => options.summary = true,
            "--sessions" => options.sessions = true,
            "--projects" => options.projects = true,
            "--findings" => options.findings = true,
            "--json" => options.json = true,
            "--renderreport" => {
                options.renderreport = true;
                options.summary = true;
                options.projects = true;
                options.findings = true;
            }
            "--tool-calls" => options.tool_calls = true,
            "--no-cache" => options.no_cache = true,
            "--transitions" => options.transitions = true,
            "--compare" => match args.next() {
                Some(value) => match parse_since(&value) {
                    Some(Since::Days(days)) if days.checked_mul(2 * DAY_MS).is_some() => {
                        options.compare = Some(days)
                    }
                    _ => {
                        return Invocation::Error(format!(
                            "`{value}` is not a period length; use a day count like 7d"
                        ));
                    }
                },
                None => return Invocation::Error("--compare needs a period like 7d".to_owned()),
            },
            "--subagents" => options.subagents = true,
            "--skills" => options.skills = true,
            "--compaction-causes" => options.compaction_causes = true,
            "--compaction-settings" => {
                options.compaction_settings = true;
                options.compaction_causes = true;
            }
            "--retention" => options.retention = true,
            "--budget" => options.budget = true,
            "--economics" => options.economics = true,
            "--cache-hit" => match args.next() {
                Some(value) => match parse_levels(&value) {
                    Some(levels) => options.cache_hit = levels,
                    None => {
                        return Invocation::Error(format!(
                            "`{value}` is not a list of hit rates; use percentages like 50,80,95"
                        ));
                    }
                },
                None => {
                    return Invocation::Error(
                        "--cache-hit needs percentages like 50,80,95".to_owned(),
                    );
                }
            },
            "--scenario" => options.scenario = true,
            "--scenario-model" => match args.next().map(|v| parse_names(&v)) {
                Some(Some(names)) => options.scenario_model = names,
                _ => {
                    return Invocation::Error(
                        "--scenario-model needs model names like claude-haiku-5-5,my-local"
                            .to_owned(),
                    );
                }
            },
            "--scenario-prices" => match args.next().map(|v| parse_names(&v)) {
                Some(Some(specs)) => options.scenario_prices = specs,
                _ => {
                    return Invocation::Error(
                        "--scenario-prices needs snapshot ids or files like 1a2b3c,other.json"
                            .to_owned(),
                    );
                }
            },
            "--token-factor" => match args.next().map(|v| v.parse::<f64>()) {
                Some(Ok(f)) if f.is_finite() && (0.1..=10.0).contains(&f) => {
                    options.token_factor = Some(f);
                }
                _ => {
                    return Invocation::Error(
                        "--token-factor needs a number from 0.1 to 10, like 1.3".to_owned(),
                    );
                }
            },
            "--actuals" => match args.next().map(|v| parse_names(&v)) {
                Some(Some(files)) => options.actuals = files,
                _ => {
                    return Invocation::Error(
                        "--actuals needs files of paid amounts like november.json,cost-report.json"
                            .to_owned(),
                    );
                }
            },
            "--explain" => options.explain = true,
            "--save-daily" => options.save_daily = true,
            "--month" => match args.next() {
                Some(value) => match agentmeter_core::budget::parse_month(&value) {
                    Some(month) => options.month = Some(month),
                    None => {
                        return Invocation::Error(format!(
                            "`{value}` is not a month; use a month like 2026-12"
                        ));
                    }
                },
                None => return Invocation::Error("--month needs a month like 2026-12".to_owned()),
            },
            "--config" => match args.next() {
                Some(value) => options.config = Some(value),
                None => return Invocation::Error("--config needs a file".to_owned()),
            },
            "--prices" => match args.next() {
                Some(value) => options.prices = Some(value),
                None => {
                    return Invocation::Error("--prices needs a snapshot file or id".to_owned());
                }
            },
            "--prices-import" => match args.next() {
                Some(value) => options.import.file = Some(value),
                None => {
                    return Invocation::Error("--prices-import needs a file".to_owned());
                }
            },
            "--prices-diff" => match (args.next(), args.next()) {
                (Some(a), Some(b)) => options.prices_diff = Some((a, b)),
                _ => {
                    return Invocation::Error(
                        "--prices-diff needs two snapshots (files or ids)".to_owned(),
                    );
                }
            },
            "--format" | "--retrieved-at" | "--source" | "--source-url" | "--fx-rate"
            | "--fx-date" | "--fx-source" => {
                let Some(value) = args.next() else {
                    return Invocation::Error(format!("{arg} needs a value"));
                };
                let slot = match arg.as_str() {
                    "--format" => &mut options.import.format,
                    "--retrieved-at" => &mut options.import.retrieved_at,
                    "--source" => &mut options.import.source,
                    "--source-url" => &mut options.import.source_url,
                    "--fx-rate" => &mut options.import.fx_rate,
                    "--fx-date" => &mut options.import.fx_date,
                    _ => &mut options.import.fx_source,
                };
                *slot = Some(value);
            }
            "--ai-report" => {
                options.ai_report = true;
                options.findings = true;
            }
            "--ai-report-max" => match args.next().and_then(|v| v.parse::<usize>().ok()) {
                Some(n) if (1..=agentmeter_core::ai_report::MAX_LIMIT).contains(&n) => {
                    options.ai_report_max = Some(n)
                }
                _ => {
                    return Invocation::Error(format!(
                        "--ai-report-max needs a number from 1 to {}",
                        agentmeter_core::ai_report::MAX_LIMIT
                    ));
                }
            },
            "--changed-on" => match args.next() {
                Some(value) => match parse_date_ms(&value) {
                    Some(ms) => options.changed_on = Some(ms),
                    None => {
                        return Invocation::Error(format!(
                            "`{value}` is not a date; use a day like 2026-10-01"
                        ));
                    }
                },
                None => return Invocation::Error("--changed-on needs a date".to_owned()),
            },
            "--change-label" => match args.next() {
                Some(value) => options.change_label = Some(value),
                None => return Invocation::Error("--change-label needs a text".to_owned()),
            },
            "--capture" | "--captures" | "--delete-capture" | "--compare-captures" => {
                let action = match arg.as_str() {
                    "--captures" => Some(CaptureAction::List),
                    "--capture" => args.next().map(CaptureAction::Save),
                    "--delete-capture" => args.next().map(CaptureAction::Delete),
                    _ => match (args.next(), args.next()) {
                        (Some(a), Some(b)) => Some(CaptureAction::Compare(a, b)),
                        _ => None,
                    },
                };
                let Some(action) = action else {
                    return Invocation::Error(format!("{arg} needs its capture name(s)"));
                };
                if let CaptureAction::Save(n) | CaptureAction::Delete(n) = &action
                    && !agentmeter_core::capture::valid_name(n)
                {
                    return Invocation::Error(CAPTURE_NAME.to_owned());
                }
                if let CaptureAction::Compare(a, b) = &action
                    && !(agentmeter_core::capture::valid_name(a)
                        && agentmeter_core::capture::valid_name(b))
                {
                    return Invocation::Error(CAPTURE_NAME.to_owned());
                }
                if options.capture.replace(action).is_some() {
                    return Invocation::Error(
                        "--capture, --captures, --compare-captures and --delete-capture do not combine"
                            .to_owned(),
                    );
                }
            }
            "--task-start" | "--task-end" | "--task-add" | "--task-list" | "--task-delete" => {
                let action = match arg.as_str() {
                    "--task-start" => args.next().map(TaskAction::Start),
                    "--task-add" => args.next().map(TaskAction::Add),
                    "--task-delete" => args.next().map(TaskAction::Delete),
                    "--task-end" => Some(TaskAction::End),
                    _ => Some(TaskAction::List),
                };
                let Some(action) = action else {
                    return Invocation::Error(format!("{arg} needs a value"));
                };
                if let TaskAction::Start(label) | TaskAction::Add(label) = &action
                    && !agentmeter_core::tasks::valid_label(label)
                {
                    return Invocation::Error(format!(
                        "a task label is text of up to {} characters, not blank",
                        agentmeter_core::tasks::MAX_LABEL
                    ));
                }
                if options.task.replace(action).is_some() {
                    return Invocation::Error(
                        "--task-start, --task-end, --task-add, --task-list and --task-delete do not combine"
                            .to_owned(),
                    );
                }
            }
            "--tasks" => options.tasks = true,
            "--variant" => match args.next() {
                Some(v) if agentmeter_core::tasks::valid_variant(&v) => options.variant = Some(v),
                _ => {
                    return Invocation::Error(
                        "--variant needs a name of letters, digits, - _ . up to 32".to_owned(),
                    );
                }
            },
            "--outcome" => match args.next().as_deref() {
                Some(o @ ("done" | "failed" | "abandoned")) => options.outcome = Some(o.to_owned()),
                _ => {
                    return Invocation::Error(
                        "--outcome needs done, failed or abandoned".to_owned(),
                    );
                }
            },
            "--rating" => match args.next().and_then(|v| v.parse::<u8>().ok()) {
                Some(r) if (1..=5).contains(&r) => options.rating = Some(r),
                _ => return Invocation::Error("--rating needs a number from 1 to 5".to_owned()),
            },
            "--from" | "--to" => {
                let end = arg == "--to";
                match args.next().map(|v| parse_time(&v, end)) {
                    Some(Some(ms)) if end => options.task_to = Some(ms),
                    Some(Some(ms)) => options.task_from = Some(ms),
                    _ => {
                        return Invocation::Error(format!(
                            "{arg} needs a time like 2026-12-14T09:30:00Z or a date like 2026-12-14"
                        ));
                    }
                }
            }
            "--probe" => {
                options.probe = true;
                options.findings = true;
            }
            "--instructions" => match args.next() {
                Some(value) => options.instructions = Some(value),
                None => return Invocation::Error("--instructions needs a directory".to_owned()),
            },
            "--since" => match args.next() {
                Some(value) => match parse_since(&value) {
                    Some(since) => options.since = Some(since),
                    None => {
                        return Invocation::Error(format!(
                            "`{value}` is not a period; use 7d or a date like 2026-10-01"
                        ));
                    }
                },
                None => return Invocation::Error("--since needs a value".to_owned()),
            },
            "--check" => match args.next().as_deref() {
                Some("data-quality") => options.check = Some(Check::DataQuality),
                Some(other) => {
                    return Invocation::Error(format!(
                        "`{other}` is not a check; the only check is: {CHECKS}"
                    ));
                }
                None => {
                    return Invocation::Error(format!("--check needs a check: {CHECKS}"));
                }
            },
            "--tool" => match args.next().as_deref() {
                Some("claude") => options.tool = Tool::Claude,
                Some("codex") => options.tool = Tool::Codex,
                Some("all") => options.tool = Tool::All,
                _ => return Invocation::Error("--tool needs claude, codex or all".to_owned()),
            },
            "--project" => match args.next() {
                Some(value) => options.project = Some(value),
                None => return Invocation::Error("--project needs a name".to_owned()),
            },
            _ => return Invocation::Error(format!("unknown option `{arg}`")),
        }
    }
    if let Some(bundle) = options.report {
        bundle.apply(&mut options);
    }
    if options.probe && options.tool == Tool::Codex {
        return Invocation::Error(
            "--probe asks Claude Code; it does not apply to codex".to_owned(),
        );
    }
    let importing = options.import.file.is_some();
    if options.import.others_given() && !importing {
        return Invocation::Error(
            "--format, --retrieved-at, --source, --source-url and --fx-* belong to --prices-import"
                .to_owned(),
        );
    }
    if importing || options.prices_diff.is_some() {
        if importing && options.prices_diff.is_some() {
            return Invocation::Error(
                "--prices-import and --prices-diff do not combine".to_owned(),
            );
        }
        let others = options.budget
            || options.economics
            || options.scenario
            || !options.actuals.is_empty()
            || options.save_daily
            || options.prices.is_some()
            || options.since.is_some()
            || options.project.is_some()
            || options.capture.is_some()
            || options.summary
            || options.sessions
            || options.projects
            || options.findings
            || options.report.is_some();
        if others {
            return Invocation::Error(
                "--prices-import and --prices-diff stand alone: they read a file and write or print a snapshot, not a report"
                    .to_owned(),
            );
        }
    }
    if importing {
        let i = &options.import;
        match i.format.as_deref() {
            Some("openrouter" | "litellm") => {}
            Some("agentmeter") => {
                if i.retrieved_at.is_some()
                    || i.source.is_some()
                    || i.source_url.is_some()
                    || i.fx_rate.is_some()
                {
                    return Invocation::Error(
                        "--format agentmeter takes the dates, source and exchange rate from the file itself"
                            .to_owned(),
                    );
                }
            }
            _ => {
                return Invocation::Error(
                    "--prices-import needs --format openrouter, litellm or agentmeter".to_owned(),
                );
            }
        }
        if i.fx_rate.is_some() != i.fx_date.is_some()
            || i.fx_rate.is_some() != i.fx_source.is_some()
        {
            return Invocation::Error(
                "--fx-rate, --fx-date and --fx-source come together: a rate without its date and source cannot be checked later"
                    .to_owned(),
            );
        }
    }
    if options.ai_report_max.is_some() && !options.ai_report {
        return Invocation::Error("--ai-report-max needs --ai-report".to_owned());
    }
    if options.compare.is_some() && options.since.is_some() {
        return Invocation::Error(
            "--compare sets both periods itself; it does not combine with --since".to_owned(),
        );
    }
    if options.changed_on.is_some() && options.since.is_some() {
        return Invocation::Error(
            "--changed-on sets both periods itself; it does not combine with --since".to_owned(),
        );
    }
    let actuals = !options.actuals.is_empty();
    if options.month.is_some()
        && !(options.budget || options.economics || options.scenario || actuals)
    {
        return Invocation::Error(
            "--month needs --budget, --economics, --scenario or --actuals".to_owned(),
        );
    }
    if options.config.is_some()
        && !(options.budget || options.economics || options.scenario || actuals || options.tasks)
    {
        return Invocation::Error(
            "--config needs --budget, --economics, --scenario, --actuals or --tasks".to_owned(),
        );
    }
    if (options.budget || options.economics || options.scenario || actuals)
        && (options.since.is_some() || options.project.is_some())
    {
        return Invocation::Error(
            "--budget, --economics, --scenario and --actuals cover whole months of every project; \
             they do not combine with --since or --project (use --month)"
                .to_owned(),
        );
    }
    if options.explain
        && !(options.budget || options.economics || options.scenario || actuals || options.tasks)
    {
        return Invocation::Error(
            "--explain needs --budget, --economics, --scenario, --actuals or --tasks".to_owned(),
        );
    }
    if !options.cache_hit.is_empty() && !(options.economics || options.scenario) {
        return Invocation::Error("--cache-hit needs --economics or --scenario".to_owned());
    }
    if !options.scenario
        && (!options.scenario_model.is_empty()
            || !options.scenario_prices.is_empty()
            || options.token_factor.is_some())
    {
        return Invocation::Error(
            "--scenario-model, --scenario-prices and --token-factor need --scenario".to_owned(),
        );
    }
    if options.scenario
        && options.scenario_model.is_empty()
        && options.scenario_prices.is_empty()
        && options.cache_hit.is_empty()
        && options.token_factor.is_none()
    {
        return Invocation::Error(
            "--scenario needs something to change: --scenario-model, --scenario-prices, \
             --cache-hit or --token-factor"
                .to_owned(),
        );
    }
    if options.save_daily
        && (options.budget
            || options.economics
            || options.scenario
            || actuals
            || options.prices.is_some()
            || options.since.is_some()
            || options.project.is_some()
            || options.capture.is_some())
    {
        return Invocation::Error(
            "--save-daily writes every day the logs hold, alone: it does not combine with \
             --budget, --economics, --scenario, --actuals, --prices, --since, --project or the capture options"
                .to_owned(),
        );
    }
    if options.change_label.is_some()
        && options.changed_on.is_none()
        && !matches!(options.capture, Some(CaptureAction::Save(_)))
    {
        return Invocation::Error("--change-label needs --changed-on or --capture".to_owned());
    }
    if matches!(options.capture, Some(CaptureAction::Save(_))) && options.since.is_none() {
        return Invocation::Error(
            "--capture needs --since to say which period it records".to_owned(),
        );
    }
    if let Some(e) = task_errors(&options) {
        return Invocation::Error(e);
    }
    if !(options.sessions
        || options.projects
        || options.findings
        || options.instructions.is_some()
        || options.tool_calls
        || options.transitions
        || options.compare.is_some()
        || options.subagents
        || options.skills
        || options.compaction_causes
        || options.changed_on.is_some()
        || options.budget
        || options.economics
        || options.scenario
        || actuals
        || options.save_daily
        || importing
        || options.prices_diff.is_some()
        || options.capture.is_some()
        || options.task.is_some()
        || options.tasks)
    {
        options.summary = true;
    }
    Invocation::Run(options)
}

/// What is wrong with the task options of a line, if anything.
fn task_errors(o: &Options) -> Option<String> {
    let action = o.task.as_ref();
    let start_or_add = matches!(action, Some(TaskAction::Start(_) | TaskAction::Add(_)));
    let end_or_add = matches!(action, Some(TaskAction::End | TaskAction::Add(_)));
    let add = matches!(action, Some(TaskAction::Add(_)));
    if o.variant.is_some() && !start_or_add {
        return Some("--variant needs --task-start or --task-add".to_owned());
    }
    if (o.outcome.is_some() || o.rating.is_some()) && !end_or_add {
        return Some("--outcome and --rating need --task-end or --task-add".to_owned());
    }
    if (o.task_from.is_some() || o.task_to.is_some()) && !add {
        return Some("--from and --to need --task-add".to_owned());
    }
    if add {
        match (o.task_from, o.task_to) {
            (Some(from), Some(to)) if from < to => {}
            (Some(_), Some(_)) => return Some("--to must be after --from".to_owned()),
            _ => return Some("--task-add needs --from and --to".to_owned()),
        }
    }
    if action.is_some() {
        let others = o.tasks
            || o.summary
            || o.sessions
            || o.projects
            || o.findings
            || o.report.is_some()
            || o.since.is_some()
            || o.prices.is_some()
            || o.budget
            || o.economics
            || o.scenario
            || !o.actuals.is_empty()
            || o.save_daily
            || o.capture.is_some()
            || o.check.is_some()
            || o.instructions.is_some()
            || o.tool_calls
            || o.transitions
            || o.compare.is_some()
            || o.subagents
            || o.skills
            || o.compaction_causes
            || o.retention
            || o.changed_on.is_some()
            || o.ai_report
            || o.probe
            || o.renderreport
            || o.import.file.is_some()
            || o.prices_diff.is_some();
        if others {
            return Some(
                "--task-start, --task-end, --task-add, --task-list and --task-delete stand alone: \
                 they write or read the task file, not a report"
                    .to_owned(),
            );
        }
        if o.project.is_some() && matches!(action, Some(TaskAction::List | TaskAction::Delete(_))) {
            return Some("--project goes with --task-start, --task-end or --task-add".to_owned());
        }
    }
    if o.tasks && o.project.is_some() {
        return Some(
            "--tasks takes the project of each task from the task file and names sessions of \
             other projects; it does not combine with --project"
                .to_owned(),
        );
    }
    None
}

pub fn help(version: &str) -> String {
    format!(
        "agentmeter {version} — diagnosis for coding-agent usage

Usage:
  agentmeter [options]

Without options on a terminal agentmeter opens a menu of the reports below; anywhere else it
prints the summary.

Reports (several analyses under one question; the single options follow):
      --report overview  Totals, findings and projects (--summary --findings --projects)
      --report changes   The last 7 days next to the 7 before (--compare 7d; another period
                         with --compare <Nd>)
      --report waste     Repeated tool calls, compactions, sub-agents (--tool-calls
                         --compaction-causes --subagents). Reads tool calls.
      --report start     Instruction files of this directory and skills (--instructions .
                         --skills). Reads tool calls and instruction files.
      --report ai        The findings as compact JSON for an AI (--ai-report --tool-calls
                         --skills). Reads tool calls.

Reads the Claude Code (~/.claude, or CLAUDE_CONFIG_DIR) and Codex CLI (~/.codex, or
CODEX_HOME) session logs and reports totals and findings with next steps.
Read-only, no network. Each source is reported on its own. Only --probe starts another
program: Claude Code itself.

Options:
      --summary          Totals, days and compactions (default)
      --sessions         The sessions with the most input
      --projects         Input per project
      --findings         Rules with measured values and tips
      --since <period>   Only requests from the last N days (7d) or from a date (2026-10-01)
      --tool <name>      claude, codex or all (default: every source that has data)
      --project <name>   Only projects whose name contains <name>
      --probe            Ask Claude Code what a session start holds: runs
                         `claude -p /context` in an empty directory and in the three
                         busiest projects. Answered locally, no model request and no
                         session file, but it starts claude with that directory's
                         configuration (MCP servers, hooks). Implies --findings.
      --instructions <dir>
                         The instruction files that apply to <dir> (CLAUDE.md, AGENTS.md, rules,
                         imports): where from, size, whether they load at session start. Reads
                         files only; with --probe, Claude Code confirms what it loads there.
      --tool-calls       Also read tool calls and results: repeated reads of the same file
                         area, identical failed calls and very large outputs. Opens message
                         content for call ids, paths, a fingerprint of commands and the byte
                         size of results; no command or output text is kept or printed.
      --transitions      Timeline of session starts, resumes/forks, compactions and pauses
                         with the context around each; with --tool-calls also the areas read
                         again right after a compaction. Metadata only; a pause or a new chat
                         is a marker, never a verdict.
      --compare <Nd>     The last N days next to the N days before them: requests per active day,
                         input per request, cache share, compactions, median start context,
                         sub-agent share and cache rebuilds, each with both values, change and
                         denominators. Windows with too few days or requests get no change;
                         model and front-end shifts are named. Shows changes, never causes.
                         Does not combine with --since; --project and --tool apply.
      --subagents        Consumption of main sessions and of the agents they delegated to,
                         only where the log names the parent; runs that overlapped in time;
                         with --tool-calls files several agents read or wrote. Per agent type
                         the model asked for against the one that ran (--prices adds amounts).
                         Metadata only; an overlap is a reason to look, not a conflict.
      --skills           Installed skills called and not observed in the period, with the size
                         of each entry in the session-start skill list. Opens message content
                         for the skill name of Skill calls and reads the SKILL.md headers (name
                         and description length) of user, plugin and project skills; no skill
                         content is kept. A skill started by hand with /name is not counted.
      --compaction-causes
                         Compactions by project, model and session: count, size before
                         (min, quartiles, max), automatic/manual/unknown and rate per 1,000
                         requests, with hints whether a size limit or the way of working is
                         the lever. A correlation, never a cause. Metadata only.
      --compaction-settings
                         Also read today's auto-compact settings (autoCompactWindow, per model
                         under modelSettings, autoCompactEnabled) from the Claude Code
                         settings files of the user and of each project's working directory,
                         and compare them with the sizes. Reads those files only; the setting
                         is today's, never assigned to compactions of the past. Implies
                         --compaction-causes.
      --retention        Also read how long Claude Code keeps transcripts (cleanupPeriodDays,
                         default 30 days) from the settings files of the user and of each
                         project's working directory, and compare it with the age of the oldest
                         request: close to it, earlier logs may have been deleted (a hint, not
                         proof). Reads those files only; Codex has no such setting (not
                         measurable). Gaps between the first and last day with requests are
                         always shown, without saying whether they are pauses or missing logs.
      --changed-on <date>
                         The period before a change next to the period since it, of equal
                         length: the same figures as --compare. The date (like 2026-10-01) is
                         yours, never guessed. A difference is not an effect of the change;
                         model and front-end shifts and short periods are named as limits.
                         Does not combine with --since.
      --change-label <t> Your name for the change, shown with --changed-on or kept in a capture.
      --capture <name>   Save the figures of the period given by --since (not the logs) as a
                         local capture, for later comparison. Never overwrites; numbers only,
                         no conversation, code or configuration text. Needs --since and one
                         source (--tool). Files: $AGENTMETER_DATA_DIR/captures, else
                         $XDG_DATA_HOME/agentmeter/captures, else ~/.local/share/agentmeter/captures.
      --captures         List the stored captures.
      --compare-captures <earlier> <later>
                         Compare two captures like --compare; not comparable (with the reason)
                         across other sources, projects or rule versions.
      --delete-capture <name>
                         Delete a capture.
      --task-start <label> [--variant <name>] [--project <name>]
                         Experimental: open a task now, in the project of this directory
                         (as the Claude Code logs name it; --project names another). One
                         open task per project. Written to <data dir>/tasks.json: id, label,
                         variant, project, start, end, outcome and rating, nothing else.
      --task-end [--outcome done|failed|abandoned] [--rating 1-5] [--project <name>]
                         Close the open task of the project now (outcome: unknown if not given).
      --task-add <label> --from <time> --to <time> [--project <name>] [--variant <name>]
                         [--outcome ..] [--rating ..]
                         Add a closed task afterwards. Times like 2026-12-14T09:30:00Z, or a
                         date: --from at 00:00 UTC, --to at the end of that day.
      --task-list        List the tasks of the task file.
      --task-delete <id> Remove a task.
      --tasks            Experimental: per closed task the requests of its project inside its
                         window (main and sub-agent), tokens by class, models, the sessions it
                         partly holds and the sessions of other projects in the same window
                         (named, not counted); a cost with --prices or the price table of
                         agentmeter.toml, else tokens only, never 0. Open tasks are listed, not
                         costed. Closed tasks with a variant are grouped: n, medians and ranges,
                         outcomes, rating; under 5 tasks per group no statement, with more only
                         differences of medians with a hypothesis and the confounders seen.
                         Outcome and rating are self-reported. --since selects tasks by start.
      --budget           The month's usage priced with the price table of your agentmeter.toml:
                         an estimate of the API-equivalent value (a reconstructed API price if
                         you set an API budget, else a list-price equivalent), the daily rate and
                         a projection to the end of the month. What you pay and the estimate are
                         never mixed; a model without a price makes the figure a lower bound,
                         never 0. No network. Days the logs no longer hold come from the daily
                         files if you wrote them (--save-daily). The month is the current one
                         (UTC) unless --month says otherwise.
      --economics        What the month's usage is worth at list prices, from the same logs
                         and price book as --budget: cost split into fresh input, cache
                         reads, cache writes (5 min, 1 h) and output (thinking where logged);
                         your declared plans ([[plan]] in agentmeter.toml, a change in the
                         middle of a month prorated by day) set against the API list-price
                         equivalent of the usage on those days, with a break-even range, its
                         assumptions and the note that the plan quota is not local; cache
                         what-ifs; the cost of model switches; a comparison of every session
                         with Claude Code's own cost-state estimate; and what cannot be
                         determined. Every amount says what it is (reconstructed, list-price
                         equivalent, declared, scenario, estimated by the tool) and how
                         complete it is. No network; reads the logs only, not the daily file.
      --cache-hit <list> Hit rates in percent for the --economics what-if, like 50,80,95
                         (default 50,70,90,95), and for the rows of --scenario (default none).
      --scenario         Price scenarios on the month's historical tokens, from the same
                         logs and price book as --economics: what the same tokens would cost
                         at the prices of other models or price snapshots, at other cache hit
                         rates or with more tokens. Not evidence of performance: it does not
                         say another model does the same work or counts the same tokens; no
                         ranking, no recommendation. Needs one of the options below (or
                         --cache-hit). Sub-agent requests priced as another model carry a
                         hypothesis and their disadvantages. Every amount is a scenario;
                         a missing price makes a row a lower bound or not comparable, never 0.
      --scenario-model <list>
                         Models the tokens are priced as, like claude-haiku-5-5,my-local; a
                         name the book has no price for is not comparable. For a local model
                         write its price into the book (agentmeter.toml or a snapshot).
      --scenario-prices <list>
                         More price snapshots (ids or files) to price with: the same models
                         at another provider's prices, and --scenario-model in each book.
      --token-factor <x> Multiplies every token class of the scenario rows (0.1 to 10,
                         default 1 = as logged), e.g. 1.3 for a tokenizer that counts more.
      --actuals <list>   Files of what you paid (an invoice you wrote down in the agentmeter
                         format, or the JSON of Anthropic's cost report, fetched by you),
                         set beside the reconstruction of the same models and months, from
                         the same logs and price book as --economics, and beside your plan
                         figures. Paid, reconstructed and plan amounts are never mixed or
                         added; the deviation per month and provider comes with possible
                         causes as hypotheses; tax, fees and discount are their own items,
                         \"not determinable\" when the file does not state them. Files are
                         only read. No network. --month limits it to one month.
      --explain          The cost reports in text with every assumption, caveat and evidence
                         block (observed, interpreted, hypothesis, test, refuted if). Without
                         it they show their figures with the kind of each amount, the price
                         snapshot, the quota note and what cannot be determined; --json always
                         holds everything.
      --month <YYYY-MM>  The month --budget, --economics and --scenario cover (--actuals: limits
                         the months of the files).
      --config <file>    The agentmeter.toml for --budget, --economics, --scenario and --tasks; else ./agentmeter.toml, else
                         $XDG_CONFIG_HOME/agentmeter/agentmeter.toml, else
                         ~/.config/agentmeter/agentmeter.toml.
      --save-daily       Write the token counts per UTC day and model of every source to
                         <data dir>/daily/<tool>.json, so --budget survives the deletion of old
                         logs (cleanupPeriodDays). Only on request, merged per day (the version
                         with more requests wins), numbers only: no project, session, prompt or
                         path. Data dir as for captures.
      --prices <file|id> A price snapshot instead of the table of agentmeter.toml: prices
                         --budget, and the cache prices of the findings. Each price shows its
                         origin, quality, retrieval date and validity; the report names the
                         snapshot id. Never fetched: the file is yours (see --prices-import).
      --prices-import <file> --format <openrouter|litellm|agentmeter>
                         Read a model list or price file you downloaded yourself and write
                         it as an unchangeable snapshot (<data dir>/prices/<id>.json, id =
                         start of its SHA-256). Reads a file, uses no network. Also:
                         --retrieved-at <date> (default: today), --source <text>,
                         --source-url <url>, and --fx-rate <EUR per unit> with --fx-date and
                         --fx-source for a snapshot in another currency.
      --prices-diff <a> <b>
                         What differs between two snapshots, both named by id and hash.
      --ai-report        A compact, machine-readable diagnosis for an AI to evaluate (JSON, own
                         layout): the top findings of --findings and, where you also give them,
                         of --tool-calls, --skills and --instructions, each with what was
                         measured, what is uncertain, what is only a guess, what to check and how
                         an improvement would show; plus data coverage and limits. At most 3
                         findings (--ai-report-max), in a fixed order; the rest is counted and
                         named. No prompt, command, output, configuration or skill text; home
                         directories shortened to ~. Calls no model, changes nothing. Implies
                         --findings; with --json the report is added as `ai_report` to the
                         full output instead.
      --ai-report-max <n>
                         Findings the AI report keeps, 1 to 20 (default 3).
      --no-cache         Read every Claude Code log afresh, without the read cache
                         (<data dir>/cache/claude: per log file the metadata already read,
                         never message content; safe to delete)
      --json             Print JSON instead of text (schema: docs/reference/json.md)
      --renderreport     Print a request for `renderreport render` instead of text, to make a
                         PDF: agentmeter --renderreport | renderreport render - -o usage.pdf
                         (implies --summary, --projects and --findings)
      --check <name>     data-quality: exit 1 if a source has unreadable data or none to
                         analyse, 0 otherwise, 2 for a bad call. Findings never fail it.
  -h, --help             Show this help
  -V, --version          Show the version"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(args: &[&str]) -> Invocation {
        parse(args.iter().copied())
    }

    #[test]
    fn no_flag_means_summary() {
        let Invocation::Run(options) = run(&[]) else {
            panic!("expected a run");
        };
        assert!(options.summary && !options.findings);
    }

    #[test]
    fn flags_combine_and_take_values() {
        let Invocation::Run(options) =
            run(&["--findings", "--since", "7d", "--project", "x", "--json"])
        else {
            panic!("expected a run");
        };
        assert!(options.findings && !options.summary && options.json);
        assert_eq!(options.since, Some(Since::Days(7)));
        assert_eq!(options.project.as_deref(), Some("x"));
    }

    #[test]
    fn bad_input_is_an_error() {
        assert!(matches!(run(&["--since", "soon"]), Invocation::Error(_)));
        assert!(matches!(run(&["--since"]), Invocation::Error(_)));
        assert!(matches!(
            run(&["--since", "99999999999999999d"]),
            Invocation::Error(_)
        ));
        assert!(matches!(run(&["--nope"]), Invocation::Error(_)));
        assert_eq!(run(&["-V"]), Invocation::Version);
    }

    #[test]
    fn check_accepts_only_known_names() {
        let Invocation::Run(options) = run(&["--check", "data-quality"]) else {
            panic!("expected a run");
        };
        assert_eq!(options.check, Some(Check::DataQuality));
        let Invocation::Error(message) = run(&["--check", "findings"]) else {
            panic!("expected an error");
        };
        assert!(message.contains("data-quality"));
        assert!(matches!(run(&["--check"]), Invocation::Error(_)));
    }

    #[test]
    fn probe_implies_findings_and_needs_claude() {
        let Invocation::Run(options) = run(&["--probe"]) else {
            panic!("expected a run");
        };
        assert!(options.probe && options.findings && !options.summary);
        assert!(matches!(
            run(&["--probe", "--tool", "codex"]),
            Invocation::Error(_)
        ));
    }

    #[test]
    fn instructions_takes_a_directory_and_stands_alone() {
        let Invocation::Run(options) = run(&["--instructions", "/x"]) else {
            panic!("expected a run");
        };
        assert_eq!(options.instructions.as_deref(), Some("/x"));
        assert!(!options.summary);
        assert!(matches!(run(&["--instructions"]), Invocation::Error(_)));
    }

    #[test]
    fn tool_calls_is_a_flag_of_its_own() {
        let Invocation::Run(options) = run(&["--tool-calls"]) else {
            panic!("expected a run");
        };
        assert!(options.tool_calls && !options.summary);
        let Invocation::Run(options) = run(&[]) else {
            panic!("expected a run");
        };
        assert!(!options.tool_calls);
    }

    #[test]
    fn transitions_is_a_flag_of_its_own() {
        let Invocation::Run(options) = run(&["--transitions"]) else {
            panic!("expected a run");
        };
        assert!(options.transitions && !options.summary && !options.tool_calls);
    }

    #[test]
    fn compare_takes_a_day_count_and_stands_alone() {
        let Invocation::Run(options) = run(&["--compare", "7d"]) else {
            panic!("expected a run");
        };
        assert_eq!(options.compare, Some(7));
        assert!(!options.summary);
        for bad in [
            &["--compare"][..],
            &["--compare", "2026-10-01"],
            &["--compare", "0d"],
        ] {
            assert!(matches!(run(bad), Invocation::Error(_)), "{bad:?}");
        }
        assert!(matches!(
            run(&["--compare", "7d", "--since", "7d"]),
            Invocation::Error(_)
        ));
        let Invocation::Run(options) = run(&[]) else {
            panic!("expected a run");
        };
        assert_eq!(options.compare, None);
    }

    #[test]
    fn subagents_is_a_flag_of_its_own() {
        let Invocation::Run(options) = run(&["--subagents"]) else {
            panic!("expected a run");
        };
        assert!(options.subagents && !options.summary && !options.tool_calls);
    }

    #[test]
    fn skills_is_a_flag_of_its_own() {
        let Invocation::Run(options) = run(&["--skills"]) else {
            panic!("expected a run");
        };
        assert!(options.skills && !options.summary && !options.tool_calls);
        let Invocation::Run(options) = run(&[]) else {
            panic!("expected a run");
        };
        assert!(!options.skills);
    }

    #[test]
    fn compaction_flags_are_opt_in_and_settings_imply_causes() {
        let Invocation::Run(options) = run(&["--compaction-causes"]) else {
            panic!("expected a run");
        };
        assert!(options.compaction_causes && !options.compaction_settings && !options.summary);
        let Invocation::Run(options) = run(&["--compaction-settings"]) else {
            panic!("expected a run");
        };
        assert!(options.compaction_causes && options.compaction_settings && !options.summary);
        let Invocation::Run(options) = run(&[]) else {
            panic!("expected a run");
        };
        assert!(!options.compaction_causes && !options.compaction_settings);
    }

    #[test]
    fn changed_on_needs_a_date_and_stands_alone() {
        let Invocation::Run(options) =
            run(&["--changed-on", "2026-10-01", "--change-label", "new rules"])
        else {
            panic!("expected a run");
        };
        assert!(options.changed_on.is_some() && !options.summary);
        assert_eq!(options.change_label.as_deref(), Some("new rules"));
        for bad in [
            &["--changed-on"][..],
            &["--changed-on", "7d"],
            &["--change-label", "x"],
            &["--changed-on", "2026-10-01", "--since", "7d"],
        ] {
            assert!(matches!(run(bad), Invocation::Error(_)), "{bad:?}");
        }
    }

    #[test]
    fn capture_actions_are_validated_and_exclusive() {
        let Invocation::Run(options) = run(&["--capture", "a", "--since", "7d"]) else {
            panic!("expected a run");
        };
        assert_eq!(options.capture, Some(CaptureAction::Save("a".into())));
        assert!(!options.summary);
        assert!(matches!(
            run(&["--compare-captures", "a", "b"]),
            Invocation::Run(_)
        ));
        for bad in [
            &["--capture", "a"][..],
            &["--capture", "../a", "--since", "7d"],
            &["--delete-capture"],
            &["--compare-captures", "a"],
            &["--captures", "--delete-capture", "a"],
        ] {
            assert!(matches!(run(bad), Invocation::Error(_)), "{bad:?}");
        }
    }

    #[test]
    fn budget_stands_alone_and_takes_a_month_and_a_config() {
        let Invocation::Run(options) =
            run(&["--budget", "--month", "2026-10", "--config", "a.toml"])
        else {
            panic!("expected a run");
        };
        assert!(options.budget && !options.summary);
        assert_eq!(options.month, Some((2026, 10)));
        assert_eq!(options.config.as_deref(), Some("a.toml"));
        for bad in [
            &["--month", "2026-10"][..],
            &["--config", "a.toml"],
            &["--budget", "--month", "2026-13"],
            &["--budget", "--month"],
            &["--budget", "--since", "7d"],
            &["--budget", "--project", "x"],
        ] {
            assert!(matches!(run(bad), Invocation::Error(_)), "{bad:?}");
        }
    }

    #[test]
    fn economics_stands_alone_takes_a_month_a_config_and_hit_rate_levels() {
        let Invocation::Run(options) = run(&[
            "--economics",
            "--month",
            "2026-11",
            "--config",
            "a.toml",
            "--cache-hit",
            "90,50",
        ]) else {
            panic!("expected a run");
        };
        assert!(options.economics && !options.budget && !options.summary);
        assert_eq!(options.month, Some((2026, 11)));
        assert_eq!(options.cache_hit, [50, 90]);
        let Invocation::Run(options) = run(&["--economics"]) else {
            panic!("expected a run");
        };
        assert!(options.cache_hit.is_empty());
        for bad in [
            &["--economics", "--since", "7d"][..],
            &["--economics", "--project", "x"],
            &["--economics", "--save-daily"],
            &["--cache-hit", "50"],
            &["--economics", "--cache-hit", "101"],
            &["--economics", "--cache-hit", "x"],
            &["--economics", "--cache-hit"],
        ] {
            assert!(matches!(run(bad), Invocation::Error(_)), "{bad:?}");
        }
    }

    #[test]
    fn price_import_and_diff_stand_alone_and_need_their_format() {
        let ok = ["--prices-import", "f.json", "--format", "litellm"];
        let Invocation::Run(options) = run(&ok) else {
            panic!("import parses");
        };
        assert!(!options.summary && options.import.file.as_deref() == Some("f.json"));
        for bad in [
            &["--prices-import", "f.json"][..],
            &["--prices-import", "f.json", "--format", "csv"],
            &["--format", "litellm"],
            &[
                "--prices-import",
                "f.json",
                "--format",
                "litellm",
                "--budget",
            ],
            &[
                "--prices-import",
                "f.json",
                "--format",
                "litellm",
                "--fx-rate",
                "0.9",
            ],
            &[
                "--prices-import",
                "f.json",
                "--format",
                "agentmeter",
                "--retrieved-at",
                "2026-10-01",
            ],
            &["--prices-diff", "a"],
            &["--prices-diff", "a", "b", "--findings"],
            &["--save-daily", "--prices", "x"],
        ] {
            assert!(matches!(run(bad), Invocation::Error(_)), "{bad:?}");
        }
        assert!(matches!(
            run(&["--prices-diff", "a", "b"]),
            Invocation::Run(_)
        ));
        assert!(matches!(
            run(&["--budget", "--prices", "x"]),
            Invocation::Run(_)
        ));
    }

    #[test]
    fn save_daily_writes_alone() {
        let Invocation::Run(options) = run(&["--save-daily"]) else {
            panic!("expected a run");
        };
        assert!(options.save_daily && !options.summary);
        for bad in [
            &["--save-daily", "--budget"][..],
            &["--save-daily", "--since", "7d"],
            &["--save-daily", "--project", "x"],
            &["--save-daily", "--captures"],
        ] {
            assert!(matches!(run(bad), Invocation::Error(_)), "{bad:?}");
        }
    }

    #[test]
    fn ai_report_implies_findings_and_its_limit_needs_it() {
        let Invocation::Run(options) = run(&["--ai-report", "--ai-report-max", "5"]) else {
            panic!("expected a run");
        };
        assert!(options.ai_report && options.findings && !options.summary);
        assert_eq!(options.ai_report_max, Some(5));
        for bad in [
            &["--ai-report-max", "5"][..],
            &["--ai-report", "--ai-report-max", "0"],
            &["--ai-report", "--ai-report-max", "x"],
        ] {
            assert!(matches!(run(bad), Invocation::Error(_)), "{bad:?}");
        }
    }

    #[test]
    fn a_report_switches_on_its_analyses_and_keeps_what_the_line_set() {
        let Invocation::Run(options) = run(&["--report", "waste"]) else {
            panic!("expected a run");
        };
        assert!(options.tool_calls && options.compaction_causes && options.subagents);
        assert!(!options.summary && !options.skills);
        let Invocation::Run(options) = run(&["--compare", "30d", "--report", "changes"]) else {
            panic!("expected a run");
        };
        assert_eq!(options.compare, Some(30));
        let Invocation::Run(options) = run(&["--report", "start", "--instructions", "/x"]) else {
            panic!("expected a run");
        };
        assert!(options.skills);
        assert_eq!(options.instructions.as_deref(), Some("/x"));
        let Invocation::Run(options) = run(&["--report", "ai"]) else {
            panic!("expected a run");
        };
        assert!(options.ai_report && options.findings && options.tool_calls && options.skills);
        let Invocation::Error(message) = run(&["--report", "everything"]) else {
            panic!("expected an error");
        };
        assert!(message.contains("overview"));
        assert!(matches!(run(&["--report"]), Invocation::Error(_)));
        // A report that sets both periods itself refuses --since like --compare does.
        assert!(matches!(
            run(&["--report", "changes", "--since", "7d"]),
            Invocation::Error(_)
        ));
    }

    #[test]
    fn dates_are_accepted() {
        assert!(matches!(
            run(&["--since", "2026-10-01"]),
            Invocation::Run(Options {
                since: Some(Since::Date(_)),
                ..
            })
        ));
    }
}
