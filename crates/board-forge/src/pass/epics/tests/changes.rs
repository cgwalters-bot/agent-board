//! Enabled-path extensions to the historical recording. No forge is contacted.
use super::*;
use crate::changes::diff::{FIRST_WINDOW, SKEW, detail_query};

const FOLLOWED: &str = "cgwalters-forge/agent-board";

fn state_reads(replay: &mut Replay) {
    let mut reads = vec![json!({"request":{"get":format!("{API_ROOT}user")},
        "answer":{"status":200,"link":null,"body":{"login":"cgwalters-bot"}}})];
    for entry in &replay.requests {
        let variables = &entry["request"]["variables"];
        if !variables["after"].is_null()
            || entry["request"] != graphql_key(plan::COMMENTS_QUERY, variables)
        {
            continue;
        }
        let url = format!(
            "{API_ROOT}repos/{}/{}/issues/{}/comments?per_page=100&page=1",
            variables["owner"].as_str().unwrap(),
            variables["name"].as_str().unwrap(),
            variables["number"]
        );
        let body: Vec<_> = entry["answer"]["data"]["repository"]["issue"]["comments"]["nodes"]
            .as_array().into_iter().flatten()
            .map(|c| json!({"html_url":c["url"],"body":c["body"],"user":c["author"],
                "created_at":c["createdAt"],"updated_at":c["lastEditedAt"].as_str().unwrap_or_else(|| text(c,"/createdAt"))}))
            .collect();
        reads.push(json!({"request":{"get":url},"answer":{"status":200,"link":null,"body":body}}));
    }
    replay.requests.extend(reads);
}

fn live_versions(replay: &mut Replay) {
    let version = stamp(replay.now - time::Duration::hours(1));
    let mut observed = Vec::new();
    for replay_entry in &replay.requests {
        let mut entry = replay_entry.clone();
        let variables = entry["request"]["variables"].clone();
        let data = &mut entry["answer"]["data"];
        let query;
        let nodes = if let Some(listing) = data.pointer_mut("/repository/issues") {
            query = EPICS_QUERY;
            listing["totalCount"] = json!(listing["nodes"].as_array().unwrap().len());
            &mut listing["nodes"]
        } else if replay_entry["request"] == graphql_key(EPIC_SUBS_QUERY, &variables)
            && let Some(issue) = data
                .pointer_mut("/repository/issue")
                .filter(|i| i.get("subIssues").is_some())
        {
            query = EPIC_SUBS_QUERY;
            issue["number"] = variables["number"].clone();
            issue["repository"] = json!({"nameWithOwner": "cgwalters-forge/tracker"});
            &mut issue["subIssues"]["nodes"]
        } else {
            continue;
        };
        for node in nodes
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .filter(|n| n.is_object())
        {
            node["updatedAt"] = json!(version);
            for card in node["projectItems"]["nodes"].as_array_mut().unwrap() {
                let card = card.as_object_mut().unwrap();
                for field in ["priority", "status", "why"] {
                    card.entry(field).or_insert(Value::Null);
                }
            }
        }
        entry["request"] = graphql_key(&observed_query(query, false, true), &variables);
        observed.push(entry);
    }
    replay.requests.extend(observed);
}

fn diff_fixture(replay: &mut Replay, repo: &str, since: OffsetDateTime, change: &str) {
    let since = crate::changes::format_time(since).unwrap();
    let get = format!(
        "{API_ROOT}repos/{repo}/issues?state=all&sort=updated&direction=asc&since={since}&per_page=100"
    );
    let (status, body) = match change {
        "read failure" => (500, json!({"message":"fixture read failed"})),
        "stage 0 child change" => (200, json!([{"number":284}])),
        _ => (200, json!([])),
    };
    replay
        .requests
        .push(json!({"request":{"get":get},"answer":{"status":status,"link":null,"body":body}}));
    if change == "stage 0 child change" {
        let (owner, name) = repo.split_once('/').unwrap();
        replay.requests.push(json!({
            "request": graphql_key(&detail_query(&[284]), &json!({"owner":owner,"name":name,"since":since})),
            "answer": {"data":{"repository":{"i0":{"__typename":"Issue","number":284,
                "state":"OPEN","url":format!("https://github.com/{repo}/issues/284"),"title":"Tracked child",
                "updatedAt":stamp(replay.now),"timelineItems":{"nodes":[],"pageInfo":{"hasNextPage":false}}}}}},
        }));
    }
}

