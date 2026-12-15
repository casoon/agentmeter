//! Golden tests on small synthetic fixtures, one per format epoch. The fixtures hold no real
//! data: invented ids, an invented working directory, a one-letter message text.

use agentmeter_claude::read;
use agentmeter_core::model::Dataset;
use std::fs;
use std::path::{Path, PathBuf};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
}

fn load(name: &str) -> Dataset {
    read(&[fixture(name)])
}

#[test]
fn subagent_log_names_its_parent_by_the_session_folder() {
    let d = load("epoch-current");
    assert_eq!(d.agent_links.len(), 1);
    let link = &d.agent_links[0];
    assert_eq!(
        (link.agent.as_str(), link.parent.as_deref(), link.basis),
        ("agent-1", Some("sess-main"), Some("session_folder"))
    );
}

#[test]
fn streaming_duplicates_keep_the_largest_copy() {
    let d = load("epoch-streaming");
    // msg_A appears three times with output 5, 5, 300; msg_B once; the synthetic line is no request.
    assert_eq!(d.requests.len(), 2);
    assert_eq!(d.stats.duplicates_merged, 2);
    let a = d.requests.iter().find(|r| r.message_id == "msg_A").unwrap();
    assert_eq!((a.output, a.context()), (300, 3010));
    assert_eq!(d.requests.iter().map(|r| r.context()).sum::<u64>(), 6015);
    assert_eq!(
        d.stats.skipped_lines, 1,
        "the garbage line is counted, not fatal"
    );
    assert_eq!(d.stats.requests_flat_cache, 4);
    assert_eq!(d.stats.requests_with_ttl_split, 0);
    assert_eq!(a.project, "demo-app");
}

#[test]
fn cache_creation_only_nested_and_ttl_split() {
    let d = load("epoch-nested-cache");
    assert_eq!(d.requests.len(), 3);
    let sum = |f: fn(&agentmeter_core::Request) -> u64| d.requests.iter().map(f).sum::<u64>();
    // N1: flat total 0 but nested 1000 + 4000. N3: only the flat total, counted as 5 min.
    assert_eq!(sum(|r| r.cache_write_5m), 1000 + 300 + 50);
    assert_eq!(sum(|r| r.cache_write_1h), 4000);
    assert_eq!(sum(|r| r.context()), 5002 + 5301 + 5351);
    assert_eq!(d.stats.requests_with_ttl_split, 2);
    assert_eq!(d.stats.requests_flat_cache, 1);
}

#[test]
fn current_epoch_sidechain_replay_and_compaction() {
    let d = load("epoch-current");
    assert_eq!(
        d.requests.len(),
        4,
        "M1, M2, M3 and the sub-agent's own request"
    );
    assert_eq!(d.stats.replays_dropped, 1);
    assert_eq!(d.stats.duplicates_merged, 0);
    let sum = |f: fn(&agentmeter_core::Request) -> u64| d.requests.iter().map(f).sum::<u64>();
    assert_eq!(sum(|r| r.context()), 163_511);
    assert_eq!(sum(|r| r.cache_read), 20_000);
    assert_eq!(sum(|r| r.cache_write_1h), 20_500);
    assert_eq!(sum(|r| r.cache_write_5m), 123_000);
    assert_eq!(sum(|r| r.output), 260);
    assert_eq!(d.requests.iter().filter(|r| r.sub).count(), 1);
    assert_eq!(d.stats.first_version.as_deref(), Some("2.1.309"));

    assert_eq!(d.compactions.len(), 2);
    let (c1, c2) = (&d.compactions[0], &d.compactions[1]);
    assert_eq!(
        (c1.tokens_before, c1.tokens_after, c1.auto),
        (150_000, Some(20_000), Some(true))
    );
    assert_eq!((c2.tokens_before, c2.auto), (90_000, Some(false)));
    assert_eq!(c1.event_id, "c1");

    assert_eq!(
        d.session_starts.len(),
        1,
        "sub-agent files are no session starts"
    );
    assert!(d.session_starts[0].clean);
}

