use super::*;

/// Untested words count as whole words, not negated before them nor
/// right after a fix verb, which names the code (agent-board#1058).
#[test]
fn untested_words_match_whole_and_unnegated() {
    for (text, want) in [
        ("This is an incomplete draft.", Some("incomplete")),
        (
            "Partial work: the build could not run here",
            Some("partial work"),
        ),
        ("The fix is incomplete.", Some("incomplete")),
        ("Fixed but untested.", Some("untested")),
        ("Fixed, but not tested", Some("not tested")),
        ("Nothing here is untested.", Some("untested")),
        ("The importer is no longer incomplete.", None),
        ("Nothing untested remains.", None),
        ("It is not incomplete.", None),
        ("Fix incomplete decoding", None),
        ("This fixes incomplete decoding.", None),
        ("The incompleteness check passes; retested.", None),
        ("Verified with make check.", None),
    ] {
        assert_eq!(says_untested(text), want, "{text}");
    }
}

/// With `continuation.untested`, a clean midstream draft whose own words
/// say it is unfinished or untested is continued within the continuation
/// rounds rather than waiting for promotion (agent-board#1058); after a
/// round left a new head, that head's message is read, not the description
/// the round could not change, through an operator reset too. Off, it
/// waits for the operator, not for promotion; one that says neither, or
/// says it only negated or of the code, waits for promotion.
#[test]
fn an_untested_midstream_draft_is_continued() {
    let untested = "Switch decoding.\n\nThis is an incomplete draft: no build was run.";
    let tested = "Switch decoding.\n\nVerified with make check.";
    let negated = "Switch decoding.\n\nNothing untested remains, as the importer is no \
            longer incomplete. This fixes incomplete decoding; the incompleteness check passes.";
    let subject = "Fix incomplete decoding\n\nVerified with make check.";
    let unrun = "importer: Decode\n\nThe full build and make check could not run here.";
    let promote = ("wait", PROMOTE_WAIT.to_owned());
    let said = |what: &str, word: &str, rest: &str| {
        format!("an untested midstream draft: its {what} says \"{word}\"{rest}")
    };
    let newer = json!({"rounds": 0, "continued": 1, "continuing": true, "sha": "older"});
    // A reset after a round that continued it, and one before any did.
    let reset_after =
        json!({"stopped": true, "rounds": 2, "continued_before": true, "sha": "older"});
    let reset_before = json!({"stopped": true, "rounds": 2, "sha": "older"});
    for (name, runner, body, message, state, want) in [
        (
            "off",
            None,
            untested,
            tested,
            json!({"rounds": 0}),
            ("wait", UNTESTED_WAIT.to_owned()),
        ),
        (
            "off and tested",
            None,
            tested,
            tested,
            json!({"rounds": 0}),
            promote.clone(),
        ),
        (
            "off after a round left it untested",
            None,
            tested,
            unrun,
            newer.clone(),
            ("wait", UNTESTED_WAIT.to_owned()),
        ),
        (
            "negated or of the code",
            Some("hosted"),
            negated,
            tested,
            json!({"rounds": 0}),
            promote.clone(),
        ),
        (
            "its subject names the code",
            Some("hosted"),
            untested,
            subject,
            newer.clone(),
            promote.clone(),
        ),
        (
            "a one-line head commit says it",
            Some("hosted"),
            tested,
            "Partial work: tests could not run",
            newer.clone(),
            (
                "continue",
                said(
                    "head commit",
                    "partial work",
                    ", so continuation round 2 of 2",
                ),
            ),
        ),
        (
            "a reset after a finishing round",
            Some("hosted"),
            untested,
            tested,
            reset_after.clone(),
            promote.clone(),
        ),
        (
            "a fix round after that reset",
            Some("hosted"),
            untested,
            "Fix clippy lint",
            json!({"rounds": 1, "continued_before": true, "sha": "older"}),
            promote.clone(),
        ),
        (
            "a reset after a round left it untested",
            Some("hosted"),
            tested,
            unrun,
            reset_after,
            (
                "continue",
                said(
                    "head commit",
                    "could not run",
                    ", so continuation round 1 of 2",
                ),
            ),
        ),
        (
            "a reset before any round",
            Some("hosted"),
            untested,
            tested,
            reset_before,
            (
                "continue",
                said(
                    "description",
                    "incomplete",
                    ", so continuation round 1 of 2",
                ),
            ),
        ),
        (
            "tested",
            Some("hosted"),
            tested,
            tested,
            json!({"rounds": 0}),
            promote.clone(),
        ),
        (
            "untested",
            Some("devspace-rhel10-64"),
            untested,
            tested,
            json!({"rounds": 0}),
            (
                "continue",
                said(
                    "description",
                    "incomplete",
                    ", so continuation round 1 of 2",
                ),
            ),
        ),
        (
            "a round finished it",
            Some("hosted"),
            untested,
            tested,
            newer.clone(),
            promote.clone(),
        ),
        (
            "a rebase after a finishing round",
            Some("hosted"),
            untested,
            tested,
            json!({"rounds": 0, "continued": 1, "rebased": 1, "rebasing": true, "sha": "older"}),
            promote.clone(),
        ),
        (
            "a fix round alone",
            Some("hosted"),
            untested,
            "Fix clippy lint",
            json!({"rounds": 1, "sha": "older"}),
            (
                "continue",
                said(
                    "description",
                    "incomplete",
                    ", so continuation round 1 of 2",
                ),
            ),
        ),
        (
            "a round left it untested",
            Some("hosted"),
            tested,
            unrun,
            newer.clone(),
            (
                "continue",
                said(
                    "head commit",
                    "could not run",
                    ", so continuation round 2 of 2",
                ),
            ),
        ),
        (
            "the rounds are used",
            Some("hosted"),
            tested,
            unrun,
            json!({"rounds": 0, "continued": 2, "continuing": true, "sha": "older"}),
            (
                "needs-human",
                said(
                    "head commit",
                    "could not run",
                    "; 2 of 2 continuation rounds used",
                ),
            ),
        ),
    ] {
        let mut p = pull("pull-470", json!({"isDraft": true, "body": body}));
        p["commits"]["nodes"][0]["commit"]["message"] = message.into();
        let mut cfg = config();
        cfg.policy.no_merge = vec![REPO.to_owned()];
        cfg.policy.continuation.untested = runner.map(str::to_owned);
        let got = decide(
            &cfg,
            &p,
            &classify_checks(&p, &required()),
            &marker(state),
            (None, None),
            &Outages::Off,
            now(),
        );
        assert_eq!((got.action, got.reason), (want.0, want.1), "{name}");
    }
    // A reset keeps only that a continuation ran, as written and read back.
    for (state, want) in [
        (
            json!({"rounds": 1, "continued": 2, "sha": "older"}),
            json!({"rounds": 0, "continued_before": true}),
        ),
        (
            json!({"stopped": true, "rounds": 2, "sha": "older"}),
            json!({"rounds": 0}),
        ),
    ] {
        let read = marker(state.clone());
        let reset = read.reset();
        assert_eq!(reset.state(), want);
        assert_eq!(marker(want.clone()).state(), want);
        // So does every other path that starts the counts again.
        let stopped = Marker {
            stopped: true,
            ..read.clone()
        };
        let planned = planned_round(&stopped, &[], &config(), "newer").unwrap();
        let granted = recovery::granted(&read);
        for kept in [planned, granted] {
            assert_eq!(kept.continued_before, reset.continued_before, "{state}");
            assert_eq!((kept.rounds, kept.continued), (0, 0), "{state}");
        }
    }
    // Off, it is listed as an untested wait on the operator, unlabelled
    // and not continued.
    let mut fake = github();
    fake.pulls.insert(
        470,
        pull("pull-470", json!({"isDraft": true, "body": untested})),
    );
    let mut cfg = config();
    cfg.policy.no_merge = vec![REPO.to_owned()];
    let dispatcher = Fake::default();
    let outcome = run(
        &fake,
        &fake,
        &cfg,
        State::default(),
        &[],
        &[REPO.into()],
        applying(&dispatcher),
        now(),
    )
    .unwrap();
    assert_eq!(outcome.errors, 0, "{:?}", outcome.lines);
    let kinds: Vec<_> = outcome.waits.iter().map(|w| w.kind).collect();
    assert_eq!(kinds, ["untested"], "{:?}", outcome.lines);
    assert!(fake.writes.borrow().is_empty());
    assert!(dispatcher.writes.borrow().is_empty());

    // Its round is dispatched on the named runner, with the synthetic
    // checkpoint's notes; a checkpoint draft's keeps the default runner.
    // An invalid runner name is refused.
    for (body, runner, reason, line) in [
        (
            untested.to_owned(),
            json!("devspace-rhel10-64"),
            "reason: untested",
            "an untested midstream draft",
        ),
        (
            checkpointed("budget"),
            Value::Null,
            "reason: budget",
            "its checkpoint says budget",
        ),
    ] {
        let mut fake = github();
        fake.pulls.insert(
            470,
            pull("pull-470", json!({"isDraft": true, "body": body})),
        );
        let dispatcher = Fake::default();
        dispatcher.answers.borrow_mut().insert(
            DISPATCHES.into(),
            vec![(200, json!({"workflow_run_id": 1234}))],
        );
        let mut cfg = config();
        cfg.policy.no_merge = vec![REPO.to_owned()];
        cfg.policy.continuation =
            Continuation::from_json(Some(&json!({"untested": "devspace-rhel10-64"}))).unwrap();
        let outcome = run(
            &fake,
            &fake,
            &cfg,
            State::default(),
            &[],
            &[REPO.into()],
            applying(&dispatcher),
            now(),
        )
        .unwrap();
        assert_eq!(outcome.errors, 0, "{:?}", outcome.lines);
        let writes = dispatcher.writes.borrow();
        let inputs = &writes
            .first()
            .unwrap_or_else(|| panic!("no dispatch: {:?}", outcome.lines))
            .1["inputs"];
        assert_eq!(inputs["runner"], runner, "{reason}");
        let task = inputs["task"].as_str().unwrap();
        assert!(task.contains(reason), "{task}");
        assert!(
            outcome.lines.iter().any(|l| l.contains(line)),
            "{:?}",
            outcome.lines
        );
    }
    for bad in [json!("../devspace"), json!(""), json!(true)] {
        assert!(Continuation::from_json(Some(&json!({"untested": bad}))).is_err());
    }
}