fn empty_pulls(replay: &mut Replay, repo: &str) {
    for path in ["pulls?state=open&per_page=100", "events?per_page=100"] {
        replay.requests.push(
            json!({"request":{"get":format!("{API_ROOT}repos/{repo}/{path}")},
            "answer":{"status":200,"link":null,"body":[]}}),
        );
    }
}

fn apply(forge: &Forge, repo: &str, hours: u64, state: State, now: OffsetDateTime) -> Report {
    apply_bounded(forge, repo, hours, state, now, (PASS_REQUEST_LIMIT, 0))
}

fn apply_bounded(
    forge: &Forge,
    repo: &str,
    hours: u64,
    state: State,
    now: OffsetDateTime,
    (requests, writes): (usize, usize),
) -> Report {
    let follow: Vec<_> = [repo].into_iter().filter(|repo| !repo.is_empty()).collect();
    let cfg = config(json!({"follow":follow, "changeSweepHours":hours,
        "store":"s.db", "state":"s.json", "pr":{"fixPools":["claude"]}}));
    let caps = Limits {
        dispatch: Some(0),
        writes: Some(writes),
        ..Limits::default()
    };
    let bounds = Bounds::new(
        requests,
        Instant::now() + Duration::from_secs(PASS_SECONDS_LIMIT),
    );
    block(run_within(
        forge,
        forge,
        &cfg,
        (state, Mode::Local, caps, now),
        &bounds,
    ))
    .unwrap()
}

fn idle_state(report: &Report) -> State {
    State::from_json(&report.state.as_ref().unwrap().to_json()).unwrap()
}

fn share_limited_backstop(input: &Replay, state: &State, clock: OffsetDateTime) {
    let make = || {
        Forge::new(Replay {
            now: input.now,
            requests: input.requests.clone(),
        })
    };
    // Find the existing request-share cut just after the first fresh epic.
    // Choose by observed progress instead of coupling to other stages' costs.
    for limit in 170..240 {
        let first = make();
        let cut = apply_bounded(&first, FOLLOWED, 6, state.clone(), clock, (limit, 0));
        if !first.comment_reads.borrow().contains_key(&596)
            || first.comment_reads.borrow().contains_key(&890)
            || !cut
                .lines
                .iter()
                .any(|line| line.starts_with("budget: epics stopped at its share"))
        {
            continue;
        }
        let mut carried = idle_state(&cut);
        carried.changes = cut.records.borrow().changes.clone();
        let resumed = make();
        let next = apply_bounded(&resumed, FOLLOWED, 6, carried, clock, (limit, 0));
        assert!(
            !resumed.comment_reads.borrow().contains_key(&596),
            "{:#?}",
            next.lines
        );
        assert!(
            resumed.comment_reads.borrow().contains_key(&890),
            "{:#?}",
            next.lines
        );
        return;
    }
    panic!("did not exercise an epic backstop split by the request share");
}

