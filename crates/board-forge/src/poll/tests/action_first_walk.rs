use super::*;

#[test]
fn action_first_auto_merge_maintenance_preserves_decision_gates() {
    for (change, enabled, expected) in [
        (json!({"mergeStateStatus": BEHIND}), false, "skip"),
        (json!({"mergeStateStatus": "CLEAN"}), true, "skip"),
        (
            json!({"mergeStateStatus": "DIRTY", "mergeable": CONFLICTING}),
            true,
            "fix",
        ),
        (
            json!({"mergeStateStatus": BEHIND, "reviews": {"nodes": []}}),
            true,
            "skip",
        ),
        (
            json!({"mergeStateStatus": BEHIND, "labels": {"nodes": [{"name": LABEL}]}}),
            true,
            "skip",
        ),
        (
            json!({"mergeStateStatus": BEHIND, "isDraft": true}),
            true,
            "needs-human",
        ),
    ] {
        let mut cfg = config();
        cfg.policy.action_first = enabled;
        let mut p = pull("pull-470", change.clone());
        p["autoMergeRequest"] = json!({"enabledAt": "2026-10-12T00:00:00Z"});
        let checks = classify_checks(&p, &[]);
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
        assert_eq!(decision.action, expected, "{change}: {}", decision.reason);
    }
}

#[test]
fn action_first_approved_cut_rotates_persistent_false_positives() {
    let mut fake = github();
    let approved = fake.pulls[&470].clone();
    let mut items = Vec::new();
    for number in 470..475 {
        let mut pull = approved.clone();
        pull["number"] = json!(number);
        pull["id"] = json!(format!("PR_{number}"));
        pull["isCrossRepository"] = json!(number == 474);
        fake.pulls.insert(number, pull);
        fake.page(
            &format!("repos/{REPO}/issues/{number}/comments?per_page=100"),
            None,
            None,
            json!([]),
        );
        items.push(json!({"repository_url": format!("{API_ROOT}repos/{REPO}"), "number": number, "user": {"login": BOT}, "pull_request": {}}));
    }
    let cfg = config();
    fake.page(
        &action_first::approved_path(&cfg),
        None,
        None,
        json!({"incomplete_results": false, "total_count": items.len(), "items": items}),
    );
    let repo = REPO.to_owned();
    let follow = BTreeSet::from([&repo]);
    let mut cursor = None;
    let mut merged = false;
    for _ in 0..6 {
        let shared = ActionShare::new(&fake, 35);
        let mut pass = Pass::new(&shared, &shared, &cfg, now());
        let mut outcome = Outcome::default();
        pass.approved(&follow, cursor.as_deref(), &mut outcome)
            .unwrap();
        assert_eq!(outcome.errors, 0, "{:?}", outcome.lines);
        if pass.preview_merges > 0 {
            merged = true;
            break;
        }
        assert!(outcome.approved_cut.is_some());
        cursor = outcome.approved_cut;
    }
    assert!(merged, "a persistent prefix starved the approved suffix");
}

#[test]
fn action_first_partial_ordinary_walk_preserves_unread_ask_coverage() {
    let mut fake = github();
    let mut first = fake.pulls[&470].clone();
    first["isDraft"] = json!(true);
    fake.pulls.clear();
    fake.pulls.insert(470, first.clone());
    fake.pulls.insert(471, first);
    let shared = ActionShare::new(&fake, 34);
    let cfg = config();
    let mut pass = Pass::new(&shared, &shared, &cfg, now());
    let repo = REPO.to_owned();
    let follow = [&repo].into_iter().collect();
    let mut outcome = Outcome::default();
    pass.action_first(
        &follow,
        &State::default(),
        None,
        &BTreeSet::new(),
        &mut outcome,
    );
    assert_eq!(outcome.errors, 0, "{:?}", outcome.lines);
    assert!(outcome.steps.iter().any(|s| s.number == 470));
    assert!(!outcome.steps.iter().any(|s| s.number == 471));
    assert_eq!(pass.cut.as_deref(), Some(format!("{REPO}#471").as_str()));
    // This feeds needs::Coverage.reviews_complete: published approval
    // asks for #471 must be carried forward, not treated as resolved.
    assert!(outcome.undecided.contains(REPO));
    // Its walk began, so the run log does not call it unreached.
    assert!(outcome.unreached.is_empty(), "{:?}", outcome.unreached);
}

/// A real request-counted share, beginning at discovery (activity has
/// already run). Unlike `Shared`, inspecting the balance spends nothing.
pub(super) struct ActionShare<'f> {
    pub(super) fake: &'f Fake,
    pub(super) left: Cell<usize>,
    pub(super) screens: RefCell<Vec<String>>,
    pub(super) populated: BTreeSet<String>,
    pub(super) screen_numbers: BTreeMap<String, BTreeSet<u64>>,
}

impl<'f> ActionShare<'f> {
    pub(super) fn new(fake: &'f Fake, left: usize) -> Self {
        Self {
            fake,
            left: Cell::new(left),
            screens: RefCell::new(Vec::new()),
            populated: BTreeSet::from([REPO.to_owned()]),
            screen_numbers: BTreeMap::new(),
        }
    }

    pub(super) fn charge(&self) -> Result<()> {
        if self.left.get() == 0 {
            return Err(crate::pass::ShareSpent("the share is spent".into()).into());
        }
        self.left.set(self.left.get() - 1);
        Ok(())
    }
}

impl Rest for ActionShare<'_> {
    fn get(&self, url: &str, validator: Option<(&str, &str)>) -> Result<RestResponse> {
        self.charge()?;
        self.fake.get(url, validator)
    }

    fn send(&self, method: &str, url: &str, body: &Value) -> Result<(u16, Value)> {
        self.charge()?;
        self.fake.send(method, url, body)
    }

    fn share_left(&self) -> Option<usize> {
        Some(self.left.get())
    }
}

impl Transport for ActionShare<'_> {
    fn graphql(&self, query: &str, variables: Value) -> Result<Value> {
        self.charge()?;
        if query == action_first::SCREEN {
            let repo = format!(
                "{}/{}",
                variables["owner"].as_str().unwrap(),
                variables["name"].as_str().unwrap()
            );
            self.screens.borrow_mut().push(repo.clone());
            if !self.populated.contains(&repo) {
                return Ok(json!({"repository": {"pullRequests": {
                    "nodes": [], "pageInfo": {"hasNextPage": false}
                }}}));
            }
            if let Some(numbers) = self.screen_numbers.get(&repo) {
                let mut data = self.fake.graphql(query, variables)?;
                data["repository"]["pullRequests"]["nodes"]
                    .as_array_mut()
                    .unwrap()
                    .retain(|p| numbers.contains(&p["number"].as_u64().unwrap()));
                return Ok(data);
            }
        }
        self.fake.graphql(query, variables)
    }
}