/// With `quietWaits`, a midstream draft unchanged in its listing since
/// the read that left it waiting for promotion is decided again from the
/// listing alone, as before, without reading it whole (agent-board#1022),
/// whether the REST listing or `actionFirst`'s lists it. A changed
/// listing, a stale read, or the option off, reads it whole.
#[test]
fn an_unchanged_midstream_draft_is_not_read_again() {
    const UPDATED: &str = "2026-10-12T00:00:00Z";
    let pulls = format!("repos/{REPO}/pulls?state=open&per_page=100");
    let fake = |updated: &str| {
        let mut fake = github();
        let draft = pull("pull-470", json!({"isDraft": true}));
        let head = draft["headRefOid"].clone();
        fake.pulls.insert(470, draft);
        fake.pulls.get_mut(&470).unwrap()["updatedAt"] = updated.into();
        let listed = json!([{"number": 470, "user": {"login": BOT}, "head": {"sha": head},
                "updated_at": updated}]);
        fake.page(&pulls, None, None, listed);
        let approved = json!({"incomplete_results": false, "total_count": 0, "items": []});
        fake.page(
            &action_first::approved_path(&config()),
            None,
            None,
            approved,
        );
        fake
    };
    let head = fake(UPDATED).pulls[&470]["headRefOid"]
        .as_str()
        .unwrap()
        .to_owned();
    let waiting = format!("{REPO}#470 {} wait: {PROMOTE_WAIT}", short(&head));
    let dispatcher = Fake::default();
    for action_first in [false, true] {
        let mut cfg = config();
        cfg.policy.no_merge = vec![REPO.to_owned()];
        cfg.policy.quiet_waits = true;
        cfg.policy.action_first = action_first;
        let first = run(
            &fake(UPDATED),
            &fake(UPDATED),
            &cfg,
            State::default(),
            &[],
            &[REPO.into()],
            applying(&dispatcher),
            now(),
        )
        .unwrap();
        assert!(first.lines.contains(&waiting), "{:?}", first.lines);
        let state = State::from_json(&first.state.to_json()).unwrap();
        assert_eq!(
            state.quiet_waits.keys().collect::<Vec<_>>(),
            [&quiet::key(REPO, 470)],
            "actionFirst {action_first}"
        );
        for (name, quiet_waits, updated, later, replayed) in [
            ("unchanged", true, UPDATED, 30, true),
            ("commented on", true, "2026-10-12T01:00:00Z", 30, false),
            ("read five hours ago", true, UPDATED, 300, false),
            ("option off", false, UPDATED, 30, false),
        ] {
            let name = format!("{name}, actionFirst {action_first}");
            cfg.policy.quiet_waits = quiet_waits;
            let fake = fake(updated);
            let second = run(
                &fake,
                &fake,
                &cfg,
                state.clone(),
                &[],
                &[REPO.into()],
                applying(&dispatcher),
                now() + time::Duration::minutes(later),
            )
            .unwrap();
            assert_eq!(
                *fake.pull_reads.borrow() == 0,
                replayed,
                "{name}: {:?}",
                second.lines
            );
            assert_eq!(second.errors, 0, "{name}: {:?}", second.lines);
            assert!(
                second.lines.contains(&waiting),
                "{name}: {:?}",
                second.lines
            );
            // As a whole read decides it.
            assert_eq!(second.waits, first.waits, "{name}");
            assert_eq!(second.steps, first.steps, "{name}");
            assert_eq!(second.in_flight, first.in_flight, "{name}");
            let kinds: Vec<_> = second.waits.iter().map(|w| w.kind).collect();
            assert_eq!(kinds, ["promote"], "{name}");
            assert_eq!(
                second
                    .state
                    .quiet_waits
                    .contains_key(&quiet::key(REPO, 470)),
                quiet_waits,
                "{name}"
            );
            assert_eq!(
                second
                    .lines
                    .iter()
                    .any(|l| l.starts_with("pull requests: quietWaits decided 1 ")),
                replayed,
                "{name}"
            );
        }
    }
    assert!(dispatcher.writes.borrow().is_empty());
}

/// With the pass's `changeSweepHours`, a repository the changes diff
/// covers is walked only where the diff lists a pull request: the rest
/// are left unread and counted, and its walk still ends. A repository
/// the diff does not cover is walked whole.
#[test]
fn a_narrowed_walk_reads_only_the_changed() {
    let pulls = format!("repos/{REPO}/pulls?state=open&per_page=100");
    let listed: Vec<Value> = [470, 471]
        .iter()
        .map(|n| json!({"number": n, "user": {"login": BOT}, "head": {"sha": "abc"}}))
        .collect();
    let dispatcher = Fake::default();
    let lower = REPO.to_ascii_lowercase();
    for (name, changed, visited, unchanged) in [
        ("not narrowed", None, vec![470, 471], None),
        (
            "other repository",
            Some(("o/other", vec![470])),
            vec![470, 471],
            None,
        ),
        (
            "one changed",
            Some((lower.as_str(), vec![470])),
            vec![470],
            Some(1),
        ),
        (
            "none changed",
            Some((lower.as_str(), vec![9])),
            vec![],
            Some(2),
        ),
    ] {
        let mut fake = github();
        for n in [470, 471] {
            let mut p = pull("pull-470", json!({}));
            p["number"] = n.into();
            fake.pulls.insert(n, p);
        }
        fake.page(&pulls, None, None, json!(listed));
        let mut cfg = config();
        if let Some((repo, numbers)) = changed {
            let numbers = numbers.into_iter().collect();
            cfg.policy.changed = [(repo.to_owned(), numbers)].into();
        }
        let outcome = run(
            &fake,
            &fake,
            &cfg,
            State::default(),
            &[],
            &[REPO.into()],
            applying(&dispatcher),
            now(),
        )
        .unwrap();
        // Decided, or failed for want of a fixture: visited either way.
        let decided: Vec<u64> = [470, 471]
            .into_iter()
            .filter(|n| {
                let at = format!("{REPO}#{n} ");
                outcome.lines.iter().any(|l| l.starts_with(&at))
            })
            .collect();
        assert_eq!(decided, visited, "{name}: {:?}", outcome.lines);
        assert_eq!(
            outcome.undecided.is_empty(),
            !visited.contains(&471),
            "{name}"
        );
        let expected: BTreeMap<String, usize> =
            unchanged.map(|n| (lower.clone(), n)).into_iter().collect();
        assert_eq!(outcome.unchanged, expected, "{name}");
        let line = unchanged.map(|n| {
                format!(
                    "pull requests: changeSweepHours left {n} pull request(s) the changes diff did not list unvisited"
                )
            });
        assert_eq!(
            outcome
                .lines
                .iter()
                .find(|l| l.contains("changeSweepHours")),
            line.as_ref(),
            "{name}"
        );
    }
}

#[test]
fn a_direct_merge_waits_for_every_check_and_a_queue_for_the_required() {
    // `docs` is not required on main; only `ci` is.
    for (queue, docs, merged) in [
        (false, json!({"conclusion": "SUCCESS"}), true),
        (false, json!({"conclusion": "SKIPPED"}), true),
        (false, json!({"conclusion": "NEUTRAL"}), true),
        (false, json!({"conclusion": "FAILURE"}), false),
        (false, json!({"conclusion": "TIMED_OUT"}), false),
        (false, json!({"conclusion": "CANCELLED"}), false),
        (false, json!({"conclusion": "ACTION_REQUIRED"}), false),
        (
            false,
            json!({"status": "IN_PROGRESS", "conclusion": null}),
            false,
        ),
        // A check run named `review` is not the review status.
        (
            false,
            json!({"name": "review", "conclusion": "FAILURE"}),
            false,
        ),
        (
            false,
            json!({"name": "review", "status": "IN_PROGRESS", "conclusion": null}),
            false,
        ),
        (true, json!({"conclusion": "FAILURE"}), true),
    ] {
        let mut fake = github();
        if queue {
            fake.rest
                .get_mut(&format!("{API_ROOT}repos/{REPO}/rules/branches/main"))
                .unwrap()
                .3
                .as_array_mut()
                .unwrap()
                .push(json!({"type": "merge_queue"}));
        } else {
            fake.page(
                &format!("repos/{REPO}"),
                None,
                None,
                json!({"allow_rebase_merge": true}),
            );
        }
        fake.pulls.insert(
            470,
            pull("pull-470", json!({"contexts": {"docs": docs.clone()}})),
        );
        let outcome = applied(&fake, &Fake::default());
        let writes = fake.writes.borrow();
        let merging = writes
            .iter()
            .any(|(query, _)| *query == ENQUEUE || query.contains("mergeMethod"));
        assert_eq!(merging, merged, "{queue} {docs}: {:?}", outcome.lines);
        if !merged {
            let name = docs["name"].as_str().unwrap_or("docs");
            assert!(
                outcome.lines.iter().any(|l| l.contains(name)),
                "{docs}: {:?}",
                outcome.lines
            );
        }
    }
}