#[test]
fn change_sweep_replays_epic_eligibility_through_the_store() {
    let mut original = replay();
    unchanged_890(&mut original);
    unchanged_epic(&mut original, 596, COMMENTS_596);
    unchanged_epic(
        &mut original,
        766,
        r#""after":null,"name":"tracker","number":766,"#,
    );
    let now = original.now;
    empty_pulls(&mut original, FOLLOWED);
    diff_fixture(&mut original, FOLLOWED, now - FIRST_WINDOW, "unchanged");
    let mut seeded = Replay {
        now,
        requests: original.requests.clone(),
    };
    live_versions(&mut seeded);
    state_reads(&mut seeded);
    let cold = Forge::new(seeded);
    let report = apply(&cold, FOLLOWED, 6, State::default(), now);
    let trusted = idle_state(&report).to_json();
    assert!(
        trusted["changes_sweep"]["idle_epics"]["cgwalters-forge/tracker#890"].is_object(),
        "{:#?}",
        report.lines
    );
    assert!(cold.comment_reads.borrow().contains_key(&890));
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("changes.db");
    crate::store::save(&store, &report.records.borrow(), now).unwrap();
    let marks = crate::store::changes(&store).unwrap().unwrap();
    assert_eq!(
        marks.repositories[FOLLOWED].since,
        Some(crate::changes::format_time(now).unwrap())
    );

    for (case, expected_read) in [
        ("unchanged", false),
        ("stage 0 child change", true),
        ("outside-scope child version", true),
        ("Project-only", true),
        ("child closed", true),
        ("partial relationship", false), // unread, not represented as idle
        ("ambiguous parent", true),
        ("partial listing", true),
        ("read failure", true),
        ("pending apply", true),
        ("applying receipt", true),
        ("planning run ended", true),
        ("operator direction", true),
        ("lost store", true),
        ("lost trusted state", true),
        ("corrupt trusted state", true),
        ("scope change", true),
        ("forged store at backstop", true),
    ] {
        let clock = now
            + if case == "forged store at backstop" {
                time::Duration::hours(6)
            } else {
                time::Duration::minutes(15)
            };
        let mut input = Replay {
            now,
            requests: original.requests.clone(),
        };
        if case == "child closed" || case == "partial relationship" {
            let subs = subs_mut(&mut input, 890);
            if case == "child closed" {
                for node in subs["nodes"].as_array_mut().unwrap() {
                    if node["number"] == 284 && node["repository"]["nameWithOwner"] == FOLLOWED {
                        node["state"] = json!("CLOSED");
                    }
                }
            } else {
                subs["totalCount"] = json!(subs["totalCount"].as_u64().unwrap() + 1);
            }
        }
        if case == "ambiguous parent" {
            let child = subs_mut(&mut input, 890)["nodes"][0].clone();
            let other = subs_mut(&mut input, 596);
            other["nodes"].as_array_mut().unwrap().push(child);
            other["totalCount"] = json!(other["nodes"].as_array().unwrap().len());
        }
        if case == "pending apply" {
            unapplied(&mut input);
        }
        if case == "applying receipt" {
            let receipt = comment(&mut input, COMMENTS_890, RECEIPT_890);
            receipt["body"] = json!(format!(
                "<!-- agent-board-epic-apply: {PLAN_890} -->\nApplying; do not replay."
            ));
        }
        if case == "operator direction" {
            let direction = posted(
                &input,
                890,
                7_000_000_071,
                "cgwalters",
                1,
                "Replan the remaining work.",
            );
            comments(&mut input, COMMENTS_890).push(direction);
        }
        if case == "planning run ended" {
            let record = posted(
                &input,
                890,
                7_000_000_070,
                "cgwalters-bot",
                30,
                "<!-- agent-board-dispatch: 7000000000@2026-10-23T20:03:00Z -->\nDispatched [run](https://github.com/cgwalters-forge/tracker/actions/runs/77).",
            );
            comments(&mut input, COMMENTS_890).push(record);
        }
        live_versions(&mut input);
        for entry in &mut input.requests {
            let data = &mut entry["answer"]["data"];
            if let Some(nodes) = data
                .pointer_mut("/repository/issue/subIssues/nodes")
                .and_then(Value::as_array_mut)
            {
                for child in nodes.iter_mut().filter(|n| {
                    n.get("updatedAt").is_some()
                        && n["number"] == 891
                        && n["repository"]["nameWithOwner"] == "cgwalters-forge/tracker"
                }) {
                    if case == "outside-scope child version" {
                        child["updatedAt"] = json!(stamp(now));
                    } else if case == "Project-only" {
                        child["projectItems"]["nodes"][0]["priority"]["name"] = json!("P1");
                    }
                }
            }
            if let Some(listing) = data
                .pointer_mut("/repository/issues")
                .filter(|l| l.get("totalCount").is_some())
            {
                if case == "partial listing" {
                    listing["totalCount"] = json!(99);
                }
                if matches!(
                    case,
                    "pending apply"
                        | "applying receipt"
                        | "planning run ended"
                        | "operator direction"
                ) {
                    for node in listing["nodes"]
                        .as_array_mut()
                        .unwrap()
                        .iter_mut()
                        .filter(|n| n["number"] == 890)
                    {
                        node["updatedAt"] = json!(stamp(now));
                    }
                }
            }
        }
        let repo = if case == "scope change" {
            "cgwalters-forge/tracker"
        } else {
            FOLLOWED
        };
        if repo != FOLLOWED {
            empty_pulls(&mut input, repo);
        }
        diff_fixture(&mut input, repo, clock - FIRST_WINDOW, "unchanged");
        diff_fixture(&mut input, repo, now - SKEW, case);
        diff_fixture(&mut input, repo, clock - SKEW, "unchanged");
        state_reads(&mut input);
        let mut json = trusted.clone();
        if case == "corrupt trusted state" {
            json["changes_sweep"]["observed"] = json!("not a time");
        }
        let mut state = if case == "lost trusted state" {
            State::default()
        } else {
            State::from_json(&json).unwrap()
        };
        if case == "forged store at backstop" {
            let mut forged = crate::store::Records {
                changes: Some(marks.clone()),
                ..Default::default()
            };
            forged
                .changes
                .as_mut()
                .unwrap()
                .repositories
                .get_mut(repo)
                .unwrap()
                .since = Some(crate::changes::format_time(clock).unwrap());
            crate::store::save(&store, &forged, clock).unwrap();
        }
        if case != "lost store" {
            state.changes = crate::store::changes(&store).unwrap();
        }
        if case == "planning run ended" {
            let mut pending = Replay {
                now,
                requests: input.requests.clone(),
            };
            run_77(&mut pending, None);
            let pending = apply(&Forge::new(pending), repo, 6, state, clock);
            assert!(
                stage(&pending)
                    .iter()
                    .any(|line| line.contains("waits for its plan")),
                "{:?}",
                pending.lines
            );
            state = idle_state(&pending);
            state.changes = pending.records.borrow().changes.clone();
            run_77(&mut input, Some(20));
        }
        if case == "forged store at backstop" {
            share_limited_backstop(&input, &state, clock);
        }
        let off = Forge::new(Replay {
            now,
            requests: input.requests.clone(),
        });
        let on = Forge::new(input);
        let off_report = apply(&off, repo, 0, State::default(), clock);
        let on_report = apply(&on, repo, 6, state, clock);
        assert_eq!(stage(&off_report), stage(&on_report), "{case}");
        assert_eq!(
            off_report.failures, on_report.failures,
            "{case}: {:#?}",
            on_report.lines
        );
        assert_eq!(off.written(), on.written(), "{case}");
        assert_eq!(
            on.comment_reads.borrow().contains_key(&890),
            expected_read,
            "{case}: {:#?}",
            on_report.lines
        );
        if case == "unchanged" {
            assert!(on_report.spent.requests < off_report.spent.requests);
            assert_eq!(
                idle_state(&on_report).to_json()["changes_sweep"]["idle_epics"]["cgwalters-forge/tracker#890"],
                trusted["changes_sweep"]["idle_epics"]["cgwalters-forge/tracker#890"],
                "reuse must not renew the backstop"
            );
        }
        if case == "operator direction" {
            assert!(
                stage(&on_report)
                    .iter()
                    .any(|line| line.contains("operator direction since it was last planned"))
            );
        }
        if case == "planning run ended" {
            assert!(
                stage(&on_report)
                    .iter()
                    .any(|line| line.contains("six hours after its run ended")),
                "{:?}",
                on_report.lines
            );
        }
        eprintln!(
            "{case}: requests off={} on={}; epic #890 comment pages off={} on={}",
            off_report.spent.requests,
            on_report.spent.requests,
            off.comment_reads.borrow().get(&890).copied().unwrap_or(0),
            on.comment_reads.borrow().get(&890).copied().unwrap_or(0)
        );
    }
}

