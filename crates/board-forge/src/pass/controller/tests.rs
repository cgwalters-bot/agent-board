use super::*;
use crate::pass::ci_repair::tests::{Forge as Git, Hook};
use crate::pass::tests::{Forge, block, config, own};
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
/// end, and one held, or that cannot be read, or that a contender takes
/// between the read and the write, stops the pass before any write.
#[test]
fn a_pass_writes_only_once_it_holds_the_lease() {
    type Setup = fn(&Git);
    let own = own();
    let actions = Mode::Actions(&own);
    // Name, mode, separate dispatcher, the lease before, the error.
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
            Some("the controller lease is held by rival1 until "),
        ),
        (
            "within the clock margin",
            Mode::Local,
            false,
            |g| g.put_ref(REF, &lease_of(RIVAL, -(SKEW_SECONDS as i64) / 2)),
            Some("the controller lease is held by rival1 until "),
        ),
        (
            "contender first",
            Mode::Local,
            false,
            |g| {
                let rival: Hook = Box::new(|g| g.put_ref(REF, &lease_of(RIVAL, 600)));
                *g.hook.borrow_mut() = Some(rival);
            },
            Some("another controller took the controller lease first"),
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
            let error = format!("{:#}", ran.err().unwrap());
            assert!(error.contains(refused), "{name}: {error}");
            assert!(!error.contains(REPO), "{name}: {error}");
            assert_eq!(writes, 0, "{name}");
            if name != "contender first" {
                assert_eq!(after, before, "{name}");
            }
            continue;
        }
        let report = ran.unwrap();
        assert_eq!(report.failures, 0, "{name}: {:#?}", report.lines);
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
        assert_eq!(mentions.len(), 2, "{name}: {mentions:#?}");
        assert!(report.lines[0].starts_with("controller lease: taken as "));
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
            mentions[1].starts_with(&released),
            "{name}: {}",
            mentions[1]
        );
        assert!(!mentions[1].contains(REPO), "{name}");
        assert_eq!(after, Some(format!("{RELEASED}{holder}")), "{name}");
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
/// GraphQL mutation is refused as a REST write is, and reads go on.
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
    let mutation = "mutation { addComment(input: {}) { clientMutationId } }";
    let error = Transport::graphql(&fenced, mutation, json!({})).unwrap_err();
    assert!(error.is::<Lost>(), "{error:#}");
    assert!(forge.writes.borrow().is_empty());
    fenced.get(&repo, None).unwrap();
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
    }
}