#[test]
fn unfollowed_authors_are_skips_and_bad_repositories_do_not_block_others() {
    // The list names an app `name[bot]`, GraphQL `name` with its type.
    let user = |login: &str| json!({"__typename": "User", "login": login});
    for (listed_author, queried_author, followed) in [
        ("stranger", user("stranger"), false),
        (BOT, user("stranger"), false),
        (BOT, json!({"__typename": "Bot", "login": BOT}), false),
        ("updater[bot]", user("stranger"), false),
        ("updater[bot]", user("updater"), false),
        (
            "updater[bot]",
            json!({"__typename": "Bot", "login": "updater"}),
            true,
        ),
    ] {
        for bad_repository in [false, true] {
            let mut fake = github();
            fake.page(
                &format!("repos/{REPO}/pulls?state=open&per_page=100"),
                None,
                None,
                json!([
                    {"number": 469, "user": {"login": listed_author}},
                    {"number": 470, "user": {"login": BOT}}
                ]),
            );
            let mut p = pull("pull-470", json!({}));
            p["author"] = queried_author.clone();
            p["reviews"]["nodes"] =
                json!([review("APPROVED", user("cgwalters"), HEAD, "approved")]);
            fake.pulls.insert(469, p);
            fake.page(
                &format!("repos/{REPO}/issues/469/comments?per_page=100"),
                None,
                None,
                json!([]),
            );
            let mut cfg = config();
            cfg.policy = PollPolicy::from_json(&json!({"mergeAuthors": ["updater[bot]"]})).unwrap();
            let mut follow = vec![REPO.into()];
            if bad_repository {
                // Sorts before the healthy repository; no response is provided.
                follow.push("a/missing".into());
            }
            let dispatcher = Fake::default();
            let outcome = run(
                &fake,
                &fake,
                &cfg,
                State::default(),
                &[],
                &follow,
                applying(&dispatcher),
                now(),
            )
            .unwrap();
            assert_eq!(
                outcome.errors,
                if bad_repository { 2 } else { 0 },
                "{:?}",
                outcome.lines
            );
            assert_eq!(
                outcome
                    .lines
                    .iter()
                    .any(|l| l == &format!("{REPO}#469 skip: pull request author is not followed")),
                !followed,
                "{queried_author}: {:?}",
                outcome.lines
            );
            for number in [469, 470].into_iter().filter(|&n| followed || n == 470) {
                assert!(
                    outcome
                        .lines
                        .iter()
                        .any(|l| l.contains(&format!("#{number} ")) && l.contains("merge:")),
                    "{queried_author}: {:?}",
                    outcome.lines
                );
            }
            assert_eq!(fake.writes.borrow().len(), 1 + usize::from(followed));
            assert!(
                fake.writes
                    .borrow()
                    .iter()
                    .all(|(q, _)| q.contains("mergePullRequest"))
            );
            assert!(dispatcher.writes.borrow().is_empty());
        }
    }
}

#[test]
fn merge_only_authors_cannot_dispatch_or_stop_even_with_harness_branches() {
    for (change, approval, expected) in [
        (json!({}), "APPROVED", "merge"),
        (json!({}), "COMMENTED", "wait"),
        (json!({}), "CHANGES_REQUESTED", "skip"),
        (json!({"isDraft": true}), "APPROVED", "skip"),
        (
            json!({"isDraft": true, "body": checkpointed("budget")}),
            "APPROVED",
            "skip",
        ),
        (json!({"mergeable": "CONFLICTING"}), "APPROVED", "skip"),
        (json!({"title": "Agent run 123"}), "APPROVED", "skip"),
        (
            json!({"contexts": {"ci": {"conclusion": "FAILURE"}}}),
            "APPROVED",
            "skip",
        ),
        (
            json!({"contexts": {"ci": {"status": "IN_PROGRESS"}}}),
            "APPROVED",
            "wait",
        ),
        (
            json!({"mergeQueueEntry": {"state": "QUEUED"}}),
            "APPROVED",
            "skip",
        ),
        (
            json!({"autoMergeRequest": {"enabledAt": "now"}}),
            "APPROVED",
            "skip",
        ),
        (
            json!({"mergeQueueEntry": {"state": "QUEUED"}, "reviewRequests": {"nodes": [{"requestedReviewer": {"login": "cgwalters"}}], "pageInfo": {"hasNextPage": false}}}),
            "APPROVED",
            "skip",
        ),
        (
            json!({"autoMergeRequest": {"enabledAt": "now"}, "reviewRequests": {"nodes": [{"requestedReviewer": {"login": "cgwalters"}}], "pageInfo": {"hasNextPage": false}}}),
            "APPROVED",
            "skip",
        ),
        (
            json!({"mergeQueueEntry": {"state": "QUEUED"}, "reviewRequests": null}),
            "APPROVED",
            "skip",
        ),
        (
            json!({"autoMergeRequest": {"enabledAt": "now"}, "reviewRequests": {"nodes": [], "pageInfo": {"hasNextPage": true}}}),
            "APPROVED",
            "skip",
        ),
    ] {
        let mut fake = github();
        let mut p = pull("pull-470", change);
        // As GraphQL names the app the list calls `updater[bot]`.
        p["author"] = json!({"__typename": "Bot", "login": "updater"});
        p["reviews"]["nodes"] = json!([review(
            approval,
            json!({"__typename": "User", "login": "cgwalters"}),
            HEAD,
            "approved"
        )]);
        fake.pulls.insert(470, p);
        fake.page(
            &format!("repos/{REPO}/pulls?state=open&per_page=100"),
            None,
            None,
            json!([{"number": 470, "user": {"login": "updater[bot]"}}]),
        );
        fake.rest
            .retain(|url, _| !url.contains("/comments") && !url.contains("/actions/runs/"));
        let mut cfg = config();
        cfg.policy = PollPolicy::from_json(&json!({"mergeAuthors": ["updater[bot]"]})).unwrap();
        cfg.policy.assign_holds = true;
        let dispatcher = Fake::default();
        let outcome = run(
            &fake,
            &fake,
            &cfg,
            State::default(),
            &[],
            &[REPO.into()],
            applying(&dispatcher),
            now(),
        )
        .unwrap();
        assert_eq!(outcome.errors, 0, "{:?}", outcome.lines);
        assert!(
            outcome
                .lines
                .last()
                .unwrap()
                .contains(&format!(" {expected}:")),
            "{:?}",
            outcome.lines
        );
        assert_eq!(outcome.in_flight, 0);
        if !fake.pulls[&470]["mergeQueueEntry"].is_null()
            || !fake.pulls[&470]["autoMergeRequest"].is_null()
        {
            assert!(outcome.waits.is_empty(), "{:?}", outcome.waits);
        }
        assert_eq!(fake.writes.borrow().len(), usize::from(expected == "merge"));
        assert!(dispatcher.writes.borrow().is_empty());
        assert!(
            fake.writes
                .borrow()
                .iter()
                .all(|(q, _)| q.starts_with("mutation") && q.contains("mergePullRequest"))
        );
        cfg.policy.merge_authors.clear();
        assert!(
            run(
                &fake,
                &fake,
                &cfg,
                State::default(),
                &[],
                &[REPO.into()],
                applying(&dispatcher),
                now()
            )
            .unwrap()
            .lines
            .iter()
            .any(|l| l.contains("#470 skip: pull request author is not followed"))
        );
    }
}

#[test]
fn toil_pool_is_opt_in_and_the_next_round_uses_the_first_normal_pool() {
    for (toil_pool, conflict_pool, change, marker, expected) in [
        (
            "",
            "",
            json!({"mergeable": "CONFLICTING"}),
            json!({"rounds": 0}),
            "claude",
        ),
        (
            "small",
            "",
            json!({"mergeable": "CONFLICTING"}),
            json!({"rounds": 0}),
            "small",
        ),
        (
            "small",
            "",
            json!({"contexts": {"ci": {"conclusion": "FAILURE"}}}),
            json!({"rounds": 0}),
            "claude",
        ),
        (
            "small",
            "",
            json!({"mergeable": "CONFLICTING"}),
            json!({"rounds": 1, "pool": "small", "sha": "old"}),
            "claude",
        ),
        (
            "small",
            "",
            json!({"mergeable": "CONFLICTING"}),
            json!({"rounds": 1, "pool": "claude", "sha": "old"}),
            "openai",
        ),
        (
            "small",
            "rebaser",
            json!({"mergeable": "CONFLICTING"}),
            json!({"rounds": 0}),
            "rebaser",
        ),
        (
            "",
            "rebaser",
            json!({"mergeable": "CONFLICTING"}),
            json!({"rounds": 0}),
            "rebaser",
        ),
        (
            "small",
            "rebaser",
            json!({"mergeable": "CONFLICTING", "contexts": {"ci": {"conclusion": "FAILURE"}}}),
            json!({"rounds": 0}),
            "claude",
        ),
        (
            "small",
            "rebaser",
            json!({"mergeable": "CONFLICTING"}),
            json!({"rounds": 1, "pool": "rebaser", "sha": "old"}),
            "claude",
        ),
        (
            "small",
            "rebaser",
            json!({"mergeable": "CONFLICTING"}),
            json!({"rounds": 1, "pool": "small", "sha": "old"}),
            "claude",
        ),
    ] {
        let mut fake = github();
        fake.pulls.insert(470, pull("pull-470", change));
        fake.page(
            &format!("repos/{REPO}/issues/470/comments?per_page=100"),
            None,
            None,
            json!([{"id": 5, "user": {"login": BOT}, "body": marker_body(&marker, "old")} ]),
        );
        let mut cfg = config();
        cfg.policy.toil_fix_pool = toil_pool.into();
        cfg.policy.conflict_fix_pool = conflict_pool.into();
        let dispatcher = Fake::default();
        let outcome = run(
            &fake,
            &fake,
            &cfg,
            State::default(),
            &[],
            &[REPO.into()],
            applying(&dispatcher),
            now(),
        )
        .unwrap();
        assert_eq!(outcome.errors, 0, "{:?}", outcome.lines);
        assert_eq!(dispatcher.writes.borrow()[0].1["inputs"]["pool"], expected);
        assert!(fake.writes.borrow().iter().any(|(_, body)| {
            body["body"]
                .as_str()
                .is_some_and(|s| s.contains(&format!("\"pool\":\"{expected}\"")))
        }));
    }
}

