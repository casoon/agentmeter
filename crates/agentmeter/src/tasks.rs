//! `--task-start`, `--task-end`, `--task-add`, `--task-list`, `--task-delete` and the files
//! `--tasks` reads: the only place that touches the task file. It is written only by these
//! actions, atomically (temporary file, then rename), and holds numbers and labels only.

use crate::cli::{Options, TaskAction};
use crate::render::{self, Style};
use crate::{Source, budget, captures, prices};
use agentmeter_core::prices::PriceBook;
use agentmeter_core::tasks::{self, Task, TaskFile, TasksReport};
use agentmeter_core::time::format_iso;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// `<data dir>/tasks.json`.
pub fn path() -> Option<PathBuf> {
    captures::data_dir().map(|d| d.join("tasks.json"))
}

fn store() -> Result<PathBuf, String> {
    path().ok_or_else(|| "no place for the task file: set AGENTMETER_DATA_DIR".to_owned())
}

/// The task file; a file that does not exist yet is an empty one.
fn load(path: &Path) -> Result<TaskFile, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => tasks::parse(&text).map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(TaskFile::default()),
        Err(e) => Err(format!("could not read {}: {e}", path.display())),
    }
}

fn write(path: &Path, file: &TaskFile) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("could not write {}: {e}", path.display());
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(fail)?;
    }
    let temp = path.with_extension(format!("json.tmp-{}", std::process::id()));
    std::fs::write(&temp, file.to_json()).map_err(fail)?;
    std::fs::rename(&temp, path).map_err(|e| {
        let _ = std::fs::remove_file(&temp);
        fail(e)
    })
}

fn fail(message: String) -> ExitCode {
    eprintln!("agentmeter: {message}");
    ExitCode::FAILURE
}

/// The project a marker applies to: `--project`, else the name the Claude Code logs give the
/// working directory. A note when the Codex logs name the directory otherwise.
fn project(options: &Options) -> Result<(String, Option<String>), String> {
    if let Some(p) = &options.project {
        return Ok((p.clone(), None));
    }
    let cwd = std::env::current_dir()
        .map_err(|e| format!("could not read the working directory: {e}"))?;
    let cwd = cwd.to_string_lossy();
    let name = agentmeter_claude::project_for_dir(&cwd);
    let note = agentmeter_codex::project_for_dir(&cwd)
        .filter(|codex| *codex != name)
        .map(|codex| {
            format!(
                "Codex CLI names this directory `{codex}`, Claude Code `{name}`; the task \
                 counts requests of `{name}` (choose with --project)"
            )
        });
    Ok((name, note))
}

/// The task actions; `None` when `options` asks for none of them.
pub fn store_action(options: &Options, now_ms: i64) -> Option<ExitCode> {
    let action = options.task.as_ref()?;
    let result = store().and_then(|path| {
        let mut file = load(&path)?;
        let done = apply(action, options, &mut file, now_ms)?;
        if !matches!(action, TaskAction::List) {
            write(&path, &file)?;
        }
        Ok((path, file, done))
    });
    Some(match result {
        Ok((path, file, done)) => {
            print(action, options.json, &path, &file, done);
            ExitCode::SUCCESS
        }
        Err(e) => fail(e),
    })
}

/// The file keeps whole seconds: a start is rounded down, an end up, so the window keeps every
/// request it was given.
fn second_floor(ms: i64) -> i64 {
    ms - ms.rem_euclid(1000)
}

fn second_ceil(ms: i64) -> i64 {
    ms + (1000 - ms.rem_euclid(1000)) % 1000
}

/// What an action did: the task it touched and a note.
struct Done {
    task: Option<Task>,
    note: Option<String>,
}

