use super::*;

const NOW: i64 = 24 * HOUR_MS;

fn ago(hours: i64) -> String {
    iso(NOW - hours * HOUR_MS)
}

#[test]
fn reasons_only_read_decision_rows_and_compare_both_sets() {
    for (line, expected) in [
        (
            "example/project#3 abcdef1 skip: labelled needs-human",
            Some("labelled"),
        ),
        ("example/project#3 review skip: too soon", Some("too soon")),
        (
            "example/project#3 skip: pull request author is not followed",
            Some("author not followed"),
        ),
        (
            "example/project#3 (epic example/ex#4) skip: plan https://example.com",
            Some("plan"),
        ),
        (
            "example/project skip: outside this pass's envelope",
            Some("outside the envelope"),
        ),
        (
            "example/project#3 abcdef1 wait: skip: labelled needs-human",
            None,
        ),
        ("example/project#x abcdef1 skip: y", None),
    ] {
        assert_eq!(skip_reason(line), expected, "{line}");
    }
    for (kind, known) in [
        ("labelled", skip_name as fn(&str) -> bool),
        ("wip", hold_name),
    ] {
        let last = json!({"counts": {kind: 2}});
        let current = Counts::new();
        let run = "https://github.com/example/control/actions/runs/3";
        let change = report_reasons(Some(&current), Some(run), &last, known);
        assert_eq!(
            change,
            json!({"run": run, "counts": {kind: 0}, "change": {kind: -2}})
        );
        let next = report_reasons(Some(&current), Some(run), &change, known);
        assert_eq!(next["change"], json!({}));
        let unread = report_reasons(None, Some(run), &last, known);
        assert_eq!(unread["counts"], Value::Null);
        assert_eq!(unread["change"][kind], Value::Null);
        let first = report_reasons(
            Some(&Counts::from([(kind.to_owned(), 1)])),
            Some(run),
            &Value::Null,
            known,
        );
        assert_eq!(first["change"][kind], Value::Null);
    }
}

struct Forge {
    unread_old: bool,
    unread_page: bool,
    unread_recent_log: bool,
    unread_merge_page: bool,
    hidden_stop: bool,
    reads: RefCell<Vec<String>>,
}

fn run(id: u64, hour: i64, conclusion: &str) -> Value {
    json!({"id": id, "run_attempt": 1, "created_at": ago(hour), "status": "completed", "conclusion": conclusion})
}

fn logs(id: u64) -> String {
    let raw = json!({"run": id, "attempt": 1, "skipped": {"labelled": 3}, "holds": {"budget": 2},
        "dispatches": {"large": 1}});
    format!("2026-10-15T10:00:00Z {LOG_PREFIX}{raw}\n")
}

impl Api for Forge {
    fn send(&self, _: &str, _: &str, _: &Value) -> Result<Value> {
        panic!("measurement must not write")
    }

    fn get(&self, path: &str) -> Result<Value> {
        self.reads.borrow_mut().push(path.to_owned());
        if path.contains("/actions/workflows/poll.yml/runs?") {
            // The first page fills and the last row sets a coverage boundary.
            if path.contains("&page=1&") {
                return Ok(
                    json!({"workflow_runs": [run(5, 0, "success"), run(4, 1, "failure"),
                    run(3, 1, "startup_failure"), run(2, 3, "success")]}),
                );
            }
            ensure!(!self.unread_page, "page unreadable");
            return Ok(json!({"workflow_runs": []}));
        }
        if path.contains("/actions/workflows/dispatch.yml/runs?") {
            return Ok(json!({"workflow_runs": [
                {"created_at": ago(0), "display_title": "implement example/project#5 (large)"},
                {"created_at": ago(1), "display_title": "implement example/project#6"},
                {"created_at": ago(3), "display_title": "implement example/project#7 (small)"}
            ]}));
        }
        for (id, outcome) in [(5, "skipped"), (4, "success"), (2, "failure")] {
            if path.ends_with(&format!("/runs/{id}/jobs?per_page=100")) {
                ensure!(id != 2 || !self.unread_old, "jobs unreadable");
                return Ok(json!({"total_count": 2, "jobs": [
                    {"id": id, "name": "board", "status": "completed", "conclusion": outcome},
                    {"id": 99, "name": "later", "status": "completed", "conclusion": "failure"}
                ]}));
            }
        }
        bail!("unexpected read {path}")
    }

    fn graphql(&self, query: &str, variables: Value) -> Result<Value> {
        if query == OPEN_PULLS {
            let marker = format!(
                "<!-- {}: {{\"rounds\":1,\"stopped\":true}} -->\nUnrecognized prose",
                crate::poll::MARKER
            );
            return Ok(
                json!({"repository":{"pullRequests":{"pageInfo":{"hasNextPage":false},"nodes":[
                    {"number": 7, "author":{"login":"worker"},"comments":{"totalCount":1,"nodes":[
                        {"databaseId": 50, "body":marker,"author":{"login":"worker"}}
                    ]}},
                    {"number": 9, "author":{"login":"worker"},"comments":{"totalCount": if self.hidden_stop {11} else {0},"nodes":[]}},
                    {"number": 10, "author":{"login":"visitor"},"comments":null}
                ]}}}),
            );
        }
        if query == RECENT_PULLS {
            ensure!(variables["after"].is_null(), "older merge page unreadable");
            return Ok(
                json!({"repository":{"pullRequests":{"pageInfo":{"hasNextPage":self.unread_merge_page,"endCursor":"older"},"nodes":[
                    {"state":"MERGED", "updatedAt":ago(0), "mergedAt":ago(0)},
                    {"state":"MERGED", "updatedAt":ago(3), "mergedAt":ago(3)}
                ]}}}),
            );
        }
        bail!("unexpected query")
    }