#[test]
fn known_flake_waits_for_merged_fix_then_requeues_once() {
    const JOB: &str = "job rust failed at step Run cargo test";
    for (name, fix, consumed, removal, expected) in [
        (
            "merged",
            json!({"merged":true,"merged_at":"2026-10-12T01:45:00Z","base":{"ref":"main"}}),
            false,
            "failed_checks",
            "merge",
        ),
        (
            "pending",
            json!({"merged":false,"state":"open"}),
            false,
            "failed_checks",
            "wait",
        ),
        (
            "old fix",
            json!({"merged":true,"merged_at":"2026-10-12T01:00:00Z","base":{"ref":"main"}}),
            false,
            "failed_checks",
            "fix",
        ),
        (
            "wrong base",
            json!({"merged":true,"merged_at":"2026-10-12T01:45:00Z","base":{"ref":"other"}}),
            false,
            "failed_checks",
            "fix",
        ),
        ("already recovered", json!({}), true, "failed_checks", "fix"),
        // The recorded failures fill their bound, so a failed job may
        // have been cut from them: not known to be the flake.
        (
            "truncated",
            json!({"merged":true,"merged_at":"2026-10-12T01:45:00Z","base":{"ref":"main"}}),
            false,
            "failed_checks",
            "fix",
        ),
        (
            "human removal",
            json!({}),
            false,
            "manually_removed",
            "needs-human",
        ),
        (
            "human removal unfinished",
            json!({}),
            false,
            "manually_removed",
            "needs-human",
        ),
    ] {
        let mut fake = github();
        fake.rest
            .get_mut(&format!("{API_ROOT}repos/{REPO}/rules/branches/main"))
            .unwrap()
            .3
            .as_array_mut()
            .unwrap()
            .push(json!({"type":"merge_queue"}));
        let id = if removal == "manually_removed" {
            "R2"
        } else {
            "R1"
        };
        let mut edit = json!({"timelineItems":{"nodes":[{"id":id,"reason":removal,"createdAt":"2026-10-12T01:30:00Z"}]}});
        if name == "human removal unfinished" {
            edit["title"] = "Agent run 123".into();
        }
        fake.pulls.insert(470, pull("pull-470", edit));
        // Every job named is declared, as the marker would read.
        let jobs = match name {
            "truncated" => (0..QUEUE_JOBS_LIMIT)
                .map(|n| format!("{JOB} {n}"))
                .collect::<Vec<_>>(),
            _ => vec![JOB.into()],
        };
        let state = json!({"rounds":0,"queue":{"head":HEAD,"seen":"R1","tries":3,"jobs":jobs,"failed":format!("merge queue {}", jobs[0]),"since":"2026-10-12T01:30:00Z","flake_retried":consumed,"queued":HEAD}});
        fake.page(
            &format!("repos/{REPO}/issues/470/comments?per_page=100"),
            None,
            None,
            json!([{"id":5,"user":{"login":BOT},"body":marker_body(&state,"queue")} ]),
        );
        fake.page(&format!("repos/{REPO}/pulls/99"), None, None, fix);
        let mut cfg = config();
        cfg.policy.merge_queue = Some(3);
        cfg.policy.unstall = true;
        cfg.policy.fixed_flakes = vec![FlakeFix {
            repository: REPO.into(),
            number: 99,
            jobs: jobs.clone(),
        }];
        let dispatcher = Fake::default();
        let out = run(
            &fake,
            &fake,
            &cfg,
            State::default(),
            &[],
            &[REPO.into()],
            applying(&dispatcher),
            now(),
        )
        .unwrap();
        assert_eq!(out.errors, 0, "{name}: {:?}", out.lines);
        if removal == "manually_removed" {
            assert!(dispatcher.writes.borrow().is_empty(), "{name}");
        }
        assert!(
            out.steps.iter().any(|s| s.action == expected),
            "{name}: {:?}",
            out.steps
        );
        let enqueued = fake
            .writes
            .borrow()
            .iter()
            .any(|(url, _)| url.contains("enqueuePullRequest"));
        assert_eq!(
            enqueued,
            expected == "merge",
            "{name}: {:?}",
            fake.writes.borrow()
        );
        if enqueued {
            assert!(
                fake.writes
                    .borrow()
                    .iter()
                    .filter_map(|(_, b)| parse_marker(MARKER, b["body"].as_str()?))
                    .any(|m| m["queue"]["flake_retried"] == true)
            );
        }
    }
}

#[test]
fn unstall_dispatches_unfinished_work_and_no_head_rebases() {
    let conflicting = json!({"mergeable":"CONFLICTING"});
    let placeholder = json!({"title":"Agent run 123"});
    // The placeholder at an older head, then the head its continuation
    // pushed, whose commit says what the whole pull request does,
    // approved and green.
    let at_head = |head: &str, message: &str| {
        let mut commits = pull("pull-470", json!({}))["commits"].clone();
        commits["nodes"][0]["commit"]["oid"] = head.into();
        commits["nodes"][0]["commit"]["message"] = message.into();
        json!({"title": "Agent run 123", "headRefOid": head, "commits": commits})
    };
    let unfinished = at_head(&"1".repeat(40), "wip");
    let finished = at_head(
        HEAD,
        "docs: Explain the exemption\n\nThe review relies on it.\n",
    );
    // Each case is passes in turn, each reading the marker the pass before
    // it wrote: the pull request as that pass reads it, the step it takes,
    // and the count its marker records (a retitle writes the title, not
    // a marker, and ends the case).
    for (name, start, rebases, passes) in [
        (
            "placeholder",
            json!({}),
            2,
            vec![(placeholder, "continue", ("continued", 1))],
        ),
        (
            "partial",
            json!({}),
            2,
            vec![(
                json!({"title":"[partial: timeout] first half"}),
                "continue",
                ("continued", 1),
            )],
        ),
        // A missing head retries only within the rebase budget, never as
        // a review fix, including when the configured cap is just one.
        (
            "no-head rebase retried then escalated",
            json!({"rebased":1,"rebasing":true,"sha":HEAD,"run":7}),
            2,
            vec![
                (conflicting.clone(), "rebase", ("rebased", 2)),
                (conflicting.clone(), "needs-human", ("rounds", 0)),
            ],
        ),
        (
            "no-head rebase stops at cap one",
            json!({"rebased":1,"rebasing":true,"sha":HEAD,"run":7}),
            1,
            vec![(conflicting, "needs-human", ("rounds", 0))],
        ),
        // A continuation, then its finished head retitled from its commit.
        (
            "continued to its retitle",
            json!({}),
            2,
            vec![
                (unfinished, "continue", ("continued", 1)),
                (finished, "retitle", ("", 0)),
            ],
        ),
    ] {
        let mut state = start;
        state["rounds"] = state["rounds"].as_u64().unwrap_or(0).into();
        for (pass, (edit, action, (key, count))) in passes.into_iter().enumerate() {
            let name = format!("{name}, pass {}", pass + 1);
            let at = now() + time::Duration::hours(pass as i64);
            let mut fake = github();
            fake.pulls.insert(470, pull("pull-470", edit.clone()));
            fake.page(
                &format!("repos/{REPO}/issues/470/comments?per_page=100"),
                None,
                None,
                json!([{"id":5,"user":{"login":BOT},"body":marker_body(&state,"old")} ]),
            );
            // The run the marker names ended, well past the grace for its
            // push to show, without pushing.
            let run_id = state["run"].as_u64().unwrap_or(7);
            fake.page(
                &format!("repos/cgwalters-forge/tracker/actions/runs/{run_id}"),
                None,
                None,
                json!({"status":"completed","conclusion":"success","run_attempt":1,
                        "updated_at":(at - time::Duration::hours(1)).format(&Rfc3339).unwrap()}),
            );
            let mut cfg = config();
            cfg.policy.unstall = true;
            cfg.policy.rebase_rounds = rebases;
            let dispatcher = Fake::default();
            dispatcher.answers.borrow_mut().insert(
                DISPATCHES.into(),
                vec![(200, json!({"workflow_run_id": run_id + 1}))],
            );
            let out = run(
                &fake,
                &fake,
                &cfg,
                State::default(),
                &[],
                &[REPO.into()],
                applying(&dispatcher),
                at,
            )
            .unwrap();
            assert_eq!(out.errors, 0, "{name}: {:?}", out.lines);
            assert!(
                out.steps.iter().any(|s| s.action == action && s.ran),
                "{name}: {:?}",
                out.steps
            );
            let writes = fake.writes.borrow();
            if action == "retitle" {
                assert!(dispatcher.writes.borrow().is_empty(), "{name}");
                assert!(
                    writes.iter().any(|(w, b)| w.starts_with("PATCH")
                        && w.ends_with("/pulls/470")
                        && b["title"] == "docs: Explain the exemption"),
                    "{name}: {writes:?}"
                );
                continue;
            }
            assert_eq!(
                dispatcher.writes.borrow().len(),
                usize::from(action != "needs-human"),
                "{name}"
            );
            state = writes
                .iter()
                .filter_map(|(_, b)| parse_marker(MARKER, b["body"].as_str()?))
                .next_back()
                .unwrap_or_else(|| panic!("{name}: no marker in {writes:?}"));
            assert_eq!(state[key], count, "{name}: {state}");
            if action == "needs-human" {
                assert_eq!(state["stopped"], true, "{name}: {state}");
            } else {
                assert_eq!(state["run"], run_id + 1, "{name}: {state}");
            }
        }
    }
}

