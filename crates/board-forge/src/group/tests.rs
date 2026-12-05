use super::*;
use crate::plan::Effort;

const REPO: &str = "cgwalters-forge/tracker";
const PLAN: &str = "4460001@2026-12-01T10:00:00Z";
const MEMBER_PLAN: &str = "4470001@2026-12-01T09:00:00Z";
const HEAD: &str = "1111111111111111111111111111111111111111";
const MOVED: &str = "2222222222222222222222222222222222222222";
const REQUEST: &str = include_str!("../../../../fixtures/group/request-commits.json");
const RECEIPTS: &str = include_str!("../../../../fixtures/group/receipts.json");

fn plan(item: u64, members: Vec<Member>) -> JobPlan {
    JobPlan {
        repo: REPO.into(),
        target_repo: None,
        item,
        kind: "implement".into(),
        runner: "hosted".into(),
        pool: "claude".into(),
        effort: None,
        brief: format!("Do #{item}."),
        stacks_on: None,
        past_cap: None,
        ci_repair: false,
        members,
    }
}

fn pull_member(head: Option<&str>) -> Member {
    Member::Pull {
        number: 3817,
        head: head.map(Into::into),
    }
}

fn primary() -> JobPlan {
    plan(446, vec![Member::Issue(447), pull_member(Some(HEAD))])
}

fn pull() -> PullRead {
    PullRead {
        number: 3817,
        open: true,
        bot: true,
        head_repository: "cgwalters-bot/tracker".into(),
        branch: "dispatch/446-1".into(),
        head: HEAD.into(),
        base_repository: REPO.into(),
        base: "main".into(),
    }
}

fn observed() -> Vec<Observed> {
    vec![
        Observed::Issue {
            number: 447,
            plan: Box::new(plan(447, Vec::new())),
            id: MEMBER_PLAN.into(),
        },
        Observed::Pull(pull()),
    ]
}

fn ready() -> Group {
    match validate(&primary(), PLAN, &observed()) {
        Verdict::Ready(group) => group,
        other => panic!("{other:?}"),
    }
}

