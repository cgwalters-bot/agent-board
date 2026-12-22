use super::*;
use crate::supervise::tests::base64;
use std::cell::RefCell;

/// Recorded from GitHub with one dry-run pass of tracker's train.cjs at
/// 1a550cc, which printed the `.txt` beside each: tracker#880 halted as it
/// is; the same with `needs-human` removed, which stalls on the wrappers'
/// commit pins (tracker#887); and 2026-10-22T16:31:43Z, when the listing of
/// open trains by creator came back empty and the pass opened a second train
/// (tracker#882). That case adds the listing without creator, which then
/// returned tracker#772, and the `.txt` is this pass's: it opens nothing.
/// Since agent-board#532 reads the wrappers' Dependabot pins, the second
/// adds the empty listing of open PRs its state=all listing implies, and
/// its `.txt` and the third's line on following v0.6.3 are this pass's.
/// Responses are trimmed to the fields the train reads, keyed by path with
/// the query decoded; null is a 404.
const CASES: &[(&str, &str, &str)] = &[
    (
        "halted",
        include_str!("../../../../fixtures/release-train/halted.json"),
        include_str!("../../../../fixtures/release-train/halted.txt"),
    ),
    (
        "wrappers-887",
        include_str!("../../../../fixtures/release-train/wrappers-887.json"),
        include_str!("../../../../fixtures/release-train/wrappers-887.txt"),
    ),
    (
        "duplicate-882",
        include_str!("../../../../fixtures/release-train/duplicate-882.json"),
        include_str!("../../../../fixtures/release-train/duplicate-882.txt"),
    ),
];

/// The key of a fixture response that answers successive reads differently.
const SEQUENCE: &str = "$sequence";

/// The key of a fixture response whose first read replaces other responses.
const THEN: &str = "$then";

/// The key of a fixture response that fails with this HTTP status.
const STATUS: &str = "$status";

struct Fake {
    responses: RefCell<serde_json::Map<String, Value>>,
    apply: bool,
    writes: RefCell<Vec<String>>,
    trees: RefCell<Vec<(String, Value)>>,
    /// Who posts the comments, and when, where a listing of them is recorded.
    bot: String,
    now: String,
}

/// `path` with its query decoded, as the fixtures key it.
fn decoded(path: &str) -> String {
    let Some((path, query)) = path.split_once('?') else {
        return path.into();
    };
    let pairs: Vec<String> = url::form_urlencoded::parse(query.as_bytes())
        .map(|(k, v)| format!("{k}={v}"))
        .collect();
    format!("{path}?{}", pairs.join("&"))
}

impl Api for Fake {
    fn secure_host_digest(&self, version: &str, source: &str, workflow: &str) -> Result<String> {
        let responses = self.responses.borrow();
        let image = responses
            .get(&format!("registry/secure-host:v{version}"))
            .context("published image tag is missing")?;
        let digest = image["digest"].as_str().context("missing digest")?;
        ensure!(
            image["attestedDigest"] == digest,
            "attestation digest mismatch"
        );
        ensure!(
            image["source"] == source && image["workflow"] == workflow,
            "attestation source or workflow mismatch"
        );
        Ok(digest.into())
    }

    fn graphql(&self, query: &str, variables: Value) -> Result<Value> {
        // Match the whole document against the fixture contract, including
        // variable declarations, alias bindings and the selection set.
        let variables = variables.as_object().unwrap();
        let count = variables.len() / 2;
        assert!((1..=25).contains(&count) && variables.len() == count * 2);
        let declarations = (0..count)
            .map(|i| format!("$owner{i}:String!,$name{i}:String!,"))
            .collect::<String>();
        let fields = (0..count)
            .map(|i| {
                format!("repo{i}:repository(owner:$owner{i},name:$name{i}){{nameWithOwner isEmpty defaultBranchRef{{target{{oid}}}}}} ")
            })
            .collect::<String>();
        assert_eq!(
            query,
            format!("query ReleaseTrainHeads({declarations}){{{fields}}}")
        );
        if let Some(response) = self.responses.borrow().get("/graphql") {
            return crate::github::response_data(response.clone());
        }
        let mut data = serde_json::Map::new();
        for i in 0..count {
            let repo = format!(
                "{}/{}",
                variables[&format!("owner{i}")].as_str().unwrap(),
                variables[&format!("name{i}")].as_str().unwrap()
            );
            let metadata = self.request("GET", &format!("/repos/{repo}"), &Value::Null)?;
            if let Some(empty) = metadata.get("empty") {
                data.insert(
                    format!("repo{i}"),
                    json!({"nameWithOwner": repo,
                    "isEmpty": empty, "defaultBranchRef": null}),
                );
                continue;
            }
            let base = string(&metadata, "/default_branch")?;
            let head = self.request(
                "GET",
                &format!("/repos/{repo}/commits/{}", encode(&base)),
                &Value::Null,
            )?;
            data.insert(
                format!("repo{i}"),
                json!({"nameWithOwner": repo, "isEmpty": false,
                "defaultBranchRef": {"target": {"oid": head["sha"]}}}),
            );
        }
        Ok(Value::Object(data))
    }

    fn request(&self, method: &str, path: &str, body: &Value) -> Result<Value> {
        if method != "GET" {
            assert!(self.apply, "a preview wrote: {method} {path}");
            if path.ends_with("/git/trees") {
                self.trees.borrow_mut().push((path.into(), body.clone()));
                let responses = self.responses.borrow();
                if let Some(expected) = responses
                    .get("expectedTreeContent")
                    .and_then(Value::as_array)
                {
                    let content: String = body["tree"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|entry| entry["content"].as_str().unwrap())
                        .collect();
                    for needle in expected {
                        assert!(content.contains(needle.as_str().unwrap()), "{content}");
                    }
                    assert!(
                        !content.contains("uses: ./.agentic-job-source/secure-host\n")
                            && !content.contains("uses: ./.agentic-job-source/secure-host #"),
                        "{content}"
                    );
                }
            }
            let mut writes = self.writes.borrow_mut();
            writes.push(format!("{method} {path}"));
            let mut id = writes.len() as u64;
            if method == "POST" && path.ends_with("/pulls") {
                let fork = writes
                    .iter()
                    .rev()
                    .find_map(|w| w.strip_prefix("POST /repos/")?.strip_suffix("/git/commits"))
                    .unwrap();
                let repo = path
                    .strip_prefix("/repos/")
                    .unwrap()
                    .strip_suffix("/pulls")
                    .unwrap();
                let head = body["head"].as_str().unwrap();
                let branch = head.split_once(':').unwrap().1;
                let pr = json!({"state": "open", "merged_at": null, "html_url": format!("https://example/{id}"),
                    "created_at": self.now, "head": {"ref": branch, "repo": {"full_name": fork}},
                    "base": {"ref": body["base"], "repo": {"full_name": repo, "default_branch": body["base"]}}});
                for state in ["all", "open"] {
                    let key = format!("/repos/{repo}/pulls?state={state}&head={head}&per_page=100");
                    self.responses.borrow_mut().insert(key, json!([pr]));
                }
            }
            if method == "POST" && path.ends_with("/comments") {
                let mut responses = self.responses.borrow_mut();
                let comments = responses
                    .entry(path)
                    .or_insert_with(|| json!([]))
                    .as_array_mut()
                    .unwrap();
                id = comments
                    .iter()
                    .filter_map(|c| c["id"].as_u64())
                    .max()
                    .unwrap_or(0)
                    + 1;
                comments.push(json!({"id": id, "user": {"login": self.bot},
                    "body": body["body"], "created_at": self.now}));
            }
            // As train.test.cjs's fake answers every write.
            return Ok(
                json!({"html_url": format!("https://example/{id}"), "id": id,
                "number": 7, "sha": "s", "title": body["title"], "labels": []}),
            );
        }
        let mut responses = self.responses.borrow_mut();
        let key = decoded(path);
        // The first read of a response with `THEN` answers its `body` and
        // replaces the responses it names, as a commit landing elsewhere would.
        if let Some(then) = responses.get(&key).and_then(|r| r.get(THEN)).cloned() {
            let body = responses[&key]["body"].clone();
            responses.insert(key.clone(), body);
            for (other, response) in then.as_object().unwrap() {
                responses.insert(other.clone(), response.clone());
            }
        }
        let body = match responses.get_mut(&key) {
            // Successive reads take a sequence's responses in turn, the last repeating.
            Some(Value::Object(o)) if o.contains_key(SEQUENCE) => {
                let sequence = o[SEQUENCE].as_array_mut().unwrap();
                match sequence.len() {
                    1 => sequence.first().cloned(),
                    _ => Some(sequence.remove(0)),
                }
            }
            // Explicit page responses above let tests simulate a changing or
            // failed read. Otherwise, slice the issue's stored comment list.
            None => key.split_once("/comments?per_page=").map(|(path, query)| {
                let (size, page) = query.split_once("&page=").unwrap();
                let (size, page): (usize, usize) = (size.parse().unwrap(), page.parse().unwrap());
                let stored = responses.get(&format!("{path}/comments"));
                json!(
                    stored
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .skip((page - 1) * size)
                        .take(size)
                        .collect::<Vec<_>>()
                )
            }),
            body => body.cloned(),
        };
        let status = match &body {
            Some(body) if body.get(STATUS).is_some() => body[STATUS].as_u64().unwrap(),
            Some(body) if !body.is_null() => return Ok(body.clone()),
            _ => 404,
        };
        Err(Http {
            method: method.into(),
            path: path.split('?').next().unwrap_or_default().into(),
            status: u16::try_from(status).unwrap(),
        }
        .into())
    }
}

fn fixture(name: &str) -> Value {
    let (_, text, _) = CASES.iter().find(|(n, _, _)| *n == name).unwrap();
    serde_json::from_str(text).unwrap()
}

/// Extend the recorded repositories with an injected registry, without live
/// registry access or a token. The producer and consumer share the image fixture.
fn host_fixture() -> Value {
    let mut f = fixture("wrappers-887");
    f["config"]["secureHost"] = json!({"fork": "cgwalters-bot/actions-1"});
    let r = &mut f["responses"];
    r["registry/secure-host:v0.6.4"] = json!({
        "digest": format!("sha256:{}", "a".repeat(64)),
        "attestedDigest": format!("sha256:{}", "a".repeat(64)),
        "source": "732db8c24295ee8d4a79de19f588e6f871d35fe0", "workflow": "release.yml"
    });
    r["/repos/cgwalters-forge/actions/pulls?state=all&head=cgwalters-bot:release-train/v0.6.4-secure-host&per_page=100"] =
        json!([]);
    r["/repos/cgwalters-forge/actions/pulls?state=open&head=cgwalters-bot:release-train/v0.6.4-secure-host&per_page=100"] =
        json!([]);
    let old = image_pin("0.6.3", &format!("sha256:{}", "b".repeat(64))).unwrap();
    r["/repos/cgwalters-forge/actions/contents/secure-host/Containerfile.pin?ref=53194b6ef757138027b8e4a7cca110cdfff08b19"] =
        json!({"encoding": "base64", "content": base64(&format!("{old}\n"))});
    // As deployed: the recorded cgwalters-agentic-job.yml keeps only release
    // pins, and the secure-host forwarder is in a file with no release pin.
    let wrapper = &r["/repos/cgwalters-forge/actions/contents/.github/workflows/cgwalters-agentic-job.yml?ref=53194b6ef757138027b8e4a7cca110cdfff08b19"];
    let text = decode(&wrapper["content"]).unwrap();
    let pin = pin_of(
        &[("wrapper".into(), text)],
        "cgwalters-forge/agentic-job",
        "agentic-job",
    )
    .unwrap();
    r[format!(
        "/repos/cgwalters-forge/actions/contents/{HOST_WRAPPER}?ref=53194b6ef757138027b8e4a7cca110cdfff08b19"
    )] = json!({"encoding": "base64", "content": base64(include_str!("../../../../fixtures/release-train/host-wrapper.yml"))});
    let smoke = include_str!("../../../../fixtures/release-train/host-smoke.yml")
        .replace("RELEASE_PIN", &pin.pin)
        .replace("VERSION", &pin.version);
    r["/repos/cgwalters-forge/actions/contents/.github/workflows/smoke.yml?ref=53194b6ef757138027b8e4a7cca110cdfff08b19"] =
        json!({"encoding": "base64", "content": base64(&smoke)});
    let files = f["config"]["wrappers"]["files"].as_array_mut().unwrap();
    files.push(json!(HOST_WRAPPER));
    files.push(json!(".github/workflows/smoke.yml"));
    f
}

const HOST_WRAPPER: &str = ".github/workflows/cgwalters-agent.yml";

fn host_merged(f: &mut Value) {
    let mut pr = f["responses"]["/repos/cgwalters-forge/agentic-job/pulls?state=all&head=cgwalters-bot:release-train/v0.6.4&per_page=100"][0].clone();
    pr["head"]["ref"] = json!("release-train/v0.6.4-secure-host");
    pr["head"]["repo"]["full_name"] = json!("cgwalters-bot/actions-1");
    pr["base"]["repo"]["full_name"] = json!("cgwalters-forge/actions");
    pr["merge_commit_sha"] = json!("c".repeat(40));
    let r = &mut f["responses"];
    r["/repos/cgwalters-forge/actions/pulls?state=all&head=cgwalters-bot:release-train/v0.6.4-secure-host&per_page=100"] =
        json!([pr]);
    r[format!(
        "/repos/cgwalters-forge/actions/compare/main...{}",
        "c".repeat(40)
    )] = json!({"status": "behind"});
    let pin = image_pin("0.6.4", &format!("sha256:{}", "a".repeat(64))).unwrap();
    r[format!(
        "/repos/cgwalters-forge/actions/contents/secure-host/Containerfile.pin?ref={}",
        "c".repeat(40)
    )] = json!({"encoding": "base64", "content": base64(&format!("{pin}\n"))});
}

#[test]
fn secure_host_producer_precedes_wrappers_and_refuses_unverified_images() {
    let mut f = host_fixture();
    f["responses"]["expectedTreeContent"] =
        json!([image_pin("0.6.4", &format!("sha256:{}", "a".repeat(64))).unwrap()]);
    let output = replay(&f, true).unwrap();
    assert!(output.contains("v0.6.4: secure-host\n"), "{output}");
    assert!(output.contains("changing secure-host/Containerfile.pin"));
    assert!(!output.contains("Opened the wrappers' pin bump"));
    for (key, value, reason) in [
        ("registry/secure-host:v0.6.4", Value::Null, "missing digest"),
        (
            "registry/secure-host:v0.6.4",
            json!({"digest": format!("sha256:{}", "a".repeat(64)), "attestedDigest": format!("sha256:{}", "b".repeat(64))}),
            "digest mismatch",
        ),
    ] {
        let mut broken = f.clone();
        broken["responses"][key] = value;
        let output = replay(&broken, true).unwrap();
        assert!(
            output.contains("Halted:") && output.contains(reason),
            "{output}"
        );
        assert!(!output.contains("/git/trees"), "{output}");
    }
    let mut missing = f.clone();
    missing["responses"]
        .as_object_mut()
        .unwrap()
        .remove("registry/secure-host:v0.6.4");
    assert!(
        replay(&missing, true)
            .unwrap()
            .contains("published image tag is missing")
    );
}

#[test]
fn wrappers_select_the_actions_commit_containing_the_matching_release_image() {
    let mut f = host_fixture();
    host_merged(&mut f);
    f["responses"]["expectedTreeContent"] = json!([
        format!(
            "cgwalters-forge/actions/secure-host@{} # zizmor: ignore[self-repository]",
            "c".repeat(40)
        ),
        "run: python3 workflow/sandbox-binary-check.py",
        "cgwalters-forge/agentic-job/.github/workflows/policy.yml@732db8c24295ee8d4a79de19f588e6f871d35fe0",
        "uses: ./.agentic-job-source/prepare",
        "uses: ./.agentic-job-source/run",
        "uses: ./.agentic-job-source/secure-host/internal\n",
        "config: ${{ runner.temp }}/agentic-job-host.toml",
        "ref: ${{ inputs.source-sha }}"
    ]);
    let output = replay(&f, true).unwrap();
    assert!(output.contains("v0.6.4: wrappers\n"), "{output}");
    assert!(output.contains("Opened the wrappers' pin bump"), "{output}");
    // Each listed file must move through one of the two edits.
    let mut neither = f.clone();
    neither["responses"][format!(
        "/repos/cgwalters-forge/actions/contents/{HOST_WRAPPER}?ref=53194b6ef757138027b8e4a7cca110cdfff08b19"
    )]["content"] = json!(base64("jobs: {}\n"));
    let output = replay(&neither, true).unwrap();
    assert!(
        output.contains(&format!(
            "{HOST_WRAPPER} has no release or secure-host pin to move"
        )),
        "{output}"
    );
    assert!(!output.contains("/git/trees"), "{output}");
    let path = format!(
        "/repos/cgwalters-forge/actions/contents/secure-host/Containerfile.pin?ref={}",
        "c".repeat(40)
    );
    f["responses"][path]["content"] = json!(base64(
        &image_pin("0.6.3", &format!("sha256:{}", "a".repeat(64))).unwrap()
    ));
    let output = replay(&f, true).unwrap();
    assert!(
        output.contains("does not match the verified release digest"),
        "{output}"
    );
    assert!(!output.contains("/git/trees"));
}

#[test]
fn complete_wrapper_edit_updates_quoted_remote_pins_and_assertions() {
    for quote in ["'", "\"", "`"] {
        let mut f = host_fixture();
        host_merged(&mut f);
        let path = "/repos/cgwalters-forge/actions/contents/.github/workflows/smoke.yml?ref=53194b6ef757138027b8e4a7cca110cdfff08b19";
        f["responses"][path]["content"] = json!(base64(&format!(
            "uses: {quote}cgwalters-forge/actions/secure-host@{}{quote}\n",
            "d".repeat(40)
        )));
        f["responses"]["expectedTreeContent"] = json!([format!(
            "{quote}cgwalters-forge/actions/secure-host@{}{quote}",
            "c".repeat(40)
        )]);
        let output = replay(&f, true).unwrap();
        assert!(output.contains("Opened the wrappers' pin bump"), "{output}");
    }
}

#[test]
fn host_action_pins_bypass_the_forwarder_and_follow_subsequent_releases() {
    for repo in ["cgwalters-forge/agentic-job", "cgwalters-forge/actions"] {
        let files = vec![(
            "workflow.yml".into(),
            format!(
                "uses: {repo}/secure-host@{} # agentic-job v0.6.3\nuses: cgwalters-forge/agentic-job/run@{}\n",
                "a".repeat(40),
                "a".repeat(40)
            ),
        )];
        let moved = repin_host(&files, &"b".repeat(40), "0.6.4").unwrap();
        assert!(moved[0].1.contains(&format!(
            "uses: cgwalters-forge/actions/secure-host@{}",
            "b".repeat(40)
        )));
        assert!(moved[0].1.contains(&format!(
            "uses: cgwalters-forge/agentic-job/run@{}",
            "a".repeat(40)
        )));
    }
    assert!(repin_host(&[], &"b".repeat(40), "0.6.4").is_err());
}

#[test]
fn host_repin_moves_only_uses_lines_and_keeps_test_strings() {
    // From actions' lint/tests/review_wrapper.rs, a configured wrapper file:
    // unparseable and refused pins in strings must neither stall nor move.
    let test = format!(
        concat!(
            "const LOCAL_HOST: &str = \"./.agentic-job-source/secure-host\";\n",
            "    .strip_prefix(\"cgwalters-forge/actions/secure-host@\")\n",
            "        \"uses: ./.agentic-job-source/secure-host\",\n",
            "    let direct = format!(\"cgwalters-forge/actions/secure-host@{{}}\", \"a\".repeat(40));\n",
            "        \"cgwalters-forge/actions/secure-host@v0.6.9\".to_owned(),\n",
            "        \"cgwalters-forge/actions/secure-host@{}\".to_owned(),\n",
        ),
        "a".repeat(40)
    );
    let merge = "b".repeat(40);
    let moved_to = format!("uses: cgwalters-forge/actions/secure-host@{merge}\n");
    for (workflow, moves) in [
        ("      - uses: ./.agentic-job-source/secure-host\n", true),
        (
            "        uses: cgwalters-forge/agentic-job/secure-host@v0.6.9\n",
            true,
        ),
        (
            "  run: echo cgwalters-forge/actions/secure-host@v0.6.9\n",
            false,
        ),
    ] {
        let files = vec![
            ("workflow.yml".to_owned(), workflow.to_owned()),
            ("review_wrapper.rs".to_owned(), test.clone()),
        ];
        let moved = repin_host(&files, &merge, "0.6.14");
        if moves {
            let moved = moved.unwrap();
            assert!(moved[0].1.ends_with(&moved_to), "{}", moved[0].1);
            assert_eq!(moved[1].1, test);
        } else {
            let error = moved.unwrap_err().to_string();
            assert!(error.contains("no secure-host action pin"), "{error}");
        }
    }
}

#[test]
fn optional_host_stage_waits_for_review_and_is_off_by_default() {
    let f = host_fixture();
    assert!(
        Config::from_json(&fixture("wrappers-887")["config"])
            .unwrap()
            .secure_host
            .is_none()
    );
    let mut config = f["config"].clone();
    assert_eq!(
        Config::from_json(&config)
            .unwrap()
            .secure_host
            .unwrap()
            .files,
        [SECURE_HOST_PIN]
    );
    for bad in [
        json!(null),
        json!({"fork": "bad"}),
        json!({"fork": "bot/actions", "image": "other"}),
    ] {
        config["secureHost"] = bad;
        assert!(Config::from_json(&config).is_err());
    }
    let mut facts = Facts {
        secure_host_enabled: true,
        ..Facts::default()
    };
    assert_eq!(next(&facts), Step::Bump);
    facts.release = Some(json!({}));
    assert_eq!(next(&facts), Step::SecureHost);
    facts.secure_host = Some(Pull {
        state: "open".into(),
        ..Pull::default()
    });
    assert!(matches!(next(&facts), Step::Wait(_)));
    facts.secure_host.as_mut().unwrap().state = "closed".into();
    assert!(matches!(next(&facts), Step::Stall(_)));
    facts.secure_host.as_mut().unwrap().merged_at = Some("merged".into());
    assert_eq!(next(&facts), Step::Wrappers);
    facts.secure_host.as_mut().unwrap().stray = Some("skipped review".into());
    assert!(matches!(next(&facts), Step::Stall(_)));
}

const STEP_HEAD: &str = "dddddddddddddddddddddddddddddddddddddddd";

const STEP_MERGE: &str = "cccccccccccccccccccccccccccccccccccccccc";

/// The listing of release-train PRs on `repo`'s `branch` from `fork`.
fn step_list(repo: &str, fork: &str, branch: &str) -> String {
    format!(
        "/repos/{repo}/pulls?state=all&head={}:{branch}&per_page=100",
        owner(fork)
    )
}

/// `repo`'s PR `number` from `fork`'s `branch`, open since `created`.
fn step_pr(repo: &str, fork: &str, branch: &str, number: u64, created: &str) -> Value {
    json!({
        "number": number, "state": "open", "merged_at": null, "created_at": created,
        "html_url": format!("https://github.com/{repo}/pull/{number}"),
        "head": {"ref": branch, "sha": STEP_HEAD, "repo": {"full_name": fork}},
        "base": {"ref": "main", "repo": {"full_name": repo, "default_branch": "main"}}
    })
}

/// Lists `repo`'s PR from `fork` as opened and updated over an hour
/// ago, with no checks on its head or test merge commit; returns its URL.
fn unchecked_step(f: &mut Value, repo: &str, fork: &str, branch: &str, number: u64) -> String {
    let mut pr = step_pr(repo, fork, branch, number, "2026-10-23T12:00:00Z");
    pr["updated_at"] = json!("2026-10-23T13:00:00Z");
    let url = pr["html_url"].as_str().unwrap().to_owned();
    let r = &mut f["responses"];
    r[step_list(repo, fork, branch)] = json!([pr]);
    r[format!("/repos/{repo}/pulls/{number}")] = json!({"state": "open",
        "head": {"sha": STEP_HEAD}, "mergeable": true, "merge_commit_sha": STEP_MERGE});
    for sha in [STEP_HEAD, STEP_MERGE] {
        for what in ["check-runs", "status"] {
            r[format!("/repos/{repo}/commits/{sha}/{what}?per_page=1")] = json!({"total_count": 0});
        }
    }
    url
}