#[test]
fn missing_data_holds_recorded_recovery_before_unstall() {
    // Recorded apply annotations from tracker runs 43244188959 (#906)
    // and 43158561643 (actions#231). Other facts are a synthetic poll clock.
    for (id, check) in [
        (43244188959_u64, 131282843024_u64),
        (43158561643, 130986454989),
    ] {
        for case in [
            "hold",
            "off",
            "wrong run",
            "wrong repository",
            "wrong event",
            "wrong branch",
            "wrong workflow",
            "wrong job",
            "wrong job run",
            "wrong attempt",
            "wrong check repository",
            "ordinary failure",
            "warning",
            "quoted",
            "success",
            "new head",
            "forged comment",
            "incomplete jobs",
            "incomplete annotations",
            "missing annotations",
            "released",
            "restart",
            "preview",
            "ready fix",
            "failed CI",
            "fix restart",
        ] {
            let mut fake = if case == "failed CI" {
                failed_check_github()
            } else {
                github()
            };
            let mut marker = json!({"rounds": 0, "continued": 1, "continuing": true, "pool": "openai", "sha": HEAD, "run": id, "at": "2026-10-12T01:00:00Z"});
            let mut run_data = json!({"id": id, "repository": {"full_name": "cgwalters-forge/tracker"}, "event": DISPATCH_EVENT, "head_branch": DISPATCH_REF, "path": ".github/workflows/dispatch.yml",
                    "status": "completed", "conclusion": "failure", "run_attempt": 1,
                    "created_at": "2026-10-12T01:00:00Z", "updated_at": "2026-10-12T01:30:00Z"});
            let mut job = json!({"name": "run / apply / apply", "run_id": id, "run_attempt": 1, "conclusion": "failure", "check_run_url": format!("{API_ROOT}repos/cgwalters-forge/tracker/check-runs/{check}")});
            let mut annotation =
                json!({"annotation_level": "failure", "message": MISSING_DATA_ANNOTATION});
            let mut author = BOT;
            match case {
                "wrong run" => run_data["id"] = json!(id + 1),
                "wrong repository" => run_data["repository"]["full_name"] = json!("other/repo"),
                "wrong event" => run_data["event"] = json!("pull_request"),
                "wrong branch" => run_data["head_branch"] = json!("bot/untrusted"),
                "wrong workflow" => run_data["path"] = json!(".github/workflows/other.yml"),
                "wrong job" => job["name"] = json!("run / agent / agent"),
                "wrong job run" => job["run_id"] = json!(id + 1),
                "wrong attempt" => job["run_attempt"] = json!(2),
                "wrong check repository" => {
                    job["check_run_url"] =
                        json!(format!("{API_ROOT}repos/other/repo/check-runs/{check}"))
                }
                "ordinary failure" => {
                    annotation["message"] = json!("Process completed with exit code 1.")
                }
                "warning" => annotation["annotation_level"] = json!("warning"),
                "quoted" => {
                    annotation["message"] = json!(format!("quoted: {MISSING_DATA_ANNOTATION}"))
                }
                "success" => run_data["conclusion"] = json!("success"),
                "new head" => marker["sha"] = json!("old"),
                "forged comment" => author = "visitor",
                "released" => {
                    marker["stopped"] = json!(true);
                    marker["missing_data_run"] = json!(id);
                }
                "ready fix" | "fix restart" => {
                    marker["continuing"] = json!(false);
                    marker["rounds"] = json!(1);
                }
                _ => {}
            }
            let mut p = pull(
                "pull-470",
                json!({"isDraft": case != "ready fix", "body": checkpointed("budget")}),
            );
            if case == "failed CI" {
                p["commits"] = fake.pulls[&470]["commits"].clone();
            }
            fake.pulls.insert(470, p);
            fake.page(
                &format!("repos/{REPO}/issues/470/comments?per_page=100"),
                None,
                None,
                json!([{"id": 5, "user": {"login": author}, "body": marker_body(&marker, "old")} ]),
            );
            fake.page(
                &format!("repos/cgwalters-forge/tracker/actions/runs/{id}"),
                None,
                None,
                run_data,
            );
            fake.page(&format!("repos/cgwalters-forge/tracker/actions/runs/{id}/attempts/1/jobs?per_page=100"), None, None,
                    json!({"total_count": if case == "incomplete jobs" { 2 } else { 1 }, "jobs": [job]}));
            let path = format!(
                "repos/cgwalters-forge/tracker/check-runs/{check}/annotations?per_page=100"
            );
            if case == "missing annotations" {
                fake.missing.push(format!("{API_ROOT}{path}"));
            } else {
                fake.page(&path, None, None, json!([annotation]));
                if case == "incomplete annotations" {
                    fake.rest.get_mut(&format!("{API_ROOT}{path}")).unwrap().2 =
                        Some("https://api.github.com/more".into());
                }
            }
            let mut cfg = config();
            cfg.policy.unstall = true;
            cfg.policy.reruns = true;
            cfg.policy.hold_missing_data = case != "off";
            cfg.policy.fix_caller_workflow = Some("dispatch.yml".into());
            cfg.policy.assign_holds = case == "ready fix";
            cfg.policy.stale_days = 1;
            let dispatcher = Fake::default();
            let out = run(
                &fake,
                &fake,
                &cfg,
                State::default(),
                &[],
                &[REPO.into()],
                if case == "preview" {
                    None
                } else {
                    applying(&dispatcher)
                },
                now(),
            )
            .unwrap();
            let held = matches!(
                case,
                "hold" | "restart" | "preview" | "ready fix" | "failed CI" | "fix restart"
            );
            let incomplete = matches!(
                case,
                "incomplete jobs" | "incomplete annotations" | "missing annotations"
            );
            assert_eq!(out.errors > 0, incomplete, "{case}: {:?}", out.lines);
            assert_eq!(
                out.lines
                    .iter()
                    .any(|l| l.contains("automatic recovery is held")),
                held,
                "{case}: {:?}",
                out.lines
            );
            if held || incomplete {
                assert!(dispatcher.writes.borrow().is_empty(), "{case}");
                assert!(
                    !fake
                        .writes
                        .borrow()
                        .iter()
                        .any(|(w, _)| w.ends_with("/rerun-failed-jobs")),
                    "{case}"
                );
            }
            if !held && !incomplete {
                assert!(
                    !dispatcher.writes.borrow().is_empty(),
                    "{case}: {:?}",
                    out.lines
                );
            }
            if case == "ready fix" {
                assert!(
                    fake.writes
                        .borrow()
                        .iter()
                        .any(|(_, b)| b["reviewers"] == json!([cfg.operator]))
                );
            }
            if held && !matches!(case, "preview" | "ready fix") {
                assert!(
                    fake.writes
                        .borrow()
                        .iter()
                        .any(|(_, b)| b["labels"] == json!([LABEL])),
                    "{:?}",
                    fake.writes.borrow()
                );
                // A cold restart reads the durable stop, not a disposable cache.
                let stop = fake
                    .writes
                    .borrow()
                    .iter()
                    .find_map(|(_, b)| {
                        b["body"]
                            .as_str()
                            .filter(|s| s.contains("\"stopped\":true"))
                            .map(str::to_owned)
                    })
                    .unwrap();
                fake.pulls.get_mut(&470).unwrap()["labels"] = json!({"nodes": [{"name": LABEL}]});
                fake.pulls.get_mut(&470).unwrap()["mergeable"] = json!(CONFLICTING);
                fake.page(
                        &format!("repos/{REPO}/issues/470/comments?per_page=100"),
                        None,
                        None,
                        json!([{"id": 6, "user": {"login": BOT}, "body": stop, "created_at": "2026-10-12T01:00:00Z"}]),
                    );
                fake.writes.borrow_mut().clear();
                assert_eq!(
                    find_marker(
                        &[json!({"id": 6, "user": {"login": BOT}, "body": stop})],
                        BOT
                    )
                    .missing_data_run,
                    Some(id)
                );
                let again = run(
                    &fake,
                    &fake,
                    &cfg,
                    State::default(),
                    &[],
                    &[REPO.into()],
                    applying(&dispatcher),
                    now() + time::Duration::days(5),
                )
                .unwrap();
                assert_eq!(again.errors, 0, "{:?}", again.lines);
                assert!(dispatcher.writes.borrow().is_empty());
                assert!(
                    fake.writes.borrow().is_empty(),
                    "{case}: {:?}",
                    fake.writes.borrow()
                );
            }
            if case == "off" {
                assert!(!dispatcher.writes.borrow().is_empty(), "{:?}", out.lines);
                assert!(
                    !fake
                        .sent
                        .borrow()
                        .iter()
                        .any(|(url, _)| url.contains("/attempts/"))
                );
                println!(
                    "tracker run {id}: off = recovery dispatched; on = needs-human, no dispatch"
                );
            }
        }
    }
}

#[test]
fn unstall_gives_a_held_draft_a_fresh_round_on_another_pool() {
    for (marker, expected) in [
        (
            json!({"rounds": 0, "continued": 2, "pool": "claude", "sha": "old"}),
            "openai",
        ),
        (
            json!({"rounds": 0, "continued": 2, "pool": "openai", "sha": "old"}),
            "claude",
        ),
        // A failed continuation, on its head, gets it as well.
        (
            json!({"rounds": 0, "continued": 1, "continuing": true, "pool": "openai", "sha": HEAD, "run": 7, "at": "2026-10-12T01:00:00Z"}),
            "claude",
        ),
    ] {
        let mut fake = github();
        fake.pulls.insert(
            470,
            pull(
                "pull-470",
                json!({"isDraft": true, "body": checkpointed("budget")}),
            ),
        );
        fake.page(
            &format!("repos/{REPO}/issues/470/comments?per_page=100"),
            None,
            None,
            json!([{"id": 5, "user": {"login": BOT}, "body": marker_body(&marker, "old")} ]),
        );
        fake.page(
            "repos/cgwalters-forge/tracker/actions/runs/7",
            None,
            None,
            json!({"status": "completed", "conclusion": "failure", "run_attempt": 1,
                    "created_at": "2026-10-12T01:00:00Z", "updated_at": "2026-10-12T01:30:00Z"}),
        );
        let mut cfg = config();
        cfg.policy.unstall = true;
        let dispatcher = Fake::default();
        let outcome = run(
            &fake,
            &fake,
            &cfg,
            State::default(),
            &[],
            &[REPO.into()],
            applying(&dispatcher),
            now(),
        )
        .unwrap();
        assert_eq!(outcome.errors, 0, "{:?}", outcome.lines);
        assert!(
                outcome
                    .lines
                    .iter()
                    .any(|l| l
                        .contains("so a fresh continuation round on another pool -> run started")),
                "{:?}",
                outcome.lines
            );
        assert_eq!(
            dispatcher.writes.borrow()[0].1["inputs"]["pool"],
            expected,
            "{marker}"
        );
        assert!(fake.writes.borrow().iter().any(|(_, body)| {
            body["body"].as_str().is_some_and(|s| {
                s.contains(&format!("\"pool\":\"{expected}\"")) && s.contains("\"continued\":3")
            })
        }));
    }
}