/// Member identity, type, bounds and settings: each edit of the primary or
/// of what was read, and the verdict's kind and reason.
#[test]
fn validate_table() {
    type Edit = fn(&mut JobPlan, &mut Vec<Observed>);
    fn member(o: &mut [Observed]) -> &mut JobPlan {
        match &mut o[0] {
            Observed::Issue { plan, .. } => plan,
            other => panic!("{other:?}"),
        }
    }
    fn read(o: &mut [Observed]) -> &mut PullRead {
        match &mut o[1] {
            Observed::Pull(pull) => pull,
            other => panic!("{other:?}"),
        }
    }
    let cases: Vec<(&str, Edit, &str, &str)> = vec![
        ("ready", |_, _| (), "ready", ""),
        (
            "one item",
            |p, _| p.members.clear(),
            "refused",
            "with members",
        ),
        (
            "triage",
            |p, _| p.kind = "triage".into(),
            "refused",
            "with members",
        ),
        (
            "missing read",
            |_, o| drop(o.pop()),
            "unreadable",
            "1 of its 2",
        ),
        (
            "issue named pull",
            |_, o| {
                o[0] = Observed::Pull(PullRead {
                    number: 447,
                    ..pull()
                })
            },
            "refused",
            "named an issue but is a pull request",
        ),
        (
            "pull named issue",
            |_, o| {
                o[1] = Observed::Issue {
                    number: 3817,
                    plan: Box::new(plan(3817, Vec::new())),
                    id: MEMBER_PLAN.into(),
                }
            },
            "refused",
            "named a pull request but is an issue",
        ),
        (
            "out of order",
            |_, o| o.swap(0, 1),
            "refused",
            "named an issue but is a pull request",
        ),
        (
            "member plan elsewhere",
            |_, o| member(o).repo = "other/repo".into(),
            "refused",
            "names other/repo#447",
        ),
        (
            "member plan names another issue",
            |_, o| member(o).item = 448,
            "refused",
            "not itself",
        ),
        (
            "member research",
            |_, o| member(o).kind = "research".into(),
            "refused",
            "not an implement plan",
        ),
        (
            "nested members",
            |_, o| member(o).members = vec![Member::Issue(449)],
            "refused",
            "ambiguous membership",
        ),
        (
            "member stacks",
            |_, o| member(o).stacks_on = Some(445),
            "refused",
            "stacks_on",
        ),
        (
            "member targets elsewhere",
            |_, o| member(o).target_repo = Some("a/b".into()),
            "refused",
            "target_repo",
        ),
        (
            "member repairs ci",
            |_, o| member(o).ci_repair = true,
            "refused",
            "ci_repair",
        ),
        (
            "mixed runner",
            |_, o| member(o).runner = "devspace".into(),
            "refused",
            "runner, pool or effort",
        ),
        (
            "mixed pool",
            |_, o| member(o).pool = "gpt5".into(),
            "refused",
            "runner, pool or effort",
        ),
        (
            "mixed effort",
            |_, o| member(o).effort = Some(Effort::Heavy),
            "refused",
            "runner, pool or effort",
        ),
        (
            "unpinned pull",
            |p, _| p.members[1] = pull_member(None),
            "refused",
            "names no head",
        ),
        (
            "closed pull",
            |_, o| read(o).open = false,
            "refused",
            "is not open",
        ),
        (
            "someone else's pull",
            |_, o| read(o).bot = false,
            "refused",
            "not the bot's",
        ),
        (
            "foreign pull",
            |_, o| read(o).base_repository = "other/tracker".into(),
            "refused",
            "merges into other/tracker",
        ),
        (
            "moved pull",
            |_, o| read(o).head = MOVED.into(),
            "refused",
            "moved from 1111",
        ),
        (
            "refused member",
            |_, o| o[0] = Observed::Refused(447, "has no accepted plan".into()),
            "refused",
            "member #447 has no accepted plan",
        ),
        (
            "held member",
            |_, o| o[0] = Observed::Held(447, "a run is in flight".into()),
            "deferred",
            "member #447 waits: a run is in flight",
        ),
        (
            "unreadable member",
            |_, o| o[1] = Observed::Unreadable(3817, "HTTP 502".into()),
            "unreadable",
            "#3817 could not be read: HTTP 502",
        ),
        // A refusal decides over a deferral, which decides over a failed
        // read, whichever member comes first.
        (
            "refusal first",
            |_, o| {
                o[0] = Observed::Unreadable(447, "HTTP 502".into());
                read(o).bot = false;
            },
            "refused",
            "not the bot's",
        ),
        (
            "deferral first",
            |_, o| {
                o[0] = Observed::Unreadable(447, "HTTP 502".into());
                o[1] = Observed::Held(3817, "labelled hold".into());
            },
            "deferred",
            "labelled hold",
        ),
        (
            "long briefs",
            |p, o| {
                p.brief = "x".repeat(crate::plan::PLAN_BRIEF_LIMIT);
                member(o).brief = "y".repeat(crate::plan::PLAN_BRIEF_LIMIT);
            },
            "refused",
            "past 32000",
        ),
    ];
    for (name, edit, kind, reason) in cases {
        let (mut p, mut o) = (primary(), observed());
        edit(&mut p, &mut o);
        let (got, why) = match validate(&p, PLAN, &o) {
            Verdict::Ready(_) => ("ready", String::new()),
            Verdict::Refused(why) => ("refused", why),
            Verdict::Deferred(why) => ("deferred", why),
            Verdict::Unreadable(why) => ("unreadable", why),
        };
        assert_eq!(got, kind, "{name}: {why}");
        assert!(why.contains(reason), "{name}: {why}");
    }
    let group = ready();
    assert_eq!(
        group.step_ids(),
        ["1:issue:446", "2:issue:447", "3:pull:3817"]
    );
    let task = group.task();
    for part in [
        "Do #446.",
        "Do #447.",
        "supersede cgwalters-forge/tracker#3817",
    ] {
        assert!(task.contains(part), "{task}");
    }
}