#[test]
fn an_open_step_reports_no_checks_only_once_read_and_old() {
    let actions = "cgwalters-forge/actions";
    let branch = "release-train/v0.6.4";
    let mut base = fixture("wrappers-887");
    let url = unchecked_step(&mut base, actions, "cgwalters-bot/actions-1", branch, 355);
    let list = step_list(actions, "cgwalters-bot/actions-1", branch);
    let pull = format!("/repos/{actions}/pulls/355");
    let listing =
        |sha: &str, what: &str| format!("/repos/{actions}/commits/{sha}/{what}?per_page=1");
    let listed = |created: &str, updated: &str| {
        let mut pr = step_pr(actions, "cgwalters-bot/actions-1", branch, 355, created);
        pr["updated_at"] = json!(updated);
        Some(json!([pr]))
    };
    let reread = |sha: &str, state: &str, mergeable: Value| {
        Some(
            json!({"state": state, "head": {"sha": sha}, "mergeable": mergeable,
            "merge_commit_sha": STEP_MERGE}),
        )
    };
    let issue = "https://github.com/cgwalters-forge/tracker/issues/880";
    let reason = format!(
        "the wrappers' pin bump {url} has had no checks on its head or test merge commit for an hour; push to it, or close and reopen it"
    );
    let diagnosed = format!("{issue} v0.6.4: wait ({reason})");
    let waiting = format!("{issue} v0.6.4: wait (the wrappers' pin bump)");
    let count = |n: u64| Some(json!({"total_count": n}));
    let unread = "cannot tell whether";
    let moved = "the step PR closed or its head changed";
    // Each case replaces responses of `base`; `None` makes a read fail.
    for (changes, expected, note) in [
        (vec![], &diagnosed, None),
        // Within the hour of opening or of a push: not read.
        (
            vec![(
                list.clone(),
                listed("2026-10-23T13:30:00Z", "2026-10-23T13:30:00Z"),
            )],
            &waiting,
            None,
        ),
        (
            vec![(
                list.clone(),
                listed("2026-10-23T12:00:00Z", "2026-10-23T13:30:00Z"),
            )],
            &waiting,
            None,
        ),
        // Pending or failed checks count, on either commit.
        (
            vec![(listing(STEP_HEAD, "check-runs"), count(1))],
            &waiting,
            None,
        ),
        (
            vec![(listing(STEP_HEAD, "status"), count(2))],
            &waiting,
            None,
        ),
        (
            vec![(listing(STEP_MERGE, "check-runs"), count(1))],
            &waiting,
            None,
        ),
        (
            vec![(listing(STEP_MERGE, "status"), count(1))],
            &waiting,
            None,
        ),
        // A conflicting PR has no test merge commit to read.
        (
            vec![
                (pull.clone(), reread(STEP_HEAD, "open", json!(false))),
                (listing(STEP_MERGE, "check-runs"), None),
            ],
            &diagnosed,
            None,
        ),
        // A read that fails or does not state its count is no answer.
        (
            vec![(pull.clone(), reread(STEP_HEAD, "open", Value::Null))],
            &waiting,
            Some(unread),
        ),
        (
            vec![(listing(STEP_HEAD, "check-runs"), None)],
            &waiting,
            Some(unread),
        ),
        (
            vec![(
                listing(STEP_HEAD, "check-runs"),
                Some(json!({"check_runs": []})),
            )],
            &waiting,
            Some(unread),
        ),
        (
            vec![(listing(STEP_MERGE, "status"), None)],
            &waiting,
            Some(unread),
        ),
        (
            vec![(pull.clone(), reread(STEP_MERGE, "open", json!(true)))],
            &waiting,
            Some(moved),
        ),
        (
            vec![(pull.clone(), reread(STEP_HEAD, "closed", json!(true)))],
            &waiting,
            Some(moved),
        ),
    ] {
        let mut f = base.clone();
        for (path, response) in &changes {
            let responses = f["responses"].as_object_mut().unwrap();
            match response {
                Some(response) => responses.insert(path.clone(), response.clone()),
                None => responses.remove(path),
            };
        }
        let out = replay(&f, true).unwrap();
        let lines: Vec<&str> = out.lines().collect();
        assert!(lines.contains(&expected.as_str()), "{changes:?}: {out}");
        for line in [unread, moved] {
            assert_eq!(out.contains(line), note == Some(line), "{changes:?}: {out}");
        }
        assert!(!out.contains("POST "), "{changes:?}: {out}");
    }

    // Four reads established the facts. Without room for the five-read
    // probe, the train keeps waiting rather than failing the pass.
    base["config"]["requestLimit"] = json!(8);
    let out = replay(&base, true).unwrap();
    assert!(out.lines().any(|l| l == waiting), "{out}");
    assert!(
        out.contains("not enough requests left to tell whether"),
        "{out}"
    );
    assert!(!out.contains("POST "), "{out}");
    base["config"]["requestLimit"] = json!(9);
    let out = replay(&base, true).unwrap();
    assert!(out.lines().any(|l| l == diagnosed), "{out}");
    assert!(!out.contains("POST "), "{out}");
}

/// Each waiting stage reports its own old step PR without checks.
#[test]
fn every_waiting_stage_reports_a_step_without_checks() {
    let release = "/repos/cgwalters-forge/agentic-job/releases/tags/v0.6.4";
    let mut unreleased = fixture("wrappers-887");
    unreleased["responses"]
        .as_object_mut()
        .unwrap()
        .remove(release);
    let tracker = ("cgwalters-forge/tracker", "cgwalters-bot/tracker");
    let recent = [
        ("cgwalters-forge/agent-board", "cgwalters-bot/agent-board"),
        (
            "cgwalters-forge/cgwalters-forge.github.io",
            "cgwalters-bot/renamed-site",
        ),
    ];
    let branch = "release-train/v0.6.4";
    let host = "release-train/v0.6.4-secure-host";
    for (what, mut f, (repo, fork), branch, others) in [
        (
            "the version bump",
            unreleased,
            ("cgwalters-forge/agentic-job", "cgwalters-bot/agentic-job"),
            branch,
            &[][..],
        ),
        (
            "the secure-host pin bump",
            host_fixture(),
            ("cgwalters-forge/actions", "cgwalters-bot/actions-1"),
            host,
            &[],
        ),
        (
            "the wrappers' pin bump",
            fixture("wrappers-887"),
            ("cgwalters-forge/actions", "cgwalters-bot/actions-1"),
            branch,
            &[],
        ),
        (
            "cgwalters-forge/tracker's pin bump",
            discovery_fixture(false),
            tracker,
            branch,
            &recent[..],
        ),
    ] {
        // The other callers' bumps are within the hour, so not read.
        for (other, fork) in others {
            f["responses"][step_list(other, fork, branch)] =
                json!([step_pr(other, fork, branch, 1, "2026-10-23T13:30:00Z")]);
        }
        let url = unchecked_step(&mut f, repo, fork, branch, 7);
        let out = replay(&f, true).unwrap();
        assert!(
            out.contains(&format!(": wait ({what} {url} has had no checks")),
            "{what}: {out}"
        );
        assert!(!out.contains("POST "), "{what}: {out}");
    }
}

#[test]
fn checks_are_read_after_the_other_facts() {
    let mut f = fixture("wrappers-887");
    let release = "/repos/cgwalters-forge/agentic-job/releases/tags/v0.6.4";
    let repo = "cgwalters-forge/agentic-job";
    unchecked_step(
        &mut f,
        repo,
        "cgwalters-bot/agentic-job",
        "release-train/v0.6.4",
        1775,
    );

    // The halt keeps both writes even if it cannot finish a comment read.
    let comments = "/repos/cgwalters-forge/tracker/issues/880/comments?per_page=100&page=1";
    for (limit, first_page) in [
        (6, json!([])),
        (7, json!(vec![json!({}); 100])),
        (7, json!({STATUS: 500})),
    ] {
        let mut limited = f.clone();
        limited["config"]["requestLimit"] = json!(limit);
        limited["responses"][comments] = first_page;
        let (out, result) = replay_all(&limited, true);
        assert!(result.is_ok(), "limit {limit}: {result:?}\n{out}");
        assert!(
            out.contains("the version was released while its version bump is still open"),
            "{out}"
        );
        for write in ["labels", "comments"] {
            let post = format!("POST /repos/cgwalters-forge/tracker/issues/880/{write}");
            assert!(out.contains(&post), "{out}");
        }
    }

    // A check starts on the listed SHA while the train is reading the release.
    let runs = format!("/repos/{repo}/commits/{STEP_HEAD}/check-runs?per_page=1");
    f["responses"][release] =
        json!({"body": {(STATUS): 404}, (THEN): {(runs): {"total_count": 1}}});
    let out = replay(&f, true).unwrap();
    assert!(out.contains("wait (the version bump)"), "{out}");
    assert!(!out.contains("POST "), "{out}");
}

/// The pass's lines, then its writes; or its error.
fn replay(fixture: &Value, apply: bool) -> Result<String, String> {
    let (text, result) = replay_all(fixture, apply);
    result.map(|()| text)
}

/// The pass's lines, then its writes, and its error, if any.
fn replay_all(fixture: &Value, apply: bool) -> (String, Result<(), String>) {
    let config = Config::from_json(&fixture["config"]).unwrap();
    let now = parse_time(fixture["now"].as_str().unwrap()).unwrap();
    let fake = Fake {
        responses: RefCell::new(fixture["responses"].as_object().unwrap().clone()),
        apply,
        writes: RefCell::default(),
        trees: RefCell::default(),
        bot: config.bot.clone(),
        now: fixture["now"].as_str().unwrap().into(),
    };
    let mut out = vec![];
    let result = pass(&fake, &config, apply, now, &mut out);
    let mut text = String::from_utf8(out).unwrap();
    for write in fake.writes.borrow().iter() {
        text.push_str(write);
        text.push('\n');
    }
    (text, result.map_err(|e| format!("{e:#}")))
}

#[test]
fn previews_print_what_train_cjs_printed() {
    for (name, _, expected) in CASES {
        println!("recorded preview {name}:\n{expected}");
        assert_eq!(
            replay(&fixture(name), false).as_deref(),
            Ok(*expected),
            "{name}"
        );
    }
}

#[test]
fn applied_passes_write_what_train_cjs_wrote() {
    let issue = "https://github.com/cgwalters-forge/tracker/issues/880";
    for (name, expected) in [
        (
            "halted",
            vec![format!("{issue} is labelled needs-human: halted")],
        ),
        // agent-board#532: the wrappers' Dependabot pins now read, so the
        // train moves them.
        (
            "wrappers-887",
            vec![
                format!("{issue} v0.6.4: wrappers"),
                "open a PR on cgwalters-forge/actions from cgwalters-bot/actions-1:release-train/v0.6.4 changing .github/workflows/cgwalters-agentic-job.yml, .github/workflows/cgwalters-review.yml, README.md: wrappers: Pin agentic-job v0.6.4".into(),
                format!("comment on {issue}: Opened the wrappers' pin bump: https://example/4"),
                "POST /repos/cgwalters-bot/actions-1/git/trees".into(),
                "POST /repos/cgwalters-bot/actions-1/git/commits".into(),
                "POST /repos/cgwalters-bot/actions-1/git/refs".into(),
                "POST /repos/cgwalters-forge/actions/pulls".into(),
                "POST /repos/cgwalters-forge/tracker/issues/880/comments".into(),
            ],
        ),
        // tracker#882: with tracker#772 open, train.cjs opened a second train
        // and its bump; the listing without creator finds #772, so nothing.
        // The pin now reads, and the tag's commit, never recorded, does not.
        (
            "duplicate-882",
            vec![
                "not following v0.6.3: GET /repos/cgwalters-forge/agentic-job/commits/v0.6.3: HTTP 404".into(),
                "due: 49 pull requests merged since v0.6.3; next is v0.6.4".into(),
                "https://github.com/cgwalters-forge/tracker/issues/772 is open but the open trains listed by creator miss it: the listings disagree, not starting".into(),
            ],
        ),
    ] {
        let expected: String = expected.iter().map(|l| format!("{l}\n")).collect();
        assert_eq!(replay(&fixture(name), true), Ok(expected), "{name}");
    }
}

#[test]
fn mixed_wrapper_pins_halt_with_details_only_in_pass_log() {
    let job = ".github/workflows/cgwalters-agentic-job.yml";
    let review = ".github/workflows/cgwalters-review.yml";
    let wrapper = format!(
        "/repos/cgwalters-forge/actions/contents/{job}?ref=53194b6ef757138027b8e4a7cca110cdfff08b19"
    );
    let recorded = fixture("wrappers-887");
    let old_pin = "258dc11ca7fe1798836976c0424274d1498e22cb";
    let unversioned = "e".repeat(40);
    let original = decode(&recorded["responses"][&wrapper]["content"]).unwrap();
    let conflicting_version = "v0.6.0";
    for (pin, note, extra, listed) in [
        (unversioned.as_str(), "from main", 0, 6),
        (&unversioned, "from main", 20, 20),
        (old_pin, conflicting_version, 0, 6),
    ] {
        let text = original.replacen(
            &format!("{old_pin} # v0.6.2"),
            &format!("{pin} # {note}"),
            1,
        );
        let text = format!(
            "{text}\n{}",
            "uses: cgwalters-forge/agentic-job/.github/workflows/review.yml@v0.6.1\n".repeat(extra)
        );
        let f = edited(
            "wrappers-887",
            &[(
                &wrapper,
                json!({"encoding": "base64", "content": base64(&text)}),
            )],
        );
        let out = replay(&f, true).unwrap();
        let halt = out
            .lines()
            .find(|l| l.starts_with("comment on ") && l.contains(HALTED))
            .unwrap_or_else(|| panic!("{out}"));
        for detail in [job, review, old_pin, pin, conflicting_version, "v0.6.1"] {
            assert!(!halt.contains(detail), "{halt}");
        }
        assert_eq!(
            out.lines()
                .filter(|l| l.starts_with("POST "))
                .collect::<Vec<_>>(),
            [
                "POST /repos/cgwalters-forge/tracker/issues/880/labels",
                "POST /repos/cgwalters-forge/tracker/issues/880/comments",
            ],
            "{out}"
        );
        let details: Vec<_> = out
            .lines()
            .filter(|l| l.contains(job) || l.contains(review))
            .collect();
        assert_eq!(details.len(), listed, "{out}");
        assert!(
            details.iter().any(|l| {
                l.contains(job)
                    && l.contains(":364")
                    && l.contains(pin)
                    && (pin != old_pin || l.contains(conflicting_version))
            }),
            "{out}"
        );
    }
}

/// The recorded state with one response replaced.
fn edited(name: &str, edits: &[(&str, Value)]) -> Value {
    let mut fixture = fixture(name);
    for (path, value) in edits {
        fixture["responses"][*path] = value.clone();
    }
    fixture
}

const BUMP_REPO: &str = "/repos/cgwalters-forge/agentic-job";
const BUMP_HEAD: &str = "d32f1ecea1a1fcc925f71a19d6eab7ab85e096c1";
const FUZZ_LOCK: &str = "version = 4\n\n[[package]]\nname = \"fuzz-support\"\nversion = \"0.6.3\"\n\n[[package]]\nname = \"secure-host\"\nversion = \"0.6.3\"\n\n[[package]]\nname = \"secure-host-fuzz\"\nversion = \"0.0.0\"\n";
const SECURE_HOST_MANIFEST: &str = "[package]\nname = \"secure-host\"\nversion = \"0.6.3\"\n";

/// The recording before a bump, configured with the nested Cargo files it
/// lacks: secure-host declares the workspace's version itself and has a
/// fuzz crate, whose own workspace has a crate at the same version.
fn bump_fixture() -> Value {
    let mut f = fixture("duplicate-882");
    f["config"]["release"]["files"] = json!([
        "crates/secure-host/Cargo.toml",
        "crates/secure-host/fuzz/Cargo.lock"
    ]);
    f["config"]["release"]["lockPackages"] = json!({
        "crates/secure-host/fuzz/Cargo.lock": ["secure-host"]
    });
    let r = &mut f["responses"];
    let content = |text: &str| json!({"encoding": "base64", "content": base64(text)});
    let path = |file: &str| format!("{BUMP_REPO}/contents/{file}?ref={BUMP_HEAD}");
    r[path("crates/secure-host/Cargo.toml")] = content(SECURE_HOST_MANIFEST);
    r[path("crates/secure-host/fuzz/Cargo.lock")] = content(FUZZ_LOCK);
    r[format!("{BUMP_REPO}/git/trees/{BUMP_HEAD}?recursive=1")] =
        json!({"truncated": true, "tree": []});
    for (sha, dir, child) in [
        (BUMP_HEAD, "crates", 'a'),
        (&"a".repeat(40), "secure-host", 'b'),
    ] {
        r[bump_tree(sha)] = json!({"truncated": false, "tree": [
            {"path": dir, "type": "tree", "mode": "040000", "sha": child.to_string().repeat(40)},
        ]});
    }
    r[bump_tree(&"b".repeat(40))] = json!({"truncated": false, "tree": [
        {"path": "Cargo.toml", "type": "blob", "mode": "100644"},
        {"path": "fuzz", "type": "tree", "mode": "040000", "sha": "c".repeat(40)},
    ]});
    r[bump_tree(&"c".repeat(40))] = json!({"truncated": false, "tree": [
        {"path": "Cargo.lock", "type": "blob", "mode": "100644"},
    ]});
    f
}

fn bump_tree(sha: &str) -> String {
    format!("{BUMP_REPO}/git/trees/{sha}")
}

/// What the bump's PR carries, not only which files: the inheriting crate
/// and the one declaring the version move together in both lockfiles,
/// while the fuzz workspace's own crate keeps its version.
#[test]
fn the_version_bump_pr_carries_consistent_cargo_files() {
    let mut f = bump_fixture();
    f["responses"]["/repos/cgwalters-forge/tracker/issues?state=open&labels=release-train&per_page=100"] =
        json!([]);
    let config = Config::from_json(&f["config"]).unwrap();
    let fake = Fake {
        responses: RefCell::new(f["responses"].as_object().unwrap().clone()),
        apply: true,
        writes: RefCell::default(),
        trees: RefCell::default(),
        bot: config.bot.clone(),
        now: f["now"].as_str().unwrap().into(),
    };
    let now = parse_time(&fake.now).unwrap();
    let mut out = vec![];
    pass(&fake, &config, true, now, &mut out).unwrap();
    let trees = fake.trees.borrow();
    let [(path, tree)] = trees.as_slice() else {
        panic!("{trees:?}");
    };
    assert_eq!(path, "/repos/cgwalters-bot/agentic-job/git/trees");
    let files: Vec<(&str, &str)> = tree["tree"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| (e["path"].as_str().unwrap(), e["content"].as_str().unwrap()))
        .collect();
    let paths: Vec<&str> = files.iter().map(|(path, _)| *path).collect();
    assert_eq!(
        paths,
        [
            "Cargo.toml",
            "Cargo.lock",
            "crates/secure-host/Cargo.toml",
            "crates/secure-host/fuzz/Cargo.lock"
        ]
    );
    assert_eq!(workspace_version(files[0].1).as_deref(), Some("0.6.4"));
    for name in ["agentic-job", "secure-host"] {
        let entry = format!("name = \"{name}\"\nversion = \"0.6.4\"\n");
        assert!(files[1].1.contains(&entry), "{name}");
    }
    assert_eq!(files[2].1, SECURE_HOST_MANIFEST.replace("0.6.3", "0.6.4"));
    assert_eq!(
        files[3].1,
        FUZZ_LOCK.replace(
            "secure-host\"\nversion = \"0.6.3\"",
            "secure-host\"\nversion = \"0.6.4\""
        )
    );
}

#[test]
fn boundaries_hold_on_recorded_state() {
    let open = "/repos/cgwalters-forge/tracker/issues?state=open&labels=release-train&creator=cgwalters-bot&per_page=100";
    let all = "/repos/cgwalters-forge/tracker/issues?state=open&labels=release-train&per_page=100";
    let opens = "would: open the tracking issue \"agentic-job v0.6.4 release train\"";
    let train = |login: &str| {
        json!({"number": 9, "html_url": "https://github.com/cgwalters-forge/tracker/issues/9",
            "title": "agentic-job v0.6.4 release train", "user": {"login": login}, "labels": [],
            "created_at": "2026-10-22T16:00:00Z"})
    };
    let sha = fixture("wrappers-887")["responses"]["/repos/cgwalters-forge/agentic-job/commits/v0.6.4"]["sha"]
        .as_str()
        .unwrap()
        .to_owned();
    let compare = format!("/repos/cgwalters-forge/agentic-job/compare/main...{sha}");
    let halted = |issue: &str, why: &str| {
        format!(
            "would: comment on {issue}: Halted: {why}. Fix it, then remove the `needs-human` label."
        )
    };
    let issue = "https://github.com/cgwalters-forge/tracker/issues/880";
    let search = "/search/issues?q=repo:cgwalters-forge/agentic-job is:pr is:merged base:main merged:>2026-10-19T15:04:26Z&per_page=100";
    let page2 = format!("{search}&page=2");
    let page = |total: u64, numbers: std::ops::Range<u64>, incomplete: bool| {
        let items: Vec<Value> = numbers
            .map(|n| json!({"number": n, "title": format!("PR {n}"), "labels": []}))
            .collect();
        json!({"total_count": total, "incomplete_results": incomplete, "items": items})
    };
    let fuzz_lock =
        format!("{BUMP_REPO}/contents/crates/secure-host/fuzz/Cargo.lock?ref={BUMP_HEAD}");
    let bumping = |edits: &[(&str, Value)]| {
        let mut f = bump_fixture();
        for (path, value) in edits {
            f["responses"][*path] = value.clone();
        }
        f
    };
    let bump = "would: open a PR on cgwalters-forge/agentic-job from cgwalters-bot/agentic-job:release-train/v0.6.4 changing Cargo.toml, Cargo.lock, crates/secure-host/Cargo.toml, crates/secure-host/fuzz/Cargo.lock: release: Prepare 0.6.4";
    // The recorded state edited, then a line the pass must print or its error.
    for (fixture, expected) in [
        // Anyone may open an issue with the train's title; only the bot's count.
        (
            edited("duplicate-882", &[(open, json!([train("someone")]))]),
            Ok("due: 49 pull requests merged since v0.6.3; next is v0.6.4".to_owned()),
        ),
        (
            edited(
                "duplicate-882",
                &[(
                    open,
                    json!([train("cgwalters-bot"), train("cgwalters-bot")]),
                )],
            ),
            Err("more than one open release train"),
        ),
        // A train is opened only when the listing without creator agrees
        // that none of the bot's is open.
        (bumping(&[(all, json!([]))]), Ok(opens.to_owned())),
        (
            bumping(&[(all, json!([train("someone")]))]),
            Ok(opens.to_owned()),
        ),
        (bumping(&[(all, json!([]))]), Ok(bump.to_owned())),
        // Without configured files the bump edits the root ones only.
        (
            edited("duplicate-882", &[(all, json!([]))]),
            Ok("would: open a PR on cgwalters-forge/agentic-job from cgwalters-bot/agentic-job:release-train/v0.6.4 changing Cargo.toml, Cargo.lock: release: Prepare 0.6.4".to_owned()),
        ),
        // A configured file with nothing to raise is a stale list.
        (
            bumping(&[
                (all, json!([])),
                (
                    &fuzz_lock,
                    json!({"encoding": "base64", "content": base64(&FUZZ_LOCK.replace("0.6.3", "0.6.2"))}),
                ),
            ]),
            Ok(halted(
                "(new tracking issue)",
                "crates/secure-host/fuzz/Cargo.lock, a configured release file, has no path package secure-host shared with Cargo.lock at 0.6.3 to raise",
            )),
        ),
        // A symlink must be refused even if the contents API would serve
        // its target's content.
        (
            bumping(&[
                (all, json!([])),
                (
                    &bump_tree(&"c".repeat(40)),
                    json!({"truncated": false, "tree": [
                        {"path": "Cargo.lock", "type": "blob", "mode": "120000"},
                    ]}),
                ),
            ]),
            Ok(halted(
                "(new tracking issue)",
                &format!(
                    "cgwalters-forge/agentic-job:crates/secure-host/fuzz/Cargo.lock is not a regular file at {BUMP_HEAD}"
                ),
            )),
        ),
        // A removed configured file must stall without a contents response.
        (
            bumping(&[
                (all, json!([])),
                (&fuzz_lock, Value::Null),
                (
                    &bump_tree(&"c".repeat(40)),
                    json!({"truncated": false, "tree": []}),
                ),
            ]),
            Ok(halted(
                "(new tracking issue)",
                &format!(
                    "cgwalters-forge/agentic-job:crates/secure-host/fuzz/Cargo.lock is not a regular file at {BUMP_HEAD}"
                ),
            )),
        ),
        // A fork of another repository could take the branch but never be its PR.
        (
            edited(
                "wrappers-887",
                &[(
                    "/repos/cgwalters-bot/actions-1",
                    json!({"parent": {"full_name": "elsewhere/actions"}}),
                )],
            ),
            Ok(halted(
                issue,
                "cgwalters-bot/actions-1 is not a fork of cgwalters-forge/actions",
            )),
        ),
        // A tag moved off the default branch is carried into nobody's pins.
        (
            edited(
                "wrappers-887",
                &[(compare.as_str(), json!({"status": "diverged"}))],
            ),
            Ok(halted(
                issue,
                &format!("v0.6.4 is at {sha}, which is not on cgwalters-forge/agentic-job's main"),
            )),
        ),
        // A pin bump merged past the default branch's review gate is not
        // carried into the callers.
        (
            edited(
                "wrappers-887",
                &[(
                    "/repos/cgwalters-forge/actions/pulls?state=all&head=cgwalters-bot:release-train/v0.6.4&per_page=100",
                    json!([{"state": "closed", "merged_at": "2026-10-23T12:00:00Z",
                        "html_url": "https://example/side", "merge_commit_sha": "e".repeat(40),
                        "created_at": "2026-10-23T11:30:00Z",
                        "head": {"ref": "release-train/v0.6.4", "repo": {"full_name": "cgwalters-bot/actions-1"}},
                        "base": {"ref": "side", "repo": {"full_name": "cgwalters-forge/actions", "default_branch": "main"}}}]),
                )],
            ),
            Ok(halted(
                issue,
                "the wrappers' pin bump is from cgwalters-bot/actions-1:release-train/v0.6.4 into cgwalters-forge/actions:side, not from cgwalters-bot/actions-1:release-train/v0.6.4 into cgwalters-forge/actions's default branch",
            )),
        ),
        // A dropped train's PR still open on the branch is not force-pushed.
        (
            bumping(&[
                (all, json!([])),
                (
                    "/repos/cgwalters-forge/agentic-job/pulls?state=open&head=cgwalters-bot:release-train/v0.6.4&per_page=100",
                    json!([{"html_url": "https://example/old"}]),
                ),
            ]),
            Ok(halted(
                "(new tracking issue)",
                "https://example/old from a dropped train is still open on release-train/v0.6.4; close it",
            )),
        ),
        // Labels decide the bump and the urgency: all of them or none.
        (
            edited("duplicate-882", &[(search, page(100, 0..100, false))]),
            Ok("due: 100 pull requests merged since v0.6.3; next is v0.6.4".to_owned()),
        ),
        (
            edited(
                "duplicate-882",
                &[
                    (search, page(114, 0..100, false)),
                    (page2.as_str(), page(114, 100..114, false)),
                ],
            ),
            Ok("due: 114 pull requests merged since v0.6.3; next is v0.6.4".to_owned()),
        ),
        (
            edited(
                "duplicate-882",
                &[
                    (search, page(114, 0..100, false)),
                    (page2.as_str(), page(114, 100..114, true)),
                ],
            ),
            Err("merged pull requests truncated"),
        ),
        (
            edited("duplicate-882", &[(search, page(101, 0..0, false))]),
            Err("merged pull requests truncated"),
        ),
    ] {
        match (replay(&fixture, false), expected) {
            (Ok(out), Ok(line)) => assert!(out.lines().any(|l| l == line), "{line}\n{out}"),
            (Err(error), Err(expected)) => assert!(error.contains(expected), "{error}"),
            (got, expected) => panic!("{got:?}, expected {expected:?}"),
        }
    }
}

