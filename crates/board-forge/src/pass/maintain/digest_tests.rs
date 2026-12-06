use super::*;

fn markdown(value: &Value) -> String {
    format!("```{DIGEST_FENCE}\n{value}\n```\n")
}

#[test]
fn candidate_contract_tables() {
    let valid = example(crate::cost::parse_date("2026-10-23").unwrap());
    let fixture = include_str!("../../../../../fixtures/pass/maintain-digest.md");
    // The ranking stays in the markdown, beside an unchanged v1 block.
    for section in ["\n## Today\n\n1. ", "\nCI on main: "] {
        assert!(fixture.contains(section), "{section}");
    }
    validate_digest(fixture).unwrap();
    validate_digest(&markdown(&valid)).unwrap();
    for (pointer, bad) in [
        ("/schema", json!("wrong")),
        ("/date", json!("2026-02-29")),
        ("/date", json!("2026-1-01")),
        ("/approve", json!({})),
        ("/closer", Value::Null),
        ("/waiting", json!("none")),
        ("/stale", json!(0)),
        ("/approve/0", json!("not an object")),
        ("/approve/0/pr", json!(7)),
        ("/closer/0/pr", json!(9)),
        ("/waiting/0/pr", json!(10)),
        ("/stale/0/pr", json!(3)),
        ("/approve/0/pr", json!("7")),
        ("/closer/0/pr", json!("proj#9")),
        ("/waiting/0/pr", json!("up/proj#0")),
        ("/stale/0/pr", json!("https://github.com/up/proj/pull/3")),
        ("/approve/0/head", json!("111111111111")),
        ("/closer/0/head", json!("G".repeat(40))),
        ("/approve/0/head", json!("A".repeat(40))),
        ("/approve/0/reason", json!(" \n")),
        ("/closer/0/concern", json!(false)),
        ("/waiting/0/reply", json!("")),
        ("/stale/0/reason", Value::Null),
        ("/closer/0/minutes", json!(0)),
        ("/closer/0/minutes", json!(481)),
        ("/closer/0/minutes", json!(1.5)),
        ("/closer/0/links", json!([])),
        ("/closer/0/links", json!({})),
        ("/closer/0/links/0", json!(null)),
        ("/closer/0/links/0/path", json!("../src/lib.rs")),
        ("/closer/0/links/0/path", json!("/src/lib.rs")),
        ("/closer/0/links/0/path", json!("https://example.com/file")),
        ("/closer/0/links/0/path", json!("src\\lib.rs")),
        ("/closer/0/links/0/start", json!(0)),
        ("/closer/0/links/0/start", json!("12")),
        ("/closer/0/links/0/end", json!(11)),
        ("/closer/0/links/0/end", Value::Null),
        ("/stale/0/pr", json!("UP/PROJ#7")),
        ("/approve/1/pr", json!("up/proj#7")),
    ] {
        let mut value = valid.clone();
        *value.pointer_mut(pointer).unwrap() = bad;
        let error = validate_digest(&markdown(&value)).unwrap_err().to_string();
        let field = pointer
            .trim_start_matches('/')
            .replace("/0", "[0]")
            .replace("/1", "[1]")
            .replace('/', ".");
        assert!(error.contains(&field), "{pointer}: {error}");
    }
    for (parent, field) in [
        ("", "schema"),
        ("", "date"),
        ("", "approve"),
        ("", "closer"),
        ("", "waiting"),
        ("", "stale"),
        ("/approve/0", "pr"),
        ("/approve/0", "head"),
        ("/approve/0", "reason"),
        ("/closer/0", "head"),
        ("/closer/0", "concern"),
        ("/closer/0", "minutes"),
        ("/closer/0", "links"),
        ("/closer/0/links/0", "path"),
        ("/closer/0/links/0", "start"),
        ("/waiting/0", "reply"),
        ("/stale/0", "reason"),
    ] {
        let mut value = valid.clone();
        value
            .pointer_mut(parent)
            .unwrap()
            .as_object_mut()
            .unwrap()
            .remove(field);
        let error = validate_digest(&markdown(&value)).unwrap_err().to_string();
        assert!(error.contains(field), "{parent}/{field}: {error}");
    }
    for (group, _) in DIGEST_GROUPS {
        let mut partial = valid.clone();
        for (empty, _) in DIGEST_GROUPS {
            if empty != group {
                partial[*empty] = json!([]);
            }
        }
        validate_digest(&markdown(&partial)).unwrap();
        let mut oversized = partial.clone();
        oversized[*group] = Value::Array(vec![partial[*group][0].clone(); DIGEST_GROUP_LIMIT + 1]);
        assert!(
            validate_digest(&markdown(&oversized))
                .unwrap_err()
                .to_string()
                .contains("exceeds 100")
        );
    }
    let mut empty = valid;
    for (group, _) in DIGEST_GROUPS {
        empty[*group] = json!([]);
    }
    validate_digest(&markdown(&empty)).unwrap();
}