#[test]
fn review_turn_prioritizes_only_actionable_change_requests() {
    let early = ["cgwalters-forge/a0", "cgwalters-forge/a1"];
    let followed = [early[0].into(), early[1].into(), REPO.into()];
    let change = |head| review("CHANGES_REQUESTED", user("cgwalters"), head, "fix this");
    let approval = later(review("APPROVED", user("cgwalters"), HEAD, "fixed"));
    let changed =
        |reviews| json!({"reviews": {"nodes": reviews, "pageInfo": {"hasPreviousPage": false}}});
    let item = |repo, number| json!({"repository_url":format!("{API_ROOT}repos/{repo}"), "pull_request":{}, "number":number, "user":{"login":BOT}});
    for (case, skip) in [
        ("off", ""),
        ("fresh", ""),
        ("combined", ""),
        ("operator before job", ""),
        ("unproven job approval", ""),
        ("job fresh", ""),
        ("job unproven", "not an eligible verdict"),
        ("stale", "no fresh formal"),
        ("superseded", "no fresh formal"),
        ("held", "PR is held"),
        ("in flight", "still in flight"),
        ("exhausted", "fix rounds exhausted"),
        ("head changed", "head or base changed"),
        ("verdict changed", "no fresh formal"),
        ("dispatch capped", "dispatch capped"),
        ("false positives", "request share spent"),
    ] {
        let mut fake = github();
        let mut cfg = config();
        if case != "off" {
            let pr: PrOptions = serde_json::from_value(json!({"reviewTurn": {}})).unwrap();
            pr.apply(&mut cfg.policy);
        }
        let combined = case == "combined";
        cfg.policy.action_first = combined;
        let mut items = vec![item(REPO, 470), item("elsewhere/unfollowed", 470)];
        for (index, repo) in early.into_iter().enumerate() {
            let mut open = Vec::new();
            for n in 1..=if combined { 1 } else { 49 } {
                let number = 100 + index as u64 * 100 + n;
                let mut idle = pull("pull-470", json!({"number": number}));
                idle["baseRepository"]["nameWithOwner"] = json!(repo);
                idle["reviews"]["nodes"] = json!([]);
                idle["comments"]["nodes"] = json!([]);
                idle["comments"]["pageInfo"]["hasPreviousPage"] = json!(false);
                fake.pulls.insert(number, idle);
                open.push(json!({"number": number, "user": {"login": BOT}}));
                if case == "false positives" {
                    items.push(item(repo, number));
                }
            }
            for (path, body) in [
                ("pulls?state=open&per_page=100", json!(open)),
                ("events?per_page=100", json!([])),
                ("rules/branches/main", fixture("rules")),
                ("branches/main", json!({"name":"main","protected":false})),
            ] {
                fake.page(&format!("repos/{repo}/{path}"), None, None, body);
            }
        }
        let fields = match case {
            "stale" => changed(vec![change("older")]),
            "superseded" => changed(vec![change(HEAD), later(change("older"))]),
            "job fresh" | "job unproven" => {
                changed(vec![review("CHANGES_REQUESTED", job(), HEAD, "fix this")])
            }
            "operator before job" => changed(vec![
                change(HEAD),
                later(review("CHANGES_REQUESTED", job(), HEAD, "fix this too")),
            ]),
            "unproven job approval" => changed(vec![
                change(HEAD),
                later(review("APPROVED", job(), HEAD, "no provenance")),
            ]),
            "false positives" => changed(vec![]),
            _ => changed(vec![change(HEAD)]),
        };
        if case == "job unproven" {
            fake.page(
                &format!("repos/{REPO}/actions/runs/{REVIEW_RUN}"),
                None,
                None,
                job_run(&json!("older")),
            );
        }
        let mut candidate = pull("pull-470", fields);
        if case == "held" {
            candidate["labels"]["nodes"] = json!([{"name": HOLD_LABEL}]);
        }
        fake.late_pull_fields = match case {
            "head changed" => {
                let mut fields = changed(vec![change("newer")]);
                fields["headRefOid"] = json!("newer");
                Some(fields)
            }
            "verdict changed" => Some(changed(vec![change(HEAD), approval.clone()])),
            _ => None,
        };
        fake.pulls.insert(470, candidate);
        if combined {
            let mut approved = pull("pull-470", changed(vec![approval.clone()]));
            approved["number"] = json!(471);
            approved["id"] = json!("pull-471");
            let mut stale = pull("pull-470", changed(vec![change("older")]));
            stale["number"] = json!(472);
            stale["id"] = json!("pull-472");
            fake.pulls.insert(471, approved);
            fake.pulls.insert(472, stale);
            items.push(item(REPO, 472));
            fake.page(
                &action_first::approved_path(&cfg),
                None,
                None,
                json!({"items": [item(REPO, 471)], "total_count": 1, "incomplete_results": false}),
            );
            fake.page(
                &format!("repos/{REPO}/pulls?state=open&per_page=100"),
                None,
                None,
                json!([470, 471, 472].map(|n| json!({"number":n,"user":{"login":BOT}}))),
            );
            for n in [471, 472] {
                fake.page(
                    &format!("repos/{REPO}/issues/{n}/comments?per_page=100"),
                    None,
                    None,
                    json!([]),
                );
            }
        }
        let marker = match case {
            "in flight" => Some(json!({"sha":"older","rounds":1,"run":8})),
            "exhausted" => Some(json!({"sha":"older","rounds":cfg.policy.fix_rounds()})),
            _ => None,
        };
        fake.page(
                &format!("repos/{REPO}/issues/470/comments?per_page=100"),
                None,
                None,
                json!(marker.into_iter().map(|marker| json!({"id":10,"user":{"login":BOT},"body":marker_body(&marker, "a round")})).collect::<Vec<_>>()),
            );
        fake.page(
            &format!("repos/{}/actions/runs/8", cfg.dispatch_repo),
            None,
            None,
            json!({"status":"in_progress"}),
        );
        let search = priority_turn::search_path(&cfg, "review:changes_requested");
        fake.page(
            &search,
            None,
            None,
            json!({"items":items,"total_count":items.len(),"incomplete_results":false}),
        );

        let dispatcher = Fake::default();
        let dispatching = ActionShare::new(&dispatcher, usize::MAX);
        let shared = ActionShare::new(&fake, if combined { 160 } else { 82 });
        let caps = caps::Caps::new(caps::Limits {
            dispatch: (case == "dispatch capped").then_some(0),
            ..caps::Limits::default()
        });
        let outcome = run_capped_after_direction(
            &shared,
            &shared,
            &cfg,
            State {
                share_cursor: Some(early[0].into()),
                ..State::default()
            },
            (&[], &followed),
            applying(&dispatching),
            Some(&caps),
            now(),
            None,
            true,
        )
        .unwrap();
        assert_eq!(outcome.errors, 0, "{case}: {:?}", outcome.lines);
        let first = &outcome.steps[0];
        if combined {
            assert_eq!(
                (first.number, first.action, first.ran),
                (471, "merge", true),
                "{:?}",
                outcome.lines
            );
            let fix = &outcome.steps[1];
            assert_eq!(
                (fix.number, fix.action, fix.ran),
                (470, "fix", true),
                "{:?}",
                outcome.lines
            );
            assert_eq!(outcome.dispatched, 1, "{:?}", outcome.lines);
            assert!(
                outcome
                    .lines
                    .iter()
                    .any(|l| l.contains("#472 review-turn skip:")),
                "{:?}",
                outcome.lines
            );
            assert!(
                outcome
                    .steps
                    .iter()
                    .any(|step| step.number == 472 && step.action != "fix"),
                "{:?}",
                outcome.lines
            );
        } else if matches!(
            case,
            "fresh" | "job fresh" | "operator before job" | "unproven job approval"
        ) {
            assert_eq!(
                (first.repository.as_str(), first.number, first.action),
                (REPO, 470, "fix")
            );
            assert!(first.ran, "{:?}", outcome.lines);
            assert_eq!(outcome.dispatched, 1);
            assert_eq!(outcome.steps.iter().filter(|s| s.number == 470).count(), 1);
        } else {
            assert_eq!(first.repository, early[0], "{case}: {:?}", outcome.lines);
            assert_eq!(outcome.dispatched, 0, "{case}: {:?}", outcome.lines);
            assert!(
                fake.writes.borrow().is_empty(),
                "{case}: {:?}",
                fake.writes.borrow()
            );
            assert!(!outcome.decided.contains(&(REPO.into(), 470)));
            if !skip.is_empty() {
                assert!(
                    outcome
                        .lines
                        .iter()
                        .any(|l| l.contains("review-turn skip:") && l.contains(skip)),
                    "{case}: {:?}",
                    outcome.lines
                );
            }
        }
        assert_eq!(
            fake.sent
                .borrow()
                .iter()
                .filter(|(url, _)| url.ends_with(&search))
                .count(),
            usize::from(case != "off")
        );
    }
}

#[test]
fn action_first_discovery_keeps_a_decision_margin_and_resumes() {
    let fake = github();
    let cfg = config();
    let repos: Vec<String> = std::iter::once(REPO.to_owned())
        .chain((0..9).map(|n| format!("cgwalters-forge/z{n}")))
        .collect();
    let follow = repos.iter().collect();
    let mut cursor = None;
    let mut screened = BTreeSet::new();
    for _ in 0..2 {
        let shared = ActionShare::new(&fake, 40);
        let mut pass = Pass::new(&shared, &shared, &cfg, now());
        pass.apply = Some(Apply {
            dispatcher: &shared,
            workflow: "dispatch.yml".into(),
            pools: vec!["claude".into()],
            git_ref: None,
        });
        let mut outcome = Outcome::default();
        let (next, _, _) = pass.action_first(
            &follow,
            &State {
                action_first_cursor: cursor.clone(),
                ..State::default()
            },
            None,
            &BTreeSet::new(),
            &mut outcome,
        );
        assert_eq!(outcome.errors, 0, "{:?}", outcome.lines);
        assert_eq!(pass.merged, 1, "{:?}", outcome.lines);
        assert_eq!(shared.screens.borrow().len(), 8);
        assert!(next.is_some());
        assert!(pass.cut.is_none());
        screened.extend(shared.screens.borrow().iter().cloned());
        cursor = next;
    }
    assert_eq!(screened, repos.into_iter().collect());
}

#[test]
fn action_first_disjoint_discovery_batches_keep_pending_decisions() {
    let mut fake = github();
    let approved = fake.pulls[&470].clone();
    for number in [470, 471] {
        let mut pull = approved.clone();
        pull["number"] = json!(number);
        pull["id"] = json!(format!("PR_{number}"));
        // Both screen ready, but only the second passes fresh authorization.
        pull["isCrossRepository"] = json!(number == 471);
        fake.pulls.insert(number, pull);
    }
    let repos: Vec<String> = std::iter::once(REPO.to_owned())
        .chain((0..15).map(|n| format!("cgwalters-forge/z{n:02}")))
        .collect();
    let populated = BTreeSet::from([repos[0].clone(), repos[8].clone()]);
    let pages = fake.rest.clone();
    for repo in &populated {
        for (url, page) in &pages {
            fake.rest.insert(url.replace(REPO, repo), page.clone());
        }
        for number in [470, 471] {
            fake.page(
                &format!("repos/{repo}/issues/{number}/comments?per_page=100"),
                None,
                None,
                json!([]),
            );
        }
    }
    let cfg = config();
    let follow = repos.iter().collect();
    let mut state = State {
        interval_seconds: MIN_INTERVAL_SECONDS,
        ..State::default()
    };
    let mut merged = BTreeSet::new();
    for round in 0..4 {
        let mut shared = ActionShare::new(&fake, 40);
        shared.populated = populated.clone();
        let mut pass = Pass::new(&shared, &shared, &cfg, now());
        pass.apply = Some(Apply {
            dispatcher: &shared,
            workflow: "dispatch.yml".into(),
            pools: vec!["claude".into()],
            git_ref: None,
        });
        let mut outcome = Outcome::default();
        let (next, _, positions) =
            pass.action_first(&follow, &state, None, &BTreeSet::new(), &mut outcome);
        assert_eq!(outcome.errors, 0, "{:?}", outcome.lines);
        let screens = shared.screens.borrow();
        assert_eq!(*screens, repos[(round % 2) * 8..(round % 2 + 1) * 8]);
        if pass.merged > 0 {
            assert_eq!(pass.merged, 1);
            merged.insert(screens[0].clone());
        }
        if round == 1 {
            assert_eq!(positions.len(), 2, "both pending repositories must survive");
        }
        state.share_cursor = pass.cut;
        state.action_first_cursor = next;
        state.action_first_positions = positions;
        state = State::from_json(&state.to_json()).unwrap();
    }
    assert_eq!(
        merged, populated,
        "ready merges starved in disjoint batches"
    );
    for invalid in [
        json!(null),
        json!([]),
        json!({"invalid": 471}),
        json!({REPO: 0}),
        json!({REPO: "471"}),
    ] {
        let mut value = state.to_json();
        value["action_first_positions"] = invalid;
        assert!(State::from_json(&value).is_err());
    }
}