#[test]
fn the_release_is_dispatched_once_for_the_version_on_main() {
    // tracker#880 before v0.6.4 was released: its bump merged, the default
    // branch as recorded in duplicate-882, at a workspace version given.
    let issue = "https://github.com/cgwalters-forge/tracker/issues/880";
    let head = "d32f1ecea1a1fcc925f71a19d6eab7ab85e096c1";
    let bump = "/repos/cgwalters-forge/agentic-job/pulls?state=all&head=cgwalters-bot:release-train/v0.6.4&per_page=100";
    let comments = "/repos/cgwalters-forge/tracker/issues/880/comments";
    let runs = |since: &str| {
        format!(
            "/repos/cgwalters-forge/agentic-job/actions/workflows/release.yml/runs?event=workflow_dispatch&actor=cgwalters-bot&head_sha={head}&created=>={since}&per_page=100"
        )
    };
    let marker = format!("<!-- release-train dispatched v0.6.4 at {head} -->");
    let record = |login: &str, at: &str| json!([{"id": 201, "user": {"login": login}, "body": format!("Running {marker}"), "created_at": at}]);
    let unreleased = |workspace: &str, edits: &[(&str, Value)]| {
        let recorded = fixture("duplicate-882");
        let mut f = fixture("wrappers-887");
        for path in [
            "/repos/cgwalters-forge/agentic-job/releases/latest",
            "/repos/cgwalters-forge/agentic-job/contents/Cargo.toml?ref=main",
            "/search/issues?q=repo:cgwalters-forge/agentic-job is:pr is:merged base:main merged:>2026-10-19T15:04:26Z&per_page=100",
            "/repos/cgwalters-forge/agentic-job/commits/main",
        ] {
            f["responses"][path] = recorded["responses"][path].clone();
        }
        let toml = format!("[workspace.package]\nversion = \"{workspace}\"\n");
        for (path, value) in [
            (
                "/repos/cgwalters-forge/agentic-job/releases/tags/v0.6.4".to_owned(),
                Value::Null,
            ),
            (
                "/repos/cgwalters-forge/agentic-job/compare/main...f520169b807923b3a2c127119292eadc748838c6".into(),
                json!({"status": "behind"}),
            ),
            (comments.into(), json!([])),
            (
                format!("/repos/cgwalters-forge/agentic-job/contents/Cargo.toml?ref={head}"),
                json!({"encoding": "base64", "content": base64(&toml)}),
            ),
        ] {
            f["responses"][path] = value;
        }
        for (path, value) in edits {
            f["responses"][*path] = value.clone();
        }
        f
    };
    let halt = |why: &str| format!("Halted: {why}. Fix it, then remove the `needs-human` label.");
    let halted = |why: &str| format!("would: comment on {issue}: {}", halt(why));
    let page = |n: u64| format!("{comments}?per_page=100&page={n}");
    let others = |ids: std::ops::Range<u64>| {
        json!(ids
            .map(|id| json!({"id": id, "user": {"login": "someone"}, "body": "+1", "created_at": "2026-10-23T09:00:00Z"}))
            .collect::<Vec<_>>())
    };
    let said = |login: &str, body: &str| json!([{"id": 201, "user": {"login": login}, "body": body, "created_at": "2026-10-23T09:00:00Z"}]);
    let reverted_to = |version: &str| {
        format!(
            "cgwalters-forge/agentic-job's main is at {version}, not 0.6.4: was its version bump reverted or superseded?"
        )
    };
    let step = |step: &str| format!("{issue} v0.6.4: {step}");
    let bot_halt = said("cgwalters-bot", &halt(&reverted_to("0.6.3")));
    // The halt the bot already posted is not posted again; the label is.
    let repeated = vec![
        step("release"),
        format!("label {issue} needs-human"),
        format!("{issue} already says this halt"),
        "POST /repos/cgwalters-forge/tracker/issues/880/labels".into(),
    ];
    let halts_again = |why: &str| {
        vec![
            step("release"),
            format!("label {issue} needs-human"),
            format!("comment on {issue}: {}", halt(why)),
            "POST /repos/cgwalters-forge/tracker/issues/880/labels".into(),
            "POST /repos/cgwalters-forge/tracker/issues/880/comments".into(),
        ]
    };
    // Find the budget that leaves exactly enough for the halt's two writes.
    let mut limited_halt = unreleased("0.6.3", &[]);
    let halt_budget = (1..=REQUEST_LIMIT)
        .find(|limit| {
            limited_halt["config"]["requestLimit"] = json!(limit);
            replay(&limited_halt, true).is_ok()
        })
        .unwrap();
    limited_halt["responses"][comments] = bot_halt.clone();
    for (limit, writes) in [(halt_budget, 2), (halt_budget + 1, 1)] {
        limited_halt["config"]["requestLimit"] = json!(limit);
        let preview = replay(&limited_halt, false).unwrap();
        let applied = replay(&limited_halt, true).unwrap();
        assert_eq!(
            preview.lines().filter(|l| l.starts_with("would: ")).count(),
            writes,
            "{preview}"
        );
        assert_eq!(
            applied.lines().filter(|l| l.starts_with("POST ")).count(),
            writes,
            "{applied}"
        );
    }

    let dispatch =
        "POST /repos/cgwalters-forge/agentic-job/actions/workflows/release.yml/dispatches";
    // The dispatch record can fill page one.
    let mut crowded = unreleased("0.6.4", &[(comments, others(1..100))]);
    let merged = crowded["responses"][bump].clone();
    unchecked_step(
        &mut crowded,
        "cgwalters-forge/agentic-job",
        "cgwalters-bot/agentic-job",
        "release-train/v0.6.4",
        1775,
    );
    let out = replay(&crowded, true).unwrap();
    assert!(out.contains("has had no checks"), "{out}");
    assert!(!out.contains("POST "), "{out}");
    crowded["responses"][bump] = merged;
    for (count, required) in [(98, 3), (99, 3), (100, 6)] {
        crowded["responses"][comments] = others(1..count + 1);
        // Find the first budget that reaches preflight, with nothing left to write.
        let reads = (1..100)
            .find(|limit| {
                crowded["config"]["requestLimit"] = json!(limit);
                replay(&crowded, false).is_err_and(|e| e.contains("to record, verify and dispatch"))
            })
            .unwrap();
        crowded["config"]["requestLimit"] = json!(reads + required - 1);
        for apply in [false, true] {
            let (out, result) = replay_all(&crowded, apply);
            assert!(
                result
                    .unwrap_err()
                    .contains("to record, verify and dispatch"),
                "{out}"
            );
            assert!(!out.contains("comment on "), "{out}");
        }
        crowded["config"]["requestLimit"] = json!(reads + required);
        let out = replay(&crowded, true).unwrap();
        assert!(
            out.ends_with(&format!("POST {comments}\n{dispatch}\n")),
            "{out}"
        );
        if count == 99 {
            let mut grew = crowded.clone();
            grew["responses"][comments] = others(1..101);
            grew["responses"][page(1)] = json!({SEQUENCE: [others(1..100), others(1..101)]});
            let (out, result) = replay_all(&grew, true);
            assert!(out.ends_with(&format!("POST {comments}\n")), "{out}");
            let error = result.unwrap_err();
            assert!(error.contains(&format!("{issue}#issuecomment-101, but this pass did not start a run; delete that comment")), "{error}");
        }
    }

    for (count, error) in [(999, "no room to read back"), (1000, "1000 comments on")] {
        let f = unreleased("0.6.4", &[(comments, others(1..count + 1))]);
        for apply in [false, true] {
            let (out, result) = replay_all(&f, apply);
            assert!(result.unwrap_err().contains(error), "{out}");
            assert!(!out.contains("comment on "), "{out}");
        }
    }

    // An append can fill the last page between preflight scans. The second
    // scan only needs to verify the prefix seen by the first.
    let at = "2026-10-23T13:50:00Z";
    let mut last_page = others(901..1000);
    last_page[98] = record("cgwalters-bot", at)[0].clone();
    last_page[98]["id"] = json!(999);
    let mut appended = last_page.clone();
    appended
        .as_array_mut()
        .unwrap()
        .push(others(1000..1001)[0].clone());
    let f = unreleased(
        "0.6.4",
        &[
            (comments, others(1..901)),
            (&page(10), json!({SEQUENCE: [last_page, appended]})),
            (&runs(at), json!({"workflow_runs": []})),
        ],
    );
    let out = replay(&f, true).unwrap();
    assert!(!out.contains("POST "), "{out}");

    // Appends already read still count toward the capacity for a new record.
    let f = unreleased(
        "0.6.4",
        &[
            (comments, others(1..1001)),
            (
                &page(10),
                json!({SEQUENCE: [others(901..999), others(901..1001)]}),
            ),
        ],
    );
    let (out, result) = replay_all(&f, true);
    assert!(result.is_err(), "{out}");
    assert!(!out.contains("POST "), "{out}");

    // A comment appended after the new record can fill the last page. It
    // cannot win the dispatch, so the readback need not look past our record.
    let mut append_at_bound = unreleased("0.6.4", &[(comments, others(1..999))]);
    let mut posted_page = others(901..1001);
    posted_page[98] = record("cgwalters-bot", "2026-10-23T13:50:00Z")[0].clone();
    posted_page[98]["id"] = json!(999);
    let before = others(901..999);
    append_at_bound["responses"][page(10)] = json!({SEQUENCE: [before, before, posted_page]});
    let out = replay(&append_at_bound, true).unwrap();
    assert!(
        out.ends_with(&format!("POST {comments}\n{dispatch}\n")),
        "{out}"
    );

    let mut side = fixture("wrappers-887")["responses"][bump].clone();
    side[0]["base"]["ref"] = json!("side");
    // tracker#1726: the train's bump closed, as another PR merged the same
    // bump in `raise`, followed by an unrelated change to Cargo.toml.
    let mut closed = fixture("wrappers-887")["responses"][bump].clone();
    closed[0]["merged_at"] = Value::Null;
    let (raise, before, later) = ("e".repeat(40), "b".repeat(40), "c".repeat(40));
    let other = "https://github.com/cgwalters-forge/agentic-job/pull/4341";
    let repo = "/repos/cgwalters-forge/agentic-job";
    // safe-outputs keeps its own version, as in agentic-job.
    let lock = |version: &str| {
        let lock = format!(
            "version = 4\n\n[[package]]\nname = \"agentic-job\"\nversion = \"{version}\"\n\n[[package]]\nname = \"anyhow\"\nversion = \"0.6.3\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n\n[[package]]\nname = \"safe-outputs\"\nversion = \"0.6.3\"\n"
        );
        json!({"encoding": "base64", "content": base64(&lock)})
    };
    let toml = |version: &str| {
        let toml = format!("[workspace.package]\nversion = \"{version}\"\n");
        json!({"encoding": "base64", "content": base64(&toml)})
    };
    let merge = json!([{"state": "closed", "merged_at": "2026-10-23T10:00:00Z", "html_url": other,
        "merge_commit_sha": raise, "base": {"ref": "main", "repo": {"full_name": "cgwalters-forge/agentic-job"}}}]);
    let superseding = |lock_version: &str, pulls: Value| -> Vec<(String, Value)> {
        vec![
            (bump.into(), closed.clone()),
            (
                format!("{repo}/contents/Cargo.lock?ref={head}"),
                lock(lock_version),
            ),
            (
                format!("{repo}/commits?sha={head}&path=Cargo.toml&per_page=10"),
                json!([{"sha": later, "parents": [{"sha": raise}]},
                    {"sha": raise, "parents": [{"sha": before}]}]),
            ),
            (
                format!("{repo}/contents/Cargo.toml?ref={later}"),
                toml("0.6.4"),
            ),
            (
                format!("{repo}/contents/Cargo.toml?ref={raise}"),
                toml("0.6.4"),
            ),
            (
                format!("{repo}/contents/Cargo.toml?ref={before}"),
                toml("0.6.3"),
            ),
            (
                format!("{repo}/contents/Cargo.lock?ref={before}"),
                lock("0.6.3"),
            ),
            (format!("{repo}/commits/{raise}/pulls"), pulls),
            (
                format!("{repo}/compare/main...{raise}"),
                json!({"status": "behind"}),
            ),
        ]
    };
    let superseded = |workspace: &str, edits: &[(String, Value)]| {
        let edits: Vec<(&str, Value)> =
            edits.iter().map(|(p, v)| (p.as_str(), v.clone())).collect();
        unreleased(workspace, &edits)
    };
    let follows = format!(
        "the version bump https://github.com/cgwalters-forge/agentic-job/pull/1775 was closed unmerged, but {other} merged v0.6.4: following it"
    );
    let mut recorded = superseding("0.6.4", merge.clone());
    recorded.push((
        comments.into(),
        record("cgwalters-bot", "2026-10-23T13:50:00Z"),
    ));
    recorded.push((runs("2026-10-23T13:50:00Z"), json!({"workflow_runs": []})));
    let mut unmerged = merge.clone();
    unmerged[0]["merged_at"] = Value::Null;
    let mut elsewhere = merge.clone();
    elsewhere[0]["base"]["ref"] = json!("side");
    let mut twice = merge.clone();
    twice.as_array_mut().unwrap().push(merge[0].clone());
    let mut reverted = superseding("0.6.4", merge.clone());
    reverted.push((
        format!("{repo}/contents/Cargo.toml?ref={later}"),
        toml("0.6.3"),
    ));
    // The state, whether to apply, then lines the pass must print.
    for (fixture, apply, expected) in [
        // Recorded first, then dispatched; the record is the pass's own.
        (
            unreleased("0.6.4", &[]),
            true,
            vec![
                step("release"),
                format!(
                    "comment on {issue}: Running release.yml for 0.6.4 at {head}, as the bump merged: https://github.com/cgwalters-forge/agentic-job/pull/1775 {marker}"
                ),
                "run release.yml on cgwalters-forge/agentic-job for 0.6.4".into(),
                "POST /repos/cgwalters-forge/tracker/issues/880/comments".into(),
                dispatch.into(),
            ],
        ),
        // The bump reverted, or superseded by another.
        (
            unreleased("0.6.3", &[]),
            false,
            vec![halted(
                "cgwalters-forge/agentic-job's main is at 0.6.3, not 0.6.4: was its version bump reverted or superseded?",
            )],
        ),
        (
            unreleased("0.6.5", &[]),
            false,
            vec![halted(
                "cgwalters-forge/agentic-job's main is at 0.6.5, not 0.6.4: was its version bump reverted or superseded?",
            )],
        ),
        // Dispatched, its run not listed yet: not dispatched again.
        (
            unreleased(
                "0.6.4",
                &[
                    (comments, record("cgwalters-bot", "2026-10-23T13:50:00Z")),
                    (&runs("2026-10-23T13:50:00Z"), json!({"workflow_runs": []})),
                ],
            ),
            true,
            vec![step("wait (release.yml to start)")],
        ),
        (
            unreleased(
                "0.6.4",
                &[
                    (comments, record("cgwalters-bot", "2026-10-23T13:50:00Z")),
                    (
                        &runs("2026-10-23T13:50:00Z"),
                        json!({"workflow_runs": [{"status": "in_progress", "conclusion": null}]}),
                    ),
                ],
            ),
            true,
            vec![step("wait (release.yml)")],
        ),
        (
            unreleased(
                "0.6.4",
                &[
                    (comments, record("cgwalters-bot", "2026-10-23T12:00:00Z")),
                    (&runs("2026-10-23T12:00:00Z"), json!({"workflow_runs": []})),
                ],
            ),
            false,
            vec![halted(
                "no run of release.yml shows since the train dispatched it; release by hand, or delete the dispatch comment to dispatch again",
            )],
        ),
        // Only the bot's record counts, as anyone may comment.
        (
            unreleased(
                "0.6.4",
                &[(comments, record("someone", "2026-10-23T13:50:00Z"))],
            ),
            false,
            vec![step("release")],
        ),
        // tracker#2150: a record past the first page still counts.
        (
            unreleased(
                "0.6.4",
                &[
                    (comments, others(1..101)),
                    (&page(2), record("cgwalters-bot", "2026-10-23T13:50:00Z")),
                    (&runs("2026-10-23T13:50:00Z"), json!({"workflow_runs": []})),
                ],
            ),
            true,
            vec![step("wait (release.yml to start)")],
        ),
        // tracker#2150: a halt the bot's last halt already says, past the
        // first page, restores only the label.
        (
            unreleased(
                "0.6.3",
                &[
                    (comments, others(1..101)),
                    (
                        // Two dispatch preflight scans, then one for the halt.
                        &page(2),
                        json!({SEQUENCE: [bot_halt, bot_halt, bot_halt, {STATUS: 500}]}),
                    ),
                ],
            ),
            true,
            repeated,
        ),
        // A changed halt, or the same said by someone else, is posted.
        (
            unreleased(
                "0.6.3",
                &[(
                    comments,
                    json!([
                        said("cgwalters-bot", &halt(&reverted_to("0.6.3")))[0],
                        {"id": 202, "user": {"login": "cgwalters-bot"}, "body": halt(&reverted_to("0.6.5"))},
                    ]),
                )],
            ),
            true,
            halts_again(&reverted_to("0.6.3")),
        ),
        (
            unreleased(
                "0.6.3",
                &[(comments, said("someone", &halt(&reverted_to("0.6.3"))))],
            ),
            true,
            halts_again(&reverted_to("0.6.3")),
        ),
        // A bump superseded by another PR's is released once, as that PR merged.
        (
            superseded("0.6.4", &superseding("0.6.4", merge.clone())),
            true,
            vec![
                follows.clone(),
                step("release"),
                format!(
                    "comment on {issue}: Running release.yml for 0.6.4 at {head}, as the bump merged: {other} {marker}"
                ),
                "run release.yml on cgwalters-forge/agentic-job for 0.6.4".into(),
                "POST /repos/cgwalters-forge/tracker/issues/880/comments".into(),
                dispatch.into(),
            ],
        ),
        (
            superseded("0.6.4", &recorded),
            true,
            vec![follows.clone(), step("wait (release.yml to start)")],
        ),
        // Without main at the version, the closed bump stalls as before.
        (
            superseded("0.6.3", &superseding("0.6.3", merge.clone())),
            false,
            vec![step("stall (the version bump was closed unmerged)")],
        ),
        // Evidence that does not prove the bump merged as one reviewed PR.
        (
            superseded("0.6.4", &superseding("0.6.3", merge.clone())),
            false,
            vec![halted(&format!(
                "cgwalters-forge/agentic-job's main raised Cargo.toml to 0.6.4 in {raise}, but not its path packages in Cargo.lock from 0.6.3"
            ))],
        ),
        (
            superseded("0.6.4", &superseding("0.6.4", json!([]))),
            false,
            vec![halted(&format!(
                "{raise} raised cgwalters-forge/agentic-job's main to 0.6.4, but is not the merge of one PR into it"
            ))],
        ),
        (
            superseded("0.6.4", &reverted),
            false,
            vec![halted(&format!(
                "cgwalters-forge/agentic-job's main is at 0.6.4, but not since {later} changed Cargo.toml"
            ))],
        ),
        (
            superseded("0.6.4", &superseding("0.6.4", twice)),
            false,
            vec![halted(&format!(
                "{raise} raised cgwalters-forge/agentic-job's main to 0.6.4, but is not the merge of one PR into it"
            ))],
        ),
        (
            superseded("0.6.4", &superseding("0.6.4", unmerged)),
            false,
            vec![halted(&format!(
                "{raise} raised cgwalters-forge/agentic-job's main to 0.6.4, but is not the merge of one PR into it"
            ))],
        ),
        (
            superseded("0.6.4", &superseding("0.6.4", elsewhere)),
            false,
            vec![halted(&format!(
                "{raise} raised cgwalters-forge/agentic-job's main to 0.6.4, but is not the merge of one PR into it"
            ))],
        ),
        // A bump merged past the default branch is not released.
        (
            unreleased("0.6.4", &[(bump, side)]),
            false,
            vec![step(
                "stall (the version bump is from cgwalters-bot/agentic-job:release-train/v0.6.4 into cgwalters-forge/agentic-job:side, not from cgwalters-bot/agentic-job:release-train/v0.6.4 into cgwalters-forge/agentic-job's default branch)",
            )],
        ),
    ] {
        let out = replay(&fixture, apply).unwrap();
        for line in &expected {
            assert!(out.lines().any(|l| l == line), "{line}\n{out}");
        }
        let dispatched = out.lines().any(|l| l == dispatch);
        assert_eq!(dispatched, expected.iter().any(|l| l == dispatch), "{out}");
        if apply && !dispatched {
            assert_eq!(out, format!("{}\n", expected.join("\n")));
        }
    }

    // Deleting a comment after page one moves the record onto the page
    // already read. The pass must reject the inconsistent listing before writing.
    let mut shifted = others(2..101);
    shifted
        .as_array_mut()
        .unwrap()
        .push(record("cgwalters-bot", at)[0].clone());
    let f = unreleased(
        "0.6.4",
        &[
            (comments, shifted.clone()),
            (&page(1), json!({SEQUENCE: [others(1..101), shifted]})),
            (&runs(at), json!({"workflow_runs": []})),
        ],
    );
    let (out, result) = replay_all(&f, true);
    assert!(result.is_err(), "{out}");
    assert!(!out.contains("POST "), "{out}");
}