/// Deterministic transitive grouping: an item two groups name, directly or
/// through a chain or cycle, is ambiguous; the same group again is not.
#[test]
fn claims_table() {
    // Each group's primary and members, claimed in order.
    type Groups<'a> = &'a [(u64, &'a [u64])];
    let cases: &[(&str, Groups, Result<(), &str>)] = &[
        ("one group", &[(446, &[447, 448])], Ok(())),
        ("disjoint", &[(446, &[447]), (450, &[451])], Ok(())),
        ("same group twice", &[(446, &[447]), (446, &[447])], Ok(())),
        (
            "shared member",
            &[(446, &[447]), (450, &[447])],
            Err("#447 is also in #446's group"),
        ),
        (
            "chain",
            &[(446, &[447]), (447, &[448])],
            Err("#447 is also in #446's group"),
        ),
        (
            "cycle",
            &[(446, &[447]), (447, &[446])],
            Err("#446 is also in #446's group"),
        ),
        (
            "member of a later primary",
            &[(447, &[448]), (446, &[447])],
            Err("#447 is also in #447's group"),
        ),
    ];
    for (name, groups, expected) in cases {
        let mut claims = Claims::default();
        let mut result = Ok(());
        for (primary, members) in *groups {
            let members: Vec<Member> = members.iter().map(|&n| Member::Issue(n)).collect();
            result = claims.claim(REPO, *primary, &members);
            if result.is_err() {
                break;
            }
        }
        match (result, expected) {
            (Ok(()), Ok(())) => (),
            (Err(why), Err(expected)) => assert!(why.contains(expected), "{name}: {why}"),
            (got, expected) => panic!("{name}: {got:?} != {expected:?}"),
        }
    }
    // A refused claim takes nothing, so the first group keeps every item.
    let mut claims = Claims::default();
    claims.claim(REPO, 446, &[Member::Issue(447)]).unwrap();
    assert!(
        claims
            .claim(REPO, 450, &[Member::Issue(451), Member::Issue(447)])
            .is_err()
    );
    assert_eq!(claims.holder(REPO, 451), None);
    assert_eq!(claims.holder(&REPO.to_uppercase(), 447), Some(446));
}

/// The overlap waiver shared with agent-board#1081: only the group's own
/// unchanged pull member with no run in flight.
#[test]
fn supersedes_table() {
    let group = ready();
    for (name, repo, pull, head, in_flight, waived) in [
        ("admitted member", REPO, 3817, HEAD, false, true),
        (
            "case of the name",
            "CGWALTERS-FORGE/tracker",
            3817,
            HEAD,
            false,
            true,
        ),
        ("moved since", REPO, 3817, MOVED, false, false),
        ("in flight", REPO, 3817, HEAD, true, false),
        ("unrelated pull", REPO, 3900, HEAD, false, false),
        ("issue member's number", REPO, 447, HEAD, false, false),
        (
            "other repository",
            "other/tracker",
            3817,
            HEAD,
            false,
            false,
        ),
    ] {
        assert_eq!(
            group.supersedes(repo, pull, head, in_flight),
            waived,
            "{name}"
        );
    }
}

/// Before dispatch, every accepted plan revision and pull identity is read
/// again; any change defers the whole group.
#[test]
fn revalidate_table() {
    let group = ready();
    type Edit = fn(&mut Vec<Observed>);
    let cases: [(&str, Edit, Option<&str>); 3] = [
        ("unchanged", |_| (), None),
        (
            "member plan edited",
            |o| {
                if let Observed::Issue { id, .. } = &mut o[0] {
                    *id = "4470001@2026-12-01T11:00:00Z".into();
                }
            },
            Some("step 2:issue:447 changed"),
        ),
        (
            "pull base retargeted",
            |o| {
                if let Observed::Pull(pull) = &mut o[1] {
                    pull.base = "next".into();
                }
            },
            Some("step 3:pull:3817 changed"),
        ),
    ];
    for (name, edit, expected) in cases {
        let mut o = observed();
        edit(&mut o);
        let Verdict::Ready(fresh) = validate(&primary(), PLAN, &o) else {
            panic!("{name}");
        };
        assert_eq!(
            group.revalidate(&fresh).err().as_deref(),
            expected,
            "{name}"
        );
    }
}

/// Without a caller capability a ready group has no request: it is held,
/// never sent as one item. With one, the request is the fixture.
#[test]
fn request_needs_caller_capability() {
    let group = ready();
    assert_eq!(group.request(None), Err(CALLER_DEPENDENCY));
    let expected: Value = serde_json::from_str(REQUEST).unwrap();
    assert_eq!(group.request(Some(Publication::Commits)).unwrap(), expected);
    let series = group.request(Some(Publication::Series)).unwrap();
    assert_eq!(series["publication"], "series");
    assert_eq!(series["steps"], expected["steps"]);
}

/// The caller's receipt: ordered step identities, per-step publication and
/// partial publication, for each fixture case.
#[test]
fn receipt_fixtures() {
    let group = ready();
    let cases: Value = serde_json::from_str(RECEIPTS).unwrap();
    let cases = cases.as_object().unwrap();
    assert!(cases.len() >= 10, "{}", cases.len());
    for (name, case) in cases {
        let publication = match case["publication"].as_str().unwrap() {
            "commits" => Publication::Commits,
            "series" => Publication::Series,
            other => panic!("{name}: {other}"),
        };
        let got = check_receipt(&group, publication, &case["receipt"]);
        let expect = case["expect"].as_str().unwrap();
        match (got, expect.split_once(':')) {
            (Ok(Receipt::Complete(pulls)), Some(("complete", want))) => {
                let want: Vec<u64> = want.split(',').map(|n| n.parse().unwrap()).collect();
                assert_eq!(pulls, want, "{name}");
            }
            (Ok(Receipt::Partial { published, next }), Some(("partial", want))) => {
                assert_eq!(format!("{published},{next}"), want, "{name}");
            }
            (Ok(Receipt::Unpublished), None) if expect == "unpublished" => (),
            (Err(error), Some(("error", want))) => {
                let error = format!("{error:#}");
                assert!(error.contains(want), "{name}: {error}");
            }
            (got, _) => panic!("{name}: {got:?} != {expect}"),
        }
    }
}