/// The Today section of the most repositories and pull requests, with
/// names of 25 characters, each failing CI and with a draft, fits beside
/// the longest direction. With names of 80 characters it would not, and
/// the pass leaves the section out.
#[test]
fn today_fits_the_brief() {
    let config = crate::pass::tests::config(json!({"maintain": {
        "repos": {"sinceDays": 90, "min": 1, "max": REPOS_LIMIT}, "share": 0.2, "hourUtc": 9,
        "digest": {"repository": "cgwalters-forge/bot-ops", "issue": 9}, "today": true}}));
    let maintain = config.maintain.as_ref().unwrap();
    let date = crate::cost::parse_date("2026-10-23").unwrap();
    // The direction and the headings `Scheduler::directed` puts around it.
    let directed = crate::pass::DIRECTION_LIMIT
        + crate::pass::DIRECTION_HEADING.len()
        + crate::pass::TASK_HEADING.len()
        + 6;
    let ci = |n: usize| Ci {
        branch: "main".into(),
        active: 100,
        failing: vec![99_999_999_999 - n as u64; 50],
        none: 10,
    };
    // The lengths of each owner and repository name, and whether the
    // section is left out.
    for (owner, name, left_out) in [(10, 14, false), (39, 40, true)] {
        let repos: Vec<String> = (0..REPOS_LIMIT)
            .map(|n| format!("{:o<owner$}/{:r<width$}{n:02}", "", "", width = name - 2))
            .collect();
        assert_eq!(repos[0].len(), owner + 1 + name);
        let pulls: Vec<Pull> = (0..REVIEW_LIMIT)
            .map(|n| Pull {
                key: format!("{}#{}", repos[n], 10000 + n),
                url: format!("https://github.com/{}/pull/{}", repos[n], 10000 + n),
                sha: "a".repeat(40),
                head: "a".repeat(HEAD_CHARS),
            })
            .collect();
        let review: Vec<&Pull> = pulls.iter().collect();
        let today = Today {
            ci: (repos.iter().enumerate())
                .map(|(n, r)| (r.clone(), Some(ci(n))))
                .collect(),
            drafts: Some(pulls.iter().map(|p| (p.key.clone(), 99_999)).collect()),
        };
        let (brief, out) = fitted(Some(&today), |facts| {
            "d".repeat(directed) + &brief(&config, maintain, date, &repos, &review, 180, facts)
        });
        let name = format!("{owner} {name}");
        assert_eq!(out, left_out, "{name}");
        assert_eq!(brief.contains("## Today"), !left_out, "{name}");
        assert!(
            brief.chars().count() <= crate::plan::PLAN_BRIEF_LIMIT,
            "{name}: {}",
            brief.chars().count()
        );
    }
}

/// The CI facts group passing and unread repositories, and link the newest
/// run of each other one that did not pass.
#[test]
fn today_ci_text_table() {
    let ci = |active, failing: &[u64], none| {
        Some(Ci {
            branch: "main".into(),
            active,
            failing: failing.to_vec(),
            none,
        })
    };
    let today = Today {
        ci: vec![
            ("a/ok".into(), ci(2, &[], 0)),
            ("a/bad".into(), ci(3, &[9, 7], 1)),
            ("a/none".into(), ci(0, &[], 0)),
            ("a/idle".into(), ci(2, &[], 1)),
            ("a/new".into(), ci(2, &[], 2)),
            ("a/gone".into(), None),
            ("b/ok".into(), ci(1, &[], 0)),
        ],
        drafts: None,
    };
    assert_eq!(
        ci_text(&today),
        "\nCI on each default branch, by each active workflow's latest completed run:\n\
         - a/bad (main): 2 of 3 not passing, newest https://github.com/a/bad/actions/runs/9; 1 with \
         no run in the newest 100\n\
         - a/none (main): no active workflows\n\
         - a/idle (main): all of 1 with a run passing; 1 with no run in the newest 100\n\
         - a/new (main): no completed run of its 2 active workflow(s) in the newest 100\n\
         - passing: a/ok, b/ok\n\
         - unread: a/gone\n"
    );
}

#[test]
fn candidate_block_tables() {
    let valid = markdown(&example(crate::cost::parse_date("2024-02-29").unwrap()));
    for body in [
        String::new(),
        "```json\n{}\n```".into(),
        format!("```{DIGEST_FENCE}\n{{}}"),
        format!("```{DIGEST_FENCE}\nnot JSON\n```"),
        format!("```{DIGEST_FENCE}\n[]\n```"),
        format!("{valid}\n{valid}"),
        format!("{valid}{}", "x".repeat(DIGEST_MAX_BYTES)),
    ] {
        assert!(validate_digest(&body).is_err());
    }
    validate_digest(&valid).unwrap();
}