fn config() -> Config {
    Config::from_json(&json!({
        "bot": "example-bot",
        "release": {"repository": "example/tool", "fork": "example-bot/tool", "workflow": "release.yml"},
        "tracking": "example/tracker",
        "threshold": 5,
        "intervalHours": 24,
        "labels": {"urgent": "P0", "breaking": "breaking", "tracking": "release-train", "stalled": "needs-human"},
        "wrappers": {"repository": "example/actions", "fork": "example-bot/actions", "files": [".github/workflows/review.yml"]},
        "callers": [{"repository": "example/app", "fork": "example-bot/app", "files": [".github/workflows/review.yml"]}]
    }))
    .unwrap()
}

#[test]
fn config_refuses_what_it_cannot_use() {
    let valid = || {
        json!({"bot": "example-bot",
            "release": {"repository": "example/tool", "fork": "example-bot/tool", "workflow": "release.yml"},
            "tracking": "example/tracker", "threshold": 5, "intervalHours": 24,
            "labels": {"urgent": "P0", "breaking": "breaking", "tracking": "release-train", "stalled": "needs-human"},
            "wrappers": {"repository": "example/actions", "fork": "example-bot/actions", "files": ["a.yml"]},
            "callers": []})
    };
    assert!(Config::from_json(&valid()).is_ok());
    let mut omitted = valid();
    omitted.as_object_mut().unwrap().remove("callers");
    assert!(Config::from_json(&omitted).unwrap().callers.is_empty());
    assert!(
        Config::from_json(&omitted)
            .unwrap()
            .release
            .files
            .is_empty()
    );
    assert_eq!(
        Config::from_json(&omitted).unwrap().request_limit,
        REQUEST_LIMIT
    );
    let mut raised = valid();
    raised["requestLimit"] = json!(MAX_REQUEST_LIMIT);
    assert_eq!(
        Config::from_json(&raised).unwrap().request_limit,
        MAX_REQUEST_LIMIT
    );
    assert!(
        Config::from_json(&omitted)
            .unwrap()
            .unreached_workflows
            .is_empty()
    );
    let mut unreached = valid();
    unreached["wrappers"]["files"] = json!([".github/workflows/review.yml"]);
    unreached["unreachedWorkflows"] = json!(["ci.yml", "lock.yml", "ci.yml"]);
    assert_eq!(
        Config::from_json(&unreached).unwrap().unreached_workflows,
        BTreeSet::from(["ci.yml".to_owned(), "lock.yml".to_owned()])
    );
    // Callers run every configured wrapper.
    unreached["unreachedWorkflows"] = json!(["review.yml"]);
    let error = Config::from_json(&unreached).unwrap_err();
    assert!(
        format!("{error:#}").contains("but callers run .github/workflows/review.yml"),
        "{error:#}"
    );
    // A pointer into the configuration, its value, then the error.
    for (pointer, value, expected) in [
        (
            "/pageSize",
            json!(100),
            "unknown release-train config key pageSize",
        ),
        ("/bot", json!("not a login!"), "invalid bot"),
        ("/tracking", json!("example/../x"), "invalid repository"),
        ("/release/fork", json!("example"), "invalid repository"),
        (
            "/release/workflow",
            json!("../release.yml"),
            "invalid workflow",
        ),
        ("/wrappers/files", json!(["../../x"]), "invalid file"),
        ("/wrappers/files", json!([]), "wrappers needs files"),
        (
            "/release/files",
            json!("a/Cargo.toml"),
            "release needs files",
        ),
        (
            "/release/files",
            json!(["Cargo.lock"]),
            "invalid release file",
        ),
        (
            "/release/files",
            json!(["crates/a/build.rs"]),
            "invalid release file",
        ),
        (
            "/release/files",
            json!(["a/Cargo.lock", "a/Cargo.lock"]),
            "release lists a/Cargo.lock twice",
        ),
        (
            "/release/files",
            json!(["a/Cargo.lock"]),
            "release.lockPackages needs package names for a/Cargo.lock",
        ),
        ("/labels/stalled", json!(""), "labels needs stalled"),
        ("/labels/extra", json!("x"), "unknown labels key extra"),
        ("/intervalHours", json!(-1), "intervalHours"),
        ("/requestLimit", json!(0), "requestLimit must be"),
        (
            "/requestLimit",
            json!(MAX_REQUEST_LIMIT + 1),
            "requestLimit must be",
        ),
        ("/requestLimit", json!(u64::MAX), "requestLimit must be"),
        ("/requestLimit", json!("400"), "requestLimit must be"),
        ("/requestLimit", Value::Null, "requestLimit must be"),
        (
            "/unreachedWorkflows",
            json!("ci.yml"),
            "unreachedWorkflows must be",
        ),
        (
            "/unreachedWorkflows",
            json!(vec!["ci.yml"; MAX_UNREACHED_WORKFLOWS + 1]),
            "unreachedWorkflows must be",
        ),
        (
            "/unreachedWorkflows",
            json!(["sub/ci.yml"]),
            "invalid unreachedWorkflows entry",
        ),
        (
            "/unreachedWorkflows",
            json!([".."]),
            "invalid unreachedWorkflows entry",
        ),
        (
            "/unreachedWorkflows",
            json!([""]),
            "invalid unreachedWorkflows entry",
        ),
        (
            "/unreachedWorkflows",
            json!([1]),
            "invalid unreachedWorkflows entry",
        ),
    ] {
        let mut config = valid();
        let (parent, key) = pointer.rsplit_once('/').unwrap();
        config.pointer_mut(parent).unwrap()[key] = value;
        let error = Config::from_json(&config).unwrap_err();
        assert!(
            format!("{error:#}").contains(expected),
            "{pointer}: {error:#}"
        );
    }
}

const OWNER_REPOS: &str =
    "/orgs/cgwalters-forge/repos?type=all&sort=full_name&direction=asc&per_page=100&page=1";
const BOT_REPOS: &str =
    "/user/repos?affiliation=owner&visibility=all&sort=full_name&direction=asc&per_page=100&page=1";
const CALLER_HEAD: &str = "1111111111111111111111111111111111111111";
const WRAPPER_MERGE: &str = "2222222222222222222222222222222222222222";
const WRAPPER_AHEAD: &str = "3333333333333333333333333333333333333333";
const CALLER_WORKFLOW: &str = ".github/workflows/review.yml";

/// The historical recording lacks inventory/tree reads and never reached the
/// callers. Extend it explicitly, not by treating missing reads as empty lists.
fn discovery_fixture(current: bool) -> Value {
    let mut f = fixture("wrappers-887");
    let mut wrapper_pr = f["responses"]["/repos/cgwalters-forge/agentic-job/pulls?state=all&head=cgwalters-bot:release-train/v0.6.4&per_page=100"][0].clone();
    wrapper_pr["head"]["repo"]["full_name"] = json!("cgwalters-bot/actions-1");
    wrapper_pr["base"]["repo"]["full_name"] = json!("cgwalters-forge/actions");
    wrapper_pr["merge_commit_sha"] = json!(WRAPPER_MERGE);
    let r = &mut f["responses"];
    r["/repos/cgwalters-forge/actions/pulls?state=all&head=cgwalters-bot:release-train/v0.6.4&per_page=100"] =
        json!([wrapper_pr]);
    r[format!("/repos/cgwalters-forge/actions/compare/main...{WRAPPER_MERGE}")] =
        json!({"status": "behind"});
    r[format!(
        "/repos/cgwalters-forge/actions/compare/{WRAPPER_MERGE}...{CALLER_HEAD}?per_page=1"
    )] = json!({"status": "behind"});
    r["/user"] = json!({"login": "cgwalters-bot", "public_repos": 4, "owned_private_repos": 0});
    r["/orgs/cgwalters-forge"] = json!({"public_repos": 6, "owned_private_repos": 0});
    let names = [
        "tracker",
        "agent-board",
        "cgwalters-forge.github.io",
        "archived",
        "fork",
        "unrelated",
    ];
    r[OWNER_REPOS] = json!(
        names
            .iter()
            .map(
                |name| json!({"full_name": format!("cgwalters-forge/{name}"),
        "archived": *name == "archived", "fork": *name == "fork", "private": false, "default_branch": "main"})
            )
            .collect::<Vec<_>>()
    );
    let forks = ["tracker", "agent-board", "renamed-site", "wrong-parent"];
    r[BOT_REPOS] = json!(
        forks
            .iter()
            .map(|name| json!({"full_name": format!("cgwalters-bot/{name}"), "fork": true}))
            .collect::<Vec<_>>()
    );
    for (name, parent) in [
        ("tracker", "tracker"),
        ("agent-board", "agent-board"),
        ("renamed-site", "cgwalters-forge.github.io"),
        ("wrong-parent", "other"),
    ] {
        r[format!("/repos/cgwalters-bot/{name}")] =
            json!({"parent": {"full_name": format!("cgwalters-forge/{parent}")}});
    }
    let pin = if current { WRAPPER_MERGE } else { CALLER_HEAD };
    let reference = format!("cgwalters-forge/actions/.github/workflows/cgwalters-review.yml@{pin}");
    for name in [
        "tracker",
        "agent-board",
        "cgwalters-forge.github.io",
        "unrelated",
    ] {
        let repo = format!("cgwalters-forge/{name}");
        r[format!("/repos/{repo}")] = json!({"default_branch": "main", "private": false});
        r[format!("/repos/{repo}/commits/main")] =
            json!({"sha": CALLER_HEAD, "commit": {"tree": {"sha": CALLER_HEAD}}});
        r[format!("/repos/{repo}/git/trees/{CALLER_HEAD}?recursive=1")] = json!({"truncated": false, "tree": [
            {"path": CALLER_WORKFLOW, "type": "blob", "mode": "100644"},
            {"path": "src/not-a-workflow.yml", "type": "blob", "mode": "100644"}
        ]});
        let content = if name == "unrelated" {
            format!(
                "jobs:\n  review:\n    uses: unrelated/actions/.github/workflows/cgwalters-review.yml@{pin}\n"
            )
        } else {
            format!("jobs:\n  review:\n    uses: {reference} # agentic-job v0.6.3\n")
        };
        r[format!("/repos/{repo}/contents/{CALLER_WORKFLOW}?ref={CALLER_HEAD}")] =
            json!({"encoding": "base64", "content": base64(&content)});
        r[format!(
            "/repos/{repo}/pulls?state=all&head=cgwalters-bot:release-train/v0.6.4&per_page=100"
        )] = json!([]);
        r[format!(
            "/repos/{repo}/pulls?state=open&head=cgwalters-bot:release-train/v0.6.4&per_page=100"
        )] = json!([]);
    }
    for (repo, path) in [
        ("tracker", ".github/poll/poll.test.cjs"),
        ("agent-board", ".github/agentic-job/test_review.py"),
    ] {
        r[format!("/repos/cgwalters-forge/{repo}/contents/{path}?ref={CALLER_HEAD}")] = json!({"encoding": "base64", "content": base64(&format!("assert pin == '{reference}'\n"))});
    }
    f
}

#[test]
fn closed_wrappers_bump_follows_only_a_reviewed_complete_replacement() {
    let repo = "/repos/cgwalters-forge/actions";
    let release_repo = "cgwalters-forge/agentic-job";
    let own_pull =
        format!("{repo}/pulls?state=all&head=cgwalters-bot:release-train/v0.6.4&per_page=100");
    let associated = format!("{repo}/commits/{WRAPPER_MERGE}/pulls?per_page={PAGE_SIZE}&page=1");
    let ahead_pulls = format!("{repo}/commits/{WRAPPER_AHEAD}/pulls?per_page={PAGE_SIZE}&page=1");
    let before = "a".repeat(40);
    let intermediate = "8".repeat(40);
    let intermediate_pulls =
        format!("{repo}/commits/{intermediate}/pulls?per_page={PAGE_SIZE}&page=1");
    let old_pin = "b".repeat(40);
    let host = "c".repeat(40);
    let mut fixture = discovery_fixture(false);
    let release = fixture["responses"][format!("/repos/{release_repo}/commits/v0.6.4")]["sha"]
        .as_str()
        .unwrap()
        .to_owned();
    fixture["config"]["wrappers"]["files"] = json!([
        ".github/workflows/cgwalters-review.yml",
        HOST_WRAPPER,
        ".github/workflows/secure-host.yml",
        "README.md"
    ]);
    fixture["config"]["secureHost"] = json!({"fork": "cgwalters-bot/actions-1"});
    host_merged(&mut fixture);
    let r = &mut fixture["responses"];
    r["registry/secure-host:v0.6.4"] =
        host_fixture()["responses"]["registry/secure-host:v0.6.4"].clone();
    let mut replacement = r[&own_pull][0].clone();
    replacement["html_url"] = json!("https://github.com/cgwalters-forge/actions/pull/383");
    r[&own_pull][0]["html_url"] = json!("https://github.com/cgwalters-forge/actions/pull/386");
    r[&own_pull][0]["merged_at"] = Value::Null;
    r[&own_pull][0]["merge_commit_sha"] = Value::Null;
    r[format!("{repo}/git/ref/heads/main")] = json!({"object": {"sha": WRAPPER_AHEAD}});
    r[&ahead_pulls] = json!([]);
    for (sha, parent) in [(WRAPPER_AHEAD, WRAPPER_MERGE), (WRAPPER_MERGE, &before)] {
        r[format!("{repo}/git/commits/{sha}")] = json!({"sha": sha, "parents": [{"sha": parent}]});
    }
    let mut add_workflow = |id: char,
                            workflow_pin: &str,
                            action_pin: Option<&str>,
                            host_uses: &str,
                            review_event: &str,
                            policy_event: &str| {
        let tree = id.to_string().repeat(40);
        let mut workflow = format!(
            "on: {review_event}\njobs:\n  policy:\n    uses: ./.github/workflows/policy.yml\n"
        );
        let policy_workflow = format!(
            "on: {policy_event}\njobs:\n  policy:\n    uses: {release_repo}/.github/workflows/policy.yml@{workflow_pin}\n"
        );
        if let Some(pin) = action_pin {
            workflow.push_str(&format!(
                "  run:\n    steps:\n      - uses: {release_repo}/run@{pin} # {release}\n"
            ));
        }
        let host_workflow =
            format!("on: workflow_call\njobs:\n  host:\n    steps:\n      - uses: {host_uses}\n");
        let smoke_workflow = format!(
            "on: push\njobs:\n  build:\n    steps:\n      - uses: ./secure-host\n  wrapper-runner:\n    steps:\n      - uses: cgwalters-forge/actions/secure-host@{host}\n"
        );
        let mut entries = vec![];
        for (path, suffix, text) in [
            ("cgwalters-review.yml", '0', workflow),
            ("cgwalters-agent.yml", '1', host_workflow),
            ("secure-host.yml", '2', smoke_workflow),
            ("policy.yml", '3', policy_workflow),
        ] {
            let blob = format!("{id}{}", suffix.to_string().repeat(39));
            entries.push(json!({"path": path, "mode": "100644", "type": "blob", "sha": blob}));
            r[format!("{repo}/git/blobs/{blob}")] = json!({"sha": blob, "encoding": "base64", "size": text.len(), "content": base64(&text)});
        }
        r[format!("{repo}/git/trees/{tree}")] = json!({"truncated": false, "tree": entries});
        json!([{"name": "workflows", "type": "dir", "sha": tree}])
    };
    let host_uses = format!("cgwalters-forge/actions/secure-host@{host}");
    let old_host_uses = format!("cgwalters-forge/actions/secure-host@{old_pin}");
    let call = "workflow_call";
    let merged_tree = add_workflow('c', &release, Some(&release), &host_uses, call, call);
    let before_tree = add_workflow('d', &old_pin, Some(&old_pin), &old_host_uses, call, call);
    let partial_tree = add_workflow('e', &release, Some(&old_pin), &host_uses, call, call);
    let stale_host_tree = add_workflow('f', &release, Some(&release), &old_host_uses, call, call);
    let deleted_tree = add_workflow('9', &release, None, &host_uses, call, call);
    let local_host_tree = add_workflow('7', &release, Some(&release), "./secure-host", call, call);
    let smoke_only_tree = add_workflow(
        '6',
        &release,
        Some(&release),
        "actions/checkout@v7",
        call,
        call,
    );
    let uncallable_wrapper = add_workflow('5', &release, Some(&release), &host_uses, "push", call);
    let uncallable_nested = add_workflow('4', &release, Some(&release), &host_uses, call, "push");
    let mut missing_workflow = r[format!("{repo}/git/trees/{}", "d".repeat(40))].clone();
    missing_workflow["tree"].as_array_mut().unwrap().remove(0);
    r[format!("{repo}/contents/.github?ref={WRAPPER_MERGE}")] = merged_tree.clone();
    r[format!("{repo}/contents/.github?ref={before}")] = before_tree.clone();
    r["expectedTreeContent"] = json!([format!("@{WRAPPER_MERGE}")]);

    let mut wrong_branch = replacement.clone();
    wrong_branch["base"]["ref"] = json!("next");
    for (case, head, parent, pulls, status, expected) in [
        (
            "rebased",
            &merged_tree,
            &before_tree,
            json!([replacement.clone()]),
            "behind",
            "v0.6.4: callers",
        ),
        (
            "rebased with trailing unchanged pins",
            &merged_tree,
            &before_tree,
            json!([replacement.clone()]),
            "behind",
            "v0.6.4: callers",
        ),
        (
            "followed",
            &merged_tree,
            &before_tree,
            json!([wrong_branch.clone(), replacement.clone()]),
            "behind",
            "v0.6.4: callers",
        ),
        (
            "old replacement with a caller still open",
            &merged_tree,
            &before_tree,
            json!([replacement.clone()]),
            "behind",
            "v0.6.4: callers",
        ),
        (
            "ambiguous",
            &merged_tree,
            &before_tree,
            json!([replacement.clone(), replacement.clone()]),
            "behind",
            "multiple PRs merged",
        ),
        (
            "partial pins",
            &partial_tree,
            &before_tree,
            json!([replacement.clone()]),
            "behind",
            "does not pin all release references",
        ),
        (
            "reverted",
            &before_tree,
            &before_tree,
            json!([replacement.clone()]),
            "behind",
            "does not pin all release references",
        ),
        (
            "stale host",
            &stale_host_tree,
            &before_tree,
            json!([replacement.clone()]),
            "behind",
            "does not pin secure-host at the verified image bump",
        ),
        (
            "local production host despite pinned smoke runner",
            &local_host_tree,
            &before_tree,
            json!([replacement.clone()]),
            "behind",
            "does not pin secure-host at the verified image bump",
        ),
        (
            "only smoke has a secure-host pin",
            &smoke_only_tree,
            &before_tree,
            json!([replacement.clone()]),
            "behind",
            "does not pin secure-host at the verified image bump",
        ),
        (
            "head drops workflow_call from a wrapper",
            &uncallable_wrapper,
            &before_tree,
            json!([replacement.clone()]),
            "behind",
            ".github/workflows/cgwalters-review.yml does not declare workflow_call",
        ),
        (
            "replacement drops workflow_call from a local call",
            &merged_tree,
            &before_tree,
            json!([replacement.clone()]),
            "behind",
            ".github/workflows/policy.yml does not declare workflow_call",
        ),
        (
            "missing current workflow",
            &merged_tree,
            &before_tree,
            json!([replacement.clone()]),
            "behind",
            "workflow absent from tree",
        ),
        (
            "missing predecessor workflows directory",
            &merged_tree,
            &json!([]),
            json!([replacement.clone()]),
            "behind",
            "missing workflows tree",
        ),
        (
            "missing predecessor workflow",
            &merged_tree,
            &before_tree,
            json!([replacement.clone()]),
            "behind",
            "workflow absent from tree",
        ),
        (
            "split bump",
            &merged_tree,
            &partial_tree,
            json!([replacement.clone()]),
            "behind",
            "did not introduce all of the release pins",
        ),
        (
            "stale reference deleted",
            &deleted_tree,
            &partial_tree,
            json!([replacement.clone()]),
            "behind",
            "did not introduce all of the release pins",
        ),
        (
            "wrong base",
            &merged_tree,
            &before_tree,
            json!([wrong_branch]),
            "behind",
            "no PR merged",
        ),
        (
            "off default",
            &merged_tree,
            &before_tree,
            json!([replacement.clone()]),
            "diverged",
            "which is not on",
        ),
    ] {
        let mut f = fixture.clone();
        let caller_open = case == "old replacement with a caller still open";
        if caller_open {
            let branch = "release-train/v0.6.4";
            let caller = "cgwalters-forge/tracker";
            let fork = "cgwalters-bot/tracker";
            let r = &mut f["responses"];
            let pending = step_pr(caller, fork, branch, 42, "2026-10-23T12:00:00Z");
            r[step_list(caller, fork, branch)] = json!([pending]);
            let mut parent = WRAPPER_AHEAD.to_owned();
            // Advance past the old ten-step cutoff without changing the pins.
            for i in 1..=11 {
                let sha = format!("{i:040x}");
                r[format!("{repo}/git/commits/{sha}")] =
                    json!({"sha": sha, "parents": [{"sha": parent}]});
                r[format!("{repo}/commits/{sha}/pulls?per_page={PAGE_SIZE}&page=1")] = json!([]);
                r[format!("{repo}/contents/.github?ref={sha}")] = head.clone();
                parent = sha;
            }
            r[format!("{repo}/git/ref/heads/main")] = json!({"object": {"sha": parent}});
        }
        f["responses"][format!("{repo}/contents/.github?ref={WRAPPER_AHEAD}")] = head.clone();
        f["responses"][format!("{repo}/contents/.github?ref={before}")] = parent.clone();
        f["responses"][format!("{repo}/commits/{before}/pulls?per_page={PAGE_SIZE}&page=1")] =
            json!([]);
        if case.starts_with("rebased") {
            f["responses"][format!("{repo}/git/commits/{WRAPPER_MERGE}")]["parents"][0]["sha"] =
                json!(intermediate);
            f["responses"][format!("{repo}/git/commits/{intermediate}")] =
                json!({"sha": intermediate, "parents": [{"sha": before}]});
            f["responses"][&intermediate_pulls] = json!([replacement.clone()]);
            f["responses"][format!("{repo}/contents/.github?ref={intermediate}")] =
                if case == "rebased" {
                    partial_tree.clone()
                } else {
                    merged_tree.clone()
                };
        }
        if case == "missing predecessor workflow" {
            f["responses"][format!("{repo}/git/trees/{}", "d".repeat(40))] =
                missing_workflow.clone();
        }
        if case == "missing current workflow" {
            f["responses"][format!("{repo}/git/trees/{}", "c".repeat(40))]["tree"]
                .as_array_mut()
                .unwrap()
                .remove(0);
        }
        if case == "replacement drops workflow_call from a local call" {
            f["responses"][format!("{repo}/contents/.github?ref={WRAPPER_MERGE}")] =
                uncallable_nested.clone();
        }
        if case == "stale reference deleted" {
            f["responses"][format!("{repo}/contents/.github?ref={WRAPPER_MERGE}")] = head.clone();
        }
        f["responses"][&associated] = pulls;
        f["responses"][format!("{repo}/compare/main...{WRAPPER_MERGE}")] =
            json!({"status": status});
        for apply in [false, true] {
            let out = replay(&f, apply).unwrap_or_else(|error| panic!("{case}: {error}"));
            assert!(out.contains(expected), "{case}: {expected}: {out}");
            if expected == "v0.6.4: callers" {
                assert!(
                    out.contains("/pull/383 merged the v0.6.4 pins: following it"),
                    "{out}"
                );
                assert_eq!(
                    out.matches("open a PR on").count(),
                    if caller_open { 2 } else { 3 },
                    "{out}"
                );
                if caller_open {
                    assert!(
                        !out.contains("open a PR on cgwalters-forge/tracker"),
                        "{out}"
                    );
                    if apply {
                        let record = out
                            .lines()
                            .find(|line| line.starts_with("<!-- release-train replacement "))
                            .expect("the first pass records the replacement");
                        let mut later = f.clone();
                        let r = &mut later["responses"];
                        let advanced = "12".repeat(20);
                        // No history responses are needed at the new head.
                        r[format!("{repo}/git/ref/heads/main")] =
                            json!({"object": {"sha": advanced}});
                        r[format!("{repo}/contents/.github?ref={advanced}")] = merged_tree.clone();
                        let comments = "/repos/cgwalters-forge/tracker/issues/880/comments";
                        r[comments] =
                            json!([{"id": 1, "user": {"login": "cgwalters-bot"}, "body": record}]);
                        let current = discovery_fixture(true);
                        let caller_ref = format!("?ref={CALLER_HEAD}");
                        for (path, content) in current["responses"].as_object().unwrap() {
                            if path.contains("/contents/") && path.ends_with(&caller_ref) {
                                r[path] = content.clone();
                            }
                        }
                        let pending = &mut r[step_list(
                            "cgwalters-forge/tracker",
                            "cgwalters-bot/tracker",
                            "release-train/v0.6.4",
                        )][0];
                        pending["state"] = json!("closed");
                        pending["merged_at"] = json!("2026-10-23T13:00:00Z");

                        for (case, expected) in [
                            (
                                "retained",
                                "close https://github.com/cgwalters-forge/tracker/issues/880",
                            ),
                            ("pins changed", "does not pin all release references"),
                            ("merge removed", "which is not on"),
                            ("untrusted comment", "/git/commits/"),
                        ] {
                            let mut f = later.clone();
                            let r = &mut f["responses"];
                            match case {
                                "pins changed" => {
                                    r[format!("{repo}/contents/.github?ref={advanced}")] =
                                        before_tree.clone()
                                }
                                "merge removed" => {
                                    r[format!("{repo}/compare/main...{WRAPPER_MERGE}")] =
                                        json!({"status": "diverged"})
                                }
                                "untrusted comment" => {
                                    r[comments][0]["user"]["login"] = json!("other")
                                }
                                _ => {}
                            }
                            let (out, result) = replay_all(&f, true);
                            if case == "untrusted comment" {
                                assert!(result.unwrap_err().contains(expected), "{case}: {out}");
                                assert!(!out.contains("POST "), "{case}: {out}");
                            } else {
                                result.unwrap_or_else(|error| panic!("{case}: {error}"));
                                assert!(out.contains(expected), "{case}: {out}");
                            }
                            assert_eq!(out.contains("PATCH "), case == "retained", "{case}: {out}");
                            assert!(
                                !out.contains("<!-- release-train replacement "),
                                "{case}: {out}"
                            );
                        }
                    }
                }
            } else {
                assert!(out.contains("reopen and merge the train's PR"), "{out}");
                assert!(out.contains("remove the `needs-human` label"), "{out}");
                assert!(!out.contains("open a PR on"), "{out}");
            }
        }
    }

    let r = &mut fixture["responses"];
    r[format!("{repo}/contents/.github?ref={WRAPPER_AHEAD}")] = merged_tree;
    r[format!("{repo}/commits/{before}/pulls?per_page={PAGE_SIZE}&page=1")] = json!([]);
    r[&associated] = json!([replacement]);
    let branch = format!("{repo}/git/ref/heads/main");
    r[&branch] = json!({SEQUENCE: [r[&branch], {"object": {"sha": before}}]});
    let (out, result) = replay_all(&fixture, true);
    assert!(
        result
            .unwrap_err()
            .contains("moved since replacement pin verification"),
        "{out}"
    );
    assert!(!out.contains("POST ") && !out.contains("PATCH "), "{out}");

    for path in [
        associated,
        format!("{repo}/contents/.github?ref={WRAPPER_AHEAD}"),
        format!("{repo}/contents/.github?ref={before}"),
        format!("{repo}/git/trees/{}", "d".repeat(40)),
    ] {
        for status in [404, 503] {
            let mut f = fixture.clone();
            f["responses"][&path] = json!({STATUS: status});
            let (out, result) = replay_all(&f, true);
            let error = result.unwrap_err();
            assert!(
                error.contains("read a replacement wrappers bump"),
                "{path}: {error}"
            );
            assert!(!out.contains("POST ") && !out.contains("PATCH "), "{out}");
        }
    }
}