#[test]
fn action_first_pending_repository_wraps_after_other_repositories() {
    let mut fake = github();
    let approved = fake.pulls[&470].clone();
    let other = "cgwalters-forge/zzz".to_owned();
    let repos = [REPO.to_owned(), other.clone()];
    for number in 470..475 {
        let mut pull = approved.clone();
        pull["number"] = json!(number);
        pull["id"] = json!(format!("PR_{number}"));
        pull["isCrossRepository"] = json!(number == 474);
        fake.pulls.insert(number, pull);
        for repo in &repos {
            fake.page(
                &format!("repos/{repo}/issues/{number}/comments?per_page=100"),
                None,
                None,
                json!([]),
            );
        }
    }
    let pages = fake.rest.clone();
    for (url, page) in pages {
        fake.rest.insert(url.replace(REPO, &other), page);
    }
    let cfg = config();
    let follow = repos.iter().collect();
    let mut state = State {
        interval_seconds: MIN_INTERVAL_SECONDS,
        ..State::default()
    };
    let mut merged = false;
    for _ in 0..6 {
        let mut shared = ActionShare::new(&fake, 34);
        shared.populated = repos.iter().cloned().collect();
        shared.screen_numbers = BTreeMap::from([
            (REPO.to_owned(), (470..474).collect()),
            (other.clone(), BTreeSet::from([474])),
        ]);
        let mut pass = Pass::new(&shared, &shared, &cfg, now());
        pass.apply = Some(Apply {
            dispatcher: &shared,
            workflow: "dispatch.yml".into(),
            pools: vec!["claude".into()],
            git_ref: None,
        });
        let mut outcome = Outcome::default();
        let (next, _, positions) =
            pass.action_first(&follow, &state, None, &BTreeSet::new(), &mut outcome);
        assert_eq!(outcome.errors, 0, "{:?}", outcome.lines);
        assert_eq!(shared.screens.borrow().len(), 2);
        if pass.merged > 0 {
            merged = true;
            break;
        }
        state.share_cursor = pass.cut;
        state.action_first_cursor = next;
        state.action_first_positions = positions;
        state = State::from_json(&state.to_json()).unwrap();
    }
    assert!(merged, "one repository monopolized every decision share");
}

#[test]
fn action_first_review_census_preserves_the_decision_margin() {
    let mut fake = github();
    let mut cfg = config();
    cfg.policy.review_pools = vec!["claude".into()];
    let repos: Vec<String> = std::iter::once(REPO.to_owned())
        .chain((0..9).map(|n| format!("cgwalters-forge/z{n}")))
        .collect();
    for repo in &repos {
        let workflow = review_workflow(&cfg, repo).unwrap();
        let since = (now() - time::Duration::days(1)).date();
        fake.page(&format!("repos/{repo}/actions/workflows/{workflow}/runs?event={DISPATCH_EVENT}&created=%3E%3D{since}&per_page={REVIEW_DISPATCH_READS}"), None, None, json!({"workflow_runs": []}));
    }
    let follow = repos.iter().collect();
    let shared = ActionShare::new(&fake, 40);
    let mut pass = Pass::new(&shared, &shared, &cfg, now());
    pass.apply = Some(Apply {
        dispatcher: &shared,
        workflow: "dispatch.yml".into(),
        pools: vec!["claude".into()],
        git_ref: None,
    });
    let mut outcome = Outcome::default();
    let (next, _, _) = pass.action_first(
        &follow,
        &State::default(),
        None,
        &BTreeSet::new(),
        &mut outcome,
    );
    assert_eq!(outcome.errors, 0, "{:?}", outcome.lines);
    assert_eq!(pass.merged, 1, "{:?}", outcome.lines);
    assert_eq!(shared.screens.borrow().len(), 4);
    assert!(next.is_some());
    assert!(pass.cut.is_none());
    // Even repositories deferred by discovery still hold review slots.
    assert_eq!(pass.review_runs.len(), repos.len());
}

#[test]
fn action_first_rotates_persistent_false_positives_before_a_merge() {
    let mut fake = github();
    let approved = fake.pulls[&470].clone();
    for number in 470..474 {
        let mut pull = approved.clone();
        pull["number"] = json!(number);
        pull["id"] = json!(format!("PR_{number}"));
        // The cheap screen cannot see this fresh authorization failure.
        pull["isCrossRepository"] = json!(number == 473);
        fake.pulls.insert(number, pull);
        fake.page(
            &format!("repos/{REPO}/issues/{number}/comments?per_page=100"),
            None,
            None,
            json!([]),
        );
    }
    let cfg = config();
    let repos: Vec<String> = std::iter::once(REPO.to_owned())
        .chain((0..9).map(|n| format!("cgwalters-forge/z{n}")))
        .collect();
    let follow = repos.iter().collect();
    let mut state = State {
        interval_seconds: MIN_INTERVAL_SECONDS,
        ..State::default()
    };
    let mut screened = BTreeSet::new();
    let mut merged = false;
    for _ in 0..4 {
        let shared = ActionShare::new(&fake, 40);
        let mut pass = Pass::new(&shared, &shared, &cfg, now());
        pass.apply = Some(Apply {
            dispatcher: &shared,
            workflow: "dispatch.yml".into(),
            pools: vec!["claude".into()],
            git_ref: None,
        });
        let mut outcome = Outcome::default();
        let (next, _, positions) =
            pass.action_first(&follow, &state, None, &BTreeSet::new(), &mut outcome);
        assert_eq!(outcome.errors, 0, "{:?}", outcome.lines);
        screened.extend(shared.screens.borrow().iter().cloned());
        if pass.merged > 0 {
            merged = true;
            break;
        }
        state.share_cursor = pass.cut;
        state.action_first_cursor = next;
        state.action_first_positions = positions;
        assert!(state.share_cursor.is_some());
        state = State::from_json(&state.to_json()).unwrap();
    }
    assert!(
        merged,
        "eligible PR starved behind persistent screen false positives"
    );
    assert_eq!(screened, repos.into_iter().collect());
    for invalid in [
        json!(null),
        json!(42),
        json!("invalid"),
        json!(format!("{REPO}#470")),
    ] {
        let mut value = state.to_json();
        value["action_first_cursor"] = invalid;
        assert!(State::from_json(&value).is_err());
    }
}

/// Where the pass's share runs out, the walk stops between pull
/// requests: the rest wait, undecided rather than failed, and each
/// applying pass's walk starts from the state the last one returned,
/// at the pull request it stopped at, so that a share too small for
/// every followed pull request leaves none out pass after pass
/// (agent-board#748).
#[test]
fn the_share_stops_the_walk_and_the_next_pass_starts_there() {
    const OTHER: &str = "cgwalters-forge/zzz";
    let mut fake = github();
    for path in ["events?per_page=100", "pulls?state=open&per_page=100"] {
        fake.page(&format!("repos/{OTHER}/{path}"), None, None, json!([]));
    }
    let follow = [REPO.to_owned(), OTHER.to_owned()];
    let dispatcher = Fake::default();
    let pass = |state: State, walks: usize, apply: bool| {
        fake.sent.borrow_mut().clear();
        let shared = Shared::new(&fake, walks);
        let dispatching = Shared::new(&dispatcher, usize::MAX);
        let apply = apply.then(|| Apply {
            dispatcher: &dispatching,
            workflow: "dispatch.yml".into(),
            pools: vec!["claude".into()],
            git_ref: None,
        });
        // As the next pass reads it.
        let state = match state == State::default() {
            true => state,
            false => State::from_json(&state.to_json()).unwrap(),
        };
        run(&shared, &fake, &config(), state, &[], &follow, apply, now()).unwrap()
    };
    let pulls = |repo: &str| format!("{API_ROOT}repos/{repo}/pulls?state=open&per_page=100");
    let read = |repo: &str| fake.sent.borrow().iter().any(|(u, _)| *u == pulls(repo));
    let walked = |outcome: &Outcome| {
        outcome
            .lines
            .iter()
            .any(|l| l.starts_with(&format!("{REPO}#470 ")))
    };
    let spent = |at: &str, waiting: usize| {
        format!(
            "pull requests: the stage's request share is spent at {at}; {waiting} repositories wait for the next pass, which starts there"
        )
    };
    let unreached = |outcome: &Outcome| -> Vec<String> {
        let suffix = " skip: deferred, not reached this pass";
        (outcome.lines.iter())
            .filter_map(|l| l.strip_suffix(suffix).map(str::to_owned))
            .collect()
    };

    // Room for the first repository's listing only: its pull request
    // is not walked, and the other repository is not reached.
    let first = pass(State::default(), 1, true);
    assert!(read(REPO) && !read(OTHER) && !walked(&first));
    let at = format!("{REPO}#470");
    assert!(first.lines.contains(&spent(&at, 2)), "{:?}", first.lines);
    assert_eq!(unreached(&first), [OTHER], "{:?}", first.lines);
    assert_eq!(first.errors, 0, "{:?}", first.lines);
    assert!(first.undecided.contains(REPO) && first.undecided.contains(OTHER));
    assert_eq!(first.state.share_cursor.as_deref(), Some(at.as_str()));
    // A preview stops alike but keeps the cursor it was given.
    let preview = pass(State::default(), 1, false);
    assert!(preview.lines.contains(&spent(&at, 2)));
    assert_eq!(preview.state.share_cursor, None);

    // The next pass, as the same share again, starts at that pull
    // request, walks it, and stops at the next repository.
    let second = pass(first.state.clone(), 2, true);
    assert!(walked(&second), "{:?}", second.lines);
    assert!(
        second.lines.contains(&spent(OTHER, 2)),
        "{:?}",
        second.lines
    );
    assert_eq!(second.state.share_cursor.as_deref(), Some(OTHER));
    assert_eq!(unreached(&second), [OTHER], "{:?}", second.lines);

    // The third starts there and wraps around to the first repository.
    let third = pass(second.state.clone(), 1, true);
    assert!(read(OTHER) && !walked(&third), "{:?}", fake.sent.borrow());
    assert!(third.lines.contains(&spent(REPO, 1)), "{:?}", third.lines);
    assert!(third.undecided.contains(REPO) && !third.undecided.contains(OTHER));
    assert_eq!(third.state.share_cursor.as_deref(), Some(REPO));
    assert_eq!(unreached(&third), [REPO], "{:?}", third.lines);

    // With room for all, everything is walked and the cursor dropped.
    let whole = pass(third.state.clone(), usize::MAX, true);
    assert!(read(REPO) && read(OTHER) && walked(&whole));
    assert!(!whole.lines.iter().any(|l| l.starts_with("pull requests: ")));
    assert!(unreached(&whole).is_empty(), "{:?}", whole.lines);
    assert_eq!(whole.state.share_cursor, None);
}