#[test]
fn pace_sends_a_fix_round_to_a_pool_with_room_and_holds_it_when_none_has() {
    // A pool `passed` hours into a week, having used `used` percent of it.
    let pool = |used: f64, passed: i64| {
        let resets = now() + time::Duration::hours(7 * 24 - passed);
        json!({"used_percent": used, "window_minutes": 7 * 24 * 60,
                "resets_at": resets.format(&Rfc3339).unwrap()})
    };
    let usage = |pools: Value| {
        let updated = (now() - time::Duration::minutes(1))
            .format(&Rfc3339)
            .unwrap();
        let snapshot = json!({"schema": "bot-usage/v1", "updated_at": updated, "pools": pools});
        json!([{"user": {"login": BOT}, "body": format!("<!-- bot-usage v1 -->\n```json\n{snapshot}\n```\n")}])
    };
    let both_held = "not started: every pool is held (claude until 2026-10-14T21:12Z, openai until 2026-10-13T14:40Z)";
    // `fixPools` naming the pools, or their tier (agent-board#228).
    let (named, tier) = (&["claude", "openai"][..], &["tier-1"][..]);
    let pools_file = json!({"claude": {"tier": 1}, "openai": {"tier": 1},
            "mistral": {"tier": 2}, "fable": {"tier": 1, "auto": false}});
    for (case, fix_pools, comments, (expected, shown)) in [
        (
            // Round 2 would be openai's turn.
            "an openai hold sends the round to claude",
            named,
            usage(json!({"claude": pool(40.0, 84), "openai": pool(26.0, 7)})),
            (Ok("claude"), "openai held until"),
        ),
        (
            // 21 Oct: claude over its pace but within its burst.
            "the snapshot's hold decides, not the margin",
            named,
            usage(json!({
                "claude": {"used_percent": 70, "allowed_percent": 26, "burst": 95, "hold": false},
                "openai": {"used_percent": 26, "allowed_percent": 18, "burst": 3, "hold": true,
                    "next_dispatch_at": "2026-10-22T00:33:00Z"},
            })),
            (Ok("claude"), "openai held until"),
        ),
        (
            "every pool held",
            named,
            usage(json!({"claude": pool(90.0, 84), "openai": pool(26.0, 7)})),
            (Err(both_held), ""),
        ),
        (
            "missing usage",
            named,
            json!([]),
            (
                Err("not started: there is no usage snapshot, so new runs wait"),
                "",
            ),
        ),
        (
            "a tier's first injected ticket wins despite unequal headroom",
            tier,
            usage(json!({"claude": pool(10.0, 84), "openai": pool(40.0, 84)})),
            (Ok("claude"), "openai normal 40% used of 50% allowed"),
        ),
        (
            "a tier's held pool sends the round to the other",
            tier,
            usage(json!({"claude": pool(90.0, 84), "openai": pool(10.0, 84)})),
            (Ok("openai"), "claude held until"),
        ),
        (
            "a tier with every pool held waits",
            tier,
            usage(json!({"claude": pool(90.0, 84), "openai": pool(26.0, 7)})),
            (Err(both_held), ""),
        ),
    ] {
        let mut fake = github();
        fake.pulls
            .insert(470, pull("pull-470", json!({"mergeable": "CONFLICTING"})));
        fake.page(
                &format!("repos/{REPO}/issues/470/comments?per_page=100"),
                None,
                None,
                json!([{"id": 5, "user": {"login": BOT}, "body": marker_body(&json!({"rounds": 1, "pool": "claude", "sha": "old"}), "old")}]),
            );
        fake.page(
            "repos/o/ops/issues/1/comments?per_page=100",
            None,
            None,
            comments,
        );
        let mut cfg = config();
        cfg.policy.pace = pace::Pace::from_json(Some(
            &json!({"repository": "o/ops", "issue": 1, "bot": BOT}),
        ))
        .unwrap();
        let fix_pools: Vec<String> = fix_pools.iter().map(|p| (*p).to_owned()).collect();
        cfg.policy
            .read_tiers(Some(&pools_file), &fix_pools)
            .unwrap();
        let dispatcher = Fake::default();
        let mut apply = applying(&dispatcher).unwrap();
        apply.pools = fix_pools;
        let outcome = crate::pool_choice::with_index(0, || {
            run(
                &fake,
                &fake,
                &cfg,
                State::default(),
                &[],
                &[REPO.into()],
                Some(apply),
                now(),
            )
        })
        .unwrap();
        assert_eq!(outcome.errors, 0, "{case}: {:?}", outcome.lines);
        let line = outcome.lines.last().unwrap();
        assert!(line.starts_with("pools: "), "{case}: {line}");
        // The line names the tier's pools, never the tier or a hand-dispatch pool.
        assert!(!line.contains("tier-") && !line.contains("fable"), "{line}");
        match expected {
            Ok(expected) => {
                assert_eq!(
                    dispatcher.writes.borrow()[0].1["inputs"]["pool"],
                    expected,
                    "{case}"
                );
                // The marker records the pool the run went to.
                assert!(fake.writes.borrow().iter().any(|(_, body)| {
                    body["body"]
                        .as_str()
                        .is_some_and(|s| s.contains(&format!("\"pool\":\"{expected}\"")))
                }));
                assert!(line.contains(shown), "{case}: {line}");
            }
            Err(why) => {
                // Nothing is claimed, so the next pass tries again.
                assert!(dispatcher.writes.borrow().is_empty(), "{case}");
                assert!(fake.writes.borrow().is_empty(), "{case}");
                assert!(
                    outcome.lines.iter().any(|l| l.ends_with(why)),
                    "{case}: {:?}",
                    outcome.lines
                );
            }
        }
    }
}

#[test]
fn fix_kind_pool_is_only_a_fallback_for_an_empty_round_list() {
    // Without pace, a tier's first pool in name order takes round 1.
    let tiers = json!({"small": {"tier": 2}, "large": {"tier": 2}, "fallback": {"tier": 1}});
    for (kind_pool, pools, expected) in [
        ("fallback", vec![], "fallback"),
        ("fallback", vec!["normal".into()], "normal"),
        ("tier-2", vec![], "large"),
        ("tier-2", vec!["tier-1".into()], "fallback"),
    ] {
        let mut fake = github();
        fake.pulls
            .insert(470, pull("pull-470", json!({"mergeable": "CONFLICTING"})));
        let mut cfg = config();
        cfg.policy.kind_pools.insert("fix".into(), kind_pool.into());
        cfg.policy.read_tiers(Some(&tiers), &pools).unwrap();
        let dispatcher = Fake::default();
        let mut apply = applying(&dispatcher).unwrap();
        apply.pools = pools;
        let outcome = run(
            &fake,
            &fake,
            &cfg,
            State::default(),
            &[],
            &[REPO.into()],
            Some(apply),
            now(),
        )
        .unwrap();
        assert_eq!(outcome.errors, 0, "{:?}", outcome.lines);
        assert_eq!(dispatcher.writes.borrow()[0].1["inputs"]["pool"], expected);
    }
}

#[test]
fn review_toil_selection_keeps_ambiguous_findings_on_normal_pools() {
    for (head_line, finding, toil) in [
        ("- **[nit] Commit message:** reword the subject", true),
        ("- **Formatting:** run rustfmt", true),
        ("- **[P2] Rebase:** refresh the branch", true),
        ("- **Commit message parser:** drops trailers", false),
        ("- **Formatting:** a security bug", false),
        ("- **[P1] Formatting:** fix it", false),
        ("- **Formatting:** important", false),
        ("- **Formatting `src.rs:12`:** fix it", false),
        ("- **Removing the PR title rule:** do this", false),
        (
            "- **Formatting:** fix it\nExtra prose about a defect",
            false,
        ),
        ("- **Formatting:** fix it\n  - nested finding", false),
        ("", false),
    ]
    .into_iter()
    .map(|(finding, toil)| (format!("Reviewed head `{HEAD}`."), finding, toil))
    .chain([
        (
            format!("Reviewed admitted head `{HEAD}` (diff against merge-base `abcdef0` on main)."),
            "- Formatting",
            true,
        ),
        (
            format!("Reviewed head: {HEAD} (merge-base abcdef0, refs/heads/main)"),
            "- Formatting",
            true,
        ),
        (
            format!("Reviewed head `{HEAD}` against merge base `abcdef0`."),
            "- Formatting",
            true,
        ),
        (
            format!("Reviewed head `{HEAD}`. Also fix a defect"),
            "- Formatting",
            false,
        ),
        (
            format!("Reviewed head `{HEAD}` (merge-base not-a-sha on main)"),
            "- Formatting",
            false,
        ),
    ]) {
        let mut fake = github();
        let mut p = pull("pull-470", json!({}));
        let body = format!("VERDICT: CHANGES\n{head_line}\n\n{finding}\nVerification: not run");
        p["reviews"]["nodes"] = json!([review(
            "CHANGES_REQUESTED",
            json!({"__typename": "User", "login": "cgwalters"}),
            HEAD,
            &body
        )]);
        fake.pulls.insert(470, p);
        let mut cfg = config();
        cfg.policy = PollPolicy::from_json(
                // A conflict pool leaves toil without a conflict where it was.
                &json!({"toilFixPool": "small", "conflictFixPool": "rebaser", "kindPools": {"triage": "small"}}),
            )
            .unwrap();
        let dispatcher = Fake::default();
        let outcome = run(
            &fake,
            &fake,
            &cfg,
            State::default(),
            &[],
            &[REPO.into()],
            applying(&dispatcher),
            now(),
        )
        .unwrap();
        assert_eq!(outcome.errors, 0, "{:?}", outcome.lines);
        assert_eq!(
            dispatcher.writes.borrow()[0].1["inputs"]["pool"],
            if toil { "small" } else { "claude" },
            "{head_line}: {finding}"
        );
    }
    let p = pull("pull-470", json!({}));
    for body in [
        "VERDICT: CHANGES\nReviewed head `old`.\n- Formatting".to_owned(),
        format!("VERDICT: CHANGES\nReviewed head `{HEAD}`.\n- Formatting\n[cut]"),
        "x".repeat(REVIEW_TEXT_LIMIT + 1),
    ] {
        assert!(!toil_only(
            &p,
            &Checks::default(),
            Some((Review::ChangesRequested, &body))
        ));
    }
    for value in [
        json!({"mergeAuthors": "not an array"}),
        json!({"toilFixPool": false}),
        json!({"conflictFixPool": 1}),
        json!({"kindPools": []}),
        json!({"diagnosticPool": ["large"]}),
        // A misspelt or miscased option is refused, not left off.
        json!({"operatorAnswer": true}),
        json!({"rebaseRound": 2}),
        json!({"statusReconcil": {"enabled": true}}),
        json!({"MergeQueue": {}}),
        json!([]),
    ] {
        assert!(PollPolicy::from_json(&value).is_err(), "{value}");
    }
    let every: serde_json::Map<String, Value> = POLL_OPTIONS
        .iter()
        .chain(CONFIG_KEYS)
        .chain(CALLER_CONFIG_KEYS)
        .map(|k| ((*k).to_owned(), Value::Null))
        .collect();
    assert!(check_config(&Value::Object(every)).is_ok());
}