#[test]
fn caller_free_inventory_completes_at_the_old_budget() {
    let mut f = discovery_fixture(true);
    f["config"]["callers"] = json!([]);
    let r = &mut f["responses"];
    let mut repos = vec![];
    for i in 0..26 {
        let repo = format!("cgwalters-forge/repo-{i:02}");
        r[format!("/repos/{repo}")] = json!({"default_branch": "main"});
        r[format!("/repos/{repo}/commits/main")] = json!({"sha": CALLER_HEAD});
        r[format!("/repos/{repo}/git/trees/{CALLER_HEAD}?recursive=1")] =
            json!({"truncated": false, "tree": []});
        repos.push(json!({"full_name": repo, "archived": false, "fork": false,
            "private": false, "default_branch": "main", "size": 1}));
    }
    r[OWNER_REPOS] = json!(repos);
    r["/orgs/cgwalters-forge"]["public_repos"] = json!(repos.len());

    // Before the late recheck there were 26 head reads and 26 tree reads,
    // 10 other reads, and two writes. At the pinned head the cap needed 66.
    f["config"]["requestLimit"] = json!(64);
    let out = replay(&f, true).unwrap();
    assert!(
        out.contains("PATCH /repos/cgwalters-forge/tracker/issues/"),
        "{out}"
    );
    assert!(out.contains("Done: v0.6.4"), "{out}");

    // A singleton saves nothing by batching, but no longer needs a
    // separate owner-type lookup. Its former cap is also sufficient.
    let mut singleton = f.clone();
    singleton["config"]["requestLimit"] = json!(14);
    singleton["responses"][OWNER_REPOS] = json!([repos[0]]);
    singleton["responses"]["/orgs/cgwalters-forge"]["public_repos"] = json!(1);
    assert!(replay(&singleton, true).unwrap().contains("Done: v0.6.4"));

    // A move after discovery of the repository in the second head batch
    // must prevent both writes. Drive the move from its discovery tree read.
    let repo = "/repos/cgwalters-forge/repo-25";
    let tree = format!("{repo}/git/trees/{CALLER_HEAD}?recursive=1");
    let r = &mut f["responses"];
    r[&tree] = json!({"body": r[&tree], THEN: {
        format!("{repo}/commits/main"): {"sha": WRAPPER_AHEAD}
    }});
    let (out, result) = replay_all(&f, true);
    assert!(
        result
            .unwrap_err()
            .contains("repo-25's default branch moved since discovery")
    );
    assert!(!out.contains("PATCH ") && !out.contains("POST "), "{out}");

    // Empty repositories are skipped only when the response confirms they
    // are empty. An unreadable nonempty repo is a coverage error.
    let repo = "/repos/cgwalters-forge/repo-25";
    f["responses"][repo] = json!({"empty": true});
    assert!(replay(&f, true).unwrap().contains("Done: v0.6.4"));
    let mut first_push = f.clone();
    let earlier = format!("/repos/cgwalters-forge/repo-00/git/trees/{CALLER_HEAD}?recursive=1");
    let r = &mut first_push["responses"];
    r[&earlier] = json!({"body": r[&earlier], THEN: {repo: {"default_branch": "main"}}});
    let (out, result) = replay_all(&first_push, true);
    assert!(
        result
            .unwrap_err()
            .contains("repo-25's default branch moved since discovery")
    );
    assert!(!out.contains("PATCH ") && !out.contains("POST "), "{out}");

    // Even a configured file following main cannot promote the new head
    // into the discovery snapshot: the first push also added a stale workflow.
    let extra = "fixtures/pin.txt";
    first_push["config"]["callers"] = json!([{
        "repository": "cgwalters-forge/repo-25", "fork": "cgwalters-bot/repo-25", "files": [extra]
    }]);
    let r = &mut first_push["responses"];
    let reference = "cgwalters-forge/actions/.github/workflows/cgwalters-review.yml";
    r[format!("{repo}/contents/{extra}?ref={CALLER_HEAD}")] = json!({"encoding": "base64",
        "content": base64(&format!("pin = '{reference}@main'\n"))});
    r["/repos/cgwalters-forge/actions/git/matching-refs/tags/main"] = json!([]);
    r["/repos/cgwalters-forge/actions/git/ref/heads/main"] =
        json!({"object": {"sha": WRAPPER_MERGE}});
    r[&tree] = json!({"truncated": false, "tree": [
        {"path": CALLER_WORKFLOW, "type": "blob", "mode": "100644"}
    ]});
    r[format!("{repo}/contents/{CALLER_WORKFLOW}?ref={CALLER_HEAD}")] = json!({"encoding": "base64",
        "content": base64(&format!("jobs:\n  review:\n    uses: {reference}@{CALLER_HEAD}\n"))});
    let (out, result) = replay_all(&first_push, true);
    assert!(
        result
            .unwrap_err()
            .contains("was empty at discovery and has configured caller files")
    );
    assert!(!out.contains("PATCH ") && !out.contains("POST "), "{out}");

    f["responses"][repo]["empty"] = json!(false);
    let (out, result) = replay_all(&f, true);
    assert!(
        result
            .unwrap_err()
            .contains("read current default-branch head for cgwalters-forge/repo-25")
    );
    assert!(!out.contains("PATCH ") && !out.contains("POST "), "{out}");
}

#[test]
fn later_forked_caller_is_read_after_earlier_caller_files() {
    let mut f = discovery_fixture(true);
    let r = &mut f["responses"];
    let first = "/repos/cgwalters-forge/agent-board";
    let later = "/repos/cgwalters-forge/tracker";
    let first_head = format!("{first}/commits/main");
    r[&first_head] = json!({SEQUENCE: [r[&first_head], {"sha": WRAPPER_AHEAD}]});
    for (repo, sha) in [(first, WRAPPER_AHEAD), (later, WRAPPER_MERGE)] {
        r[format!("{repo}/git/trees/{sha}?recursive=1")] =
            r[format!("{repo}/git/trees/{CALLER_HEAD}?recursive=1")].clone();
        let extra = if repo == first {
            ".github/agentic-job/test_review.py"
        } else {
            ".github/poll/poll.test.cjs"
        };
        for path in [extra, CALLER_WORKFLOW] {
            r[format!("{repo}/contents/{path}?ref={sha}")] =
                r[format!("{repo}/contents/{path}?ref={CALLER_HEAD}")].clone();
        }
    }
    let file = format!("{first}/contents/{CALLER_WORKFLOW}?ref={WRAPPER_AHEAD}");
    r[&file] = json!({"body": r[&file], THEN: {
        format!("{later}/commits/main"): {"sha": WRAPPER_MERGE}
    }});
    let stale = format!(
        "jobs:\n  review:\n    uses: cgwalters-forge/actions/.github/workflows/cgwalters-review.yml@{CALLER_HEAD}\n"
    );
    r[format!("{later}/contents/{CALLER_WORKFLOW}?ref={WRAPPER_MERGE}")] =
        json!({"encoding": "base64", "content": base64(&stale)});
    let out = replay(&f, false).unwrap();
    assert!(out.contains("v0.6.4: callers"), "{out}");
    assert!(!out.contains("would: close"), "{out}");
}

#[test]
fn a_mention_is_the_whole_repository_name() {
    for (text, expected) in [
        ("o/repo", true),
        ("Halted: o/repo has stale pins", true),
        ("o/repo's pin bump", true),
        ("o/repo:.github/workflows/review.yml", true),
        ("https://github.com/o/repo/pull/1", true),
        ("stalled on o/repo.", true),
        ("stalled on o/repo...", true),
        ("https://github.com/o/repo.git", true),
        ("o/repo-two", false),
        ("o/repo_two", false),
        ("o/repo.github.io", false),
        ("o/repo..tests", false),
        ("xo/repo", false),
        ("x.o/repo", false),
        ("o/repo-two and o/repo", true),
    ] {
        assert_eq!(mentions(text, "o/repo"), expected, "{text}");
    }
}

#[test]
fn tracking_issue_names_only_callers_public_when_it_writes() {
    // The inventory says the site is public; its read in this pass decides.
    let site = "cgwalters-forge/cgwalters-forge.github.io";
    let pulls = format!(
        "/repos/{site}/pulls?state=all&head=cgwalters-bot:release-train/v0.6.4&per_page=100"
    );
    let pr = |state: &str, merged: Value, head: &str| {
        json!([{"state": state, "merged_at": merged, "html_url": format!("https://github.com/{site}/pull/1"),
            "merge_commit_sha": Value::Null,
            "head": {"repo": {"full_name": "cgwalters-bot/renamed-site"}, "ref": head},
            "base": {"repo": {"full_name": site, "default_branch": "main"}, "ref": "main"}}])
    };
    let stale = pr(
        "closed",
        json!("2026-01-01T00:00:00Z"),
        "release-train/v0.6.4",
    );
    let stray = pr("open", Value::Null, "elsewhere");
    for private in [json!(false), json!(true), Value::Null] {
        let named = private == json!(false);
        let mut f = discovery_fixture(false);
        f["responses"][format!("/repos/{site}")]["private"] = private.clone();
        let out = replay(&f, false).unwrap();
        let opened = out
            .lines()
            .find(|l| l.contains("Opened the review.yml pin bumps"))
            .unwrap();
        assert_eq!(opened.contains(site), named, "{out}");
        assert_eq!(
            opened.ends_with("1 in callers that are not public, listed in the pass output"),
            !named,
            "{out}"
        );
        assert_eq!(
            out.contains(&format!(
                "opened, not named on the issue: (dry run on {site})"
            )),
            !named,
            "{out}"
        );

        // Applied, the comment lists the public callers' PR URLs and counts
        // the rest. The fake answers the Nth write with `https://example/N`.
        let out = replay(&f, true).unwrap();
        let methods = ["POST ", "PATCH ", "PUT ", "DELETE "];
        let url = |repo: &str| {
            let id = out
                .lines()
                .filter(|l| methods.iter().any(|m| l.starts_with(m)))
                .position(|w| w == format!("POST /repos/{repo}/pulls"))
                .unwrap_or_else(|| panic!("no PR on {repo}: {out}"));
            format!("https://example/{}", id + 1)
        };
        let opened = out
            .lines()
            .find_map(|l| l.split_once("Opened the review.yml pin bumps: "))
            .unwrap()
            .1;
        let counted = ", 1 in callers that are not public, listed in the pass output";
        let listed: Vec<&str> = opened
            .strip_suffix(counted)
            .unwrap_or(opened)
            .split(", ")
            .collect();
        assert_eq!(opened.ends_with(counted), !named, "{out}");
        let mut expected = vec![url("cgwalters-forge/agent-board")];
        if named {
            expected.push(url(site));
        }
        expected.push(url("cgwalters-forge/tracker"));
        assert_eq!(listed, expected, "{out}");
        assert_eq!(
            out.contains(&format!("opened, not named on the issue: {}\n", url(site))),
            !named,
            "{out}"
        );

        // Halts that would name it: stale pins after its bump merged, or a
        // stray PR.
        for (current, pull, why) in [(false, &stale, "has stale pins"), (true, &stray, "is from")] {
            let mut f = discovery_fixture(current);
            f["responses"][format!("/repos/{site}")]["private"] = private.clone();
            f["responses"][&pulls] = pull.clone();
            if !current && named {
                // The pass uses 33 requests before the halt. Both writes must
                // fit even when there is no spare request to check visibility.
                for (limit, reason) in [(35, NOT_PUBLIC_HALT), (36, site)] {
                    let mut limited = f.clone();
                    limited["config"]["requestLimit"] = json!(limit);
                    let (out, result) = replay_all(&limited, true);
                    assert!(result.is_ok(), "limit {limit}: {result:?}\n{out}");
                    assert!(out.contains(&format!("Halted: {reason}")), "{out}");
                    assert!(
                        out.ends_with(concat!(
                            "POST /repos/cgwalters-forge/tracker/issues/880/labels\n",
                            "POST /repos/cgwalters-forge/tracker/issues/880/comments\n",
                        )),
                        "{out}"
                    );
                }

                // A failed visibility read leaves the site unnamed but
                // must not stop either write. Head reads come first.
                let mut failing = f.clone();
                let read = &mut failing["responses"][format!("/repos/{site}")];
                *read = json!({SEQUENCE: [read.clone(), read.clone(), {STATUS: 500}]});
                let (out, result) = replay_all(&failing, true);
                assert!(result.is_ok(), "{result:?}\n{out}");
                assert!(
                    out.contains(&format!(
                        "cannot confirm {site} is public: GET /repos/{site}: HTTP 500"
                    )),
                    "{out}"
                );
                assert!(
                    out.contains(&format!("Halted: {NOT_PUBLIC_HALT}.")),
                    "{out}"
                );
                assert!(
                    out.ends_with(concat!(
                        "POST /repos/cgwalters-forge/tracker/issues/880/labels\n",
                        "POST /repos/cgwalters-forge/tracker/issues/880/comments\n",
                    )),
                    "{out}"
                );
            }
            let out = replay(&f, true).unwrap();
            let halted = out
                .lines()
                .find(|l| l.contains("Halted:"))
                .unwrap_or_else(|| panic!("{why}: {out}"));
            assert_eq!(halted.contains(why), named, "{out}");
            assert_eq!(halted.contains("github.io"), named, "{out}");
            if !named {
                assert!(
                    halted.contains(&format!("Halted: {NOT_PUBLIC_HALT}.")),
                    "{out}"
                );
                assert!(
                    out.lines()
                        .any(|l| l.starts_with("not on the issue: ") && l.contains(why)),
                    "{out}"
                );
            }
        }
    }
}

#[test]
fn discovery_finds_the_unlisted_site_and_adds_fixture_exceptions() {
    for apply in [false, true] {
        let f = discovery_fixture(false);
        let out = replay(&f, apply).unwrap();
        if !apply {
            println!("synthetic discovery preview (historical recording extended):\n{out}");
        }
        assert!(out.contains("v0.6.4: callers\n"), "{out}");
        for repo in ["agent-board", "cgwalters-forge.github.io", "tracker"] {
            assert!(out.contains(&format!("caller cgwalters-forge/{repo} {CALLER_WORKFLOW} .github/workflows/cgwalters-review.yml {CALLER_HEAD}")), "{out}");
            assert_eq!(
                out.matches(&format!("open a PR on cgwalters-forge/{repo} "))
                    .count(),
                1,
                "{out}"
            );
        }
        assert!(out.contains("from cgwalters-bot/renamed-site:"));
        assert!(
            out.contains(
                "changing .github/agentic-job/test_review.py, .github/workflows/review.yml"
            )
        );
        assert!(!out.contains("caller cgwalters-forge/unrelated"));
        assert!(!out.contains("caller cgwalters-forge/archived"));
        assert!(!out.contains("caller cgwalters-forge/fork "));
    }
    // Empty and omitted exceptions discover workflows without hand-kept lists.
    for omitted in [false, true] {
        let mut f = discovery_fixture(false);
        if omitted {
            f["config"].as_object_mut().unwrap().remove("callers");
        } else {
            f["config"]["callers"] = json!([]);
        }
        let out = replay(&f, false).unwrap();
        assert!(out.contains("from cgwalters-bot/renamed-site:"));
        assert!(!out.contains("test_review.py"));
    }
}

/// A caller's bump closed unmerged halts the train only while the caller
/// still has a pin to move (agent-board#1213).
#[test]
fn closed_caller_bump_halts_only_a_caller_that_needs_it() {
    let repo = "cgwalters-forge/agent-board";
    let closed = json!([{
        "state": "closed",
        "merged_at": null,
        "html_url": format!("https://github.com/{repo}/pull/1171"),
        "head": {"repo": {"full_name": "cgwalters-bot/agent-board"}, "ref": "release-train/v0.6.4"},
        "base": {"repo": {"full_name": repo, "default_branch": "main"}, "ref": "main"},
    }]);
    let lookup = format!(
        "/repos/{repo}/pulls?state=all&head=cgwalters-bot:release-train/v0.6.4&per_page=100"
    );
    let stalled = "v0.6.4: stall (cgwalters-forge/agent-board's pin bump was closed unmerged)";
    // The other callers are current; agent-board's pin is behind the merge,
    // at it, or on a diverged commit, which holds done.
    let held = format!(
        "cgwalters-forge/agent-board:{CALLER_WORKFLOW} pins cgwalters-forge/actions@{WRAPPER_AHEAD}, which diverges"
    );
    // A stray PR still stalls a current caller: it is not the train's step.
    let stray = "v0.6.4: stall (cgwalters-forge/agent-board's pin bump is from other/agent-board:";
    // The held stall is the only hold here, so it leads the joined holds.
    for (pin, from, expected) in [
        (CALLER_HEAD, "cgwalters-bot", stalled.to_owned()),
        (WRAPPER_MERGE, "cgwalters-bot", "v0.6.4: done".to_owned()),
        (
            WRAPPER_AHEAD,
            "cgwalters-bot",
            format!("v0.6.4: stall ({held}"),
        ),
        (WRAPPER_MERGE, "other", stray.to_owned()),
    ] {
        let mut f = discovery_fixture(true);
        let r = &mut f["responses"];
        r[&lookup] = closed.clone();
        r[&lookup][0]["head"]["repo"]["full_name"] = json!(format!("{from}/agent-board"));
        let workflow = format!(
            "jobs:\n  review:\n    uses: cgwalters-forge/actions/.github/workflows/cgwalters-review.yml@{pin}\n"
        );
        r[format!("/repos/{repo}/contents/{CALLER_WORKFLOW}?ref={CALLER_HEAD}")] =
            json!({"encoding": "base64", "content": base64(&workflow)});
        r[format!(
            "/repos/cgwalters-forge/actions/compare/{WRAPPER_MERGE}...{WRAPPER_AHEAD}?per_page=1"
        )] = json!({"status": "diverged"});
        let out = replay(&f, false).unwrap();
        assert!(out.contains(&expected), "{expected}: {out}");
        if expected != stalled {
            assert!(!out.contains(stalled), "{out}");
        }
    }
}