#[test]
fn unknown_type_and_new_fields_are_counted_and_change_nothing() {
    let d = load("epoch-current");
    assert_eq!(d.stats.unknown_types.get("future-event"), Some(&1));
    assert_eq!(d.stats.unknown_usage_fields.get("new_counter"), Some(&1));
    assert_eq!(d.stats.skipped_lines, 0);

    // The same logs without the unknown line and field give identical requests and compactions.
    let copy = std::env::temp_dir().join(format!("agentmeter-golden-{}", std::process::id()));
    let _ = fs::remove_dir_all(&copy);
    let source = fixture("epoch-current/projects/demo-app");
    for (relative, text) in [
        (
            "sess-main.jsonl",
            fs::read_to_string(source.join("sess-main.jsonl")).unwrap(),
        ),
        (
            "sess-main/subagents/agent-1.jsonl",
            fs::read_to_string(source.join("sess-main/subagents/agent-1.jsonl")).unwrap(),
        ),
    ] {
        let cleaned: String = text
            .lines()
            .filter(|line| !line.contains("future-event"))
            .map(|line| line.replace("\"new_counter\":7,", ""))
            .map(|line| line + "\n")
            .collect();
        let target = copy.join("projects/demo-app").join(relative);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(target, cleaned).unwrap();
    }
    let clean = read(std::slice::from_ref(&copy));
    fs::remove_dir_all(&copy).unwrap();
    assert_eq!(clean.stats.unknown_usage_fields.len(), 0);
    assert_eq!(clean.requests, d.requests);
    assert_eq!(clean.compactions, d.compactions);
}

#[test]
fn resumed_session_and_file_without_usage_are_marked() {
    let d = load("epoch-resumed");
    assert_eq!(d.stats.files, 2);
    assert_eq!(d.stats.files_without_usage, 1);
    let new = d
        .session_starts
        .iter()
        .find(|s| s.session == "sess-new")
        .unwrap();
    assert!(!new.clean);
    assert_eq!(new.reason, Some("inherited-history"));
    // The inherited request keeps its original session id.
    assert!(d.requests.iter().any(|r| r.session == "sess-old"));
}

#[test]
fn missing_directory_reads_as_nothing() {
    let d = read(&[fixture("does-not-exist")]);
    assert_eq!(d.stats.files, 0);
    assert!(d.requests.is_empty());
}

#[test]
fn project_is_the_directory_with_subagents_and_worktrees_folded_in() {
    let d = load("epoch-projects");
    assert_eq!(d.requests.len(), 3);
    // The sub-agent line has cwd "agent-abc123", the worktree line cwd "feat": neither is a project.
    assert!(
        d.requests.iter().all(|r| r.project == "demo-app"),
        "{:?}",
        d.requests
    );
}

