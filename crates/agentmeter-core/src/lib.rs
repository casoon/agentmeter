//! Normalised usage schema, aggregation and finding rules.
//!
//! Adapters turn an agent's session logs into a [`Dataset`]; everything in this crate works on
//! that and never touches a file.

pub mod actuals;
pub mod ai_report;
pub mod before_after;
pub mod budget;
pub mod capture;
pub mod check;
pub mod compaction;
pub mod compare;
pub mod daily;
pub mod economics;
pub mod findings;
pub mod format;
pub mod gaps;
pub mod instructions;
pub mod limits;
pub mod minitoml;
pub mod model;
pub mod plans;
pub mod price_snapshot;
pub mod prices;
pub mod reconcile;
pub mod report;
pub mod scenario;
pub mod skills;
pub mod subagents;
pub mod tasks;
pub mod time;
pub mod toolcalls;
pub mod transitions;

pub use findings::{Evaluation, Finding, Level, evaluate};
pub use model::{Compaction, DataQuality, Dataset, ReadStats, Request, SessionStart};