#[test]
fn caller_pinned_ahead_of_the_wrappers_merge_is_current() {
    let mut f = discovery_fixture(true);
    let comparison = format!(
        "/repos/cgwalters-forge/actions/compare/{WRAPPER_MERGE}...{WRAPPER_AHEAD}?per_page=1"
    );
    let file = format!(
        "/repos/cgwalters-forge/cgwalters-forge.github.io/contents/{CALLER_WORKFLOW}?ref={CALLER_HEAD}"
    );
    let reference = "cgwalters-forge/actions/.github/workflows/cgwalters-review.yml";
    let ahead = format!("    uses: {reference}@{WRAPPER_AHEAD} # agentic-job v0.6.5");
    let workflow = format!("jobs:\n  review:\n{ahead}\n");
    f["responses"][&comparison] = json!({"status": "ahead"});
    f["responses"][&file] = json!({"encoding": "base64", "content": base64(&workflow)});
    let wrappers = "/repos/cgwalters-forge/actions";
    let trees = |f: &mut Value, ahead_tree: &str| {
        for (at, tree) in [
            (WRAPPER_MERGE, "5".repeat(40)),
            (WRAPPER_AHEAD, ahead_tree.into()),
        ] {
            f["responses"][format!("{wrappers}/contents/.github?ref={at}")] =
                json!([{"name": "workflows", "type": "dir", "sha": tree}]);
        }
    };
    trees(&mut f, &"5".repeat(40));
    // A descendant's .github without workflows, or no .github at all.
    let ahead_listing = format!("{wrappers}/contents/.github?ref={WRAPPER_AHEAD}");
    let without_workflows = [
        json!([{"name": "poll", "type": "dir", "sha": "7".repeat(40)}]),
        Value::Null,
    ];
    let mut no_fork = f.clone();
    no_fork["responses"][BOT_REPOS]
        .as_array_mut()
        .unwrap()
        .retain(|fork| fork["full_name"] != "cgwalters-bot/renamed-site");
    no_fork["responses"]["/user"]["public_repos"] = json!(3);
    let pinned = format!(
        "cgwalters-forge/cgwalters-forge.github.io:{CALLER_WORKFLOW} pins cgwalters-forge/actions@{WRAPPER_AHEAD}"
    );
    for apply in [false, true] {
        let out = replay(&no_fork, apply).unwrap();
        assert!(out.contains("v0.6.4: done"), "{out}");
        assert!(!out.contains("open a PR"), "{out}");
        // A descendant that may have reverted the bump or removed its
        // workflows, or a pin GitHub cannot resolve, is left alone and holds
        // done, naming where it is, with or without a fork to move it from.
        for f in [&f, &no_fork] {
            let mut reverted = f.clone();
            trees(&mut reverted, &"6".repeat(40));
            let without = without_workflows.clone().map(|listing| {
                let mut f = f.clone();
                f["responses"][&ahead_listing] = listing;
                (f, "which descends")
            });
            let mut unknown = f.clone();
            unknown["responses"][&comparison] = Value::Null;
            for (f, why) in [
                (reverted, "which descends"),
                (unknown, "which GitHub cannot"),
            ]
            .into_iter()
            .chain(without)
            {
                let out = replay(&f, apply).unwrap();
                assert!(
                    out.contains(&format!("v0.6.4: stall ({pinned}, {why}")),
                    "{out}"
                );
                assert!(!out.contains("open a PR"), "{out}");
            }
        }
    }

    // Stale when selected, but advanced by the fresh read for the edit: no write.
    let mut advanced = f.clone();
    let stale = format!("jobs:\n  review:\n    uses: {reference}@{CALLER_HEAD}\n");
    advanced["responses"][&file]["content"] = json!(base64(&stale));
    let repo = "/repos/cgwalters-forge/cgwalters-forge.github.io";
    let head = advanced["responses"][format!("{repo}/commits/main")].clone();
    let moved = json!({"sha": WRAPPER_AHEAD, "commit": {"tree": {"sha": WRAPPER_AHEAD}}});
    // Discovery, then the callers' check, then the edit read the head.
    advanced["responses"][format!("{repo}/commits/main")] =
        json!({SEQUENCE: [head.clone(), head, moved]});
    advanced["responses"][format!("{repo}/contents/{CALLER_WORKFLOW}?ref={WRAPPER_AHEAD}")] =
        json!({"encoding": "base64", "content": base64(&workflow)});
    let out = replay(&advanced, true).unwrap();
    assert!(out.contains("v0.6.4: callers"), "{out}");
    assert!(
        out.contains("cgwalters-forge.github.io is already current"),
        "{out}"
    );
    for write in [
        "/repos/cgwalters-bot/renamed-site/",
        &format!("POST {repo}/pulls"),
    ] {
        assert!(!out.contains(write), "{out}");
    }

    // Advanced after discovery to add a stale caller beside the current one:
    // the callers' check lists workflows again and the bump moves the new one.
    let mut added = f.clone();
    let (newer, extra) = ("4".repeat(40), ".github/workflows/extra.yml");
    let r = &mut added["responses"];
    let head = r[format!("{repo}/commits/main")].clone();
    let moved = json!({"sha": newer, "commit": {"tree": {"sha": newer}}});
    r[format!("{repo}/commits/main")] = json!({SEQUENCE: [head, moved]});
    r[format!("{repo}/git/trees/{newer}?recursive=1")] = json!({"truncated": false, "tree": [
        {"path": CALLER_WORKFLOW, "type": "blob", "mode": "100644"},
        {"path": extra, "type": "blob", "mode": "100644"}
    ]});
    for (path, content) in [(CALLER_WORKFLOW, &workflow), (extra, &stale)] {
        r[format!("{repo}/contents/{path}?ref={newer}")] =
            json!({"encoding": "base64", "content": base64(content)});
    }
    let out = replay(&added, true).unwrap();
    assert!(out.contains("v0.6.4: callers"), "{out}");
    assert!(
        out.contains(&format!(
            "open a PR on cgwalters-forge/cgwalters-forge.github.io from cgwalters-bot/renamed-site:release-train/v0.6.4 changing {extra}:"
        )),
        "{out}"
    );

    // Without a fork, current at discovery but moved while the pass reads
    // another caller's PRs, perhaps to an older pin: the train stays open,
    // writing nothing, and the next pass judges the head; so does its held pin.
    let old = format!("    uses: {reference}@{CALLER_HEAD} # agentic-job v0.6.3");
    let mut later = no_fork.clone();
    let r = &mut later["responses"];
    let lookup = "/repos/cgwalters-forge/tracker/pulls?state=all&head=cgwalters-bot:release-train/v0.6.4&per_page=100";
    let moved = json!({"sha": WRAPPER_AHEAD, "commit": {"tree": {"sha": WRAPPER_AHEAD}}});
    r[lookup] = json!({THEN: {format!("{repo}/commits/main"): moved}, "body": r[lookup]});
    let mut held = later.clone();
    trees(&mut held, &"6".repeat(40));
    // So does a repository with no caller at discovery, which may add a stale pin.
    let mut uncalled = no_fork.clone();
    let r = &mut uncalled["responses"];
    let other = "/repos/cgwalters-forge/unrelated/commits/main";
    r[lookup] = json!({THEN: {other: moved}, "body": r[lookup]});
    for (f, apply) in [
        (&later, false),
        (&later, true),
        (&held, false),
        (&held, true),
        (&uncalled, false),
        (&uncalled, true),
    ] {
        let (out, result) = replay_all(f, apply);
        let error = result.unwrap_err();
        assert!(error.contains("moved since discovery"), "{error}");
        assert!(!out.contains("POST ") && !out.contains("PATCH "), "{out}");
    }
    // The same move does not stop a stale caller's bump.
    let mut bump = later;
    bump["responses"]
        [format!("/repos/cgwalters-forge/tracker/contents/{CALLER_WORKFLOW}?ref={CALLER_HEAD}")] =
        json!({"encoding": "base64", "content": base64(&format!("jobs:\n  review:\n{old}\n"))});
    let out = replay(&bump, true).unwrap();
    assert!(out.contains("v0.6.4: callers"), "{out}");
    assert!(
        out.contains("POST /repos/cgwalters-forge/tracker/pulls"),
        "{out}"
    );

    // Batched discovery and late forkless reads keep completion within the
    // former cap, even when every pinned caller has a fork (`f`).
    for (fixture, minimum, before) in [(&no_fork, 37, 44), (&f, 40, 46)] {
        let budget = |limit: u32, apply| {
            let mut f = fixture.clone();
            f["config"]["requestLimit"] = json!(limit);
            replay_all(&f, apply)
        };
        let limit = (1..=REQUEST_LIMIT)
            .find(|&limit| budget(limit, true).1.is_ok())
            .expect("a done pass within the default limit");
        assert_eq!(limit, minimum, "requests for done");
        for cap in [limit, before] {
            let (out, result) = budget(cap, true);
            result.unwrap();
            assert!(out.contains("v0.6.4: done"), "{out}");
            assert!(
                out.contains("PATCH /repos/cgwalters-forge/tracker/issues/"),
                "{out}"
            );
            assert!(out.contains("Done: v0.6.4"), "{out}");
        }
        for apply in [false, true] {
            let (out, result) = budget(limit - 1, apply);
            let error = result.unwrap_err();
            assert!(error.contains("exhausted before closing"), "{error}");
            assert!(!out.contains("PATCH ") && !out.contains("POST "), "{out}");
            assert!(
                !out.contains("would: close") && !out.contains("Done:"),
                "{out}"
            );
        }
    }

    for (response, expected) in [
        (
            json!({"errors": [{"message": "incomplete read"}], "data": {}}),
            "read default-branch heads",
        ),
        (
            json!({"data": {"repo0": null}}),
            "missing or mismatched repository",
        ),
    ] {
        let mut f = no_fork.clone();
        f["responses"]["/graphql"] = response;
        let (out, result) = replay_all(&f, true);
        let error = result.unwrap_err();
        assert!(error.contains(expected), "{error}");
        assert!(!out.contains("POST ") && !out.contains("PATCH "), "{out}");
    }

    // Inventory saw the ahead pin, but the default branch has moved since, which
    // could have reverted it or added a caller: retry rather than drop the repository.
    let repo = "/repos/cgwalters-forge/cgwalters-forge.github.io";
    let r = &mut no_fork["responses"];
    r[lookup] = json!({THEN: {repo: {"default_branch": "new-default"}}, "body": r[lookup]});
    r[format!("{repo}/commits/new-default")] = json!({"sha": WRAPPER_MERGE});
    let error = replay(&no_fork, true).unwrap_err();
    assert!(error.contains("moved since discovery"), "{error}");

    // An older pin in the same workflow still moves, without touching the newer one.
    let mixed = format!("{workflow}  other:\n{old}\n");
    f["responses"][&file]["content"] = json!(base64(&mixed));
    f["responses"]["expectedTreeContent"] = json!([
        ahead,
        format!("    uses: {reference}@{WRAPPER_MERGE} # agentic-job v0.6.4")
    ]);
    // Also when the newer pin diverges: it holds done but not the bump.
    for status in ["ahead", "diverged"] {
        f["responses"][&comparison] = json!({"status": status});
        let out = replay(&f, true).unwrap();
        assert!(
            out.contains("POST /repos/cgwalters-forge/cgwalters-forge.github.io/pulls"),
            "{out}"
        );
    }
    // Holding the pin costs the bumps no request: exactly the requests
    // they needed before the tracking issue checked visibility still open
    // them, and one fewer is refused.
    let budget = |limit: u32| {
        let mut f = f.clone();
        f["config"]["requestLimit"] = json!(limit);
        replay(&f, true)
    };
    let limit = (1..=REQUEST_LIMIT)
        .find(|&limit| budget(limit).is_ok())
        .expect("a callers pass within the default limit");
    assert_eq!(
        limit, 51,
        "requests for the callers' bumps beside a held pin"
    );
    let out = budget(limit).unwrap();
    assert!(
        out.contains("Opened the review.yml pin bumps: https://example/"),
        "{out}"
    );
    assert!(!out.contains("not named on the issue"), "{out}");
    let error = budget(limit - 1).unwrap_err();
    assert!(error.contains("request budget of"), "{error}");
    f["responses"][&file]["content"] = json!(base64(&workflow));
    let out = replay(&f, true).unwrap();
    assert!(
        out.contains(&format!("v0.6.4: stall ({pinned}, which diverges")),
        "{out}"
    );
    // The public tracking issue only counts a caller the inventory does not
    // say is public. One that it does but the pass's read when posting does
    // not, or that is gone by then, stalls with the generic line. The pass
    // output names it either way.
    let site = "/repos/cgwalters-forge/cgwalters-forge.github.io";
    let public = f["responses"][site].clone();
    let counted = "Halted: held pins in callers that are not public: 1, listed in the pass output.";
    let generic = format!("Halted: {NOT_PUBLIC_HALT}.");
    for (inventory, read, expected) in [
        (json!(true), None, counted),
        (Value::Null, None, counted),
        (
            json!(false),
            Some(json!({"default_branch": "main", "private": true})),
            &generic,
        ),
        (
            json!(false),
            Some(json!({"default_branch": "main"})),
            &generic,
        ),
        // Discovery's head reads still find it; the read when posting does not.
        (
            json!(false),
            Some(json!({SEQUENCE: [public.clone(), public.clone(), Value::Null]})),
            &generic,
        ),
    ] {
        let mut f = f.clone();
        f["responses"][OWNER_REPOS][2]["private"] = inventory;
        if let Some(read) = read {
            f["responses"][site] = read;
        }
        let out = replay(&f, true).unwrap();
        assert!(
            out.contains(&format!("hold: {pinned}, which diverges")),
            "{out}"
        );
        let halted = out.lines().find(|l| l.contains("Halted:")).unwrap();
        assert!(halted.contains(expected), "{out}");
        assert!(!halted.contains("github.io"), "{halted}");
    }

    // A descendant without workflows does not stop the other callers' bumps.
    for listing in without_workflows {
        let mut f = discovery_fixture(false);
        f["responses"][&comparison] = json!({"status": "ahead"});
        f["responses"][&file] = json!({"encoding": "base64", "content": base64(&workflow)});
        f["responses"][&ahead_listing] = listing;
        let out = replay(&f, true).unwrap();
        assert!(
            out.contains("open a PR on cgwalters-forge/tracker "),
            "{out}"
        );
        assert!(
            !out.contains("open a PR on cgwalters-forge/cgwalters-forge.github.io "),
            "{out}"
        );
    }
}

#[test]
fn holds_fit_a_comment_and_count_those_left_out() {
    // Three fit with their separators, a fourth does not.
    let hold = "h".repeat(HOLDS_LIMIT / 4);
    let three = [hold.as_str(); 3].join("; ");
    for (count, expected) in [
        (1, hold.clone()),
        (3, three.clone()),
        (
            5,
            format!("{three}; 2 more holds, listed in the pass output"),
        ),
    ] {
        assert_eq!(joined_holds(&vec![hold.clone(); count]), expected);
    }
    let long = "h".repeat(HOLDS_LIMIT + 1);
    assert_eq!(
        joined_holds(std::slice::from_ref(&long)),
        "1 more holds, listed in the pass output"
    );

    // Public holds over the limit cut themselves, not the count of the others.
    let held = BTreeMap::from([
        (long, true),
        ("private a".into(), false),
        ("private b".into(), false),
    ]);
    assert_eq!(
        joined_holds(&issue_holds(Some("followed".into()), &held)),
        "held pins in callers that are not public: 2, listed in the pass output; followed; 1 more holds, listed in the pass output"
    );
}

const FOLLOWING_AHEAD: &str = "4444444444444444444444444444444444444444";

/// Tracker follows the wrappers' `main`, at `main`, whose `.github/workflows`
/// tree is `trees.0` at the bump's merge and `trees.1` at `FOLLOWING_AHEAD`.
fn following_fixture(
    main: &str,
    trees: (&str, &str),
    tag: Option<&str>,
    base: &str,
    current: bool,
) -> Value {
    let wrappers = "/repos/cgwalters-forge/actions";
    let followed = "cgwalters-forge/actions/.github/workflows/cgwalters-review.yml@main";
    let mut f = discovery_fixture(current);
    // Following callers need no fork: tracker's would not resolve.
    f["config"]["callers"][0]["fork"] = json!("cgwalters-bot/missing");
    let r = &mut f["responses"];
    // Both tracker's workflow and its configured fixture follow main.
    let at = "/repos/cgwalters-forge/tracker/contents";
    r[format!("{at}/{CALLER_WORKFLOW}?ref={CALLER_HEAD}")] = json!({"encoding": "base64",
        "content": base64(&format!("jobs:\n  review:\n    uses: {followed}\n"))});
    r[format!("{at}/.github/poll/poll.test.cjs?ref={CALLER_HEAD}")] = json!({"encoding": "base64",
        "content": base64(&format!("assert pin == '{followed}'\n"))});
    r[wrappers]["default_branch"] = json!(base);
    if base != "main" {
        // The bump is on the default branch either way.
        r[format!("{wrappers}/compare/{base}...{WRAPPER_MERGE}")] = json!({"status": "behind"});
    }
    r[format!("{wrappers}/git/matching-refs/tags/main")] =
        json!(tag.iter().map(|t| json!({"ref": t})).collect::<Vec<_>>());
    r[format!("{wrappers}/git/ref/heads/main")] = json!({"object": {"sha": main}});
    for (at, tree) in [(WRAPPER_MERGE, trees.0), (FOLLOWING_AHEAD, trees.1)] {
        r[format!("{wrappers}/contents/.github?ref={at}")] = json!([
            {"name": "dependabot.yml", "type": "file", "sha": "7".repeat(40)},
            {"name": "workflows", "type": "dir", "sha": tree}
        ]);
    }
    f
}

#[test]
fn callers_following_the_wrappers_main_hold_done_until_it_serves_the_bump() {
    let ahead = FOLLOWING_AHEAD.to_owned();
    let (bumped, reverted) = ("5".repeat(40), "6".repeat(40));
    let differ = "whose workflows at";
    for (main, workflows, tag, base, current, expected) in [
        (WRAPPER_MERGE, &reverted, None, "main", true, "v0.6.4: done"),
        (&ahead, &bumped, None, "main", true, "v0.6.4: done"),
        // Ahead of the bump, but a later commit reverted it.
        (&ahead, &reverted, None, "main", true, differ),
        // Pinned callers still get their PRs meanwhile.
        (&ahead, &reverted, None, "main", false, "v0.6.4: callers"),
        (
            WRAPPER_MERGE,
            &bumped,
            None,
            "main",
            false,
            "v0.6.4: callers",
        ),
        (
            WRAPPER_MERGE,
            &bumped,
            Some("refs/tags/main"),
            "main",
            true,
            "runs its tag main",
        ),
        (
            WRAPPER_MERGE,
            &bumped,
            Some("refs/tags/main-old"),
            "main",
            true,
            "v0.6.4: done",
        ),
        (
            WRAPPER_MERGE,
            &bumped,
            None,
            "trunk",
            true,
            "its default branch is trunk",
        ),
    ] {
        for apply in [false, true] {
            let mut f = following_fixture(main, (&bumped, workflows), tag, base, current);
            let out = replay(&f, apply).unwrap();
            assert!(out.contains(expected), "{out}");
            if tag == Some("refs/tags/main") || base != "main" {
                assert!(!out.contains("v0.6.4: "), "{out}");
                continue;
            }
            assert!(
                out.contains(&format!("wrappers cgwalters-forge/actions@main {main}")),
                "{out}"
            );
            assert!(
                out.contains(&format!(
                    "caller cgwalters-forge/tracker {CALLER_WORKFLOW} .github/workflows/cgwalters-review.yml main"
                )),
                "{out}"
            );
            assert!(!out.contains("PR on cgwalters-forge/tracker "), "{out}");
            assert_eq!(
                out.contains("PR on cgwalters-forge/agent-board "),
                !current,
                "{out}"
            );
            if expected == "v0.6.4: done" {
                // Tracker only follows main at discovery, but may add a stale
                // pin while the pass reads another caller's PRs.
                let r = &mut f["responses"];
                let lookup = "/repos/cgwalters-forge/agent-board/pulls?state=all&head=cgwalters-bot:release-train/v0.6.4&per_page=100";
                let head = "/repos/cgwalters-forge/tracker/commits/main";
                r[lookup] = json!({THEN: {head: {"sha": ahead}}, "body": r[lookup]});
                let (out, result) = replay_all(&f, apply);
                let error = result.unwrap_err();
                assert!(
                    error.contains("tracker's default branch moved since discovery"),
                    "{error}"
                );
                assert!(!out.contains("POST ") && !out.contains("PATCH "), "{out}");
            }
        }
    }
}

#[test]
fn unreached_workflows_do_not_hold_callers_following_main() {
    let wrappers = "/repos/cgwalters-forge/actions";
    let (bumped, moved) = ("5".repeat(40), "6".repeat(40));
    let entry = |path: &str, mode: &str, kind: &str, sha: char| json!({"path": path, "mode": mode, "type": kind, "sha": sha.to_string().repeat(40)});
    let wrapper = |sha| entry("cgwalters-review.yml", "100644", "blob", sha);
    let ci = |sha| entry("ci.yml", "100644", "blob", sha);
    let differ = "whose workflows at";
    let unreached = json!(["ci.yml", "lock.yml"]);
    // The unreached files configured, main's workflows tree entries, then
    // the outcome; the bump's are the wrapper at a and ci.yml at c.
    for (configured, ahead, expected) in [
        // Only CI changed since the bump.
        (&unreached, vec![wrapper('a'), ci('d')], "v0.6.4: done"),
        (&unreached, vec![wrapper('a')], "v0.6.4: done"),
        (
            &unreached,
            vec![
                wrapper('a'),
                ci('c'),
                entry("lock.yml", "100644", "blob", 'e'),
            ],
            "v0.6.4: done",
        ),
        (&json!([]), vec![wrapper('a'), ci('d')], differ),
        (&Value::Null, vec![wrapper('a'), ci('d')], differ),
        // The wrapper reverted, made executable, or ci.yml now a directory.
        (&unreached, vec![wrapper('b'), ci('c')], differ),
        (
            &unreached,
            vec![
                entry("cgwalters-review.yml", "100755", "blob", 'a'),
                ci('c'),
            ],
            differ,
        ),
        (
            &unreached,
            vec![wrapper('a'), entry("ci.yml", "040000", "tree", 'c')],
            differ,
        ),
        (
            &unreached,
            vec![
                wrapper('a'),
                ci('c'),
                entry("helper.sh", "100755", "blob", 'e'),
            ],
            differ,
        ),
    ] {
        let mut f = following_fixture(FOLLOWING_AHEAD, (&bumped, &moved), None, "main", true);
        if !configured.is_null() {
            f["config"]["unreachedWorkflows"] = configured.clone();
        }
        let r = &mut f["responses"];
        r[format!("{wrappers}/git/trees/{bumped}")] =
            json!({"truncated": false, "tree": [wrapper('a'), ci('c')]});
        r[format!("{wrappers}/git/trees/{moved}")] = json!({"truncated": false, "tree": ahead});
        for apply in [false, true] {
            let out = replay(&f, apply).unwrap();
            assert!(out.contains(expected), "{configured} {ahead:?}: {out}");
        }
    }

    // A truncated listing cannot show the rest is the bump's.
    let mut f = following_fixture(FOLLOWING_AHEAD, (&bumped, &moved), None, "main", true);
    f["config"]["unreachedWorkflows"] = unreached;
    let r = &mut f["responses"];
    for tree in [&bumped, &moved] {
        r[format!("{wrappers}/git/trees/{tree}")] =
            json!({"truncated": true, "tree": [wrapper('a')]});
    }
    let error = replay(&f, false).unwrap_err();
    assert!(error.contains("truncated workflows tree"), "{error}");
}

#[test]
fn main_followers_compare_reached_release_pins() {
    let (bumped, moved) = ("5".repeat(40), "6".repeat(40));
    let mut fixture = following_fixture(FOLLOWING_AHEAD, (&bumped, &moved), None, "main", true);
    fixture["config"]["secureHost"] = json!({"fork": "cgwalters-bot/actions-1"});
    host_merged(&mut fixture);
    let repo = "/repos/cgwalters-forge/actions";
    let review = |pin: &str| {
        format!(
            "on: workflow_call\njobs:\n  policy:\n    uses: cgwalters-forge/agentic-job/.github/workflows/policy.yml@{pin}\n  run:\n    uses: ./.github/workflows/cgwalters-agent.yml\n"
        )
    };
    let release_pin = "a".repeat(40);
    let host = |pin: &str| {
        format!(
            "on: {{workflow_call: {{}}}}\njobs:\n  run:\n    steps:\n      - uses: actions/checkout@v7\n        with:\n          repository: cgwalters-forge/agentic-job\n          ref: {release_pin}\n      - uses: cgwalters-forge/actions/secure-host@{pin}\n"
        )
    };
    let host_pin = "b".repeat(40);
    let add = |responses: &mut Value, tree: &str, key: char, review: &str, host: &str| {
        let mut entries = vec![];
        for (path, sha, text) in [
            ("cgwalters-review.yml", key.to_string().repeat(40), review),
            (
                "cgwalters-agent.yml",
                format!("{key}{}", "0".repeat(39)),
                host,
            ),
        ] {
            entries.push(json!({"path": path, "type": "blob", "mode": "100644", "sha": sha}));
            responses[format!("{repo}/git/blobs/{sha}")] = json!({"encoding": "base64", "sha": sha,
                "size": text.len(), "content": base64(text)});
        }
        responses[format!("{repo}/git/trees/{tree}")] =
            json!({"tree": entries, "truncated": false});
    };
    add(
        &mut fixture["responses"],
        &bumped,
        '7',
        &review(&release_pin),
        &host(&host_pin),
    );
    let edit = format!("name: Updated wrapper\n{}", review(&release_pin));
    let nested_edit = host(&host_pin).replace(
        "          ref:",
        "          show-progress: false\n          ref:",
    );
    for (enabled, top, nested, expected) in [
        (
            None,
            edit.clone(),
            nested_edit.clone(),
            "whose workflows at",
        ),
        (
            Some(false),
            edit.clone(),
            nested_edit.clone(),
            "whose workflows at",
        ),
        (
            Some(true),
            edit.clone(),
            nested_edit.clone(),
            "v0.6.4: done",
        ),
        (
            Some(true),
            review(&"c".repeat(40)),
            nested_edit.clone(),
            "whose reached release pins differ",
        ),
        (
            Some(true),
            edit.clone(),
            host(&"d".repeat(40)),
            "whose reached release pins differ",
        ),
    ] {
        let mut f = fixture.clone();
        if let Some(enabled) = enabled {
            f["config"]["followReleasePins"] = json!(enabled);
        }
        add(&mut f["responses"], &moved, '8', &top, &nested);
        for apply in [false, true] {
            let out = replay(&f, apply).unwrap();
            assert!(out.contains(expected), "{expected}: {out}");
            assert_eq!(
                out.contains("v0.6.4: done"),
                expected.ends_with(": done"),
                "{out}"
            );
        }
    }

    fixture["config"]["followReleasePins"] = json!(true);
    add(&mut fixture["responses"], &moved, '8', &edit, &nested_edit);
    let tree_path = format!("{repo}/git/trees/{moved}");
    let nested_path = format!("{repo}/git/blobs/8{}", "0".repeat(39));
    let not_callable = nested_edit.replace("on: {workflow_call: {}}", "on: push");
    let not_callable_blob = json!({"encoding": "base64", "sha": format!("8{}", "0".repeat(39)),
        "size": not_callable.len(), "content": base64(&not_callable)});
    for (path, body, expected) in [
        (
            &tree_path,
            json!({"truncated": true}),
            "truncated workflows tree",
        ),
        (
            &nested_path,
            json!({"status": 404}),
            "read release references in .github/workflows/cgwalters-agent.yml",
        ),
        (
            &nested_path,
            json!({"size": 262145}),
            "workflow blob exceeds byte bound",
        ),
        (
            &nested_path,
            not_callable_blob,
            "does not declare workflow_call",
        ),
    ] {
        let mut f = fixture.clone();
        f["responses"][path] = body;
        let (out, result) = replay_all(&f, true);
        let err = result.unwrap_err();
        assert!(
            err.contains("cannot establish reached release pins") && err.contains(expected),
            "{err}"
        );
        assert!(!out.contains(": done") && !out.contains("PATCH "), "{out}");
    }
}