#[test]
fn change_sweep_epic_only_rechecks_recent_versions_and_missing_store() {
    let mut input = replay();
    unchanged_890(&mut input);
    let now = input.now;
    for recent in [false, true] {
        let mut first = Replay {
            now,
            requests: input.requests.clone(),
        };
        live_versions(&mut first);
        if recent {
            for entry in &mut first.requests {
                if let Some(nodes) = entry["answer"]["data"]
                    .pointer_mut("/repository/issues/nodes")
                    .and_then(Value::as_array_mut)
                {
                    for node in nodes
                        .iter_mut()
                        .filter(|n| n["number"] == 890 && n.get("updatedAt").is_some())
                    {
                        node["updatedAt"] = json!(stamp(now));
                    }
                }
            }
        }
        state_reads(&mut first);
        let cold = Forge::new(Replay {
            now,
            requests: first.requests.clone(),
        });
        let report = apply(&cold, "", 6, State::default(), now);
        let trusted = idle_state(&report);
        assert_eq!(
            trusted.to_json()["changes_sweep"]["idle_epics"]["cgwalters-forge/tracker#890"]
                .is_object(),
            !recent,
            "{:?}",
            report.lines
        );
        let marks = report.records.borrow().changes.clone().unwrap();
        let clock = now + time::Duration::minutes(15);
        if recent {
            // The updatedAt returned for the epic did not tick after this edit.
            let direction = posted(
                &first,
                890,
                7_000_000_071,
                "cgwalters",
                0,
                "Replan the remaining work.",
            );
            comments(&mut first, COMMENTS_890).push(direction);
            state_reads(&mut first);
        }
        for store_read in [true, false] {
            let mut state = trusted.clone();
            state.changes = store_read.then(|| marks.clone());
            let forge = Forge::new(Replay {
                now,
                requests: first.requests.clone(),
            });
            let report = apply(&forge, "", 6, state, clock);
            assert_eq!(
                forge.comment_reads.borrow().contains_key(&890),
                recent || !store_read,
                "{:?}",
                report.lines
            );
            if recent {
                assert!(
                    stage(&report)
                        .iter()
                        .any(|line| line.contains("operator direction since it was last planned")),
                    "{:?}",
                    report.lines
                );
            }
        }
    }
}

#[test]
fn change_sweep_pending_plan_still_applies_with_live_checks() {
    let mut input = replay();
    unfinished(&mut input);
    unapplied(&mut input);
    let now = input.now;
    live_versions(&mut input);
    state_reads(&mut input);
    let off = Forge::new(Replay {
        now,
        requests: input.requests.clone(),
    });
    let on = Forge::new(input);
    let off_report = apply_bounded(&off, "", 0, State::default(), now, (PASS_REQUEST_LIMIT, 10));
    let on_report = apply_bounded(&on, "", 6, State::default(), now, (PASS_REQUEST_LIMIT, 10));
    assert_eq!(stage(&off_report), stage(&on_report));
    assert_eq!(on_report.failures, 0, "{:?}", on_report.lines);
    assert_eq!(off.written(), on.written());
    assert!(
        on.written()
            .iter()
            .any(|write| write == "POST repos/cgwalters-forge/tracker/issues/890/comments"),
        "{:?}",
        on_report.lines
    );
    assert!(
        on_report.lines.iter().any(|line| line
            .starts_with("apply epic cgwalters-forge/tracker#890")
            && line.contains("Created")),
        "{:?}",
        on_report.lines
    );
}
