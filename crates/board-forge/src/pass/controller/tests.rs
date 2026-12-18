use super::*;
use crate::pass::ci_repair::tests::{Forge as Git, Hook};
use crate::pass::tests::{Forge, block, config, own};
use crate::poll::text;
use std::cell::Cell;
use std::rc::Rc;

const REPO: &str = "cgwalters-forge/tracker";
const REF: &str = "agent-board/controller";
const RIVAL: &str = "rival1";
const HOLDER: &str = "aaaa1111";

fn setting() -> Setting {
    Setting {
        repository: REPO.into(),
        name: REF.into(),
    }
}

fn leased() -> Config {
    config(json!({"controllerLease": {"repository": REPO, "ref": REF}}))
}

/// `holder`'s lease, expiring `seconds` from now (before it, where negative).
fn lease_of(holder: &str, seconds: i64) -> String {
    let now = OffsetDateTime::now_utc();
    let lease = Lease {
        holder: holder.into(),
        taken_at: lease::stamp(now - time::Duration::minutes(5)).unwrap(),
        expires_at: lease::stamp(now + time::Duration::seconds(seconds)).unwrap(),
    };
    serde_json::to_string(&lease).unwrap()
}

/// Git data for the lease in `REPO`, a missing ref answered as the live
/// client answers it.
fn live_git() -> Git {
    let git = Git::new();
    git.live.set(true);
    git
}

/// The pass's test forge, with [`live_git`].
fn forge() -> Forge {
    let mut forge = Forge::new(None, false);
    forge.git = Some(live_git());
    forge
}

fn git(forge: &Forge) -> &Git {
    forge.git.as_ref().unwrap()
}

/// A pass at the forge's time, its dispatcher `dispatcher` or the forge.
fn pass(forge: &Forge, dispatcher: Option<&Forge>, mode: Mode<'_>) -> Result<Report> {
    let (now, config) = (forge.replay.now, leased());
    let dispatcher = dispatcher.unwrap_or(forge);
    let within = (mode, Limits::default());
    block(run(
        forge,
        dispatcher,
        &config,
        State::default(),
        within,
        now,
    ))
}

fn lease_at(git: &Git) -> Lease {
    serde_json::from_str(&git.message_of(REF).unwrap()).unwrap()
}