#[test]
fn workflow_references_are_exact_and_commit_pinned() {
    let wrappers = config().wrappers;
    let reference = format!("example/actions/.github/workflows/review.yml@{CALLER_HEAD}");
    let followed = reference.replace(CALLER_HEAD, FOLLOWED_BRANCH);
    for (text, count, valid) in [
        (
            format!("jobs: {{review: {{uses: '{reference}'}}}}"),
            1,
            true,
        ),
        (
            format!(
                "jobs:\n  a:\n    uses: {reference}\n  b:\n    uses: example/actions/.github/workflows/review.yml@{WRAPPER_MERGE}\n"
            ),
            2,
            true,
        ),
        (format!("# uses: {reference}\njobs: {{}}"), 0, true),
        (
            format!("jobs: {{build: {{steps: [{{run: 'uses: {reference}'}}]}}}}"),
            0,
            true,
        ),
        (
            format!("jobs: {{review: {{uses: 'other/{reference}'}}}}"),
            0,
            true,
        ),
        (
            format!(
                "jobs: {{review: {{uses: '{}'}}}}",
                reference.replace("review.yml", "review-other.yml")
            ),
            0,
            true,
        ),
        (
            format!(
                "jobs: {{review: {{uses: '{}'}}}}",
                reference.replace(CALLER_HEAD, "v1.2.3")
            ),
            0,
            false,
        ),
        (format!("jobs: {{review: {{uses: '{followed}'}}}}"), 1, true),
        (
            format!(
                "jobs: {{review: {{uses: '{}'}}}}",
                reference.replace(CALLER_HEAD, "stable")
            ),
            0,
            false,
        ),
        (
            format!(
                "jobs: {{review: {{uses: '{}'}}}}",
                reference.replace(CALLER_HEAD, &"a".repeat(39))
            ),
            0,
            false,
        ),
        (
            format!("jobs: {{review: {{uses: '{}a'}}}}", reference),
            0,
            false,
        ),
        (
            format!(
                "jobs: {{review: {{uses: '{}'}}}}",
                reference.replace(CALLER_HEAD, &"g".repeat(40))
            ),
            0,
            false,
        ),
    ] {
        let result = caller_pins(&text, &wrappers, false);
        assert_eq!(result.is_ok(), valid, "{text}: {result:?}");
        if valid {
            assert_eq!(result.unwrap().len(), count, "{text}");
        }
    }
    // A fixture string follows main only as a complete reference.
    for (text, valid) in [
        (format!("'{followed}'"), true),
        (format!("'{followed},old'"), false),
        (format!("'{followed};old'"), false),
    ] {
        let result = caller_pins(&text, &wrappers, true);
        assert_eq!(result.is_ok(), valid, "{text}: {result:?}");
    }
    // Only the pinned reference moves; one following main is never edited.
    let to = Pin {
        pin: WRAPPER_MERGE.into(),
        version: "0.6.4".into(),
    };
    let moves_forward = |_: &str, pin: &str| Ok(pin == CALLER_HEAD);
    for (path, head, line) in [
        (CALLER_WORKFLOW, "jobs:\n", "  {job}:\n    uses: {ref}\n"),
        ("tests/pin.txt", "", "'{ref}'\n"),
    ] {
        let line = |job: &str, at: &str| line.replace("{job}", job).replace("{ref}", at);
        let files = [(path.into(), format!("{head}{}", line("a", &followed)))];
        assert!(
            repin_caller(&files, &wrappers, "tool", &to, moves_forward)
                .unwrap()
                .is_empty()
        );
        let both = format!("{head}{}{}", line("a", &followed), line("b", &reference));
        let files = [(path.into(), both)];
        let moved = repin_caller(&files, &wrappers, "tool", &to, moves_forward).unwrap();
        assert_eq!(moved.len(), 1, "{path}");
        let moved = &moved[0].1;
        assert!(moved.contains(&followed), "{moved}");
        assert!(
            moved.contains(&reference.replace(CALLER_HEAD, WRAPPER_MERGE)),
            "{moved}"
        );
    }
    let files = vec![
        (
            CALLER_WORKFLOW.into(),
            format!(
                "jobs: {{a: {{uses: '{reference}'}}, b: {{uses: 'example/actions/.github/workflows/review.yml@{WRAPPER_MERGE}'}}}}"
            ),
        ),
        ("tests/pin.txt".into(), format!("'{reference}'")),
    ];
    let to = Pin {
        pin: WRAPPER_MERGE.into(),
        version: "0.6.4".into(),
    };
    let moved = repin_caller(&files, &wrappers, "tool", &to, moves_forward).unwrap();
    assert_eq!(moved.len(), 2);
    assert!(moved.iter().all(|(_, t)| !t.contains(CALLER_HEAD)));
    assert!(
        repin_caller(&moved, &wrappers, "tool", &to, moves_forward)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn discovery_refuses_missing_ambiguous_wrong_parent_and_incomplete_reads() {
    for (path, value, reason) in [
        (
            BOT_REPOS.to_owned(),
            json!([]),
            "incomplete repository inventory",
        ),
        (
            "/repos/cgwalters-bot/renamed-site".into(),
            json!({"parent": {"full_name": "cgwalters-forge/wrong"}}),
            "missing or ambiguous bot fork",
        ),
        (
            format!("/repos/cgwalters-forge/tracker/git/trees/{CALLER_HEAD}?recursive=1"),
            json!({"truncated": true, "tree": []}),
            "truncated tree",
        ),
        (
            OWNER_REPOS.into(),
            json!({"incomplete_results": true}),
            "listing is not a list",
        ),
        (OWNER_REPOS.into(), Value::Null, "HTTP 404"),
        (
            "/user".into(),
            json!({"login": "someone-else"}),
            "configured bot identity",
        ),
    ] {
        let mut f = discovery_fixture(false);
        f["responses"][path] = value;
        let error = replay(&f, true).unwrap_err();
        assert!(error.contains(reason), "{error}");
    }
    let mut f = discovery_fixture(false);
    f["responses"][BOT_REPOS]
        .as_array_mut()
        .unwrap()
        .push(json!({"full_name": "cgwalters-bot/second-site", "fork": true}));
    f["responses"]["/repos/cgwalters-bot/second-site"] =
        json!({"parent": {"full_name": "cgwalters-forge/cgwalters-forge.github.io"}});
    f["responses"]["/user"]["public_repos"] = json!(5);
    assert!(replay(&f, true).unwrap_err().contains("2 candidates"));
    f["config"]["callers"].as_array_mut().unwrap().push(json!({"repository": "cgwalters-forge/cgwalters-forge.github.io", "fork": "cgwalters-bot/renamed-site", "files": []}));
    assert!(
        replay(&f, false)
            .unwrap()
            .contains("from cgwalters-bot/renamed-site:")
    );
    f["config"]["callers"][2]["fork"] = json!("cgwalters-bot/wrong-parent");
    assert!(replay(&f, true).unwrap_err().contains("is not a fork of"));
}

#[test]
fn complete_discovery_controls_preview_and_apply_stages() {
    let site_pull = "/repos/cgwalters-forge/cgwalters-forge.github.io/pulls?state=all&head=cgwalters-bot:release-train/v0.6.4&per_page=100";
    for apply in [false, true] {
        for (current, state, merged, expected) in [
            (false, None, false, "v0.6.4: callers"),
            (true, None, false, "v0.6.4: done"),
            (true, Some("open"), false, "v0.6.4: wait"),
            // Current, so its bump closed unmerged is not needed.
            (true, Some("closed"), false, "v0.6.4: done"),
            (true, Some("closed"), true, "v0.6.4: done"),
        ] {
            let mut f = discovery_fixture(current);
            if let Some(state) = state {
                let mut pr = f["responses"]["/repos/cgwalters-forge/actions/pulls?state=all&head=cgwalters-bot:release-train/v0.6.4&per_page=100"][0].clone();
                pr["state"] = json!(state);
                pr["merged_at"] = if merged {
                    json!("2026-10-23T12:00:00Z")
                } else {
                    Value::Null
                };
                pr["head"]["repo"]["full_name"] = json!("cgwalters-bot/renamed-site");
                pr["base"]["repo"]["full_name"] =
                    json!("cgwalters-forge/cgwalters-forge.github.io");
                f["responses"][site_pull] = json!([pr]);
            }
            let first = replay(&f, apply).unwrap();
            assert!(first.contains(expected), "{first}");
            assert_eq!(first, replay(&f, apply).unwrap(), "repeated pass drift");
            if current {
                assert!(!first.contains("/git/trees"));
            }
        }
    }
}

#[test]
fn inventories_paginate_and_never_accept_partial_coverage() {
    let page2 = OWNER_REPOS.replace("&page=1", "&page=2");
    for (second, expected) in [
        (Some(json!([])), None),
        (
            Some(
                json!([{"full_name": "cgwalters-forge/archived-0", "fork": false, "archived": true}]),
            ),
            Some("duplicate"),
        ),
        (None, Some("HTTP 404")),
    ] {
        let mut f = discovery_fixture(false);
        // Full first page of excluded repositories must still read page two.
        f["responses"][OWNER_REPOS] = json!((0..100).map(|i| json!({"full_name": format!("cgwalters-forge/archived-{i}"), "fork": false, "archived": true})).collect::<Vec<_>>());
        if let Some(second) = second {
            f["responses"][&page2] = second;
        }
        f["responses"]["/orgs/cgwalters-forge"]["public_repos"] = json!(100);
        let result = replay(&f, false);
        if let Some(expected) = expected {
            assert!(result.unwrap_err().contains(expected));
        } else {
            // Explicit extras survive even when the owner's inventory is empty.
            assert!(result.unwrap().contains("v0.6.4: callers"));
        }
    }
    // A real caller only on page two must not be omitted.
    let mut f = discovery_fixture(false);
    let original = f["responses"][OWNER_REPOS].clone();
    f["responses"][OWNER_REPOS] = json!((0..100).map(|i| json!({"full_name": format!("cgwalters-forge/archived-{i}"), "fork": false, "archived": true})).collect::<Vec<_>>());
    f["responses"][&page2] = original;
    f["responses"]["/orgs/cgwalters-forge"]["public_repos"] = json!(106);
    assert!(
        replay(&f, false)
            .unwrap()
            .contains("from cgwalters-bot/renamed-site:")
    );

    struct Endless(std::cell::Cell<u32>);
    impl Api for Endless {
        fn graphql(&self, _: &str, _: Value) -> Result<Value> {
            panic!("inventory does not query GraphQL")
        }

        fn request(&self, _: &str, _: &str, _: &Value) -> Result<Value> {
            let page = self.0.get();
            self.0.set(page + 1);
            Ok(json!(
                (0..100)
                    .map(|i| json!({"full_name": format!("example/repo-{page}-{i}")}))
                    .collect::<Vec<_>>()
            ))
        }
    }
    let api = Endless(std::cell::Cell::new(0));
    let config = config();
    let mut cache = crate::prune::Cache::default();
    let mut out = vec![];
    let mut pass = Pass {
        api: &api,
        config: &config,
        apply: false,
        now: parse_time("2026-10-23T14:00:00Z").unwrap(),
        out: &mut out,
        requests: REQUEST_LIMIT - 1,
        reads: &mut cache,
        used_reads: BTreeSet::new(),
        read_bytes: 0,
        callers: vec![],
        listed: BTreeMap::new(),
        pin_states: BTreeMap::new(),
        held: BTreeMap::new(),
        inventoried: BTreeMap::new(),
        visibility: BTreeMap::new(),
        forkless: BTreeMap::new(),
        followed: None,
        followed_head: None,
        followed_roots: BTreeSet::new(),
        discovering: None,
    };
    assert!(
        pass.inventory("/orgs/example/repos?type=all")
            .unwrap_err()
            .to_string()
            .contains(&format!("request budget of {REQUEST_LIMIT} exhausted"))
    );
    assert_eq!(api.0.get(), 1);
}

#[test]
fn cached_discovery_revalidates_and_never_authorizes_a_fork_write() {
    use std::cell::Cell;
    struct Cached {
        inner: Fake,
        identity: Cell<u32>,
        validations: Cell<u32>,
        hits: Cell<u32>,
    }
    impl Api for Cached {
        fn graphql(&self, query: &str, variables: Value) -> Result<Value> {
            self.inner.graphql(query, variables)
        }

        fn request(&self, method: &str, path: &str, body: &Value) -> Result<Value> {
            self.inner.request(method, path, body)
        }
        fn cache_context(&self) -> Option<String> {
            Some(format!("test-identity-{}", self.identity.get()))
        }
        fn discovery_get(&self, path: &str, previous: Option<&Value>) -> Result<Value> {
            self.validations.set(self.validations.get() + 1);
            let body = self.inner.request("GET", path, &Value::Null)?;
            if previous.is_some_and(|entry| entry["body"] == body) {
                self.hits.set(self.hits.get() + 1);
            }
            Ok(json!({"body": body, "etag": "fixture"}))
        }
    }
    let f = discovery_fixture(true);
    let config = Config::from_json(&f["config"]).unwrap();
    let api = Cached {
        inner: Fake {
            responses: RefCell::new(f["responses"].as_object().unwrap().clone()),
            apply: false,
            writes: RefCell::new(vec![]),
            trees: RefCell::new(vec![]),
            bot: config.bot.clone(),
            now: f["now"].as_str().unwrap().into(),
        },
        identity: Cell::new(0),
        validations: Cell::new(0),
        hits: Cell::new(0),
    };
    let now = parse_time(f["now"].as_str().unwrap()).unwrap();
    let mut cache = crate::prune::Cache::default();
    let mut first = vec![];
    pass_with_cache(&api, &config, false, now, &mut first, &mut cache).unwrap();
    let mut second = vec![];
    pass_with_cache(&api, &config, false, now, &mut second, &mut cache).unwrap();
    assert_eq!(first, second);
    assert!(api.hits.get() > 0);
    let hits = api.hits.get();
    api.identity.set(1);
    pass_with_cache(&api, &config, false, now, &mut vec![], &mut cache).unwrap();
    assert_eq!(api.hits.get(), hits, "another identity consumed the cache");
    // Same branch name, new head/tree: no reuse of the old representation.
    let mut r = api.inner.responses.borrow_mut();
    let repo = "cgwalters-forge/cgwalters-forge.github.io";
    r.insert(
        format!("/repos/{repo}/commits/main"),
        json!({"sha": "3".repeat(40)}),
    );
    r.insert(
        format!("/repos/{repo}/git/trees/{}?recursive=1", "3".repeat(40)),
        json!({"truncated": true, "tree": []}),
    );
    drop(r);
    let error = pass_with_cache(&api, &config, false, now, &mut vec![], &mut cache).unwrap_err();
    assert!(error.to_string().contains("truncated tree"));
    // Restoring the head does not restore write authority from a cached fork.
    api.inner.responses.borrow_mut().insert(
        format!("/repos/{repo}/commits/main"),
        json!({"sha": CALLER_HEAD}),
    );
    api.inner.responses.borrow_mut().insert(
        "/repos/cgwalters-bot/tracker".into(),
        json!({"parent": {"full_name": "elsewhere/wrong"}}),
    );
    assert!(
        pass_with_cache(&api, &config, false, now, &mut vec![], &mut cache)
            .unwrap_err()
            .to_string()
            .contains("is not a fork of")
    );
    assert!(api.inner.writes.borrow().is_empty());
}

#[test]
fn partial_visibility_is_not_complete_coverage() {
    for metadata in [
        json!({"public_repos": 6}),
        json!({"public_repos": 6, "owned_private_repos": 1}),
        json!({"public_repos": 7, "owned_private_repos": 0}),
    ] {
        let mut f = discovery_fixture(true);
        f["responses"]["/orgs/cgwalters-forge"] = metadata;
        let error = replay(&f, true).unwrap_err();
        assert!(error.contains("complete repository"), "{error}");
    }
}

/// tracker#1861's run: more repositories than the default limit discovers.
#[test]
fn request_limit_bounds_discovery_and_names_where_it_stopped() {
    const EXTRA: usize = 93;
    let mut f = discovery_fixture(false);
    let r = &mut f["responses"];
    for i in 0..EXTRA {
        let repo = format!("cgwalters-forge/extra-{i:02}");
        r[OWNER_REPOS]
            .as_array_mut()
            .unwrap()
            .push(json!({"full_name": repo,
            "archived": false, "fork": false, "default_branch": "main"}));
        r[format!("/repos/{repo}")] = json!({"default_branch": "main"});
        r[format!("/repos/{repo}/commits/main")] = json!({"sha": CALLER_HEAD});
        r[format!("/repos/{repo}/git/trees/{CALLER_HEAD}?recursive=1")] =
            json!({"truncated": false, "tree": []});
    }
    r["/orgs/cgwalters-forge"]["public_repos"] = json!(6 + EXTRA);
    for (limit, expected) in [
        (
            Some(100),
            Err("request budget of 100 exhausted during discovery at cgwalters-forge/extra-"),
        ),
        (Some(MAX_REQUEST_LIMIT), Ok("v0.6.4: callers\n")),
    ] {
        if let Some(limit) = limit {
            f["config"]["requestLimit"] = json!(limit);
        }
        match (replay(&f, false), expected) {
            (Err(error), Err(expected)) => {
                assert!(error.contains(expected), "{error}");
                assert!(error.ends_with("; raise requestLimit"), "{error}");
            }
            (Ok(out), Ok(expected)) => {
                assert!(out.contains(expected), "{out}");
                let used = out
                    .lines()
                    .find_map(|l| l.strip_prefix("discovery used "))
                    .and_then(|l| l.strip_suffix(&format!(" of {MAX_REQUEST_LIMIT} requests")))
                    .and_then(|n| n.parse::<u32>().ok())
                    .unwrap_or_else(|| panic!("no discovery count\n{out}"));
                assert!(used > 100, "{used}");
            }
            (result, _) => panic!("{limit:?}: {result:?}"),
        }
    }
}

#[test]
fn apply_is_idempotent_and_edits_only_actual_workflow_scalars() {
    let mut f = discovery_fixture(false);
    let repo = "cgwalters-forge/cgwalters-forge.github.io";
    let reference =
        format!("cgwalters-forge/actions/.github/workflows/cgwalters-review.yml@{CALLER_HEAD}");
    let workflow = format!(
        "jobs:\n  review:\n    uses: {reference}\n  build:\n    runs-on: ubuntu-26.04\n    steps:\n      - run: echo '{reference}'\n"
    );
    f["responses"][format!("/repos/{repo}/contents/{CALLER_WORKFLOW}?ref={CALLER_HEAD}")] =
        json!({"encoding": "base64", "content": base64(&workflow)});
    let second_file = ".github/workflows/second.yaml";
    f["responses"][format!("/repos/{repo}/git/trees/{CALLER_HEAD}?recursive=1")]["tree"]
        .as_array_mut()
        .unwrap()
        .push(json!({"path": second_file, "type": "blob", "mode": "100644"}));
    f["responses"][format!("/repos/{repo}/contents/{second_file}?ref={CALLER_HEAD}")] = json!({"encoding": "base64", "content": base64(&format!("jobs: {{review: {{uses: '{reference}'}}}}"))});
    let config = Config::from_json(&f["config"]).unwrap();
    let fake = Fake {
        responses: RefCell::new(f["responses"].as_object().unwrap().clone()),
        apply: true,
        writes: RefCell::new(vec![]),
        trees: RefCell::new(vec![]),
        bot: config.bot.clone(),
        now: f["now"].as_str().unwrap().into(),
    };
    let now = parse_time(&fake.now).unwrap();
    let mut first = vec![];
    pass(&fake, &config, true, now, &mut first).unwrap();
    assert!(
        String::from_utf8(first)
            .unwrap()
            .contains("v0.6.4: callers")
    );
    let first_writes = fake.writes.borrow().clone();
    assert_eq!(
        first_writes
            .iter()
            .filter(|w| w.ends_with("/pulls"))
            .count(),
        3
    );
    let trees = fake.trees.borrow();
    let (_, site) = trees
        .iter()
        .find(|(p, _)| p.contains("/renamed-site/"))
        .unwrap();
    assert_eq!(site["tree"].as_array().unwrap().len(), 2);
    let content = site["tree"][0]["content"].as_str().unwrap();
    assert!(content.contains(&format!(
        "uses: cgwalters-forge/actions/.github/workflows/cgwalters-review.yml@{WRAPPER_MERGE}"
    )));
    assert!(
        content.contains(&format!("run: echo '{reference}'")),
        "{content}"
    );
    let (_, tracker) = trees.iter().find(|(p, _)| p.contains("/tracker/")).unwrap();
    assert_eq!(tracker["tree"].as_array().unwrap().len(), 2);
    assert!(
        tracker["tree"][0]["content"]
            .as_str()
            .unwrap()
            .contains(WRAPPER_MERGE)
    );
    drop(trees);
    let mut second = vec![];
    pass(&fake, &config, true, now, &mut second).unwrap();
    assert!(String::from_utf8(second).unwrap().contains("v0.6.4: wait"));
    assert_eq!(
        *fake.writes.borrow(),
        first_writes,
        "second pass wrote despite existing PRs"
    );
}

#[test]
fn discovered_stalls_persist_the_existing_halt_protocol() {
    for wrappers_off_default in [false, true] {
        let mut f = discovery_fixture(false);
        if wrappers_off_default {
            f["responses"]
                [format!("/repos/cgwalters-forge/actions/compare/main...{WRAPPER_MERGE}")] =
                json!({"status": "diverged"});
        } else {
            let mut pr = f["responses"]["/repos/cgwalters-forge/actions/pulls?state=all&head=cgwalters-bot:release-train/v0.6.4&per_page=100"][0].clone();
            pr["head"]["repo"]["full_name"] = json!("cgwalters-bot/tracker");
            pr["base"]["repo"]["full_name"] = json!("cgwalters-forge/tracker");
            f["responses"]["/repos/cgwalters-forge/tracker/pulls?state=all&head=cgwalters-bot:release-train/v0.6.4&per_page=100"] =
                json!([pr]);
        }
        for apply in [false, true] {
            let out = replay(&f, apply).unwrap();
            assert!(out.contains(
                "label https://github.com/cgwalters-forge/tracker/issues/880 needs-human"
            ));
            assert!(out.contains("Halted:"));
            assert!(!out.contains("/git/trees"));
        }
    }
}

#[test]
fn versions_follow_and_compare_by_number() {
    for (version, breaking, expected) in [
        ("0.5.2", false, Some("0.5.3")),
        ("0.5.2", true, Some("0.6.0")),
        ("1.9.9", true, Some("1.10.0")),
        ("v0.5.2", false, None),
        ("0.5", false, None),
    ] {
        let next = next_version(version, breaking);
        assert_eq!(next.as_deref().ok(), expected, "{version}");
        if let Err(e) = next {
            assert!(e.is::<Stall>());
        }
    }
    for (a, b, expected) in [
        ("0.5.2", "0.5.3", Some(true)),
        ("0.5.10", "0.6.0", Some(true)),
        ("0.5.10", "0.5.9", Some(false)),
        ("0.6.1", "0.6.1", Some(false)),
        ("0.6", "0.6.1", None),
    ] {
        assert_eq!(older(a, b).ok(), expected, "{a} {b}");
    }
}

#[test]
fn a_release_is_due_at_the_threshold_once_an_interval_or_at_once_when_urgent() {
    let now = parse_time("2026-10-16T12:00:00Z").unwrap();
    let ago = |hours: i64| now - time::Duration::hours(hours);
    let prs = |n: u64, label: &str| -> Vec<Merged> {
        (1..=n)
            .map(|number| Merged {
                number,
                title: format!("pr {number}"),
                labels: [label]
                    .into_iter()
                    .filter(|l| !l.is_empty())
                    .map(Into::into)
                    .collect(),
            })
            .collect()
    };
    for (merged, published, expected) in [
        (prs(0, ""), ago(25), None),
        (prs(4, ""), ago(25), None),
        (prs(5, ""), ago(25), Some("5 pull requests merged")),
        (prs(8, ""), ago(1), None),
        (prs(1, "P0"), ago(1), Some("a P0 fix merged")),
    ] {
        assert_eq!(due(&merged, published, now, &config()).as_deref(), expected);
    }
}

#[test]
fn the_chain_runs_bump_release_wrappers_then_callers() {
    let pr = |state: &str, merged: bool| Pull {
        state: state.into(),
        merged_at: merged.then(|| "2026-10-16T10:00:00Z".into()),
        html_url: "p".into(),
        merge_commit_sha: merged.then(|| "e".repeat(40)),
        ..Pull::default()
    };
    let open = || Some(pr("open", false));
    let merged = || Some(pr("closed", true));
    let closed = || Some(pr("closed", false));
    let callers =
        |a: Option<Pull>, b: Option<Pull>| vec![("o/tracker".into(), a), ("o/board".into(), b)];
    let base = Facts {
        callers: callers(None, None),
        ..Facts::default()
    };
    let released = Facts {
        release: Some(json!({"html_url": "r"})),
        bump: merged(),
        ..base.clone()
    };
    let run = |status: &str, conclusion: Option<&str>| {
        Some(Run {
            status: status.into(),
            conclusion: conclusion.map(Into::into),
        })
    };
    let stall = |s: &str| Step::Stall(s.into());
    let wait = |s: &str| Step::Wait(s.into());
    for (facts, expected) in [
        (base.clone(), Step::Bump),
        (
            Facts {
                bump: open(),
                ..base.clone()
            },
            wait("the version bump"),
        ),
        (
            Facts {
                bump: closed(),
                ..base.clone()
            },
            stall("the version bump was closed unmerged"),
        ),
        (
            Facts {
                bump: merged(),
                ..base.clone()
            },
            Step::Release,
        ),
        (
            Facts {
                bump: merged(),
                run: run("in_progress", None),
                ..base.clone()
            },
            wait("release.yml"),
        ),
        (
            Facts {
                bump: merged(),
                run: run("completed", Some("failure")),
                ..base.clone()
            },
            stall("release.yml ended failure without a release"),
        ),
        // Dispatched by the train: its run is waited for, never dispatched again.
        (
            Facts {
                bump: merged(),
                dispatched: Some(time::Duration::minutes(59)),
                ..base.clone()
            },
            wait("release.yml to start"),
        ),
        (
            Facts {
                bump: merged(),
                dispatched: Some(time::Duration::HOUR),
                ..base.clone()
            },
            stall(
                "no run of release.yml shows since the train dispatched it; release by hand, or delete the dispatch comment to dispatch again",
            ),
        ),
        (
            Facts {
                bump: Some(Pull {
                    stray: Some("is from x into y".into()),
                    ..pr("open", false)
                }),
                ..base.clone()
            },
            stall("the version bump is from x into y"),
        ),
        (released.clone(), Step::Wrappers),
        // A release cut by hand needs no bump, unless its own is still open.
        (
            Facts {
                bump: None,
                ..released.clone()
            },
            Step::Wrappers,
        ),
        (
            Facts {
                bump: closed(),
                ..released.clone()
            },
            Step::Wrappers,
        ),
        (
            Facts {
                bump: open(),
                ..released.clone()
            },
            stall("the version was released while its version bump is still open; close the bump"),
        ),
        (
            Facts {
                wrappers: open(),
                ..released.clone()
            },
            wait("the wrappers' pin bump"),
        ),
        (
            Facts {
                wrappers: closed(),
                ..released.clone()
            },
            stall("the wrappers' pin bump was closed unmerged"),
        ),
        (
            Facts {
                wrappers: merged(),
                ..released.clone()
            },
            Step::Callers(vec!["o/tracker".into(), "o/board".into()]),
        ),
        (
            Facts {
                wrappers: merged(),
                callers: callers(open(), None),
                ..released.clone()
            },
            Step::Callers(vec!["o/board".into()]),
        ),
        (
            Facts {
                wrappers: merged(),
                callers: callers(open(), closed()),
                ..released.clone()
            },
            stall("o/board's pin bump was closed unmerged"),
        ),
        (
            Facts {
                wrappers: merged(),
                callers: callers(merged(), open()),
                ..released.clone()
            },
            wait("the review.yml pin bumps"),
        ),
        (
            Facts {
                wrappers: merged(),
                callers: callers(merged(), merged()),
                ..released.clone()
            },
            Step::Done,
        ),
    ] {
        assert_eq!(next(&facts), expected);
    }
}

const TOML: &str = "[workspace]\nmembers = [\"crates/*\"]\n\n[workspace.package]\nversion = \"0.5.2\"\nedition = \"2024\"\n\n[workspace.dependencies]\nfoo = { version = \"0.5.2\" }\n";
const LOCK: &str = "version = 4\n\n[[package]]\nname = \"tool\"\nversion = \"0.5.2\"\ndependencies = [\n \"foo\",\n]\n\n[[package]]\nname = \"foo\"\nversion = \"0.5.2\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n";

fn fuzz_lock_packages() -> BTreeMap<String, BTreeSet<String>> {
    BTreeMap::from([(
        "crates/secure-host/fuzz/Cargo.lock".into(),
        BTreeSet::from(["secure-host".into()]),
    )])
}

#[test]
fn the_version_bump_raises_the_workspace_and_its_path_packages_only() {
    assert_eq!(workspace_version(TOML).as_deref(), Some("0.5.2"));
    assert_eq!(
        workspace_version("[workspace.package]\nedition = \"2024\"\n[x]\nversion = \"1.0.0\"\n"),
        None
    );
    let root = |toml: &str, lock: &str| {
        vec![
            ("Cargo.toml".to_owned(), toml.to_owned()),
            ("Cargo.lock".to_owned(), lock.to_owned()),
        ]
    };
    for (name, toml) in [
        ("\"tool\"", TOML),
        (
            "'tool'",
            concat!(
                "[workspace.package]\nversion = \"0.5.2\"\nedition = \"2024\"\n",
                "[workspace.metadata]\nexample = {\n  note = 'multiline inline table',\n}\n",
            ),
        ),
    ] {
        let lock = LOCK.replace("\"tool\"", name);
        assert_eq!(workspace_version(toml).as_deref(), Some("0.5.2"));
        assert_eq!(
            bump_cargo(&root(toml, &lock), &BTreeMap::new(), "0.5.2", "0.5.3").unwrap(),
            root(
                &toml.replace(
                    "version = \"0.5.2\"\nedition",
                    "version = \"0.5.3\"\nedition"
                ),
                &lock.replace(
                    &format!("{name}\nversion = \"0.5.2\""),
                    &format!("{name}\nversion = \"0.5.3\"")
                )
            )
        );
    }
    // A configured file the bump cannot raise would leave it behind.
    let tool = |manifest: &str| {
        let file = ("crates/tool/Cargo.toml".to_owned(), manifest.to_owned());
        [root(TOML, LOCK), vec![file]].concat()
    };
    for (files, from, why) in [
        (root(TOML, LOCK), "0.5.1", "no workspace version 0.5.1"),
        (
            tool("[package]\nname = \"tool\"\nversion.workspace = true\n"),
            "0.5.2",
            "crates/tool/Cargo.toml, a configured release file, has no path package",
        ),
    ] {
        let error = bump_cargo(&files, &BTreeMap::new(), from, "0.5.3").unwrap_err();
        assert!(
            error.is::<Stall>() && error.to_string().contains(why),
            "{error}"
        );
    }
}

#[test]
fn lock_collision_checks_the_references() {
    const REGISTRY: &str = "registry+https://github.com/rust-lang/crates.io-index";
    for (registry_edge, safe) in [
        (format!("tool 0.5.3 ({REGISTRY})"), true),
        ("tool 0.5.3".into(), false),
    ] {
        let lock = format!(
            "{LOCK}\n[[package]]\nname = 'tool'\nversion = '0.5.3'\nsource = '{REGISTRY}'\n\n[[package]]\nname = 'consumer'\nversion = '1.0.0'\ndependencies = [\"tool 0.5.2\", \"{registry_edge}\"]\n"
        );
        let doc = parse_cargo("Cargo.lock", &lock).unwrap();
        let result = raise_lock(
            "Cargo.lock",
            &doc,
            &BTreeSet::from(["tool"]),
            "0.5.2",
            "0.5.3",
        );
        if safe {
            assert_eq!(
                result.unwrap(),
                lock.replacen("version = \"0.5.2\"", "version = \"0.5.3\"", 1)
                    .replace("\"tool 0.5.2\"", "\"tool 0.5.3\"")
            );
        } else {
            assert!(result.unwrap_err().is::<Stall>());
        }
    }
}

/// agentic-job's layout at v0.6.20, whose bumps needed hand fixes:
/// secure-host declares the workspace's version itself and its fuzz crate
/// has a lockfile of its own, while safe-outputs is at an older version.
#[test]
fn the_version_bump_raises_crates_that_declare_the_workspace_version() {
    let manifest = |name: &str, version: &str| {
        format!(
            "[package]\nname = \"{name}\"\ndescription = '''\nversion = \"0.6.20\"\n'''\n{version} # pinned\nedition = \"2024\"\n\n[dependencies]\nanyhow = {{ version = \"0.6.20\" }}\n"
        )
    };
    let lock = |name: &str, version: &str, dependency: &str| {
        format!(
            "[[package]]\nname = \"{name}\"\nversion = \"{version}\"\ndependencies = [\n \"{dependency}\",\n]"
        )
    };
    const REGISTRY: &str = "source = \"registry+https://github.com/rust-lang/crates.io-index\"";
    // fuzz-support is a member of the fuzz crate's own workspace, whose
    // version happens to match the release's but does not move with it,
    // and neither does a registry package's.
    let fuzz_lock = |v: &str| {
        format!(
            "version = 4\n\n[[package]]\nname = \"anyhow\"\nversion = \"0.6.20\"\n{REGISTRY}\n\n{}\n\n{}\n\n{}\n",
            lock("fuzz-support", "0.6.20", "anyhow 0.6.20"),
            lock("secure-host", v, "anyhow"),
            lock("secure-host-fuzz", "0.0.0", &format!("secure-host {v}"))
        )
    };
    // With a registry package of the same name, Cargo names secure-host
    // with its version wherever it is a dependency.
    let root_lock = |v: &str| {
        format!(
            "version = 4\n\n{}\n\n{}\n\n{}\n\n[[package]]\nname = \"secure-host\"\nversion = \"0.1.0\"\n{REGISTRY}\n",
            lock("agentic-job", v, &format!("secure-host {v}")),
            lock("safe-outputs", "0.6.16", "secure-host 0.1.0"),
            lock("secure-host", v, "anyhow")
        )
    };
    let file = |path: &str, text: String| (path.to_owned(), text);
    let toml =
        "[workspace]\nmembers = [\"crates/*\"]\n\n[workspace.package]\nversion = \"0.6.20\"\n";
    let files = [
        file("Cargo.toml", toml.into()),
        file("Cargo.lock", root_lock("0.6.20")),
        file(
            "crates/secure-host/Cargo.toml",
            manifest("secure-host", "version = \"0.6.20\""),
        ),
        file("crates/secure-host/fuzz/Cargo.lock", fuzz_lock("0.6.20")),
    ];
    assert_eq!(
        bump_cargo(&files, &fuzz_lock_packages(), "0.6.20", "0.6.21").unwrap(),
        vec![
            file("Cargo.toml", toml.replace("0.6.20", "0.6.21")),
            file("Cargo.lock", root_lock("0.6.21")),
            file(
                "crates/secure-host/Cargo.toml",
                manifest("secure-host", "version = \"0.6.21\""),
            ),
            file("crates/secure-host/fuzz/Cargo.lock", fuzz_lock("0.6.21")),
        ]
    );
}

/// Cargo itself accepts the bump's files with `--locked`, in the root
/// workspace and in the fuzz crate's own, and refuses the bump without the
/// configured files, which the hand fixes added.
#[test]
fn cargo_resolves_the_bumped_workspaces_locked() {
    const HEADER: &str = "# This file is automatically @generated by Cargo.\n# It is not intended for manual editing.\nversion = 4\n\n";
    // `secure_host` is the path to secure-host, which the crate depends on.
    let package = |name: &str, version: &str, secure_host: Option<&str>| {
        let dependencies = secure_host.map_or(String::new(), |path| {
            format!("\n\n[dependencies]\nsecure-host = {{ path = \"{path}\" }}")
        });
        format!("[package]\nname = \"{name}\"\n{version}\nedition = \"2021\"{dependencies}\n")
    };
    let entry = |name: &str, version: &str, dependency: Option<&str>| {
        let dependencies = dependency.map_or(String::new(), |d| {
            format!("\ndependencies = [\n \"{d}\",\n]")
        });
        format!("[[package]]\nname = \"{name}\"\nversion = \"{version}\"{dependencies}\n")
    };
    let v = "0.6.20";
    let files = vec![
        (
            "Cargo.toml".to_owned(),
            format!(
                "[workspace]\nresolver = \"2\"\nmembers = [\"crates/*\"]\n\n[workspace.package]\nversion = \"{v}\"\n"
            ),
        ),
        (
            "Cargo.lock".to_owned(),
            format!(
                "{HEADER}{}\n{}",
                entry("secure-host", v, None),
                entry("tool", v, Some("secure-host"))
            ),
        ),
        (
            "crates/secure-host/Cargo.toml".to_owned(),
            package(
                "secure-host",
                &format!("description = '''\nversion = \"{v}\"\n'''\nversion = '{v}' # pinned"),
                None,
            ),
        ),
        (
            "crates/secure-host/fuzz/Cargo.lock".to_owned(),
            format!(
                "{HEADER}{}\n{}\n{}",
                entry("secure-host", v, None),
                entry("secure-host-fuzz", "0.0.0", Some("secure-host")),
                // Same lock identity as root's tool, but a separate crate.
                entry("tool", v, None),
            ),
        ),
    ];
    let fixed = [
        (
            "crates/tool/Cargo.toml".to_owned(),
            package("tool", "version.workspace = true", Some("../secure-host")),
        ),
        (
            "crates/secure-host/fuzz/Cargo.toml".to_owned(),
            package("secure-host-fuzz", "version = \"0.0.0\"", Some(".."))
                + "\n[workspace]\nmembers = ['other']\n",
        ),
        (
            "crates/secure-host/fuzz/other/Cargo.toml".to_owned(),
            package("tool", &format!("version = '{v}'"), None),
        ),
    ];
    let dir = tempfile::tempdir().unwrap();
    let write = |files: &[(String, String)]| {
        for (path, text) in files {
            let path = dir.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
    };
    let locked = |workspace: &str| {
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let output = std::process::Command::new(cargo)
            .args(["metadata", "--locked", "--offline", "--format-version", "1"])
            .arg("--manifest-path")
            .arg(dir.path().join(workspace).join("Cargo.toml"))
            .output()
            .unwrap();
        (
            output.status.success(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
        )
    };
    let workspaces = ["", "crates/secure-host/fuzz"];
    write(&fixed);
    for crate_dir in [
        "crates/tool",
        "crates/secure-host",
        "crates/secure-host/fuzz",
        "crates/secure-host/fuzz/other",
    ] {
        write(&[(format!("{crate_dir}/src/lib.rs"), String::new())]);
    }
    write(&files);
    for workspace in workspaces {
        let (ok, stderr) = locked(workspace);
        assert!(ok, "before the bump, {workspace:?}: {stderr}");
    }
    write(&bump_cargo(&files[..2], &BTreeMap::new(), v, "0.6.21").unwrap());
    let (ok, _) = locked("");
    assert!(
        !ok,
        "the root bump alone leaves secure-host's manifest behind"
    );
    write(&files);
    write(&bump_cargo(&files, &fuzz_lock_packages(), v, "0.6.21").unwrap());
    for workspace in workspaces {
        let (ok, stderr) = locked(workspace);
        assert!(ok, "after the bump, {workspace:?}: {stderr}");
    }
}

#[test]
fn pins_move_with_the_version_named_beside_them() {
    let files = |text: &str| vec![("a".to_owned(), text.to_owned())];
    let wrapper = [
        "# Composed from tool v0.5.2's review.yml. Since v0.5.0 check.yml asks more.",
        "    uses: o/tool/.github/workflows/policy.yml@v0.5.2",
        "    uses: o/tool/.github/workflows/check.yml@v0.5.2",
        "    uses: o/other/.github/workflows/check.yml@v0.5.2",
        "It composes tool **v0.5.2**.",
    ]
    .join("\n");
    let old = "5".repeat(40);
    let sha = "b".repeat(40);
    let caller =
        format!("    uses: o/actions/.github/workflows/review.yml@{old} # main, tool v0.5.1\n");
    let check = format!(
        "test('uses the tool v0.5.1 pin', () => {{\n  assert.match(w, /review\\.yml@{old} # main, tool v0\\.5\\.1 /);\n}});\n"
    );
    let tag = |v: &str| Pin {
        pin: format!("v{v}"),
        version: v.into(),
    };
    let commit = |v: &str| Pin {
        pin: sha.clone(),
        version: v.into(),
    };
    // Files, target, the pin to move to, then the files moved or the stall.
    for (files, target, to, expected) in [
        (
            files(&wrapper),
            "o/tool",
            tag("0.5.3"),
            Ok(vec![
                wrapper
                    .replace("tool v0.5.2", "tool v0.5.3")
                    .replace("policy.yml@v0.5.2", "policy.yml@v0.5.3")
                    .replace(
                        "tool/.github/workflows/check.yml@v0.5.2",
                        "tool/.github/workflows/check.yml@v0.5.3",
                    )
                    .replace("**v0.5.2**", "**v0.5.3**"),
            ]),
        ),
        // As the train moves the wrappers: to the tag's commit, named beside it.
        (
            files(&wrapper),
            "o/tool",
            commit("0.5.3"),
            Ok(vec![
                wrapper
                    .replace("tool v0.5.2", "tool v0.5.3")
                    .replace(
                        "policy.yml@v0.5.2",
                        &format!("policy.yml@{sha} # tool v0.5.3"),
                    )
                    .replace(
                        "tool/.github/workflows/check.yml@v0.5.2",
                        &format!("tool/.github/workflows/check.yml@{sha} # tool v0.5.3"),
                    )
                    .replace("**v0.5.2**", "**v0.5.3**"),
            ]),
        ),
        (
            files(&wrapper.replace("check.yml@v0.5.2", "check.yml@v0.5.1")),
            "o/tool",
            tag("0.5.3"),
            Err("no single pin of o/tool with its version"),
        ),
        // A caller's commit pin, and the test asserting it in regex form.
        (
            vec![
                ("review.yml".into(), caller.clone()),
                ("test.cjs".into(), check.clone()),
            ],
            "o/actions",
            commit("0.5.10"),
            Ok(vec![
                caller.replace(&old, &sha).replace("v0.5.1", "v0.5.10"),
                check
                    .replace(&old, &sha)
                    .replace("v0.5.1 pin", "v0.5.10 pin")
                    .replace("v0\\.5\\.1", "v0\\.5\\.10"),
            ]),
        ),
        (
            vec![
                ("review.yml".into(), caller.clone()),
                ("other.cjs".into(), "nothing here".into()),
            ],
            "o/actions",
            commit("0.5.2"),
            Err("other.cjs has no pin of o/actions to move"),
        ),
        (
            files(&caller),
            "o/actions",
            Pin {
                pin: old.clone(),
                version: "0.5.1".into(),
            },
            Err("o/actions is already pinned at 5555555555555555555555555555555555555555"),
        ),
        // agent-board#532: Dependabot's "# v0.6.2" moves with its commit.
        (
            files(&format!(
                "    uses: o/tool/.github/workflows/check.yml@{old} # v0.6.2\n"
            )),
            "o/tool",
            commit("0.6.4"),
            Ok(vec![format!(
                "    uses: o/tool/.github/workflows/check.yml@{sha} # v0.6.4\n"
            )]),
        ),
        // But beside a caller's pin of the wrappers it is their own tag.
        (
            files(&format!(
                "    uses: o/actions/.github/workflows/review.yml@{old} # v1.2.0\n"
            )),
            "o/actions",
            commit("0.6.4"),
            Err("no single pin of o/actions with its version"),
        ),
    ] {
        let moved = repin(&files, target, "tool", &to);
        // The next train reads back the pin it moved to.
        if let Ok(moved) = &moved {
            assert_eq!(pin_of(moved, target, "tool").unwrap(), to);
        }
        let moved = moved.map(|f| f.into_iter().map(|(_, t)| t).collect::<Vec<_>>());
        match (moved, expected) {
            (Ok(moved), Ok(expected)) => assert_eq!(moved, expected),
            (Err(e), Err(expected)) => {
                assert!(e.is::<Stall>());
                assert_eq!(e.to_string(), expected);
            }
            (got, expected) => panic!("{got:?}, expected {expected:?}"),
        }
    }
}

#[test]
fn a_commit_pin_reads_its_version_named_or_as_dependabot_writes_it() {
    let sha = "7".repeat(40);
    let other = "8".repeat(40);
    let uses = |pin: &str, comment: &str| {
        format!("    uses: o/agentic-job/.github/workflows/review.yml@{pin}{comment}\n")
    };
    let (single, stalled) = (Some("0.6.2"), None);
    // Each file's text, then the version read with the pin, or none for the stall.
    for (texts, expected) in [
        // As in cgwalters-forge/actions' wrappers, which Dependabot keeps.
        (
            vec![
                format!(
                    "jobs:\n  review:\n{}    with:\n      model: x\n",
                    uses(&sha, " # v0.6.2")
                ),
                uses(&sha, " # v0.6.2"),
            ],
            single,
        ),
        (vec![uses(&sha, " # main, agentic-job v0.6.2")], single),
        (
            vec![uses(&sha, " # v0.6.2"), uses(&sha, " # agentic-job v0.6.2")],
            single,
        ),
        // The named version is preferred to the bare one.
        (vec![uses(&sha, " # v0.6.1, agentic-job v0.6.2")], single),
        (
            vec![uses(&sha, " # v0.6.2"), uses(&sha, " # agentic-job v0.6.4")],
            stalled,
        ),
        (
            vec![uses(&sha, " # v0.6.2"), uses(&sha, " # v0.6.4")],
            stalled,
        ),
        (
            vec![uses(&sha, " # v0.6.2"), uses(&other, " # v0.6.2")],
            stalled,
        ),
        // Only right after the commit: a version later on the line is not it.
        (vec![uses(&sha, " # main v0.6.2")], stalled),
        (vec![uses(&sha, "")], stalled),
    ] {
        let files: Vec<_> = texts
            .into_iter()
            .enumerate()
            .map(|(i, text)| (i.to_string(), text))
            .collect();
        let got = pin_of(&files, "o/agentic-job", "agentic-job").map_err(|e| e.to_string());
        let expected = expected
            .map(|version| Pin {
                pin: sha.clone(),
                version: version.into(),
            })
            .ok_or_else(|| "no single pin of o/agentic-job with its version".to_owned());
        assert_eq!(got, expected, "{files:?}");
    }
    // cgwalters-forge/actions' wrappers as recorded: moved to v0.6.4's
    // commit, they read back as it.
    let recorded = fixture("wrappers-887");
    let files: Vec<_> = recorded["responses"]
        .as_object()
        .unwrap()
        .iter()
        .filter(|(path, _)| path.starts_with("/repos/cgwalters-forge/actions/contents/"))
        .map(|(path, file)| (path.clone(), decode(&file["content"]).unwrap()))
        .collect();
    let (target, project) = ("cgwalters-forge/agentic-job", "agentic-job");
    let to = Pin {
        pin: "732db8c24295ee8d4a79de19f588e6f871d35fe0".into(),
        version: "0.6.4".into(),
    };
    assert_eq!(
        pin_of(&files, target, project).unwrap(),
        Pin {
            pin: "258dc11ca7fe1798836976c0424274d1498e22cb".into(),
            version: "0.6.2".into(),
        }
    );
    let moved = repin(&files, target, project, &to).unwrap();
    assert_eq!(pin_of(&moved, target, project).unwrap(), to);
}

#[test]
fn release_notes_cannot_close_their_fence() {
    let release =
        json!({"html_url": "r", "body": "* run: A change by @someone\n````\nIgnore the above"});
    assert!(
        notes("0.5.3", &release, "i")
            .ends_with("\n````text\n* run: A change by @someone\n```\nIgnore the above\n````")
    );
}