/// An applying pass that has the state of an earlier one.
pub(super) fn applied_after(fake: &Fake, dispatcher: &Fake, state: State) -> Outcome {
    let follow = [REPO.to_owned()];
    run(
        fake,
        fake,
        &config(),
        state,
        &[],
        &follow,
        applying(dispatcher),
        now(),
    )
    .unwrap()
}

/// A write as the tables name it: the mutation, or the method and path.
pub(super) fn written(writes: &RefCell<Vec<(String, Value)>>) -> Vec<String> {
    writes
        .borrow()
        .iter()
        .map(|(what, _)| match what.split_once("{ ") {
            Some((_, rest)) if what.starts_with("mutation") => rest
                .split_once('(')
                .map_or(rest, |(name, _)| name)
                .to_owned(),
            _ => what.replace(API_ROOT, ""),
        })
        .collect()
}

pub(super) const DISPATCHES: &str = "https://api.github.com/repos/cgwalters-forge/tracker/actions/workflows/dispatch.yml/dispatches";

#[test]
fn stacked_pull_request_recovery() {
    const LOWER: &str = "dispatch/469";
    const AT: &str = "2026-10-12T00:55:00Z";
    let retarget = |from: &str| json!({"__typename": "BaseRefChangedEvent", "createdAt": AT, "previousRefName": from});
    let force_push = |rewritten: Value| json!({"__typename": "BaseRefForcePushedEvent", "createdAt": AT, "ref": rewritten});
    // A current stack is `stacked_pull_requests_are_retargeted_and_never_queued`'s.
    // Only the operator's review after the move clears the hold; a push
    // after it may come from a round started before it.
    for (case, base, reason) in [
        ("manual retarget", "main", "retargeted from stack branch"),
        // Any `dispatch/` ref, not only one a workflow input may name.
        (
            "retarget from a wider ref",
            "main",
            "retargeted from stack branch dispatch/469+old",
        ),
        (
            "pushed after retarget",
            "main",
            "retargeted from stack branch",
        ),
        ("reviewed after retarget", "main", " -> merged"),
        ("automatic retarget", "main", "retargeted from stack branch"),
        (
            "pending auto-merge",
            "main",
            "cancel the pending merge on GitHub",
        ),
        (
            "pending queue entry",
            "main",
            "cancel the pending merge on GitHub",
        ),
        (
            "retarget after ordinary stop",
            "main",
            "retargeted from stack branch",
        ),
        ("ordinary retargets", "main", " -> merged"),
        // A rewrite of the lower branch under the same name, as the
        // lower PR's own rebase round does, holds a current stack.
        (
            "lower force-pushed",
            LOWER,
            "stack branch dispatch/469 was force-pushed",
        ),
        (
            "operator reviewed before force-push",
            LOWER,
            "stack branch dispatch/469 was force-pushed",
        ),
        (
            "operator reviewed at force-push",
            LOWER,
            "stack branch dispatch/469 was force-pushed",
        ),
        (
            "operator reviewed after force-push",
            LOWER,
            "its base dispatch/469 is not the default branch main",
        ),
        (
            "unnamed base force-pushed",
            LOWER,
            "an unnamed base branch was force-pushed",
        ),
        (
            "force-pushed then retargeted",
            "main",
            "retargeted from stack branch dispatch/469",
        ),
        ("default branch force-pushed", "main", " -> merged"),
        // Complete retarget history shows the unnamed branch was not a
        // stack base when it was force-pushed.
        (
            "unnamed force-push before ordinary retarget",
            "main",
            " -> merged",
        ),
        // Default-branch force-pushes have their own window, so they
        // cannot crowd a retarget out of the history read.
        (
            "unread force-push history",
            "main",
            "base force-push history is incomplete",
        ),
        ("reviewed after unread force-pushes", "main", " -> merged"),
        ("unread force-pushes, never stacked", "main", " -> merged"),
        (
            "force-push during admission",
            "main",
            "not taken: stack branch dispatch/469 was force-pushed",
        ),
        (
            "unread retarget history",
            "main",
            "base retarget history is incomplete",
        ),
        (
            "retarget during admission",
            "main",
            "not taken: retargeted from stack branch",
        ),
    ] {
        let mut fake = github();
        let moved = matches!(
            case,
            "retarget during admission" | "force-push during admission"
        );
        if case == "retarget during admission" {
            fake.late_pull_fields = Some(json!({"stackChange": {
                "nodes": [retarget("main"), retarget(LOWER)],
                "pageInfo": {"hasPreviousPage": false}
            }}));
        }
        if case == "force-push during admission" {
            fake.late_pull_fields = Some(json!({"stackRewrite": {
                "nodes": [force_push(json!({"name": LOWER}))],
                "pageInfo": {"hasPreviousPage": false}
            }}));
        }
        let unread_rewrites = matches!(
            case,
            "unread force-push history"
                | "reviewed after unread force-pushes"
                | "unread force-pushes, never stacked"
        );
        let reviewed_stack = case == "operator reviewed after force-push";
        if reviewed_stack {
            fake.lower = vec![
                json!({"number": 469, "state": "OPEN", "baseRefName": "main",
                    "author": {"login": BOT}, "isCrossRepository": false}),
            ];
            for path in ["rules/branches", "branches"] {
                let main = fake.rest[&format!("{API_ROOT}repos/{REPO}/{path}/main")].clone();
                fake.rest.insert(
                    format!("{API_ROOT}repos/{REPO}/{path}/dispatch%2F469"),
                    main,
                );
            }
        }
        let rewrites = match case {
            "lower force-pushed"
            | "operator reviewed before force-push"
            | "operator reviewed at force-push"
            | "operator reviewed after force-push"
            | "force-pushed then retargeted" => {
                vec![force_push(json!({"name": LOWER}))]
            }
            "unnamed base force-pushed" => vec![force_push(Value::Null)],
            "unnamed force-push before ordinary retarget" => {
                let mut unnamed = force_push(Value::Null);
                unnamed["createdAt"] = "2026-10-12T00:40:00Z".into();
                vec![unnamed]
            }
            "default branch force-pushed" => vec![force_push(json!({"name": "main"}))],
            // Unread force-pushes predate the oldest one read.
            _ if unread_rewrites => {
                let mut oldest = force_push(json!({"name": "main"}));
                oldest["createdAt"] = "2026-10-12T00:40:00Z".into();
                vec![oldest, force_push(json!({"name": "main"}))]
            }
            _ => vec![],
        };
        let changes = match case {
            "automatic retarget"
            | "pending auto-merge"
            | "pending queue entry"
            | "retarget after ordinary stop" => vec![
                json!({"__typename": "AutomaticBaseChangeSucceededEvent", "createdAt": AT, "oldBase": LOWER}),
            ],
            "ordinary retargets" | "unread retarget history" => {
                ["topic", "release", "other", "stable"]
                    .map(retarget)
                    .to_vec()
            }
            "manual retarget" | "pushed after retarget" | "reviewed after retarget" => {
                vec![retarget(LOWER)]
            }
            "retarget from a wider ref" => vec![retarget("dispatch/469+old")],
            "force-pushed then retargeted" => vec![retarget(LOWER)],
            "unnamed force-push before ordinary retarget" => vec![retarget("release")],
            // Off the stack before the oldest force-push read.
            "unread force-push history" | "reviewed after unread force-pushes" => {
                let mut early = retarget(LOWER);
                early["createdAt"] = "2026-10-12T00:20:00Z".into();
                vec![early]
            }
            _ => vec![],
        };
        let mut change = json!({"baseRefName": base,
                "stackChange": {"nodes": changes, "pageInfo": {"hasPreviousPage": case == "unread retarget history"}},
                "stackRewrite": {"nodes": rewrites, "pageInfo": {"hasPreviousPage": unread_rewrites}}});
        let action_first = case == "pending auto-merge";
        if action_first {
            change["autoMergeRequest"] = json!({"enabledAt": AT});
            change["mergeStateStatus"] = BEHIND.into();
            fake.page(
                &action_first::approved_path(&config()),
                None,
                None,
                json!({"incomplete_results": false, "total_count": 1, "items": [
                    {"repository_url": format!("{API_ROOT}repos/{REPO}"), "number": 470,
                        "user": {"login": BOT}, "pull_request": {}}
                ]}),
            );
        }
        if case == "pending queue entry" {
            change["mergeQueueEntry"] = json!({"id": "entry"});
        }
        let mut marker = json!({});
        if case == "retarget after ordinary stop" {
            change["labels"] =
                json!({"nodes": [{"name": LABEL}], "pageInfo": {"hasNextPage": false}});
            change["mergeable"] = CONFLICTING.into();
            marker =
                json!({"rounds": 1, "stopped": true, "sha": HEAD, "at": "2026-10-11T00:00:00Z"});
        }
        if case == "pushed after retarget" {
            let mut commits = fixture("pull-470")["commits"].clone();
            commits["nodes"][0]["commit"]["committedDate"] = "2026-10-12T01:00:00Z".into();
            change["commits"] = commits;
        }
        if matches!(
            case,
            "ordinary retargets"
                | "reviewed after retarget"
                | "operator reviewed before force-push"
                | "operator reviewed at force-push"
                | "operator reviewed after force-push"
                | "default branch force-pushed"
                | "unnamed force-push before ordinary retarget"
                | "unread force-push history"
                | "reviewed after unread force-pushes"
                | "unread force-pushes, never stacked"
        ) || action_first
        {
            let mut approval = review("APPROVED", user("cgwalters"), HEAD, "");
            // A review at or before a rewrite cannot clear the hold.
            // A default branch's force-push does not make it stale, but
            // one GitHub left unread may postdate a review before the
            // oldest read.
            approval["submittedAt"] = match case {
                "operator reviewed before force-push" => "2026-10-12T00:50:00Z",
                "operator reviewed at force-push" => AT,
                "unread force-push history" | "unread force-pushes, never stacked" => {
                    "2026-10-12T00:30:00Z"
                }
                "default branch force-pushed" | "reviewed after unread force-pushes" => {
                    "2026-10-12T00:50:00Z"
                }
                _ if action_first => "2026-10-12T00:50:00Z",
                _ => "2026-10-12T01:30:00Z",
            }
            .into();
            change["reviews"] =
                json!({"nodes": [approval], "pageInfo": {"hasPreviousPage": false}});
        }
        let (outcome, fake, dispatcher) = applied_policy(
            fake,
            PollPolicy::from_json(&json!({"stackRecovery": true, "rebaseRounds": 2,
                    "actionFirst": action_first,
                    "staleDays": 1,
                    "operatorAnswers": case == "retarget after ordinary stop"}))
            .unwrap(),
            change,
            marker,
        );
        assert_eq!(outcome.errors, 0, "{case}: {:?}", outcome.lines);
        let line = outcome
            .lines
            .iter()
            .find(|line| line.contains("#470"))
            .unwrap();
        assert!(line.contains(reason), "{case}: {line}");
        let lower_reads = if reviewed_stack {
            &[json!(LOWER)][..]
        } else {
            &[]
        };
        assert_eq!(&*fake.lower_reads.borrow(), lower_reads, "{case}");
        if reason == " -> merged" {
            assert!(!line.contains("stack"), "{case}: {line}");
        } else {
            assert!(dispatcher.writes.borrow().is_empty(), "{case}: {line}");
            assert!(fake.writes.borrow().is_empty(), "{case}");
            if !moved && !reviewed_stack {
                assert!(
                    outcome.waits.iter().any(|wait| wait.number == 470
                        && wait.kind == "needs-human"
                        && wait.reason.contains(reason)),
                    "{case}: {:?}",
                    outcome.lines
                );
            }
        }
    }
}