    fn download(&self, path: &str, _: u64) -> Result<Vec<u8>> {
        if path.ends_with("/jobs/4/logs") {
            ensure!(!self.unread_recent_log, "log unreadable");
            return Ok(logs(4).into_bytes());
        }
        if path.ends_with("/jobs/2/logs") {
            return Ok(logs(2).into_bytes());
        }
        bail!("unexpected download {path}")
    }
}

#[test]
fn outcomes_dispatch_attribution_and_other_reads_are_independent() {
    let mut s = crate::supervise::tests::settings();
    s.follow = vec!["example/project".into()];
    s.bot = "worker".into();
    s.kind_pools.insert("implement".into(), "large".into());
    s.limits.page_size = 4;
    let mut api = Forge {
        unread_old: false,
        unread_page: false,
        unread_recent_log: false,
        unread_merge_page: false,
        hidden_stop: false,
        reads: RefCell::default(),
    };
    let measure = |api: &Forge, last: Option<&Value>| {
        let c = Collector {
            api,
            s: &s,
            branch: "main".into(),
            now: NOW,
            root: "/repos/example/control".into(),
            cache: RefCell::default(),
        };
        c.effectiveness(last).unwrap()
    };
    let complete = measure(&api, None);
    assert_eq!(complete["incomplete"], json!([]), "{complete:#}");
    let window = |p, f, d, m| json!({"passes": p, "failed": f, "dispatches": d, "pass_attributed":true, "pools":{"large":d}, "merged":m});
    assert_eq!(complete["windows"]["2h"], window(2, 1, 1, 1));
    assert_eq!(complete["windows"]["24h"], window(3, 2, 2, 2));
    assert_eq!(complete["holds"]["counts"], json!({"budget":2}));
    assert_eq!(
        complete["skipped"]["run"],
        format!("https://github.com/{}/actions/runs/4", s.dispatch_repo)
    );
    assert_eq!(
        complete["stops"],
        json!({"count":1,"omitted":0,"pulls":["https://github.com/example/project/pull/7"]})
    );

    api.unread_old = true;
    api.unread_page = true;
    api.hidden_stop = true;
    let partial = measure(&api, Some(&complete));
    assert_eq!(
        partial["incomplete"],
        json!(["passes 24h", "failed 24h", "stops"])
    );
    assert_eq!(partial["windows"]["2h"], window(2, 1, 1, 1));
    let day = &partial["windows"]["24h"];
    assert_eq!(
        day,
        &json!({"passes":null,"failed":null,"dispatches":3,"pass_attributed":false,
        "pools":{"default":1,"large":1,"small":1},"merged":2})
    );
    assert_eq!(partial["stops"]["count"], Value::Null);
    assert_eq!(partial["stops"]["pulls"], complete["stops"]["pulls"]);
    assert_eq!(partial["skipped"]["change"], json!({"labelled":0}));
    assert_eq!(partial["holds"]["change"], json!({"budget":0}));

    api.unread_recent_log = true;
    api.unread_merge_page = true;
    let partial = measure(&api, Some(&complete));
    assert_eq!(partial["windows"]["2h"]["passes"], 2);
    assert_eq!(partial["windows"]["2h"]["dispatches"], 2);
    assert_eq!(partial["windows"]["2h"]["pass_attributed"], false);
    assert_eq!(partial["windows"]["2h"]["merged"], 1);
    assert_eq!(partial["windows"]["24h"]["merged"], Value::Null);
    assert_eq!(partial["skipped"]["counts"], Value::Null);
    assert_eq!(partial["holds"]["counts"], Value::Null);
    assert!(api.reads.borrow().iter().all(|p| !p.contains("/issues?")));

    let snapshot = Snapshot {
        observations: BTreeMap::from([(OPTION.into(), Some(vec![partial.clone()]))]),
        previous: None,
    };
    let check = evaluate(&snapshot, NOW, &s.limits)
        .into_iter()
        .find(|c| c["id"] == OPTION)
        .unwrap();
    assert_eq!(check["status"], "warn");
    assert_eq!(previous(Some(std::slice::from_ref(&check))), Some(&partial));
}

#[test]
fn legacy_or_unreadable_logs_do_not_claim_receipts_or_empty_holds() {
    let record = "2026-10-15T10:00:00Z example/project#2 skip: labelled needs-human\n2026-10-15T10:00:01Z summary: dispatched 0/1, writes 1/3, held 1\n";
    let legacy = pass_log_read(record, 4, Some(1));
    assert_eq!(legacy.skipped, Some(Counts::from([("labelled".into(), 1)])));
    assert_eq!(legacy.holds, None);
    assert_eq!(legacy.dispatches, None);
    assert!(pass_log_read(&logs(4), 4, Some(2)).dispatches.is_none());
    assert!(
        pass_log_read("2026-10-15T10:00:00Z setup", 4, Some(1))
            .skipped
            .is_none()
    );
}

#[test]
fn task_does_not_repeat_untyped_fields_or_prose() {
    let raw = json!({"at": ago(0), "incomplete": ["stops", "free text"], "skipped": {
        "run":"https://github.com/example/control/actions/runs/3", "counts":{"labelled":2,"free text":4},
        "change":{"labelled":-1}}, "holds":{"run":"free text","counts":{"wip":3}},
        "stops":{"count":1,"pulls":["https://github.com/example/pull/pull/4","https://example.org/free text"]}});
    let shown = summary(&raw, &BTreeSet::new());
    assert!(!shown.to_string().contains("free text"));
    assert_eq!(shown["skipped"]["run"], raw["skipped"]["run"]);
    assert_eq!(shown["holds"]["run"], Value::Null);
    assert_eq!(
        shown["stops"]["pulls"],
        json!(["https://github.com/example/pull/pull/4"])
    );
}