/// Taking the lease, as a pass does before any request after it: a preview
/// takes none, a free, released or expired one is taken and released at the
/// end. One held, or that a contender takes between the read and the write,
/// ends the pass successfully before any write, saying so; one that cannot
/// be read fails it.
#[test]
fn a_pass_writes_only_once_it_holds_the_lease() {
    type Setup = fn(&Git);
    let own = own();
    let actions = Mode::Actions(&own);
    // Name, mode, separate dispatcher, the lease before, and the error, or
    // where it starts "controller lease: ", the one line of a pass that
    // found it held.
    let cases: [(&str, Mode<'_>, bool, Setup, Option<&str>); 10] = [
        ("free", Mode::Local, false, |_| {}, None),
        ("free, in Actions", actions, true, |_| {}, None),
        (
            "released",
            Mode::Local,
            false,
            |g| g.put_ref(REF, "released by abc"),
            None,
        ),
        (
            "expired",
            Mode::Local,
            false,
            |g| g.put_ref(REF, &lease_of(RIVAL, -2 * SKEW_SECONDS as i64)),
            None,
        ),
        (
            "preview",
            Mode::Preview,
            false,
            |g| g.put_ref(REF, &lease_of(RIVAL, 300)),
            None,
        ),
        (
            "held",
            actions,
            false,
            |g| g.put_ref(REF, &lease_of(RIVAL, 300)),
            Some("controller lease: held by rival1 until "),
        ),
        (
            "within the clock margin",
            Mode::Local,
            false,
            |g| g.put_ref(REF, &lease_of(RIVAL, -(SKEW_SECONDS as i64) / 2)),
            Some("controller lease: held by rival1 until "),
        ),
        (
            "contender first",
            Mode::Local,
            false,
            |g| {
                let rival: Hook = Box::new(|g| g.put_ref(REF, &lease_of(RIVAL, 600)));
                *g.hook.borrow_mut() = Some(rival);
            },
            Some("controller lease: another writer changed it first; nothing was written"),
        ),
        (
            "not a lease",
            Mode::Local,
            false,
            |g| g.put_ref(REF, "{\"holder\": \"rival1\"}"),
            Some("the controller lease's commit is neither a lease nor a release"),
        ),
        (
            "unreadable",
            Mode::Local,
            false,
            |g| g.broken.set(true),
            Some("reading the controller lease: GitHub HTTP status 502"),
        ),
    ];
    for (name, mode, separate, setup, refused) in cases {
        let forge = forge();
        let dispatcher = separate.then(|| Forge::new(None, false));
        setup(git(&forge));
        let before = git(&forge).message_of(REF);
        let ran = pass(&forge, dispatcher.as_ref(), mode);
        let after = git(&forge).message_of(REF);
        let writes = forge.writes.borrow().len()
            + dispatcher.as_ref().map_or(0, |d| d.writes.borrow().len());
        if let Some(refused) = refused {
            let said = match refused.starts_with("controller lease: ") {
                true => {
                    let report = ran.unwrap();
                    assert_eq!(report.failures, 0, "{name}: {:#?}", report.lines);
                    assert!(report.state.is_none(), "{name}");
                    assert!(report.skipped, "{name}");
                    // After the budget's.
                    let [kept, said] = &report.lines[..] else {
                        panic!("{name}: {:#?}", report.lines);
                    };
                    assert!(kept.ends_with(" kept for it"), "{name}: {kept}");
                    assert!(
                        said.ends_with("; nothing was written to the board"),
                        "{name}: {said}"
                    );
                    said.clone()
                }
                false => format!("{:#}", ran.err().unwrap()),
            };
            assert!(said.contains(refused), "{name}: {said}");
            assert!(!said.contains(REPO), "{name}: {said}");
            assert_eq!(writes, 0, "{name}");
            if name != "contender first" {
                assert_eq!(after, before, "{name}");
            }
            continue;
        }
        let report = ran.unwrap();
        assert_eq!(report.failures, 0, "{name}: {:#?}", report.lines);
        assert!(!report.skipped, "{name}");
        let mentions = (report.lines.iter())
            .filter(|l| l.contains("controller lease"))
            .collect::<Vec<_>>();
        if matches!(mode, Mode::Preview) {
            assert!(mentions.is_empty(), "{name}: {mentions:#?}");
            assert_eq!(after, before, "{name}");
            continue;
        }
        assert!(writes > 0, "{name}: the pass wrote nothing");
        if separate {
            let dispatched = dispatcher.as_ref().unwrap().writes.borrow().len();
            assert!(dispatched > 0, "{name}: the dispatcher wrote nothing");
        }
        assert_eq!(mentions.len(), 3, "{name}: {mentions:#?}");
        assert!(report.lines[0].starts_with("controller lease: taken as "));
        assert!(mentions[1].ends_with(" request(s) of the budget kept for it"));
        assert_eq!(
            report.lines[0].contains(", over rival1's lease that expired "),
            name == "expired",
            "{name}: {}",
            report.lines[0]
        );
        let holder = &report.lines[0]["controller lease: taken as ".len()..][..HOLDER_DIGITS];
        let released =
            format!("controller lease: released by {holder} after {writes} write(s) and ");
        assert!(
            mentions[2].starts_with(&released),
            "{name}: {}",
            mentions[2]
        );
        assert!(!mentions[2].contains(REPO), "{name}");
        assert_eq!(after, Some(format!("{RELEASED}{holder}")), "{name}");
    }
}

/// `--thread --apply` holds the lease as any applying pass does: an operator
/// mention starts a run while the lease is free. One that does not take it,
/// held by another pass or for want of budget, writes nothing, so two
/// intakes cannot both claim it, and fails saying why, as nothing retries it.
#[test]
fn a_thread_run_writes_only_once_it_holds_the_lease() {
    const THREAD_REPO: &str = "cgwalters-forge/agentic-job";
    const NUMBER: u64 = 1540;
    // Name, whether another holds the lease, the requests remaining, and
    // the failure's reason.
    let cases = [
        ("free", false, None, None),
        ("held", true, None, Some("held by rival1")),
        (
            "no budget",
            false,
            Some(2 * RESERVED_REQUESTS as u64 - 2),
            Some("no request budget is left to take it"),
        ),
    ];
    for (name, held, remaining, refused) in cases {
        let mut forge = forge();
        if held {
            git(&forge).put_ref(REF, &lease_of(RIVAL, 300));
        }
        if let Some(remaining) = remaining {
            forge
                .replay
                .requests
                .push(json!({"request": {"get": format!("{API_ROOT}rate_limit")},
                "answer": {"status": 200, "link": null, "body": {"resources": {
                    "core": {"limit": 5000, "remaining": remaining, "reset": 1700000000},
                    "graphql": {"limit": 5000, "remaining": remaining, "reset": 1700000000}}}}}));
        }
        let before = git(&forge).message_of(REF);
        let at = forge.replay.now.format(&Rfc3339).unwrap();
        for (path, body) in [
            ("user".into(), json!({"login":"cgwalters-bot"})),
            (
                format!("repos/{THREAD_REPO}/issues/{NUMBER}"),
                json!({"number":NUMBER,"state":"open",
                "repository_url":format!("{API_ROOT}repos/{THREAD_REPO}"),
                "html_url":format!("https://github.com/{THREAD_REPO}/issues/{NUMBER}"),
                "user":{"login":"someone"},"comments":1,"updated_at":at}),
            ),
            (
                format!("repos/{THREAD_REPO}/issues/{NUMBER}/comments?per_page=100"),
                json!([{"id":87601,"user":{"login":"cgwalters"},"created_at":at,"updated_at":at,
                    "body":"@cgwalters-bot Please plan the fix."}]),
            ),
        ] {
            forge
                .replay
                .requests
                .push(json!({"request":{"get":format!("{API_ROOT}{path}")},
                "answer":{"status":200,"link":null,"body":body}}));
        }
        let mut settings = json!({"notifications":true,"follow":[THREAD_REPO],
            "triagePools":["claude"],"pr":{"fixPools":["claude"]},
            "controllerLease": {"repository": REPO, "ref": REF}});
        if remaining.is_some() {
            settings["requestShare"] = json!(50);
        }
        let mut config = config(settings);
        config.thread = Some(format!("{THREAD_REPO}#{NUMBER}").parse().unwrap());
        let ran = block(run(
            &forge,
            &forge,
            &config,
            State::default(),
            (Mode::Local, Limits::default()),
            forge.replay.now,
        ));
        if let Some(refused) = refused {
            let error = format!("{:#}", ran.err().unwrap());
            assert!(error.contains(THREAD_UNLEASED), "{name}: {error}");
            assert!(error.contains(refused), "{name}: {error}");
            assert!(forge.writes.borrow().is_empty(), "{name}");
            assert_eq!(git(&forge).message_of(REF), before, "{name}");
            continue;
        }
        let report = ran.unwrap();
        assert_eq!(report.failures, 0, "{name}: {:#?}", report.lines);
        assert_eq!(forge.dispatches().len(), 1, "{name}: {:#?}", report.lines);
    }
}

/// Lost in the middle of the pass, taken over, released by another writer
/// or unreadable, the lease stops every later write, and the pass fails
/// saying how many were admitted under it.
#[test]
fn a_lease_lost_mid_pass_stops_later_writes() {
    type Change = fn(&Git);
    let cases: [(&str, Change, &str); 3] = [
        (
            "taken over",
            |g| g.put_ref(REF, &lease_of(RIVAL, 600)),
            "rival1 holds it",
        ),
        (
            "released",
            |g| g.put_ref(REF, "released by rival1"),
            "another writer released or deleted it",
        ),
        (
            "unreadable",
            |g| g.broken.set(true),
            "unreadable: reading the controller lease: GitHub HTTP status 502",
        ),
    ];
    for (name, change, why) in cases {
        let forge = forge();
        // The take reads it first, then the check before the first write;
        // it changes before the second write's check.
        let hook: Hook = Box::new(change);
        *git(&forge).before_ref_read.borrow_mut() = Some((3, hook));
        let report = pass(&forge, None, Mode::Local).unwrap();
        assert_eq!(forge.writes.borrow().len(), 1, "{name}");
        let lost = (report.failed_operations.iter())
            .find(|l| l.starts_with("controller lease lost: "))
            .unwrap_or_else(|| panic!("{name}: {:#?}", report.lines));
        let prefix = format!("controller lease lost: {why}; 1 write(s) admitted under it, ");
        assert!(lost.starts_with(&prefix), "{name}: {lost}");
        assert!(
            (report.lines.iter())
                .any(|l| l.contains("controller lease lost: ") && l.contains("write not sent")),
            "{name}: {:#?}",
            report.lines
        );
        let last = report.lines.last().unwrap();
        assert!(last.ends_with(", as it was lost"), "{name}: {last}");
        assert!(
            !git(&forge)
                .message_of(REF)
                .is_some_and(|m| m.starts_with(RELEASED) && !m.ends_with(RIVAL)),
            "{name}: a lost lease was released"
        );
    }
}

/// Past [`RENEW_SECONDS`], a read renews the lease from the commit it holds,
/// so a pass that reads long before it writes keeps it; once lost, a
/// GraphQL mutation sent through the pass's budget is counted as a write
/// and refused as a REST write is, and reads go on.
#[test]
fn reads_renew_the_lease_and_mutations_are_fenced() {
    let git = live_git();
    let held = Controller::take(&git, &setting(), HOLDER).unwrap();
    let taken = lease_at(&git);
    // Its own Git data answers its reads; the lease is in `git`.
    let forge = forge();
    let fenced = Fenced {
        inner: &forge,
        lease: Some((&held, &git)),
    };
    held.renewed.set(ago(RENEW_SECONDS + 1));
    let repo = format!("{API_ROOT}repos/{REPO}");
    fenced.get(&repo, None).unwrap();
    let renewed = lease_at(&git);
    assert_eq!(
        (&renewed.holder, &renewed.taken_at),
        (&taken.holder, &taken.taken_at)
    );
    assert!(renewed.expires_at >= taken.expires_at);
    assert!(held.renewed.get() > ago(1));
    assert!(held.lost().is_none());

    git.put_ref(REF, &lease_of(RIVAL, 600));
    let bounds = Bounds::new(100, Instant::now() + Duration::from_secs(60));
    let budget = Budget {
        inner: &fenced,
        bounds: &bounds,
    };
    let mutation = "# a comment\nmutation { addComment(input: {}) { clientMutationId } }";
    let error = Transport::graphql(&budget, mutation, json!({})).unwrap_err();
    assert!(error.is::<Lost>(), "{error:#}");
    assert_eq!(bounds.writes.get(), 1);
    assert!(forge.writes.borrow().is_empty());
    let read = Transport::graphql(&budget, "query { viewer { login } }", json!({})).unwrap();
    assert_eq!(read, json!({"viewer": {"login": "cgwalters-bot"}}));
    assert_eq!(bounds.writes.get(), 1);
    fenced.get(&repo, None).unwrap();
}

/// Only a document that is positively one query reads; anything else is
/// fenced and counted as a write.
#[test]
fn graphql_documents_write_unless_positively_a_query() {
    for (query, write) in [
        ("query { viewer { login } }", false),
        ("  query Name($a: Int) { viewer { login } }", false),
        ("{ viewer { login } }", false),
        ("# a comment\n, query { viewer { login } }", false),
        ("# no mutation here\nquery { viewer { login } }", true),
        ("\u{feff}query { viewer { login } }", false),
        (
            "mutation { addComment(input: {}) { clientMutationId } }",
            true,
        ),
        (
            "# a comment\nmutation { addComment(input: {}) { clientMutationId } }",
            true,
        ),
        ("#\r\nmutation { a }", true),
        ("subscription { a }", true),
        ("queryX { a }", true),
        ("fragment F on Issue { id } query { a { ...F } }", true),
        ("query A { a } mutation B { b }", true),
        // GitHub runs neither, and neither writes.
        ("query A { a } query B { b }", false),
        ("query { a(text: \"mutation\") }", true),
        ("", true),
        ("# only a comment", true),
    ] {
        assert_eq!(is_mutation(query), write, "{query:?}");
    }
}

fn ago(seconds: u64) -> Instant {
    Instant::now() - Duration::from_secs(seconds)
}

/// A renewal another writer moved the lease before, a write past the point
/// it should have been renewed by, or one whose own read of the lease took
/// it past that point, refuses that write and every later one, and the
/// lease is not released.
#[test]
fn a_late_or_lost_renewal_stops_writes() {
    type Change = fn(&Git, &Rc<Controller>);
    let late = "not renewed 600 seconds before its expiry";
    let cases: [(&str, u64, Change, &str); 3] = [
        (
            "moved",
            RENEW_SECONDS + 1,
            |git, _| git.put_ref(REF, &lease_of(RIVAL, 600)),
            "another writer moved it before its renewal",
        ),
        ("late", LEASE_SECONDS - STOP_SECONDS, |_, _| {}, late),
        (
            "slow read",
            0,
            |git, held| {
                let held = held.clone();
                // The take read it first; the check's read takes long.
                let slow: Hook =
                    Box::new(move |_| held.renewed.set(ago(LEASE_SECONDS - STOP_SECONDS)));
                *git.before_ref_read.borrow_mut() = Some((2, slow));
            },
            late,
        ),
    ];
    for (name, since, change, why) in cases {
        let git = live_git();
        let held = Rc::new(Controller::take(&git, &setting(), HOLDER).unwrap());
        held.renewed.set(ago(since));
        change(&git, &held);
        for _ in 0..2 {
            let error = held.check(&git).unwrap_err();
            assert!(error.is::<Lost>(), "{name}");
            assert_eq!(
                error.to_string(),
                format!("controller lease lost: {why}; write not sent"),
                "{name}"
            );
        }
        assert_eq!(held.lost().as_deref(), Some(why), "{name}");
        let line = held.release(&git).unwrap();
        assert!(line.ends_with(", as it was lost"), "{name}: {line}");
    }
}

/// Lost once a start's record is posted and its run slot reserved, but
/// before its send: the pass fails naming the record, which still holds the
/// plan, and once the plan is posted again and the slot expired, the next
/// pass starts it.
#[test]
fn a_start_refused_unsent_fails_naming_its_plan() {
    let mut forge = forge();
    let config = config(json!({"controllerLease": {"repository": REPO, "ref": REF},
        "leases": true}));
    // The take creates the lease's ref, the start its slot's; the lease's
    // next read, before the start's send, fails.
    let refs = format!("POST {API_ROOT}repos/{REPO}/git/refs");
    let read = format!("GET {API_ROOT}repos/{REPO}/git/ref/{REF}");
    let created = Rc::new(Cell::new(0));
    forge.on_request = Some(Box::new({
        let created = created.clone();
        move |what| {
            created.set(created.get() + usize::from(what == refs));
            if created.get() == 2 && what == read {
                created.set(3);
                bail!("connection reset");
            }
            Ok(())
        }
    }));
    let slot = "agent-board/leases/0";
    let within = (Mode::Local, Limits::default());
    let now = forge.replay.now;
    let ran = block(run(&forge, &forge, &config, State::default(), within, now));
    let report = ran.unwrap();
    assert!(forge.dispatches().is_empty(), "{:#?}", report.lines);
    let mut held: lease::Lease =
        serde_json::from_str(&git(&forge).message_of(slot).unwrap()).unwrap();
    assert_eq!(held.run, 0);
    // The triage plan the pass posted, and its record, still dispatching.
    let posted: Vec<String> = (forge.writes.borrow().iter())
        .filter(|(m, url, _)| m == "POST" && url.ends_with("/issues/446/comments"))
        .map(|(_, _, body)| text(body, "/body").to_owned())
        .collect();
    let [plan, record] = &posted[..] else {
        panic!("{posted:#?}");
    };
    let plan_url = "https://github.com/cgwalters-forge/tracker/issues/446#issuecomment-";
    let (plan_url, record_url) = (
        format!("{plan_url}9000000001"),
        format!("{plan_url}9000000002"),
    );
    assert!(record.contains(&format!("\nDispatching the plan in {plan_url}.")));
    let failed = format!(
        "start triage cgwalters-forge/tracker#446 pool=claude failed: nothing was sent, but {record_url} still holds the plan in {plan_url}: post the plan again to dispatch it: the start was not sent: controller lease lost: "
    );
    assert!(
        report.failed_operations[0].starts_with(&failed),
        "{:#?}",
        report.failed_operations
    );
    // Posted again, once the controller lease and the run slot expired.
    let comments = format!("{API_ROOT}repos/{REPO}/issues/446/comments");
    forge
        .send("POST", &comments, &json!({"body": plan}))
        .unwrap();
    git(&forge).put_ref(REF, &lease_of(RIVAL, -2 * SKEW_SECONDS as i64));
    held.expires_at = lease::stamp(now - time::Duration::hours(1)).unwrap();
    git(&forge).put_ref(slot, &serde_json::to_string(&held).unwrap());
    let ran = block(run(&forge, &forge, &config, State::default(), within, now));
    let report = ran.unwrap();
    assert_eq!(report.failures, 0, "{:#?}", report.lines);
    let item = "cgwalters-forge/tracker#446".to_owned();
    assert!(forge.dispatches().contains(&item), "{:#?}", report.lines);
}

/// A lease taken over after the pass's last write, so that its release is
/// refused, fails the pass rather than ending it as a success.
#[test]
fn a_takeover_before_the_release_fails_the_pass() {
    let git = live_git();
    let held = Controller::take(&git, &setting(), HOLDER).unwrap();
    held.check(&git).unwrap();
    git.put_ref(REF, &lease_of(RIVAL, 600));
    let report = held.finish(&git, Ok(Report::default())).unwrap();
    let refused = format!(
        "controller lease: another writer moved it before {HOLDER} released it, after 1 write(s) and "
    );
    assert_eq!(report.failures, 1, "{:#?}", report.lines);
    assert!(
        report.failed_operations[0].starts_with(&refused),
        "{:#?}",
        report.failed_operations
    );
    assert_eq!(lease_at(&git).holder, RIVAL);
}

/// The budget is sized before the lease is taken, less the lease's own
/// requests: a pass left with none defers without reading or taking it,
/// even where another holds it.
#[test]
fn a_pass_without_budget_takes_no_lease() {
    for (remaining, takes) in [(2 * RESERVED_REQUESTS as u64 - 2, false), (1400, true)] {
        let mut forge = forge();
        forge
            .replay
            .requests
            .push(json!({"request": {"get": format!("{API_ROOT}rate_limit")},
            "answer": {"status": 200, "link": null, "body": {"resources": {
                "core": {"limit": 5000, "remaining": remaining, "reset": 1700000000},
                "graphql": {"limit": 5000, "remaining": remaining, "reset": 1700000000}}}}}));
        let config = config(json!({"controllerLease": {"repository": REPO, "ref": REF},
            "requestShare": 50}));
        let held = lease_of(RIVAL, 300);
        git(&forge).put_ref(REF, &held);
        let within = (Mode::Local, Limits::default());
        let ran = block(run(
            &forge,
            &forge,
            &config,
            State::default(),
            within,
            forge.replay.now,
        ));
        let report = ran.unwrap();
        let kept =
            format!("controller lease: {RESERVED_REQUESTS} request(s) of the budget kept for it");
        assert!(
            report.lines.contains(&kept),
            "{remaining}: {:#?}",
            report.lines
        );
        assert_eq!(report.zero_request_budget, !takes, "{remaining}");
        // Taking it reads it, and finds it held.
        let found =
            (report.lines.iter()).any(|l| l.starts_with("controller lease: held by rival1"));
        assert_eq!(found, takes, "{remaining}: {:#?}", report.lines);
        assert_eq!(git(&forge).message_of(REF), Some(held), "{remaining}");
        assert!(forge.writes.borrow().is_empty(), "{remaining}");
    }
}

#[test]
fn controller_lease_settings_are_validated() {
    for (value, refused) in [
        (
            json!({"repository": "a/b", "ref": "agent-board/controller"}),
            None,
        ),
        (
            json!({"repository": "a/b", "ref": "agent-board/x/y-1_2"}),
            None,
        ),
        (
            json!({"repository": "a", "ref": "agent-board/controller"}),
            Some("controllerLease repository"),
        ),
        (
            json!({"repository": "a/b", "ref": "heads/main"}),
            Some("controllerLease ref must be agent-board/NAME"),
        ),
        (
            json!({"repository": "a/b", "ref": "agent-board/"}),
            Some("controllerLease ref must be agent-board/NAME"),
        ),
        (
            json!({"repository": "a/b", "ref": "agent-board/a/../b"}),
            Some("controllerLease ref must be agent-board/NAME"),
        ),
        (
            json!({"repository": "a/b", "ref": "agent-board/leases/0"}),
            Some("controllerLease ref may not be under agent-board/leases"),
        ),
        (
            json!({"repository": "a/b", "ref": "agent-board/ci-repairs"}),
            Some("controllerLease ref may not be under agent-board/ci-repairs"),
        ),
        (
            json!({"repository": "a/b", "ref": "agent-board/c", "ttl": 1}),
            Some("unknown field"),
        ),
    ] {
        let checked = serde_json::from_value::<Setting>(value.clone())
            .map_err(anyhow::Error::from)
            .and_then(|s| s.check());
        match refused {
            None => checked.unwrap(),
            Some(refused) => {
                let error = format!("{:#}", checked.unwrap_err());
                assert!(error.contains(refused), "{value}: {error}");
            }
        }
        // A writer other than the pass takes the lease with a setting that
        // no pass configuration checked, as from organization sources:
        // taking it refuses the same ones before any request.
        if let (Some(refused), Ok(setting)) = (refused, serde_json::from_value(value.clone())) {
            let git = live_git();
            let taken = Controller::take(&git, &setting, HOLDER);
            let error = format!("{:#}", taken.err().unwrap());
            assert!(error.contains(refused), "{value}: {error}");
            assert_eq!(git.ref_reads.get(), 0, "{value}");
        }
    }
}