#[test]
fn logged_run_time_of_agents_is_read_and_linked_only_as_far_as_content_is_opened() {
    let dir = std::env::temp_dir().join(format!("agentmeter-claude-runs-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let project = dir.join("projects/demo");
    fs::create_dir_all(&project).unwrap();
    // A foreground agent's result, the notice of a background agent (twice: a resumed session
    // copies it), a tool result that is no agent's, and a notice of another kind.
    let notice = r#"{"type":"attachment","timestamp":"2026-10-28T12:10:00.000Z","sessionId":"s1","attachment":{"type":"queued_command","commandMode":"task-notification","prompt":"<task-notification>\n<task-id>b2</task-id>\n<result>x</result>","usage":{"durationMs":90000,"totalTokens":5,"toolUses":3}}}"#;
    let lines = [
        r#"{"type":"user","timestamp":"2026-10-28T12:05:00.000Z","sessionId":"s1","parentUuid":null,"message":{"role":"user","content":"x"},"toolUseResult":{"agentId":"a1","status":"completed","prompt":"x","totalDurationMs":60000,"totalTokens":5,"totalToolUseCount":2}}"#,
        notice,
        notice,
        r#"{"type":"user","timestamp":"2026-10-28T12:06:00.000Z","sessionId":"s1","message":{"role":"user","content":"x"},"toolUseResult":"x"}"#,
        r#"{"type":"attachment","timestamp":"2026-10-28T12:11:00.000Z","sessionId":"s1","attachment":{"type":"queued_command","commandMode":"prompt","prompt":"x"}}"#,
    ];
    fs::write(project.join("s1.jsonl"), lines.join("\n") + "\n").unwrap();

    let plain = read(std::slice::from_ref(&dir));
    let runs = |d: &Dataset| -> Vec<(String, u64)> {
        d.agent_runs
            .iter()
            .map(|r| (r.agent.clone(), r.duration_ms))
            .collect()
    };
    assert_eq!(runs(&plain), [("agent-a1".to_owned(), 60000)]);
    assert_eq!(plain.agent_runs_unlinked, 1, "the notice text stays unread");
    assert_eq!(plain.stats.skipped_lines, 0);

    let (opened, _) = agentmeter_claude::read_with_tools(std::slice::from_ref(&dir), true);
    assert_eq!(
        runs(&opened),
        [
            ("agent-a1".to_owned(), 60000),
            ("agent-b2".to_owned(), 90000)
        ]
    );
    assert_eq!(opened.agent_runs_unlinked, 0);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn progress_counts_every_file_up_to_the_total() {
    let mut calls = Vec::new();
    let dirs = [fixture("epoch-current")];
    agentmeter_claude::read_with_progress(&dirs, false, &mut |done, total| {
        calls.push((done, total));
    });
    assert_eq!(calls, [(0, 2), (1, 2), (2, 2)]);
}

#[test]
fn agent_meta_gives_type_depth_and_the_closer_parent() {
    let d = load("epoch-agent-meta");
    let link = |name: &str| d.agent_links.iter().find(|l| l.agent == name).unwrap();
    let a1 = link("agent-a1");
    assert_eq!(
        (
            a1.agent_type.as_deref(),
            a1.spawn_depth,
            a1.parent.as_deref(),
            a1.basis
        ),
        (
            Some("Explore"),
            Some(1),
            Some("sess-1"),
            Some("session_folder")
        )
    );
    // The meta file names agent a1 as the parent, and a1's log was read.
    let a2 = link("agent-a2");
    assert_eq!(
        (
            a2.agent_type.as_deref(),
            a2.spawn_depth,
            a2.parent.as_deref(),
            a2.basis
        ),
        (
            Some("general-purpose"),
            Some(2),
            Some("agent-a1"),
            Some("agent_meta")
        )
    );
    // The named parent's log is not there: the session folder stays the parent.
    let a3 = link("agent-a3");
    assert_eq!(
        (a3.parent.as_deref(), a3.basis),
        (Some("sess-1"), Some("session_folder"))
    );
    // No meta file: nothing is claimed.
    let a4 = link("agent-a4");
    assert_eq!((a4.agent_type.as_deref(), a4.spawn_depth), (None, None));
    assert_eq!(a4.requested_model, None);
}

#[test]
fn agent_meta_gives_the_requested_model_as_written_and_nothing_when_missing() {
    let d = load("epoch-agent-meta");
    let requested = |name: &str| {
        d.agent_links
            .iter()
            .find(|l| l.agent == name)
            .unwrap()
            .requested_model
            .as_deref()
    };
    assert_eq!(requested("agent-a1"), Some("sonnet"));
    assert_eq!(requested("agent-a2"), Some("claude-opus-5-5"));
    assert_eq!(requested("agent-a3"), Some("inherit"));
    // No meta file: unknown, not inherit.
    assert_eq!(requested("agent-a4"), None);
}

#[test]
fn thinking_tokens_and_cache_miss_reasons_are_read_without_changing_requests() {
    let d = load("epoch-agent-meta");
    let by_id = |id: &str| d.requests.iter().find(|r| r.message_id == id).unwrap();
    assert_eq!(by_id("msg_1").thinking, Some(40));
    assert_eq!(by_id("msg_2").thinking, None);
    // The streaming copy without diagnostics merged into msg_2; its reason is kept once.
    assert_eq!(by_id("msg_2").output, 300);
    let miss = &d.cache_misses["msg_2"];
    assert_eq!(
        (miss.reason.as_str(), miss.missed_tokens),
        ("messages_changed", Some(900))
    );
    assert_eq!(d.cache_misses["msg_3"].missed_tokens, None);
    assert_eq!(d.cache_misses.len(), 2);
    assert_eq!(d.stats.cache_miss_reasons["messages_changed"], 1);
    assert_eq!(d.stats.cache_miss_reasons["unavailable"], 1);
    assert!(d.stats.unknown_usage_fields.is_empty());
}

#[test]
fn cost_state_is_counted_and_the_last_cumulative_state_per_session_is_used() {
    let d = load("cost-state");
    // Four lines in two sessions; summing them would count the cumulative totals twice.
    assert_eq!(d.stats.cost_state_entries, 4);
    assert_eq!(d.stats.cost_state_sessions, 2);
    assert_eq!(d.stats.cost_state_sessions_unknown_model_cost, 1);
    let cost = d.stats.tool_estimated_cost.as_ref().unwrap();
    assert_eq!(cost.label, "estimated by the tool");
    // sess-cs ends at m-a 0.5 and m-b 0.0625, sess-cs2 at m-a 0.0625.
    assert_eq!(cost.by_model["m-a"], 0.5625);
    assert_eq!(cost.by_model["m-b"], 0.0625);
    assert_eq!(cost.usd, 0.625);
    // The per-model state of the last line per session is kept for the comparison.
    let states: std::collections::BTreeMap<_, _> = d
        .tool_states
        .iter()
        .map(|s| (s.session.as_str(), s))
        .collect();
    assert_eq!(states.len(), 2);
    assert!(states["sess-cs2"].unknown_model_cost && !states["sess-cs"].unknown_model_cost);
    let m = &states["sess-cs2"].models["m-a"];
    assert_eq!(
        (m.cost_usd, m.input, m.output, m.cache_read),
        (0.0625, 1, 1, 0)
    );
    // The window the tool counted: from the process start to the last line before the latest
    // entry (10:00:00 to 10:00:04 and 10:00:05 on 2026-03-01).
    let start = 1_772_359_200_000;
    assert_eq!(
        (states["sess-cs"].start_ms, states["sess-cs"].end_ms),
        (Some(start), Some(start + 4_000))
    );
    assert_eq!(states["sess-cs2"].end_ms, Some(start + 5_000));
    // cost-state lines are no requests and no unknown entry type.
    assert_eq!(d.requests.len(), 4);
    assert!(d.stats.unknown_types.is_empty());
}

#[test]
fn speed_geo_and_web_searches_are_counted_per_merged_request() {
    let d = load("cost-state");
    // The streaming copy of msg_1 is merged: one fast request, one standard, one standard in
    // the second session; msg_3 has no such fields and is not counted.
    assert_eq!(d.stats.request_speeds["fast"], 1);
    assert_eq!(d.stats.request_speeds["standard"], 2);
    assert_eq!(d.stats.request_inference_geos["us"], 1);
    assert_eq!(d.stats.request_inference_geos["global"], 2);
    assert_eq!(d.stats.web_search_requests, 2);
    assert!(d.stats.unknown_usage_fields.is_empty());
    let r = d.requests.iter().find(|r| r.message_id == "msg_1").unwrap();
    assert_eq!(
        (r.speed.as_deref(), r.inference_geo.as_deref(), r.web_search),
        (Some("fast"), Some("us"), 2)
    );
}

#[test]
fn a_working_directory_gets_the_project_name_of_its_log_directory() {
    use agentmeter_claude::project_for_dir;
    assert_eq!(project_for_dir("/Users/me/GitHub/demo-app"), "demo-app");
    assert_eq!(
        project_for_dir("/Users/me/GitHub/demo-app/.claude/worktrees/feat"),
        "demo-app"
    );
    // Outside a GitHub directory the whole path is the name, as for the log directory.
    assert_eq!(project_for_dir("/work/demo.app"), "work-demo-app");
}