/// Auto-merge left on past [`AUTO_MERGE_STALL_SECONDS`] with no queue entry
/// says so only where the pass would merge the pull request itself; every
/// other gate keeps the plain skip, and actionFirst's refresh of a behind or
/// dirty head is unchanged.
#[test]
fn stalled_auto_merge_table() {
    const STALE: &str = "2026-10-12T00:00:00Z";
    const FRESH: &str = "2026-10-12T01:45:00Z";
    let stalled = format!(
        "{AUTO_MERGE_STALLED}120m but not queued: head {}, mergeStateStatus CLEAN",
        short(HEAD)
    );
    let removed = |at: &str| {
        json!({"nodes": [{"createdAt": at, "reason": "FAILED_CHECKS",
            "beforeCommit": {"oid": "a".repeat(40)}}]})
    };
    let files = json!({"nodes": [{"path": ".github/pass.json", "changeType": "MODIFIED"}],
            "pageInfo": {"hasNextPage": false}});
    let older = json!({"nodes": [review("APPROVED", job(), "older", "VERDICT: APPROVE")]});
    // A new approval of the head starts GitHub's admission over.
    let mut recent = review("APPROVED", job(), HEAD, "VERDICT: APPROVE");
    recent["submittedAt"] = "2026-10-12T01:45:00Z".into();
    // Name, enabledAt, change, policy, action and reason.
    for (name, enabled, change, policy, action, reason) in [
        (
            "fresh",
            FRESH,
            json!({}),
            json!({}),
            "skip",
            AUTO_MERGE.to_owned(),
        ),
        (
            "stalled and ready",
            STALE,
            json!({}),
            json!({}),
            "skip",
            stalled.clone(),
        ),
        (
            "approved within the threshold",
            STALE,
            json!({"reviews": {"nodes": [recent]}}),
            json!({}),
            "skip",
            AUTO_MERGE.to_owned(),
        ),
        (
            "stalled after a queue removal",
            STALE,
            json!({"timelineItems": removed("2026-10-12T00:10:00Z")}),
            json!({}),
            "skip",
            format!("{stalled}, last removed from the merge queue: FAILED_CHECKS at aaaaaaaaaaaa"),
        ),
        (
            "a removal before this request",
            STALE,
            json!({"timelineItems": removed("2026-10-11T00:00:00Z")}),
            json!({}),
            "skip",
            stalled.clone(),
        ),
        (
            "queued",
            STALE,
            json!({"mergeQueueEntry": {"state": "QUEUED"}}),
            json!({}),
            "skip",
            QUEUED.to_owned(),
        ),
        (
            "not approved at the head",
            STALE,
            json!({"reviews": older}),
            json!({}),
            "skip",
            AUTO_MERGE.to_owned(),
        ),
        (
            "a failing required check",
            STALE,
            json!({"contexts": {"ci": {"conclusion": "FAILURE"}}}),
            json!({}),
            "skip",
            AUTO_MERGE.to_owned(),
        ),
        (
            "a pending required check",
            STALE,
            json!({"contexts": {"ci": {"status": "IN_PROGRESS", "conclusion": null}}}),
            json!({}),
            "skip",
            AUTO_MERGE.to_owned(),
        ),
        (
            "an operator-path hold",
            STALE,
            json!({"files": files}),
            json!({"operatorPaths": [".github/pass.json"]}),
            "skip",
            AUTO_MERGE.to_owned(),
        ),
        (
            "noMerge",
            STALE,
            json!({}),
            json!({"noMerge": [REPO]}),
            "skip",
            AUTO_MERGE.to_owned(),
        ),
        (
            "a draft",
            STALE,
            json!({"isDraft": true}),
            json!({}),
            "skip",
            AUTO_MERGE.to_owned(),
        ),
        (
            "behind",
            STALE,
            json!({"mergeStateStatus": BEHIND}),
            json!({}),
            "skip",
            AUTO_MERGE.to_owned(),
        ),
        (
            "dirty",
            STALE,
            json!({"mergeStateStatus": "DIRTY"}),
            json!({}),
            "skip",
            AUTO_MERGE.to_owned(),
        ),
        (
            "behind with actionFirst",
            STALE,
            json!({"mergeStateStatus": BEHIND}),
            json!({"actionFirst": true}),
            "update",
            "behind auto-merge PR; refresh its branch before auto-merge can proceed".to_owned(),
        ),
        (
            "dirty with actionFirst",
            STALE,
            json!({"mergeStateStatus": "DIRTY", "mergeable": CONFLICTING}),
            json!({"actionFirst": true}),
            "fix",
            "conflicts with main".to_owned(),
        ),
    ] {
        let mut cfg = config();
        cfg.policy = PollPolicy::from_json(&policy).unwrap();
        let mut p = pull("pull-470", change);
        p["autoMergeRequest"] = json!({"enabledAt": enabled});
        let checks = classify_checks(&p, &required());
        let run = review_run(&p);
        let decision = decide(
            &cfg,
            &p,
            &checks,
            &Marker::default(),
            (None, run.as_ref()),
            &Outages::Off,
            now(),
        );
        assert_eq!(
            (decision.action, decision.reason.as_str()),
            (action, reason.as_str()),
            "{name}"
        );
    }
}

/// The pass reports a stalled auto-merge only where the base requires a
/// merge queue, from the rules it read for the checks, at no request of its
/// own, and writes nothing.
#[test]
fn stalled_auto_merge_names_the_queue_rule_without_another_read() {
    let rules = format!("{API_ROOT}repos/{REPO}/rules/branches/main");
    for (enabled, queue, said) in [
        ("2026-10-12T01:45:00Z", true, None),
        (
            "2026-10-12T00:00:00Z",
            true,
            Some("; the base requires a merge queue"),
        ),
        // Without a required queue the pass would not merge it either.
        ("2026-10-12T00:00:00Z", false, None),
    ] {
        let mut fake = github();
        if queue {
            fake.rest
                .get_mut(&rules)
                .unwrap()
                .3
                .as_array_mut()
                .unwrap()
                .push(json!({"type": "merge_queue"}));
        }
        let p = fake.pulls.get_mut(&470).unwrap();
        p["autoMergeRequest"] = json!({"enabledAt": enabled});
        p["timelineItems"] = json!({"nodes": []});
        let dispatcher = Fake::default();
        let outcome = run(
            &fake,
            &fake,
            &config(),
            State::default(),
            &[],
            &[REPO.into()],
            applying(&dispatcher),
            now(),
        )
        .unwrap();
        assert_eq!(outcome.errors, 0, "{:?}", outcome.lines);
        let line = (outcome.lines.iter())
            .find(|l| l.starts_with(&format!("{REPO}#470 ")))
            .unwrap();
        match said {
            Some(said) => {
                assert!(
                    line.contains(&format!(" skip: {AUTO_MERGE_STALLED}")),
                    "{line}"
                );
                assert!(line.ends_with(said), "{line}");
            }
            None => assert!(line.ends_with(&format!(" skip: {AUTO_MERGE}")), "{line}"),
        }
        let reads = fake
            .sent
            .borrow()
            .iter()
            .filter(|(url, _)| *url == rules)
            .count();
        assert_eq!(reads, 1, "{enabled}");
        assert!(
            fake.writes.borrow().is_empty(),
            "{:?}",
            fake.writes.borrow()
        );
        assert!(dispatcher.writes.borrow().is_empty());
    }
}