fn apply(
    action: &TaskAction,
    options: &Options,
    file: &mut TaskFile,
    now_ms: i64,
) -> Result<Done, String> {
    match action {
        TaskAction::Start(label) => {
            let (project, note) = project(options)?;
            if let Some(open) = file.open_in(&project) {
                return Err(format!(
                    "task {} `{}` is still open in project `{project}`; close it with --task-end first",
                    open.id, open.label
                ));
            }
            let task = Task {
                id: file.take_id(),
                label: label.clone(),
                variant: options.variant.clone(),
                project,
                start_ms: second_floor(now_ms),
                end_ms: None,
                outcome: None,
                rating: None,
            };
            file.tasks.push(task.clone());
            Ok(Done {
                task: Some(task),
                note,
            })
        }
        TaskAction::End => {
            let (project, note) = project(options)?;
            let task = file
                .tasks
                .iter_mut()
                .find(|t| t.end_ms.is_none() && t.project == project)
                .ok_or_else(|| format!("no open task in project `{project}`"))?;
            if now_ms < task.start_ms {
                return Err(format!("task {} starts in the future", task.id));
            }
            // Up to and including now; at least one second long.
            task.end_ms = Some(second_ceil(now_ms).max(task.start_ms + 1000));
            task.outcome = Some(
                options
                    .outcome
                    .clone()
                    .unwrap_or_else(|| "unknown".to_owned()),
            );
            task.rating = options.rating;
            Ok(Done {
                task: Some(task.clone()),
                note,
            })
        }
        TaskAction::Add(label) => {
            let (project, note) = project(options)?;
            let task = Task {
                id: file.take_id(),
                label: label.clone(),
                variant: options.variant.clone(),
                project,
                start_ms: second_floor(options.task_from.unwrap_or_default()),
                end_ms: options.task_to.map(second_ceil),
                outcome: Some(
                    options
                        .outcome
                        .clone()
                        .unwrap_or_else(|| "unknown".to_owned()),
                ),
                rating: options.rating,
            };
            file.tasks.push(task.clone());
            Ok(Done {
                task: Some(task),
                note,
            })
        }
        TaskAction::Delete(id) => {
            let at = file
                .tasks
                .iter()
                .position(|t| &t.id == id)
                .ok_or_else(|| format!("no task `{id}`"))?;
            Ok(Done {
                task: Some(file.tasks.remove(at)),
                note: None,
            })
        }
        TaskAction::List => Ok(Done {
            task: None,
            note: None,
        }),
    }
}

fn style() -> Style {
    let terminal = std::io::stdout().is_terminal();
    let color = terminal && std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty());
    Style::new(color, render::terminal_columns().filter(|_| terminal))
}

fn print(action: &TaskAction, json: bool, path: &Path, file: &TaskFile, done: Done) {
    if let Some(note) = &done.note {
        eprintln!("agentmeter: {note}");
    }
    let verb = match action {
        TaskAction::Start(_) => "started",
        TaskAction::End => "ended",
        TaskAction::Add(_) => "added",
        TaskAction::Delete(_) => "deleted",
        TaskAction::List => "",
    };
    if json {
        let value = match (action, &done.task) {
            (TaskAction::List, _) | (_, None) => serde_json::json!({
                "schema_version": 1,
                "file": path.display().to_string(),
                "tasks": file.tasks.iter().map(Task::to_value).collect::<Vec<_>>(),
            }),
            (_, Some(task)) => {
                let mut v = serde_json::json!({
                    "schema_version": 1,
                    "file": path.display().to_string(),
                });
                v[verb] = task.to_value();
                v
            }
        };
        println!("{value}");
        return;
    }
    match &done.task {
        Some(t) if !matches!(action, TaskAction::List) => {
            let end = t
                .end_ms
                .map_or(String::new(), |e| format!(" to {}", format_iso(e)));
            println!(
                "{verb} task {} `{}` in project `{}`: {}{end}",
                t.id,
                t.label,
                t.project,
                format_iso(t.start_ms)
            );
        }
        _ => print!(
            "{}",
            render::task_list_text(&path.display().to_string(), &file.tasks, style())
        ),
    }
}

/// What `--tasks` needs before the logs are read: the tasks and the price book.
pub struct Setup {
    pub tasks: Vec<Task>,
    pub book: Option<PriceBook>,
}

/// The price book of `--tasks`: the snapshot of `--prices`, else the price table of
/// `agentmeter.toml` if there is one with prices, else none (tokens only).
fn book(options: &Options) -> Result<Option<PriceBook>, String> {
    if let Some(book) = prices::given() {
        return Ok(Some(book.clone()));
    }
    let found = match &options.config {
        Some(file) => Some(PathBuf::from(file)),
        None => budget::config_places().into_iter().find(|p| p.is_file()),
    };
    let Some(path) = found else {
        return Ok(None);
    };
    let text = std::fs::read_to_string(&path)
        .map_err(|e| format!("could not read {}: {e}", path.display()))?;
    let config = agentmeter_core::budget::parse_config_with(&text, false)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let book = config.price_book();
    Ok((!book.entries.is_empty()).then_some(book))
}

pub fn setup(options: &Options) -> Result<Setup, String> {
    let path = store()?;
    let file = load(&path)?;
    Ok(Setup {
        tasks: file.tasks,
        book: book(options)?,
    })
}

/// The task report of one source.
pub fn analyse(source: &Source, setup: &Setup, since_ms: Option<i64>) -> TasksReport {
    tasks::report(&tasks::Input {
        requests: &source.dataset.requests,
        tasks: &setup.tasks,
        book: setup.book.as_ref(),
        since_ms,
    })
}