/// `publicState` keeps no cursor naming a pull request, so the walk's
/// start repository rotates its open pull requests each time it starts
/// again: a share that has room for one pull request a pass still
/// reaches each in turn, where a fixed order would decide only the first.
#[test]
fn public_state_rotates_the_start_repository_past_a_repeated_cut() {
    let mut fake = github();
    fake.page(
        &format!("repos/{REPO}/pulls?state=open&per_page=100"),
        Some("\"p1\""),
        None,
        json!([{"number": 470, "user": {"login": BOT}}, {"number": 469, "user": {"login": BOT}}]),
    );
    fake.page(
        &format!("repos/{REPO}/issues/469/comments?per_page=100"),
        None,
        None,
        json!([]),
    );
    fake.pulls.insert(
        469,
        pull("pull-470", json!({"id": "pull-469", "number": 469})),
    );
    let follow = [REPO.to_owned()];
    let decided = |turn: u64| {
        let shared = Shared::new(&fake, 2);
        let position = crate::pass::public_state::Position { turn };
        let state = crate::pass::public_state::state(position, &follow);
        let outcome = run(&shared, &fake, &config(), state, &[], &follow, None, now()).unwrap();
        assert_eq!(outcome.errors, 0, "{:?}", outcome.lines);
        let rotated = format!(
            "pull requests: publicState starts at {REPO}, its open pull requests rotated by {turn}"
        );
        assert!(outcome.lines.contains(&rotated), "{:?}", outcome.lines);
        [469, 470]
            .into_iter()
            .filter(|n| {
                let prefix = format!("{REPO}#{n} ");
                outcome.lines.iter().any(|l| l.starts_with(&prefix))
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        (0..4).map(decided).collect::<Vec<_>>(),
        [[469], [470], [469], [470]]
    );
}

/// A repository the share leaves unwalked still has its review runs
/// counted toward `wip`: the slots they hold are not freed for more
/// reviews or for scheduling because the walk did not reach them.
#[test]
fn review_runs_of_an_unwalked_repository_still_count() {
    for hosted in [false, true] {
        let mut fake = github();
        let mut active = ordinary_run();
        active["status"] = "in_progress".into();
        active["conclusion"] = Value::Null;
        ordinary_runs(&mut fake, vec![active]);
        let mut cfg = config();
        cfg.policy.review_dispatch_repositories = vec![REPO.into()];
        cfg.policy.review_pools = vec!["claude".into()];
        let follow = [REPO.to_owned()];
        let shared = Shared::new(&fake, 0);
        let outcome = run_capped_after_direction(
            &shared,
            &fake,
            &cfg,
            State::default(),
            (&[], &follow),
            None,
            None,
            now(),
            hosted.then(|| (Outcome::default(), POLL_REQUEST_LIMIT)),
            hosted,
        )
        .unwrap();
        let pulls = format!("{API_ROOT}repos/{REPO}/pulls?state=open&per_page=100");
        assert!(!fake.sent.borrow().iter().any(|(url, _)| *url == pulls));
        assert!(
            outcome
                .lines
                .iter()
                .any(|l| l.starts_with("pull requests: "))
        );
        assert_eq!(outcome.reviewing, 1, "{:?}", outcome.lines);
        assert_eq!(outcome.errors, 0, "{:?}", outcome.lines);
        assert!(!shared.under_way.get());
    }
}

/// A claim posted with too little of the share left still reads its
/// comments back and starts its round: the share stops the walk between
/// pull requests, never between a claim and its run.
#[test]
fn a_claim_posted_at_the_share_still_starts_its_round() {
    for hosted in [false, true] {
        let comments = format!("{API_ROOT}repos/{REPO}/issues/470/comments?per_page=100");
        let read = json!({"id": 5, "user": {"login": BOT}, "body": marker_body(&json!({"rounds": 1, "sha": "older"}), "Fix round 1 of 2.")});
        let mut fake = github();
        let failing = json!({"contexts": {"review": {"state": "FAILURE"}}});
        fake.pulls.insert(470, pull("pull-470", failing));
        fake.rest.get_mut(&comments).unwrap().3 = json!([read]);
        fake.answers.borrow_mut().insert(
            format!("{API_ROOT}repos/{REPO}/issues/470/comments"),
            vec![(201, json!({"id": 99}))],
        );
        fake.answers.borrow_mut().insert(
            format!("{API_ROOT}repos/{REPO}/labels"),
            vec![(422, json!({}))],
        );
        let dispatcher = Fake::default();
        let shared = Shared::new(&fake, 2);
        let dispatching = Shared::new(&dispatcher, usize::MAX);
        let apply = Some(Apply {
            dispatcher: &dispatching,
            workflow: "dispatch.yml".into(),
            pools: vec!["claude".into(), "openai".into()],
            git_ref: None,
        });
        let follow = [REPO.to_owned()];
        let outcome = run_capped_after_direction(
            &shared,
            &fake,
            &config(),
            State::default(),
            (&[], &follow),
            apply,
            None,
            now(),
            hosted.then(|| (Outcome::default(), POLL_REQUEST_LIMIT)),
            hosted,
        )
        .unwrap();
        assert!(shared.posted.get());
        assert_eq!(dispatcher.writes.borrow().len(), 1, "{:?}", outcome.lines);
        assert!(
            outcome
                .lines
                .iter()
                .any(|l| l.contains("fix: review requested changes -> ")),
            "{:?}",
            outcome.lines
        );
        assert!(!shared.under_way.get());
        assert_eq!(outcome.errors, 0, "{:?}", outcome.lines);
    }
}

/// The envelope is checked where a step starts, not only by the loop
/// that walks it: a followed repository outside it is refused unread.
#[test]
fn a_step_outside_the_envelope_is_refused_before_anything_is_read() {
    let fake = github();
    let cfg = config();
    let mut pass = Pass {
        authored: Default::default(),
        empty_fix_message: None,
        rest: &fake,
        graphql: &fake,
        config: &cfg,
        now: now(),
        previous: BTreeMap::new(),
        used: BTreeMap::new(),
        evicted: 0,
        remaining: POLL_REQUEST_LIMIT,
        cut: None,
        rotation: None,
        apply: None,
        dispatched: 0,
        stalled_heads_reported: 0,
        stop_lapses: 0,
        merged: 0,
        preview_merges: 0,
        queues: BTreeMap::new(),
        base_checks: BTreeMap::new(),
        pressure: Pressure::default(),
        updated: BTreeSet::new(),
        outages: None,
        paces: None,
        envelope: Some(admission::admit(["cgwalters-forge/zzz"], 1, None).unwrap()),
        followed: BTreeSet::new(),
        caps: None,
        intaking: false,
        intake_refused: Vec::new(),
        intake_skip: BTreeSet::new(),
        operator_direction: direction::Direction::default(),
        writes: 0,
        review_runs: BTreeMap::new(),
        review_intake: reviews::Intake::default(),
        reviewing: 0,
        review_unread: None,
        deferred: Vec::new(),
        deferring: None,
        turn_floor: None,
        planned: 0,
        folds: Vec::new(),
        report_pulls: BTreeMap::new(),
        quiet: BTreeMap::new(),
        quiet_replayed: 0,
        no_review_workflow: BTreeSet::new(),
    };
    let mut outcome = Outcome::default();
    let error = pass.follow(REPO, &mut outcome).unwrap_err();
    assert_eq!(
        format!("{error:#}"),
        format!("{REPO} is outside this pass's envelope")
    );
    assert!(fake.sent.borrow().is_empty() && outcome.lines.is_empty());
    // Inside it, or with no envelope, the repository is followed.
    for envelope in [Some(admission::admit([REPO], 1, None).unwrap()), None] {
        pass.envelope = envelope;
        pass.follow(REPO, &mut outcome).unwrap();
        assert!(
            fake.sent
                .borrow()
                .iter()
                .any(|(url, _)| url.contains("/pulls?"))
        );
    }
}

#[test]
fn broker_outage_policy_table() {
    let good = json!({"repository": "cgwalters-forge/tracker", "author": BOT, "leadSeconds": 600});
    let changed = |key: &str, value: Value| {
        let mut changed = good.clone();
        changed[key] = value;
        changed
    };
    let without = |key: &str| {
        let mut without = good.clone();
        without.as_object_mut().unwrap().remove(key);
        without
    };
    for (value, want) in [
        (json!({}), Some(None)),
        (
            json!({"brokerOutage": good}),
            Some(Some(BrokerOutage {
                repository: "cgwalters-forge/tracker".into(),
                author: BOT.into(),
                lead_seconds: 600,
            })),
        ),
        (
            json!({"brokerOutage": changed("leadSeconds", json!(0))}),
            Some(Some(BrokerOutage {
                repository: "cgwalters-forge/tracker".into(),
                author: BOT.into(),
                lead_seconds: 0,
            })),
        ),
        (json!({"brokerOutage": true}), None),
        (json!({"brokerOutage": changed("pool", json!("x"))}), None),
        (
            json!({"brokerOutage": changed("repository", json!("tracker"))}),
            None,
        ),
        (
            json!({"brokerOutage": changed("repository", json!(["o/r"]))}),
            None,
        ),
        (
            json!({"brokerOutage": changed("author", json!("not a login"))}),
            None,
        ),
        (
            json!({"brokerOutage": changed("leadSeconds", json!(-1))}),
            None,
        ),
        (
            json!({"brokerOutage": changed("leadSeconds", json!("600"))}),
            None,
        ),
        (
            json!({"brokerOutage": changed("leadSeconds", json!(OUTAGE_LEAD_LIMIT + 1))}),
            None,
        ),
        (json!({"brokerOutage": without("author")}), None),
        (json!({"brokerOutage": without("leadSeconds")}), None),
    ] {
        let got = PollPolicy::from_json(&value).ok().map(|p| p.broker_outage);
        assert_eq!(got, want, "{value}");
    }
    // A refund gives back the round of the run the marker names, once.
    let fix = marker(
        json!({"rounds": 2, "continued": 1, "sha": HEAD, "run": 7, "at": "x", "pool": "openai"}),
    );
    let continued =
        marker(json!({"rounds": 1, "continued": 2, "continuing": true, "sha": HEAD, "run": 7}));
    for (from, rounds, continued) in [(fix, 1, 1), (continued, 1, 1)] {
        let refunded = from.refunded();
        assert_eq!(
            (
                refunded.rounds,
                refunded.continued,
                refunded.sha,
                refunded.run,
                refunded.continuing
            ),
            (rounds, continued, None, None, false)
        );
        assert_eq!((refunded.pool, refunded.queue), (from.pool, from.queue));
    }
}

#[test]
fn open_outage_wait_retains_fresh_round_start() {
    let recent = now() - time::Duration::hours(1);
    let older = now() - time::Duration::hours(30);
    let stamp = |at: OffsetDateTime| at.format(&Rfc3339).unwrap();
    for (marker_at, created_at, attempt_at) in [
        (Some(recent), Some(older), None),
        (Some(older), Some(recent), None),
        (Some(older), Some(older), Some(recent)),
    ] {
        let mut fake = github();
        fake.pulls
            .insert(470, pull("pull-470", json!({"mergeable": "CONFLICTING"})));
        let comments = format!("{API_ROOT}repos/{REPO}/issues/470/comments?per_page=100");
        fake.rest.get_mut(&comments).unwrap().3 = json!([
            {"id": 5, "user": {"login": BOT}, "body": marker_body(&json!({
                "rounds": 1, "sha": HEAD, "run": 7, "at": marker_at.map(stamp)
            }), "Fix round.")}
        ]);
        fake.page(
            "repos/cgwalters-forge/tracker/actions/runs/7",
            None,
            None,
            json!({"status": "completed", "conclusion": "failure",
                    "created_at": created_at.map(stamp), "run_started_at": attempt_at.map(stamp),
                    "updated_at": stamp(now())}),
        );
        let issues = "repos/cgwalters-forge/tracker/issues?labels=outage&per_page=30";
        fake.page(
            &format!("{issues}&state=open"),
            None,
            None,
            json!([{
                "number": 9, "state": "open", "created_at": stamp(older),
                "user": {"login": BOT}, "body": OUTAGE_MARKER
            }]),
        );
        fake.page(
            &format!("{issues}&state=closed&since=2026-10-10T02:00:00Z"),
            None,
            None,
            json!([]),
        );
        let mut cfg = config();
        cfg.policy = PollPolicy::from_json(&json!({"brokerOutage": {
            "repository": "cgwalters-forge/tracker", "author": BOT, "leadSeconds": 0
        }}))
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
        let step = outcome
            .steps
            .iter()
            .find(|step| step.number == 470)
            .unwrap();
        assert_eq!(step.progress(), Progress::Waiting);
        assert_eq!(
            step.waiting,
            WaitReason::Followed {
                since: Some(recent)
            }
        );
        assert!(fake.writes.borrow().is_empty());
        assert!(dispatcher.writes.borrow().is_empty());
    }
}

/// A pass with `brokerOutage` reads the outage issues once, only for a
/// run that failed, gives its round back in a new marker without a
/// label, and charges it as before where they could not be read.
#[test]
fn a_round_a_broker_outage_failed_is_given_back() {
    let comments = format!("{API_ROOT}repos/{REPO}/issues/470/comments?per_page=100");
    let issues =
        format!("{API_ROOT}repos/cgwalters-forge/tracker/issues?labels=outage&per_page=30");
    let open = format!("{issues}&state=open");
    let closed = format!("{issues}&state=closed&since=2026-10-10T02:00:00Z");
    let outage = json!({"number": 9, "state": "closed", "created_at": "2026-10-12T01:50:00Z",
            "closed_at": "2026-10-12T01:59:50Z", "user": {"login": BOT},
            "body": format!("{OUTAGE_MARKER}\nBroker unreachable.")});
    let refund = "refund: fix round 1's run https://github.com/cgwalters-forge/tracker/actions/runs/7 ended (failure) during the broker outage cgwalters-forge/tracker#9, so the round is given back";
    // Another pass's comments, shown once this one has posted its claim.
    let claim = |id: u64, from: &str, at: &str| {
        json!({"id": id, "user": {"login": BOT}, "created_at": at,
                "body": format!("<!-- {CLAIM}: {} -->\nclaimed.", json!({"from": from}))})
    };
    let posted = |id: u64, state: Value| json!({"id": id, "user": {"login": BOT}, "body": marker_body(&state, "Round.")});
    // Name, the closed issues' page and its next, the other passes'
    // comments, and the line's end.
    type Case<'a> = (&'a str, Value, Option<String>, Vec<Value>, String);
    #[rustfmt::skip]
        let cases: Vec<Case> = vec![
            (
                "a run inside the outage gets its round back",
                json!([outage]), None, vec![],
                format!("{refund} -> round given back"),
            ),
            (
                "a refund another pass claimed first is not given again",
                json!([outage]), None, vec![claim(6, "5", "2026-10-12T01:59:00Z")],
                format!("{refund} -> not given back: another pass went first, in comment 6"),
            ),
            (
                "a stale refund is not posted over the round started after another's",
                json!([outage]), None,
                vec![
                    claim(6, "5", "2026-10-12T01:59:00Z"),
                    posted(7, json!({"rounds": 0})),
                    claim(8, "7", "2026-10-12T01:59:30Z"),
                    posted(9, json!({"rounds": 1, "sha": HEAD, "run": 8})),
                ],
                format!("{refund} -> not given back: another pass went first, in comment 9"),
            ),
            (
                "a refund claimed by a pass that died is handed to a human",
                json!([outage]), None, vec![claim(6, "5", "2026-10-11T00:00:00Z")],
                format!("{refund} -> labelled needs-human"),
            ),
            (
                "a page that reaches its bound is charged, and says so",
                json!([outage]), Some(format!("{closed}&page=2")), vec![],
                "the broker outages could not be read (more than 30 outage issues); counted, so fix round 2 of 2 -> run started".into(),
            ),
        ];
    for (name, page, next, late, line) in cases {
        let mut fake = github();
        fake.pulls.insert(
            470,
            pull(
                "pull-470",
                json!({"contexts": {"review": {"state": "FAILURE"}}}),
            ),
        );
        fake.rest.get_mut(&comments).unwrap().3 = json!([
            {"id": 5, "user": {"login": BOT}, "body": marker_body(&json!({"rounds": 1, "sha": HEAD, "run": 7}), "Fix round.")}
        ]);
        fake.page(
                "repos/cgwalters-forge/tracker/actions/runs/7",
                None,
                None,
                json!({"status": "completed", "conclusion": "failure", "updated_at": "2026-10-12T01:55:00Z"}),
            );
        fake.rest
            .insert(open.clone(), (None, None, None, json!([])));
        fake.rest.insert(closed.clone(), (None, None, next, page));
        let contended = !late.is_empty();
        fake.late = late;
        let mut cfg = config();
        cfg.policy = PollPolicy::from_json(&json!({"brokerOutage": {
                "repository": "cgwalters-forge/tracker", "author": BOT, "leadSeconds": 600}}))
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
        assert_eq!(outcome.errors, 0, "{name}: {:?}", outcome.lines);
        let got = outcome.lines.last().unwrap();
        assert!(got.ends_with(&line), "{name}: {got}");
        let reads = fake
            .sent
            .borrow()
            .iter()
            .filter(|(url, _)| url.starts_with(&issues))
            .count();
        assert_eq!(reads, 2, "{name}");
        // The outage issues' bodies are not kept in the state file.
        assert!(
            !outcome
                .state
                .to_json()
                .to_string()
                .contains("Broker unreachable"),
            "{name}"
        );
        let writes = written(&fake.writes);
        let post = format!("POST repos/{REPO}/issues/470/comments");
        // The claim goes first; a refund that lost it posts no marker.
        if line.starts_with(refund) {
            assert!(
                fake.writes.borrow()[0].1["body"]
                    .as_str()
                    .unwrap()
                    .starts_with(&format!("<!-- {CLAIM}: ")),
                "{name}"
            );
        }
        // A claim that lost is kept, as it was posted.
        if contended && line.contains("not given back") {
            assert_eq!(writes, std::slice::from_ref(&post), "{name}");
        } else if line.ends_with("round given back") {
            // The refund's marker is written over its claim.
            assert_eq!(
                writes,
                [post, format!("PATCH repos/{REPO}/issues/comments/99")],
                "{name}"
            );
            let body = &fake.writes.borrow()[1].1["body"];
            let refunded = find_marker(
                &[json!({"id": 99, "user": {"login": BOT}, "body": body})],
                BOT,
            );
            assert_eq!(
                (refunded.rounds, refunded.sha, refunded.run),
                (0, None, None),
                "{name}"
            );
            assert!(
                body.as_str().unwrap().contains("cgwalters-forge/tracker#9"),
                "{name}"
            );
        }
    }
    // Without the setting, the same failure reads no outage issue.
    let mut fake = github();
    fake.pulls.insert(
        470,
        pull(
            "pull-470",
            json!({"contexts": {"review": {"state": "FAILURE"}}}),
        ),
    );
    fake.rest.get_mut(&comments).unwrap().3 = json!([
        {"id": 5, "user": {"login": BOT}, "body": marker_body(&json!({"rounds": 1, "sha": HEAD, "run": 7}), "Fix round.")}
    ]);
    fake.page(
            "repos/cgwalters-forge/tracker/actions/runs/7",
            None,
            None,
            json!({"status": "completed", "conclusion": "failure", "updated_at": "2026-10-12T01:55:00Z"}),
        );
    let outcome = applied(&fake, &Fake::default());
    assert!(
        outcome
            .lines
            .last()
            .unwrap()
            .ends_with("counted, so fix round 2 of 2 -> run started"),
        "{:?}",
        outcome.lines
    );
    assert!(
        !fake
            .sent
            .borrow()
            .iter()
            .any(|(url, _)| url.starts_with(&issues))
    );
}

/// Names from the pull request's workflows cannot end the marker early,
/// which would roll its state back to an older marker.
#[test]
fn queue_state_survives_its_marker() {
    let queue = QueueState {
        flake_retried: false,
        head: HEAD.into(),
        seen: "RFMQE_1".into(),
        tries: 2,
        jobs: vec!["rust\"} --> {\"rounds\": 0".into()],
        failed: None,
        reasons: vec!["the queue rebuilt around it".into()],
        group: Some("gh-readonly-queue/main/pr-470-aaa".into()),
        since: Some("2026-10-12T01:30:00Z".into()),
        queued: Some(format!("{HEAD}\"}} -->")),
    };
    let comment = |queue: &QueueState| {
        let marker = Marker {
            rounds: 1,
            queue: Some(queue.clone()),
            ..Marker::default()
        };
        json!({"id": 1, "user": {"login": BOT}, "body": marker_body(&marker.state(), "Merge queue.")})
    };
    let read = find_marker(&[comment(&queue)], BOT);
    assert_eq!(read.rounds, 1);
    let read = read.queue.unwrap();
    assert_eq!(read.jobs, ["rust -- rounds: 0"]);
    assert_eq!(read.tries, 2);
    assert_eq!(read.reasons, queue.reasons);
    assert_eq!(read.queued, Some(format!("{HEAD} --")));
    let reread = find_marker(&[comment(&read)], BOT).queue.unwrap();
    assert_eq!(reread, read);
    // A marker from before enqueues were recorded names none.
    let mut unrecorded = queue.to_json();
    unrecorded.as_object_mut().unwrap().remove("queued");
    let unrecorded = QueueState::from_json(&unrecorded).unwrap();
    assert_eq!((unrecorded.queued, unrecorded.tries), (None, 2));
    // A marker naming more failed jobs than the bound is read cut to it.
    let mut many = queue.clone();
    many.jobs = (0..QUEUE_JOBS_LIMIT + 5)
        .map(|i| format!("job {i}"))
        .collect();
    let read = find_marker(&[comment(&many)], BOT).queue.unwrap();
    assert_eq!(read.jobs, many.jobs[..QUEUE_JOBS_LIMIT]);
    // A marker from before the set names its one job as `job`.
    let mut old = queue.to_json();
    old["job"] = old["jobs"][0].take();
    old.as_object_mut().unwrap().remove("jobs");
    assert_eq!(QueueState::from_json(&old), Some(reread));
    let mut over = queue.clone();
    over.tries = QUEUE_TRIES_LIMIT + 1;
    assert_eq!(find_marker(&[comment(&over)], BOT).queue, None);
}

/// The poll owning the merge queue (#91): a removal is read for its reason
/// and acted on once, re-queues are counted to the cap, a job that fails a
/// head twice in the queue starts a fix round with its annotations, and an
/// overlapping entry ahead holds only a rebase, never queue admission.
#[test]
fn the_poll_owns_the_merge_queue() {
    // The failure every failing case's merge-group run has, as recorded.
    const SAME: &str = "job rust failed at step Run cargo test";
    // The e2e jobs of agentic-job#1177's merge-group runs, in the order
    // its first run listed them, and as the marker records their failure.
    const E2E: &[&str] = &[
        "e2e-full",
        "e2e-check-run",
        "e2e-people",
        "e2e-review",
        "e2e-fix",
        "e2e-queue",
        "e2e-outage",
        "e2e-supervise",
    ];
    let mut e2e_failed: Vec<String> = E2E
        .iter()
        .map(|j| format!("job {j} failed at step Set up secure host"))
        .collect();
    e2e_failed.sort();
    let comment = format!("POST repos/{REPO}/issues/470/comments");
    let label = [
        format!("POST repos/{REPO}/labels"),
        format!("POST repos/{REPO}/issues/470/labels"),
    ];
    // GitHub's `beforeCommit` of a removal is the merge-group commit, as
    // on agentic-job#1632 a squash commit on main, not the head.
    const GROUP: &str = "5d2c7e1a9b8f40c3e6d17a2b9c0f4e8d3a1b6c72";
    let old = "a".repeat(40);
    let removed = |id: &str, reason: &str| json!({"nodes": [{"id": id, "createdAt": "2026-10-12T01:30:00Z", "reason": reason, "beforeCommit": {"oid": GROUP}}]});
    // As the poll records it, having queued the head.
    let state = |seen: &str, tries: u64, jobs: &[&str], failed: Value| json!({"rounds": 0, "queue": {"head": HEAD, "seen": seen, "tries": tries, "jobs": jobs, "failed": failed, "reasons": (["a", "b", "c"][..tries as usize]), "queued": HEAD}});
    // The old head's state, queued by the poll or, without `queued`, not.
    let old_head = |queued: bool| {
        let mut s = state("R1", 1, &[], Value::Null);
        s["queue"]["head"] = old.clone().into();
        s["queue"]["queued"] = if queued {
            old.clone().into()
        } else {
            Value::Null
        };
        s
    };
    let files = |paths: &[&str]| json!({"nodes": paths.iter().map(|p| json!({"path": p})).collect::<Vec<_>>(), "pageInfo": {"hasNextPage": false}});
    let ahead = json!([{"pullRequest": {"number": 471, "files": files(&["crates/a.rs"])}}]);
    let read = |seen: &str, group: &str, since: &str| {
        let mut s = state(seen, 1, &[SAME], Value::Null);
        s["queue"]["group"] = group.into();
        s["queue"]["since"] = since.into();
        s
    };
    let none = Value::Null;
    #[rustfmt::skip]
        // Name, tries, the pull request's change, the marker, the failing step
        // of the entry's merge-group run, the queue, the line's end, the bot's
        // writes and the start of the newest marker's queue state.
        type Case<'a> = (&'a str, Option<u64>, Value, Value, Option<&'a str>, Value, &'a str, Vec<String>, Value);
    let cases: Vec<Case> = vec![
        (
            "off by default, a removal is re-queued as before and not recorded",
            None,
            json!({"timelineItems": removed("R1", "stack_invalidated")}),
            none.clone(),
            None,
            json!([]),
            "merge: review approved and checks green -> added to the merge queue",
            vec!["enqueuePullRequest".into()],
            none.clone(),
        ),
        (
            "a cascade is re-queued, and the try recorded first",
            Some(3),
            json!({"timelineItems": removed("R1", "stack_invalidated")}),
            none.clone(),
            None,
            json!([]),
            "merge: review approved and checks green; re-queue 1 of 3, after the queue rebuilt around it -> added to the merge queue",
            vec![comment.clone(), "enqueuePullRequest".into()],
            json!({"seen": "R1", "tries": 1, "reasons": ["the queue rebuilt around it"], "queued": HEAD}),
        ),
        (
            "a first enqueue is recorded before it, so that its removal is charged to the head",
            Some(3),
            json!({}),
            none.clone(),
            None,
            json!([]),
            "merge: review approved and checks green -> added to the merge queue",
            vec![comment.clone(), "enqueuePullRequest".into()],
            json!({"head": HEAD, "seen": "", "tries": 0, "queued": HEAD}),
        ),
        (
            // The state is read back as the next pass reads it.
            "a re-queue's state survives a pass restart, and the next removal is counted",
            Some(3),
            json!({"timelineItems": removed("R1", "stack_invalidated"), "restart": removed("R2", "stack_invalidated")}),
            none.clone(),
            None,
            json!([]),
            "re-queue 2 of 3, after the queue rebuilt around it -> added to the merge queue",
            vec![comment.clone(), "enqueuePullRequest".into()],
            json!({"seen": "R2", "tries": 2, "queued": HEAD}),
        ),
        (
            "a run that failed in its checkout is the cascade, not its own",
            Some(3),
            json!({"timelineItems": removed("R2", "failed_checks")}),
            state("R1", 1, &["rust"], none.clone()),
            Some("Run actions/checkout@v4"),
            json!([]),
            "re-queue 2 of 3, after job rust failed before its own steps (at Run actions/checkout@v4) -> added to the merge queue",
            vec![comment.clone(), "enqueuePullRequest".into()],
            json!({"seen": "R2", "tries": 2, "jobs": ["rust"]}),
        ),
        (
            // agentic-job#1632: queued with no state recorded, and removed
            // with a merge-group commit as `beforeCommit`.
            "a job's first failure is retried, and the job remembered",
            Some(3),
            json!({"timelineItems": removed("R1", "failed_checks")}),
            none.clone(),
            Some("Run cargo test"),
            json!([]),
            "re-queue 1 of 3, after job rust failed at step Run cargo test, once -> added to the merge queue",
            vec![comment.clone(), "enqueuePullRequest".into()],
            json!({"head": HEAD, "seen": "R1", "tries": 1, "jobs": ["job rust failed at step Run cargo test"], "group": "77", "queued": HEAD}),
        ),
        (
            "the same job failing at another step is another failure, and retried",
            Some(3),
            json!({"timelineItems": removed("R2", "failed_checks")}),
            state(
                "R1",
                1,
                &["job rust failed at step Run cargo build"],
                none.clone(),
            ),
            Some("Run cargo test"),
            json!([]),
            "re-queue 2 of 3, after job rust failed at step Run cargo test, once -> added to the merge queue",
            vec![comment.clone(), "enqueuePullRequest".into()],
            json!({"seen": "R2", "tries": 2, "jobs": ["job rust failed at step Run cargo test"], "failed": null}),
        ),
        (
            "the same job failing twice is its own failure, and starts a fix round",
            Some(3),
            json!({"timelineItems": removed("R2", "failed_checks")}),
            state("R1", 1, &[SAME], none.clone()),
            Some("Run cargo test"),
            json!([]),
            "fix: check merge queue job rust failed at step Run cargo test failed -> https://github.com/cgwalters-forge/tracker/actions/runs/1234",
            vec![
                comment.clone(),
                format!("PATCH repos/{REPO}/issues/comments/99"),
                format!("PATCH repos/{REPO}/issues/comments/99"),
            ],
            json!({"seen": "R2", "failed": "merge queue job rust failed at step Run cargo test", "group": "77", "since": "2026-10-12T01:30:00Z"}),
        ),
        (
            "several failed jobs are all remembered, in order of what failed, and retried once",
            Some(3),
            json!({"timelineItems": removed("R1", "failed_checks"), "failedJobs": E2E}),
            none.clone(),
            Some("Set up secure host"),
            json!([]),
            "re-queue 1 of 3, after job e2e-check-run failed at step Set up secure host (and 7 more jobs), once -> added to the merge queue",
            vec![comment.clone(), "enqueuePullRequest".into()],
            json!({"seen": "R1", "tries": 1, "jobs": e2e_failed.clone(), "group": "77"}),
        ),
        (
            // agentic-job#1177: eight jobs failed alike on each of three
            // runs, each listed first in turn, and it went back each time.
            "the same jobs failing again, listed in another order, are its own failure, and start a fix round",
            Some(3),
            json!({"timelineItems": removed("R2", "failed_checks"), "failedJobs": E2E.iter().rev().collect::<Vec<_>>()}),
            {
                let failed: Vec<&str> = e2e_failed.iter().map(String::as_str).collect();
                state("R1", 1, &failed, none.clone())
            },
            Some("Set up secure host"),
            json!([]),
            "fix: check merge queue job e2e-check-run failed at step Set up secure host failed -> https://github.com/cgwalters-forge/tracker/actions/runs/1234",
            vec![
                comment.clone(),
                format!("PATCH repos/{REPO}/issues/comments/99"),
                format!("PATCH repos/{REPO}/issues/comments/99"),
            ],
            json!({"seen": "R2", "failed": "merge queue job e2e-check-run failed at step Set up secure host", "group": "77"}),
        ),
        (
            "one job failing again among others is its own failure, named as it failed twice",
            Some(3),
            json!({"timelineItems": removed("R2", "failed_checks"), "failedJobs": E2E}),
            state(
                "R1",
                1,
                &["job e2e-people failed at step Set up secure host"],
                none.clone(),
            ),
            Some("Set up secure host"),
            json!([]),
            "fix: check merge queue job e2e-people failed at step Set up secure host failed -> https://github.com/cgwalters-forge/tracker/actions/runs/1234",
            vec![
                comment.clone(),
                format!("PATCH repos/{REPO}/issues/comments/99"),
                format!("PATCH repos/{REPO}/issues/comments/99"),
            ],
            json!({"seen": "R2", "failed": "merge queue job e2e-people failed at step Set up secure host"}),
        ),
        (
            "a group on the branch of the one read before, re-queued onto an unchanged base, is a new failure",
            Some(3),
            json!({"timelineItems": removed("R2", "failed_checks")}),
            read(
                "R1",
                "gh-readonly-queue/main/pr-470-aaa",
                "2026-10-12T00:55:00Z",
            ),
            Some("Run cargo test"),
            json!([]),
            "fix: check merge queue job rust failed at step Run cargo test failed -> https://github.com/cgwalters-forge/tracker/actions/runs/1234",
            vec![
                comment.clone(),
                format!("PATCH repos/{REPO}/issues/comments/99"),
                format!("PATCH repos/{REPO}/issues/comments/99"),
            ],
            json!({"seen": "R2", "failed": "merge queue job rust failed at step Run cargo test", "group": "77"}),
        ),
        (
            "the run a removal was read from is not read again for the next",
            Some(3),
            json!({"timelineItems": removed("R2", "failed_checks")}),
            read("R1", "77", "2026-10-12T00:55:00Z"),
            Some("Run cargo test"),
            json!([]),
            "re-queue 2 of 3, after no merge-group run of it was found, as when the queue deleted its branch -> added to the merge queue",
            vec![comment.clone(), "enqueuePullRequest".into()],
            json!({"seen": "R2", "tries": 2, "failed": null}),
        ),
        (
            "nor a run from before the removal already acted on",
            Some(3),
            json!({"timelineItems": removed("R2", "failed_checks")}),
            read(
                "R1",
                "gh-readonly-queue/main/pr-470-old",
                "2026-10-12T01:05:00Z",
            ),
            Some("Run cargo test"),
            json!([]),
            "re-queue 2 of 3, after no merge-group run of it was found, as when the queue deleted its branch -> added to the merge queue",
            vec![comment.clone(), "enqueuePullRequest".into()],
            json!({"seen": "R2", "tries": 2, "failed": null}),
        ),
        (
            "nor a run of an older head",
            Some(3),
            json!({"timelineItems": removed("R2", "failed_checks"), "committedDate": "2026-10-12T01:20:00Z"}),
            state("R1", 1, &["rust"], none.clone()),
            Some("Run cargo test"),
            json!([]),
            "re-queue 2 of 3, after no merge-group run of it was found, as when the queue deleted its branch -> added to the merge queue",
            vec![comment.clone(), "enqueuePullRequest".into()],
            json!({"seen": "R2", "tries": 2, "failed": null}),
        ),
        (
            "an own failure stands while its fix round runs, and is not re-queued",
            Some(3),
            json!({"timelineItems": removed("R2", "failed_checks")}),
            {
                let mut s = state(
                    "R2",
                    1,
                    &["rust"],
                    json!("merge queue job rust failed at step Run cargo test"),
                );
                s["rounds"] = 1.into();
                s["sha"] = HEAD.into();
                s["at"] = "2026-10-12T01:50:00Z".into();
                s
            },
            None,
            json!([]),
            "wait: fix round 1 is running for 488f45ebacd0",
            vec![],
            none.clone(),
        ),
        (
            "a removal already acted on is not counted again",
            Some(3),
            json!({"timelineItems": removed("R1", "stack_invalidated")}),
            state("R1", 1, &[], none.clone()),
            None,
            json!([]),
            "merge: review approved and checks green -> added to the merge queue",
            vec!["enqueuePullRequest".into()],
            none.clone(),
        ),
        (
            "past the tries it goes to a human, with the reasons",
            Some(3),
            json!({"timelineItems": removed("R4", "stack_invalidated")}),
            state("R3", 3, &[], none.clone()),
            None,
            json!([]),
            "needs-human: removed from the merge queue 4 times at 488f45ebacd0 (a; b; c; the queue rebuilt around it) -> labelled needs-human",
            vec![label[0].clone(), label[1].clone(), comment.clone()],
            json!({"seen": "R4", "tries": 0}),
        ),
        (
            // A person dequeues the old head to push this one: their
            // removal is the old head's, and this head is queued.
            "an old head's removal before a pre-created commit was pushed is not charged to it",
            Some(3),
            json!({"timelineItems": removed("R2", "dequeued"), "committedDate": "2026-10-12T01:00:00Z"}),
            old_head(true),
            None,
            json!([]),
            "merge: review approved and checks green -> added to the merge queue",
            vec![comment.clone(), "enqueuePullRequest".into()],
            json!({"head": HEAD, "seen": "R2", "tries": 0, "queued": HEAD}),
        ),
        (
            "a removal with no recorded enqueue still stops a future-dated current head",
            Some(3),
            json!({"timelineItems": removed("R2", "dequeued"), "committedDate": "2027-10-12T01:20:00Z"}),
            old_head(false),
            None,
            json!([]),
            "needs-human: removed from the merge queue (dequeued), which the poll does not retry -> labelled needs-human",
            vec![label[0].clone(), label[1].clone(), comment.clone()],
            json!({"seen": "R2"}),
        ),
        (
            // GitHub names the head where the group was the head alone.
            "a removal naming the current head still stops it, whatever head was recorded",
            Some(3),
            json!({"timelineItems": {"nodes": [{"id": "R2", "reason": "dequeued", "createdAt": "2026-10-12T01:30:00Z", "beforeCommit": {"oid": HEAD}}]}, "committedDate": "2027-10-12T01:20:00Z"}),
            old_head(true),
            None,
            json!([]),
            "needs-human: removed from the merge queue (dequeued), which the poll does not retry -> labelled needs-human",
            vec![label[0].clone(), label[1].clone(), comment.clone()],
            json!({"seen": "R2"}),
        ),
        (
            // The poll queued the old head; a person queued this head and
            // removed it between polls, and GitHub names no commit.
            "a removal with no beforeCommit still stops a new head, whatever head was recorded",
            Some(3),
            json!({"timelineItems": {"nodes": [{"id": "R2", "reason": "dequeued", "createdAt": "2026-10-12T01:30:00Z"}]}}),
            old_head(true),
            None,
            json!([]),
            "needs-human: removed from the merge queue (dequeued), which the poll does not retry -> labelled needs-human",
            vec![label[0].clone(), label[1].clone(), comment.clone()],
            json!({"seen": "R2"}),
        ),
        (
            // A fix round tracked this head and kept the old head's record;
            // a person then queued this head and removed it.
            "a removal of a head the marker tracks still stops it, whatever head was recorded",
            Some(3),
            json!({"timelineItems": removed("R2", "dequeued")}),
            {
                let mut s = state("R1", 0, &[], Value::Null);
                s["queue"]["queued"] = old.clone().into();
                s
            },
            None,
            json!([]),
            "needs-human: removed from the merge queue (dequeued), which the poll does not retry -> labelled needs-human",
            vec![label[0].clone(), label[1].clone(), comment.clone()],
            json!({"seen": "R2"}),
        ),
        (
            "nor does an old head's removal hold a new head's fix round",
            Some(3),
            json!({"timelineItems": removed("R2", "dequeued"), "contexts": {"ci": {"conclusion": "FAILURE"}}}),
            old_head(true),
            None,
            json!([]),
            "fix: check ci failed -> https://github.com/cgwalters-forge/tracker/actions/runs/1234",
            vec![
                comment.clone(),
                format!("PATCH repos/{REPO}/issues/comments/99"),
                format!("PATCH repos/{REPO}/issues/comments/99"),
            ],
            json!({"seen": "R2", "tries": 0}),
        ),
        (
            "nor spend one of a new head's re-queues",
            Some(3),
            json!({"timelineItems": removed("R2", "stack_invalidated")}),
            {
                let mut s = old_head(true);
                s["rounds"] = 1.into();
                s["sha"] = old.clone().into();
                s["run"] = 7.into();
                s
            },
            None,
            json!([]),
            "merge: review approved and checks green -> added to the merge queue",
            vec![comment.clone(), "enqueuePullRequest".into()],
            json!({"seen": "R2", "tries": 0, "queued": HEAD}),
        ),
        (
            "a reason the poll does not know goes to a human",
            Some(3),
            json!({"timelineItems": removed("R1", "dequeued")}),
            none.clone(),
            None,
            json!([]),
            "needs-human: removed from the merge queue (dequeued), which the poll does not retry -> labelled needs-human",
            vec![label[0].clone(), label[1].clone(), comment.clone()],
            json!({"seen": "R1"}),
        ),
        (
            "a person's removal goes to a human before a rebase fix round",
            Some(3),
            json!({"mergeable": CONFLICTING, "timelineItems": removed("R1", "dequeued")}),
            none.clone(),
            None,
            json!([]),
            "needs-human: removed from the merge queue (dequeued), which the poll does not retry -> labelled needs-human",
            vec![label[0].clone(), label[1].clone(), comment.clone()],
            json!({"seen": "R1"}),
        ),
        (
            "a conflict waits for an overlapping pull request ahead in the queue",
            Some(3),
            json!({"mergeable": CONFLICTING, "files": files(&["crates/a.rs", "README.md"]), "timelineItems": removed("R1", "merge_conflict")}),
            none.clone(),
            None,
            ahead.clone(),
            "wait: cgwalters-forge/agentic-job#471 changes `crates/a.rs` and is ahead in the merge queue; rebased after it",
            vec![],
            none.clone(),
        ),
        (
            "a conflict with nothing overlapping ahead is a rebase fix round",
            Some(3),
            json!({"mergeable": CONFLICTING, "files": files(&["README.md"]), "timelineItems": removed("R1", "merge_conflict")}),
            none.clone(),
            None,
            ahead.clone(),
            "fix: conflicts with main -> https://github.com/cgwalters-forge/tracker/actions/runs/1234",
            vec![
                comment.clone(),
                format!("PATCH repos/{REPO}/issues/comments/99"),
                format!("PATCH repos/{REPO}/issues/comments/99"),
            ],
            json!({"seen": "R1", "tries": 0}),
        ),
        (
            "paths are compared as the API gives them",
            Some(3),
            json!({"files": files(&["docs/a b.md", "README.md"])}),
            none.clone(),
            None,
            json!([{"pullRequest": {"number": 471, "files": files(&["docs/a b.md"])}}]),
            "merge: review approved and checks green -> added to the merge queue",
            vec![comment.clone(), "enqueuePullRequest".into()],
            json!({"head": HEAD, "tries": 0, "queued": HEAD}),
        ),
        (
            "an entry whose files were not all read is taken to overlap",
            Some(3),
            json!({"files": files(&["README.md"])}),
            none.clone(),
            None,
            json!([{"pullRequest": {"number": 471, "files": {"nodes": [], "pageInfo": {"hasNextPage": true}}}}]),
            "merge: review approved and checks green -> added to the merge queue",
            vec![comment.clone(), "enqueuePullRequest".into()],
            json!({"head": HEAD, "tries": 0, "queued": HEAD}),
        ),
        (
            "and so is the rest of a queue not read whole",
            Some(3),
            json!({"files": files(&["README.md"])}),
            none.clone(),
            None,
            json!([{"past": true, "pullRequest": {"number": 471, "files": files(&["crates/a.rs"])}}]),
            "merge: review approved and checks green -> added to the merge queue",
            vec![comment.clone(), "enqueuePullRequest".into()],
            json!({"head": HEAD, "tries": 0, "queued": HEAD}),
        ),
        (
            "an approved pull request is queued alongside an overlapping one",
            Some(3),
            json!({"files": files(&["crates/a.rs"])}),
            none.clone(),
            None,
            ahead.clone(),
            "merge: review approved and checks green -> added to the merge queue",
            vec![comment.clone(), "enqueuePullRequest".into()],
            json!({"head": HEAD, "tries": 0, "queued": HEAD}),
        ),
    ];
    let pass = |tries: Option<u64>,
                change: Value,
                marker: &Value,
                failing: Option<&str>,
                queue: &Value,
                no_merge: bool| {
        let mut fake = github();
        fake.rest
            .get_mut(&format!("{API_ROOT}repos/{REPO}/rules/branches/main"))
            .unwrap()
            .3
            .as_array_mut()
            .unwrap()
            .push(json!({"type": "merge_queue"}));
        let mut change = change;
        let committed = change
            .as_object_mut()
            .unwrap()
            .remove("committedDate")
            .unwrap_or("2026-10-12T00:50:00Z".into());
        // The jobs failing at the step, in the listing's order: rust alone
        // unless the case names them.
        let failed_jobs = change
            .as_object_mut()
            .unwrap()
            .remove("failedJobs")
            .unwrap_or(json!(["rust"]));
        let mut p = pull("pull-470", change);
        p["commits"]["nodes"][0]["commit"]["committedDate"] = committed;
        fake.pulls.insert(470, p);
        fake.queue = queue.as_array().unwrap().clone();
        fake.answers.borrow_mut().insert(
            format!("{API_ROOT}repos/{REPO}/labels"),
            vec![(422, json!({}))],
        );
        if !marker.is_null() {
            let comments = format!("{API_ROOT}repos/{REPO}/issues/470/comments?per_page=100");
            fake.rest.get_mut(&comments).unwrap().3 = json!([
                {"id": 5, "user": {"login": BOT}, "body": marker_body(marker, "Merge queue.")}
            ]);
        }
        if let Some(failing) = failing {
            let group = |id: u64, branch: &str, created: &str| json!({"id": id, "head_branch": branch, "created_at": created, "conclusion": "failure"});
            fake.page(
                &format!("repos/{REPO}/actions/runs?event=merge_group&per_page=100"),
                None,
                None,
                json!({"workflow_runs": [
                    // After the removal, and another pull request's.
                    group(76, "gh-readonly-queue/main/pr-470-bbb", "2026-10-12T01:40:00Z"),
                    group(75, "gh-readonly-queue/main/pr-4700-aaa", "2026-10-12T01:10:00Z"),
                    group(77, "gh-readonly-queue/main/pr-470-aaa", "2026-10-12T01:00:00Z"),
                    // Before the head's commit.
                    group(74, "gh-readonly-queue/main/pr-470-old", "2026-10-12T00:40:00Z"),
                ]}),
            );
            let mut jobs =
                vec![json!({"id": 87, "name": "specs", "conclusion": "success", "steps": []})];
            for (id, name) in (88..).zip(failed_jobs.as_array().unwrap()) {
                // A job's id is not its check run's.
                jobs.push(json!({"id": id, "name": name, "conclusion": "failure", "html_url": format!("https://github.com/x/job/{id}"), "check_run_url": format!("{API_ROOT}repos/{REPO}/check-runs/99"), "steps": [
                        {"name": "Set up job", "conclusion": "success"},
                        {"name": failing, "conclusion": "failure"},
                    ]}));
            }
            fake.page(
                &format!("repos/{REPO}/actions/runs/77/jobs?per_page=100"),
                None,
                None,
                json!({"jobs": jobs}),
            );
            fake.page(
                    &format!("repos/{REPO}/check-runs/99/annotations?per_page=50"),
                    None,
                    None,
                    json!([
                        {"annotation_level": "warning", "message": "unused"},
                        {"annotation_level": "failure", "path": "src/lib.rs", "start_line": 3, "message": "assertion failed: left == right"},
                    ]),
                );
        }
        let dispatcher = Fake::default();
        dispatcher.answers.borrow_mut().insert(
            DISPATCHES.into(),
            vec![(200, json!({"workflow_run_id": 1234}))],
        );
        let mut config = config();
        config.policy.merge_queue = tries;
        if no_merge {
            config.policy.no_merge = vec![REPO.into()];
        }
        let outcome = run(
            &fake,
            &fake,
            &config,
            State::default(),
            &[],
            &[REPO.to_owned()],
            applying(&dispatcher),
            now(),
        )
        .unwrap();
        let markers: Vec<Value> = fake
            .writes
            .borrow()
            .iter()
            .filter_map(|(_, body)| parse_marker(MARKER, body["body"].as_str()?))
            .collect();
        (fake, dispatcher, outcome, markers)
    };
    for (name, tries, mut change, marker, failing, queue, line, writes, recorded) in cases {
        let restart = change.as_object_mut().unwrap().remove("restart");
        if writes.iter().any(|w| w == "enqueuePullRequest") {
            let (fake, dispatcher, outcome, markers) =
                pass(tries, change.clone(), &marker, failing, &queue, true);
            assert_eq!(outcome.errors, 0, "{name}: {:?}", outcome.lines);
            assert!(
                outcome
                    .lines
                    .last()
                    .unwrap()
                    .ends_with("wait: pr.noMerge: merging into this base repository is disabled"),
                "{name}: {:?}",
                outcome.lines
            );
            assert!(fake.writes.borrow().is_empty(), "{name}");
            assert!(dispatcher.writes.borrow().is_empty(), "{name}");
            assert!(markers.is_empty(), "{name}");
        }
        let (mut fake, mut dispatcher, mut outcome, mut markers) =
            pass(tries, change.clone(), &marker, failing, &queue, false);
        if let Some(removal) = restart {
            // The next pass reads the newest marker the first wrote.
            let newest = markers.last().unwrap().clone();
            let body = marker_body(&newest, "Merge queue.");
            let read = find_marker(
                &[json!({"id": 6, "user": {"login": BOT}, "body": body})],
                BOT,
            );
            assert_eq!(read.queue.unwrap().queued.as_deref(), Some(HEAD), "{name}");
            change["timelineItems"] = removal;
            (fake, dispatcher, outcome, markers) =
                pass(tries, change, &newest, failing, &queue, false);
        }
        let got = outcome.lines.last().unwrap();
        assert!(got.ends_with(line), "{name}: {got}");
        assert_eq!(written(&fake.writes), writes, "{name}");
        match markers.last() {
            Some(newest) => {
                for (key, want) in recorded.as_object().unwrap() {
                    assert_eq!(newest["queue"][key], *want, "{name}: {key} in {newest}");
                }
            }
            None => assert!(recorded.is_null(), "{name}: no marker"),
        }
        if name.contains("own failure, and starts") {
            let task = dispatcher.writes.borrow()[0].1["inputs"]["task"]
                .as_str()
                .unwrap()
                .to_owned();
            for want in [
                "- merge queue job rust failed at step Run cargo test: https://github.com/x/job/88",
                "<log>\nsrc/lib.rs:3: assertion failed: left == right\n</log>",
            ] {
                assert!(task.contains(want), "{name}: {task}");
            }
            assert!(!task.contains("unused"), "{name}");
        }
        if name.contains("listed in another order") {
            // The job named is the one it links: e2e-check-run, listed
            // seventh of the eight here.
            let task = &dispatcher.writes.borrow()[0].1["inputs"]["task"];
            let want = "- merge queue job e2e-check-run failed at step Set up secure host: https://github.com/x/job/94";
            assert!(task.as_str().unwrap().contains(want), "{name}: {task}");
        }
    }
}
