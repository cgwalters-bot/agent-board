//! Offline protocol tests and historical artifact integrity. Comparison runs
//! remain synthetic; ported from agenthome's tests/eval.rs and tests/json.rs.

use super::*;
use serde_json::json;

const MANIFEST: &str = include_str!("../../../../eval/manifest.json");

const RUNS: &str = include_str!("../../../../eval/runs.json");

const SUMMARY: &str = include_str!("../../../../eval/summary.json");

const PREFLIGHT: &str = include_str!("../../../../eval/preflight.json");

const ARM_BUNDLES: &str = include_str!("../../../../eval/arms.json");

struct Fixture {
    manifest: Value,
    runs: Vec<Value>,
}

impl Fixture {
    fn new() -> Self {
        let tasks: Vec<_> = ["fix-a", "implement-b"]
            .map(|id| {
                json!({
                    "id": id, "repository": "fixture/repository",
                    "history": format!("fixture://history/{id}"),
                    "startCommit": "1".repeat(40), "taskText": format!("Synthetic common task {id}"),
                    "checks": {"artifact": format!("fixture://checks/{id}"), "sha256": "2".repeat(64)},
                    "sizingEvidence": format!("fixture://sizing/{id}")
                })
            })
            .into();
        let arms: serde_json::Map<_, _> = ARMS
            .iter()
            .enumerate()
            .map(|(i, arm)| {
                let render = json!({
                    "artifact": format!("fixture://render/{arm}"),
                    "sha256": (i + 5).to_string().repeat(64),
                    "resolvedModels": format!("fixture-resolved-map-{arm}")
                });
                (arm.to_string(), render)
            })
            .collect();
        let manifest = json!({
            "version": 1, "status": "frozen",
            "preflight": {"authorization": "fixture://authorization", "evidence": "fixture://sizing"},
            "tasks": tasks,
            "configuration": {
                "configRevision": "3".repeat(40), "harnessRevision": "4".repeat(40),
                "environment": "fixture-image@immutable", "roleInterface": "fixture://renderer-interface",
                "costBasis": {"artifact": "fixture://prices-usd-v1", "sha256": "8".repeat(64)},
                "arms": arms
            },
            "arms": ARMS, "repetitions": 3,
            "cachePolicies": ["cold", "warm"],
            "limits": {"wallSeconds": 1800, "usd": 5, "turns": 100, "tokens": 200000},
            "decisionRule": "quality-cost-time-v1"
        });
        let digest = manifest_digest(&manifest).unwrap();
        let c = &manifest["configuration"];
        let mut runs = Vec::new();
        for t in manifest["tasks"].as_array().unwrap() {
            for arm in ARMS {
                for policy in ["cold", "warm"] {
                    for repetition in 1..=3 {
                        let id =
                            format!("{}-{arm}-{policy}-{repetition}", t["id"].as_str().unwrap());
                        runs.push(json!({
                            "version": 1, "id": id, "manifestSha256": digest,
                            "runUrl": format!("fixture://runs/{id}"),
                            "artifactUrl": format!("fixture://artifacts/{id}"),
                            "taskId": t["id"], "arm": arm, "cachePolicy": policy,
                            "repetition": repetition, "startCommit": t["startCommit"],
                            "taskText": t["taskText"], "checksSha256": t["checks"]["sha256"],
                            "configRevision": c["configRevision"], "harnessRevision": c["harnessRevision"],
                            "environment": c["environment"], "renderSha256": c["arms"][arm]["sha256"],
                            "resolvedModels": c["arms"][arm]["resolvedModels"], "costBasis": c["costBasis"],
                            "telemetry": {"status": "complete"},
                            "metrics": {
                                "inputTokens": {"value": 100}, "outputTokens": {"value": 20},
                                "cacheReadTokens": {"value": if policy == "warm" { 50 } else { 0 }},
                                "cacheWriteTokens": {"value": 10},
                                "costUsd": {"value": if arm == "single-strong" { 1.0 } else { 0.5 }},
                                "wallSeconds": {"value": 100}
                            },
                            "stageSeconds": {"unavailable": "fixture runner does not expose stages"},
                            "outcome": "passed", "failures": [], "testEvidence": format!("fixture://tests/{id}")
                        }));
                    }
                }
            }
        }
        Self { manifest, runs }
    }

    fn evaluate(&self) -> Result<Value> {
        let runs = Value::Array(self.runs.clone());
        Ok(serde_json::to_value(summarize(&self.manifest, &runs)?)?)
    }

    fn redigest(&mut self) {
        let digest = manifest_digest(&self.manifest).unwrap();
        for run in &mut self.runs {
            run["manifestSha256"] = json!(digest);
        }
    }

    fn find(&mut self, arm: &str, policy: Option<&str>) -> &mut Value {
        self.runs
            .iter_mut()
            .find(|r| r["arm"] == arm && policy.is_none_or(|p| r["cachePolicy"] == p))
            .unwrap()
    }
}

fn verdicts(result: &Value) -> Vec<&str> {
    result["decisions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["verdict"].as_str().unwrap())
        .collect()
}

fn group<'a>(result: &'a Value, arm: &str, policy: &Value) -> &'a Value {
    result["groups"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["arm"] == arm && &g["cachePolicy"] == policy)
        .unwrap()
}

#[test]
fn checked_in_sample_stays_pending_without_fabricated_evidence() {
    let manifest: Value = serde_json::from_str(MANIFEST).unwrap();
    let summary = serde_json::to_value(summarize(&manifest, &json!([])).unwrap()).unwrap();
    assert_eq!(summary["status"], "pending");
    let runs = Value::Array(Fixture::new().runs);
    let error = summarize(&manifest, &runs).unwrap_err();
    assert!(error.to_string().contains("before freezing"));
}

/// The archived summary matches the current pending inputs byte for byte,
/// trailing newline included, without inventing a measured verdict.
#[test]
fn archived_preflight_summary_matches_pending_inputs_without_a_measured_verdict() {
    let manifest: Value = serde_json::from_str(MANIFEST).unwrap();
    let runs: Value = serde_json::from_str(RUNS).unwrap();
    let preflight: Value = serde_json::from_str(PREFLIGHT).unwrap();
    assert_eq!(runs, json!([]));
    let mut out = Vec::new();
    let summary = summarize(&manifest, &runs).unwrap();
    writeln!(out, "{}", pretty_json(&summary).unwrap()).unwrap();
    assert_eq!(String::from_utf8(out).unwrap(), SUMMARY);
    assert_eq!(preflight["status"], "pending");
    assert_eq!(
        preflight["evaluationCellsLaunched"],
        runs.as_array().unwrap().len()
    );
    assert_eq!(preflight["paidProbesLaunched"], 0);
    assert_eq!(
        preflight["tasksPrepared"],
        manifest["tasks"].as_array().unwrap().len()
    );
    assert_eq!(preflight["tasksFrozen"], 0);
    // Assembled bundles are pinned; the runner probe pins the rest.
    for key in ["harnessRevision", "environment"] {
        assert_eq!(manifest["configuration"][key], Value::Null);
    }
    assert_eq!(
        manifest_digest(&manifest).unwrap(),
        "202f290b802ac59281ac9b97b55374fc82cb2a4914ea3625d9e9ba5ce7ea91ce"
    );
    assert_eq!(preflight["measuredVerdict"], Value::Null);
}

#[test]
fn prepared_historical_checks_and_sizing_match_the_manifest() {
    let manifest: Value = serde_json::from_str(MANIFEST).unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for task in manifest["tasks"].as_array().unwrap() {
        let patch = std::fs::read(root.join(task["checks"]["artifact"].as_str().unwrap())).unwrap();
        assert_eq!(
            format!("{:x}", Sha256::digest(&patch)),
            task["checks"]["sha256"].as_str().unwrap()
        );
        let evidence = read_json(&root.join(task["sizingEvidence"].as_str().unwrap())).unwrap();
        assert_ne!(task["startCommit"], evidence["fixCommit"]);
        assert_eq!(evidence["checks"]["ancestry"]["exitCode"], 0);
        assert_eq!(evidence["checks"]["start"]["exitCode"], 101);
        assert_eq!(evidence["checks"]["fix"]["exitCode"], 0);
        for revision in ["start", "fix"] {
            assert_eq!(evidence["checks"][revision]["tests"], 1);
        }
        let metrics = &evidence["metrics"];
        let count = |key: &str| metrics[key].as_u64().unwrap();
        // Cache reads stay in the record even though `tokens` excludes them.
        assert_eq!(
            count("totalTokens"),
            count("inputTokens") + count("outputTokens") + count("cacheReadTokens")
        );
        let limits = &manifest["limits"];
        let limit = |key: &str| limits[key].as_f64().unwrap();
        assert!((count("inputTokens") + count("outputTokens")) as f64 <= limit("tokens"));
        // Both fit only under the input-plus-output rule, not the earlier total.
        assert!(count("totalTokens") as f64 > limit("tokens"));
        assert!(count("wallSeconds") as f64 <= limit("wallSeconds"));
        // Metered requests size the `max-requests` cap; turns stay unknown.
        assert!(count("requests") as f64 <= limit("turns"));
        assert!(metrics["costUsd"].as_f64().unwrap() <= limit("usd"));
        assert_eq!(evidence["sizing"]["status"], "fits");
        assert_eq!(metrics["turns"], Value::Null);
        let task_text = task["taskText"].as_str().unwrap();
        let payload = task_text
            .split("<agentic-job-event>\n")
            .nth(1)
            .unwrap()
            .split("\n</agentic-job-event>")
            .next()
            .unwrap();
        let event: Value = serde_json::from_str(payload).unwrap();
        assert_eq!(event["repository"], task["repository"]);
    }
}

#[test]
fn pending_preparation_validates_pins_but_never_admits_runs() {
    let mut manifest = Fixture::new().manifest;
    manifest["status"] = json!("pending");
    manifest["pending"] = json!("configuration still being prepared");
    // Assembled bundles may be pinned before the harness and environment.
    for (key, value) in [
        ("harnessRevision", Value::Null),
        ("environment", Value::Null),
    ] {
        manifest["configuration"][key] = value;
        validate_manifest(&manifest).unwrap();
        assert!(summarize(&manifest, &json!([{}])).is_err());
    }
    let partial = manifest.clone();
    manifest["configuration"] = Value::Null;
    validate_manifest(&manifest).unwrap();
    assert!(summarize(&manifest, &json!([{}])).is_err());
    type Edit = fn(&mut Value);
    let edits: [(&Value, Edit); 11] = [
        (&manifest, |m| m["preflight"] = Value::Null),
        (&manifest, |m| {
            m["tasks"][0]["checks"]["sha256"] = json!("latest")
        }),
        (&manifest, |m| {
            m["tasks"][1]["id"] = m["tasks"][0]["id"].clone()
        }),
        (&manifest, |m| m["tasks"][0]["startCommit"] = json!("main")),
        (&manifest, |m| m["configuration"] = json!({})),
        (&manifest, |m| {
            m.as_object_mut().unwrap().remove("configuration");
        }),
        (&manifest, |m| m["pending"] = json!(" ")),
        (&manifest, |m| {
            m["tasks"].as_array_mut().unwrap().pop();
        }),
        // Whatever a pending configuration pins is still checked.
        (&partial, |m| {
            m["configuration"]["configRevision"] = json!("main")
        }),
        (&partial, |m| {
            m["configuration"]["harnessRevision"] = json!("main")
        }),
        (&partial, |m| {
            m["configuration"]["arms"]["tiered"]["sha256"] = json!("latest")
        }),
    ];
    for (i, (start, edit)) in edits.iter().enumerate() {
        let mut invalid = (*start).clone();
        edit(&mut invalid);
        assert!(validate_manifest(&invalid).is_err(), "edit {i}");
    }
    manifest["tasks"] = json!([]);
    manifest["preflight"] = Value::Null;
    validate_manifest(&manifest).unwrap();
}

/// The arm bundles are references into agenthome, not copies: no prompt or
/// model ID, and every arm draws on the same base configuration files.
#[test]
fn arm_bundles_reference_agenthome_role_files_without_copying_them() {
    let bundles: Value = serde_json::from_str(ARM_BUNDLES).unwrap();
    assert_eq!(bundles["source"]["repository"], "cgwalters-forge/agenthome");
    let arms = bundles["arms"].as_object().unwrap();
    assert!(arms.keys().eq(ARMS));
    for arm in ARMS {
        let bundle = arms[arm].as_object().unwrap();
        assert!(text(bundle.get("assembly")), "{arm}");
        assert!(!bundle.contains_key("prompt") && !bundle.contains_key("model"));
    }
    assert_eq!(arms["single-strong"]["tier"], "sol");
    assert_eq!(arms["single-cheap"]["tier"], "luna");
    assert_eq!(arms["tiered"]["roles"], "roles/opencode/eval-tiered.json");
    // Model IDs and role tiers stay in agenthome's files.
    assert!(!ARM_BUNDLES.contains("praxis/") && !ARM_BUNDLES.contains("role-"));
}

/// Digests computed by agenthome's JavaScript `manifestDigest`, so recorded
/// runs stay valid.
#[test]
fn manifest_digest_matches_javascript_and_ignores_key_order() {
    let manifest = Fixture::new().manifest;
    assert_eq!(
        manifest_digest(&manifest).unwrap(),
        "c0acd25d70b88e46164d89b0e7fb69d21ed869a514fb8fa43cfb563e757e7a47"
    );
    let reordered: serde_json::Map<_, _> = manifest
        .as_object()
        .unwrap()
        .iter()
        .rev()
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    assert_eq!(
        manifest_digest(&Value::Object(reordered)).unwrap(),
        manifest_digest(&manifest).unwrap()
    );
    // Number spelling and JavaScript's array-index keys first.
    let input: Value =
        serde_json::from_str(r#"{"b": 1.0, "a": [2, {"10": 1, "9": 2, "x": 3}]}"#).unwrap();
    assert_eq!(
        manifest_digest(&input).unwrap(),
        "65211c536e345fb524eaa2859ed4ce7a0ed177fd6a23bfcc9c2db9d50c1199b4"
    );
}

#[test]
fn numbers_use_javascript_spelling() {
    for (input, expected) in [
        ("2.0", "2"),
        ("-0.0", "0"),
        ("0.1", "0.1"),
        ("-1.5", "-1.5"),
        ("1e-7", "1e-7"),
        ("1.25e-7", "1.25e-7"),
        ("1e-6", "0.000001"),
        ("123.456", "123.456"),
        ("1e20", "100000000000000000000"),
        ("1e21", "1e+21"),
        ("1.5e300", "1.5e+300"),
        ("5e-324", "5e-324"),
    ] {
        let value: Value = serde_json::from_str(input).unwrap();
        assert_eq!(js_number(value.as_f64().unwrap()), expected, "{input}");
        assert_eq!(
            pretty_json(&Canonical(&value)).unwrap(),
            expected,
            "{input}"
        );
    }
}

#[test]
fn json_keys_follow_javascript_order() {
    let mut keys = [
        "b",
        "10",
        "a",
        "9",
        "01",
        "4294967295",
        "\u{ff61}",
        "\u{1f600}",
    ];
    keys.sort_by(|left, right| javascript_key_order(left, right));
    // 2^32 - 1 is not an array index; UTF-16 puts a surrogate pair before U+FF61.
    assert_eq!(
        keys,
        [
            "9",
            "10",
            "01",
            "4294967295",
            "a",
            "b",
            "\u{1f600}",
            "\u{ff61}"
        ]
    );
}

#[test]
fn complete_matrix_aggregates_each_stratum_and_applies_the_rule() {
    let result = Fixture::new().evaluate().unwrap();
    assert_eq!(result["status"], "complete");
    assert_eq!(result["groups"].as_array().unwrap().len(), 6);
    assert_eq!(result["groups"][0]["metrics"]["costUsd"]["value"], 6.0);
    assert_eq!(
        result["groups"][0]["metrics"]["cacheReadTokens"]["value"],
        0.0
    );
    assert_eq!(
        result["groups"][3]["metrics"]["cacheReadTokens"]["value"],
        300.0
    );
    assert_eq!(verdicts(&result), ["eligible", "eligible"]);
}

#[test]
fn missing_and_truncated_telemetry_never_becomes_zero_or_a_partial_total() {
    for status in ["missing", "truncated"] {
        let mut f = Fixture::new();
        let r = f.find("tiered", None);
        r["telemetry"] = json!({"status": status, "reason": "capture interrupted"});
        for name in ["costUsd", "inputTokens", "cacheWriteTokens"] {
            r["metrics"][name] = json!({"value": null, "unavailable": "capture interrupted"});
        }
        let policy = r["cachePolicy"].clone();
        let result = f.evaluate().unwrap();
        let g = group(&result, "tiered", &policy);
        assert_eq!(
            g["metrics"]["costUsd"],
            json!({"value": null, "unavailable": "1 run(s) lack costUsd"})
        );
        assert_eq!(g["metrics"]["cacheWriteTokens"]["value"], Value::Null);
        assert_eq!(g["metrics"]["wallSeconds"]["value"], 600.0);
        assert_eq!(verdicts(&result), ["eligible", "inconclusive"]);
    }
}

/// An overflowing total is null, as JavaScript writes Infinity, and never a
/// comparable cost.
#[test]
fn overflowing_totals_are_null_not_infinite() {
    let mut f = Fixture::new();
    for r in f.runs.iter_mut().filter(|r| r["arm"] == "tiered") {
        r["metrics"]["costUsd"]["value"] = json!(f64::MAX);
    }
    let result = f.evaluate().unwrap();
    assert_eq!(
        result["groups"][2]["metrics"]["costUsd"],
        json!({"value": null})
    );
    assert_eq!(verdicts(&result), ["eligible", "inconclusive"]);
    let runs = Value::Array(f.runs.clone());
    let printed = pretty_json(&summarize(&f.manifest, &runs).unwrap()).unwrap();
    assert!(printed.contains("\"costUsd\": {\n          \"value\": null\n        }"));
}

#[test]
fn three_task_matrix_and_exposed_stage_timings_are_supported() {
    let mut f = Fixture::new();
    let mut task = f.manifest["tasks"][0].clone();
    task["id"] = json!("fix-c");
    task["taskText"] = json!("Synthetic third task");
    f.manifest["tasks"].as_array_mut().unwrap().push(task);
    let extra: Vec<_> = f
        .runs
        .iter()
        .filter(|r| r["taskId"] == "fix-a")
        .map(|r| {
            let mut r = r.clone();
            r["id"] = json!(format!("{}-third", r["id"].as_str().unwrap()));
            r["taskId"] = json!("fix-c");
            r["taskText"] = json!("Synthetic third task");
            r["stageSeconds"] = json!({"explore": {"value": 10}, "execute": {"value": 90}});
            r
        })
        .collect();
    f.runs.extend(extra);
    f.redigest();
    assert_eq!(f.runs.len(), 54);
    let result = f.evaluate().unwrap();
    assert_eq!(result["status"], "complete");
    assert_eq!(result["groups"][0]["runs"], 9);
    assert_eq!(verdicts(&result), ["eligible", "eligible"]);
    f.manifest["tasks"].as_array_mut().unwrap().pop();
    f.runs.retain(|r| r["taskId"] != "fix-c");
    let error = f.evaluate().unwrap_err();
    assert!(error.to_string().contains("mixed comparison manifests"));
}

#[test]
fn failures_count_against_quality_and_retain_spending() {
    for outcome in ["failed", "timeout", "harness-error"] {
        let mut f = Fixture::new();
        f.runs[0]["outcome"] = json!(outcome);
        f.runs[0]["failures"] = json!(["independent check not passed"]);
        let result = f.evaluate().unwrap();
        assert_eq!(result["groups"][0]["passed"], 5);
        assert_eq!(result["groups"][0]["metrics"]["costUsd"]["value"], 6.0);
        assert_eq!(
            result["groups"][0]["failures"][0],
            json!({"id": f.runs[0]["id"], "outcome": outcome, "failures": ["independent check not passed"]})
        );
        assert_eq!(verdicts(&result), ["reject", "reject"]);
    }
}

#[test]
fn cost_and_time_thresholds_apply_to_both_strata_including_the_boundary() {
    let mut f = Fixture::new();
    for r in f.runs.iter_mut().filter(|r| r["arm"] == "tiered") {
        r["metrics"]["costUsd"]["value"] = json!(0.8);
        r["metrics"]["wallSeconds"]["value"] = json!(110);
    }
    assert_eq!(verdicts(&f.evaluate().unwrap())[1], "eligible");
    f.find("tiered", Some("warm"))["metrics"]["wallSeconds"]["value"] = json!(111);
    assert_eq!(verdicts(&f.evaluate().unwrap())[1], "reject");
    let mut expensive = Fixture::new();
    expensive.find("tiered", None)["metrics"]["costUsd"]["value"] = json!(4);
    assert_eq!(verdicts(&expensive.evaluate().unwrap())[1], "reject");
}

#[test]
fn decimal_boundaries_tolerate_only_floating_point_roundoff() {
    let mut f = Fixture::new();
    for r in &mut f.runs {
        let strong = r["arm"] == "single-strong";
        r["metrics"]["costUsd"]["value"] = json!(if strong { 0.05 } else { 0.04 });
        r["metrics"]["wallSeconds"]["value"] = json!(if strong { 0.1 } else { 0.11 });
    }
    assert_eq!(verdicts(&f.evaluate().unwrap()), ["eligible", "eligible"]);
    f.find("tiered", None)["metrics"]["costUsd"]["value"] = json!(0.04 + 1e-10);
    assert_eq!(verdicts(&f.evaluate().unwrap())[1], "reject");
}

#[test]
fn incomplete_matrices_and_zero_denominators_cannot_imply_adoption() {
    let mut f = Fixture::new();
    f.runs.pop();
    assert_eq!(
        verdicts(&f.evaluate().unwrap()),
        ["inconclusive", "inconclusive"]
    );
    let empty = serde_json::to_value(summarize(&f.manifest, &json!([])).unwrap()).unwrap();
    assert_eq!(empty["status"], "incomplete");
    assert_eq!(
        empty["groups"][0]["metrics"]["costUsd"],
        json!({"value": null, "unavailable": "No runs recorded"})
    );
    let mut zero = Fixture::new();
    for r in &mut zero.runs {
        r["metrics"]["costUsd"]["value"] = json!(0);
    }
    assert_eq!(
        verdicts(&zero.evaluate().unwrap()),
        ["inconclusive", "inconclusive"]
    );
}

#[test]
fn sample_limits_and_policy_changes_require_new_records() {
    for edit in [
        |m: &mut Value| m["limits"]["usd"] = json!(0.1),
        |m: &mut Value| m["tasks"].as_array_mut().unwrap().reverse(),
        |m: &mut Value| m["preflight"]["evidence"] = json!("fixture://new-preflight"),
        |m: &mut Value| m["configuration"]["costBasis"]["sha256"] = json!("9".repeat(64)),
    ] {
        let mut f = Fixture::new();
        edit(&mut f.manifest);
        let error = f.evaluate().unwrap_err();
        assert!(error.to_string().contains("mixed comparison manifests"));
    }
}

#[test]
fn unavailable_cost_basis_stays_inconclusive_and_mixed_basis_is_rejected() {
    let mut f = Fixture::new();
    let basis = json!({"unavailable": "no comparable prices"});
    f.manifest["configuration"]["costBasis"] = basis.clone();
    f.redigest();
    for r in &mut f.runs {
        r["costBasis"] = basis.clone();
        r["metrics"]["costUsd"] = json!({"value": null, "unavailable": "no comparable prices"});
    }
    assert_eq!(
        verdicts(&f.evaluate().unwrap()),
        ["inconclusive", "inconclusive"]
    );
    f.runs[0]["metrics"]["costUsd"] = json!({"value": 0});
    assert!(
        f.evaluate()
            .unwrap_err()
            .to_string()
            .contains("unavailable cost basis")
    );
    let mut mixed = Fixture::new();
    mixed.runs[0]["costBasis"]["sha256"] = json!("9".repeat(64));
    assert!(
        mixed
            .evaluate()
            .unwrap_err()
            .to_string()
            .contains("mixed cost basis")
    );
    // Any truthy marker beside a pinned basis still forbids recorded costs.
    for marker in [json!(" "), json!(true), json!(1)] {
        let mut f = Fixture::new();
        f.manifest["configuration"]["costBasis"]["unavailable"] = marker.clone();
        f.redigest();
        let basis = f.manifest["configuration"]["costBasis"].clone();
        for r in &mut f.runs {
            r["costBasis"] = basis.clone();
        }
        let error = f.evaluate().unwrap_err().to_string();
        assert!(
            error.contains("unavailable cost basis"),
            "{marker}: {error}"
        );
    }
}

#[test]
fn mixed_task_or_config_revisions_are_rejected_rather_than_pooled() {
    for field in [
        "startCommit",
        "taskText",
        "checksSha256",
        "configRevision",
        "harnessRevision",
        "environment",
        "renderSha256",
        "resolvedModels",
        "costBasis",
    ] {
        let mut f = Fixture::new();
        f.runs[0][field] = json!("different");
        let error = f.evaluate().unwrap_err();
        assert!(error.to_string().contains("mixed"), "{field}: {error}");
    }
}

#[test]
fn invalid_records_unavailable_metrics_and_duplicate_cells_are_rejected() {
    let edits: [fn(&mut Fixture); 17] = [
        |f| f.runs.push(f.runs[0].clone()),
        |f| f.runs[0]["metrics"]["costUsd"] = json!({"value": null}),
        |f| {
            f.runs[0]["metrics"]
                .as_object_mut()
                .unwrap()
                .remove("cacheReadTokens");
        },
        |f| f.runs[0]["metrics"]["wallSeconds"]["value"] = json!(-1),
        |f| f.runs[0]["metrics"]["costUsd"]["value"] = json!("1"),
        |f| f.runs[0]["stageSeconds"] = json!({}),
        |f| f.runs[0]["telemetry"] = json!({"status": "truncated"}),
        |f| f.runs[0]["outcome"] = json!("failed"),
        |f| f.runs[0]["artifactUrl"] = json!(""),
        |f| f.runs[0]["repetition"] = json!(4),
        |f| f.runs[0]["repetition"] = json!(1.5),
        |f| f.runs[0]["arm"] = json!("unknown"),
        |f| f.runs = vec![f.runs[0].clone(); 55],
        |f| f.runs[0]["telemetry"] = json!({}),
        |f| f.runs[0]["stageSeconds"] = json!({"explore": {"value": -1}}),
        |f| {
            f.runs[0]["outcome"] = json!("failed");
            f.runs[0]["failures"] = json!([" "]);
        },
        |f| f.runs[1]["id"] = f.runs[0]["id"].clone(),
    ];
    for (i, edit) in edits.iter().enumerate() {
        let mut f = Fixture::new();
        edit(&mut f);
        assert!(f.evaluate().is_err(), "edit {i}");
    }
    // A repeated cell is a duplicate even when its repetition is spelled 1.0.
    let mut f = Fixture::new();
    let mut copy = f.runs[0].clone();
    copy["id"] = json!("copy");
    copy["repetition"] = serde_json::from_str("1.0").unwrap();
    f.runs[1] = copy;
    assert!(
        f.evaluate()
            .unwrap_err()
            .to_string()
            .contains("duplicate run or matrix cell")
    );
}

#[test]
fn freezing_requires_evidence_bounded_tasks_and_immutable_dependencies() {
    let edits: [fn(&mut Value); 14] = [
        |m| m["preflight"] = Value::Null,
        |m| m["tasks"][1]["id"] = m["tasks"][0]["id"].clone(),
        |m| m["configuration"]["costBasis"]["unavailable"] = json!("no prices"),
        |m| {
            m["tasks"].as_array_mut().unwrap().pop();
        },
        |m| {
            let tasks = m["tasks"].as_array().unwrap().clone();
            m["tasks"].as_array_mut().unwrap().extend(tasks);
        },
        |m| m["tasks"][0]["startCommit"] = json!("main"),
        |m| m["tasks"][0]["checks"]["sha256"] = json!("latest"),
        |m| m["configuration"]["arms"]["tiered"]["sha256"] = json!(""),
        |m| m["configuration"]["harnessRevision"] = json!("main"),
        // Only a pending manifest may leave these to the runner probe.
        |m| m["configuration"]["harnessRevision"] = Value::Null,
        |m| m["configuration"]["environment"] = Value::Null,
        |m| m["repetitions"] = json!(100),
        |m| m["limits"]["usd"] = json!(6),
        |m| m["arms"] = json!(["tiered", "single-strong", "single-cheap"]),
    ];
    for (i, edit) in edits.iter().enumerate() {
        let mut manifest = Fixture::new().manifest;
        edit(&mut manifest);
        assert!(validate_manifest(&manifest).is_err(), "edit {i}");
    }
}

#[test]
fn complete_summary_prints_in_javascript_field_order() {
    let f = Fixture::new();
    let runs = Value::Array(f.runs.clone());
    let printed = pretty_json(&summarize(&f.manifest, &runs).unwrap()).unwrap();
    let position = |needle: &str| printed.find(needle).unwrap();
    let order = [
        "\"status\": \"complete\"",
        "\"manifestSha256\": \"",
        "\"groups\": [",
        "\"cachePolicy\": \"cold\"",
        "\"arm\": \"single-strong\"",
        "\"runs\": 6",
        "\"expected\": 6",
        "\"passed\": 6",
        "\"failures\": []",
        "\"inputTokens\": {",
        "\"wallSeconds\": {",
        "\"decisions\": [",
        "\"verdict\": \"eligible\"",
    ];
    for pair in order.windows(2) {
        assert!(position(pair[0]) < position(pair[1]), "{pair:?}");
    }
    // Totals print as JavaScript spells them: 6, not 6.0.
    assert!(printed.contains("\"costUsd\": {\n          \"value\": 6\n        }"));
    assert!(!printed.contains("unavailable"));
}

const STRONG: &str = "p/strong";

const CHEAP: &str = "p/cheap";

/// Synthetic agenthome sources shaped like the real files: the runner
/// profile overrides some base agents, and `spare` is in the catalogue but
/// no tier's model.
fn sources() -> assemble::Sources {
    let schema = "https://opencode.ai/config.json";
    assemble::Sources {
        revision: "a".repeat(40),
        base: json!({
            "$schema": schema, "model": STRONG, "small_model": CHEAP,
            "provider": {"p": {
                "options": {"baseURL": "http://inference.invalid/v1", "apiKey": "unused"},
                "models": {
                    "strong": {"cost": {"input": 2, "output": 10}},
                    "cheap": {"cost": {"input": 0.1, "output": 0.5}},
                    "spare": {"cost": {"input": 1, "output": 5}}
                }
            }},
            "agent": {
                "build": {"prompt": "base build"},
                "plan": {"model": STRONG},
                "explore": {"mode": "subagent", "model": CHEAP},
                "fast": {"mode": "subagent", "model": CHEAP}
            }
        }),
        runner: json!({
            "$schema": schema, "default_agent": "build",
            "agent": {
                "build": {"prompt": "runner build"},
                "general": {"model": STRONG, "permission": {"edit": "deny"}},
                "fast": {"disable": true}
            }
        }),
        tiers: json!({
            "pools": {"praxis": {
                "sol": {"model": STRONG, "fallback": "luna"},
                "terra": {"model": null, "fallback": "sol"},
                "luna": {"model": CHEAP, "fallback": null}
            }},
            "roles": {"model": "sol", "small_model": "luna", "agent": {"plan": "sol", "explore": "luna"}}
        }),
        roles: json!({
            "$schema": schema, "default_agent": "role-lead",
            "agent": {
                "role-lead": {"mode": "primary", "model": STRONG, "prompt": "lead"},
                "role-worker": {"mode": "subagent", "model": CHEAP, "prompt": "work",
                                "permission": {"task": "deny"}}
            }
        }),
        base_bytes: b"price table".to_vec(),
    }
}

fn arm_spec() -> Value {
    serde_json::from_str(ARM_BUNDLES).unwrap()
}

/// Every model setting anywhere in a bundle file.
fn model_settings(value: &Value, found: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (key, value) in map {
                match (key.as_str(), value) {
                    ("model" | "small_model", Value::String(model)) => found.push(model.clone()),
                    _ => model_settings(value, found),
                }
            }
        }
        Value::Array(values) => values.iter().for_each(|v| model_settings(v, found)),
        _ => {}
    }
}

fn assembled(spec: &Value, sources: &assemble::Sources, arm: &str) -> assemble::Bundle {
    assemble::assemble(spec, sources)
        .unwrap()
        .remove(arm)
        .unwrap()
}

/// Both baselines keep the base and runner prompts, permissions and
/// providers, and route every configured and built-in agent, the reviewer
/// included, to one model, even where the sources chose another.
#[test]
fn single_model_baselines_route_every_agent_to_one_tier() {
    let mut leaky = sources();
    leaky.runner["agent"]["general"]["model"] = json!("p/spare");
    leaky.base["agent"]["title"] = json!({"model": "p/spare"});
    for source in [sources(), leaky] {
        let before = (source.base.clone(), source.runner.clone());
        for (arm, model) in [("single-strong", STRONG), ("single-cheap", CHEAP)] {
            let bundle = assembled(&arm_spec(), &source, arm);
            let mut found = Vec::new();
            model_settings(&bundle.base, &mut found);
            model_settings(&bundle.runner, &mut found);
            assert!(found.iter().all(|m| m == model), "{arm}: {found:?}");
            let agents = bundle.models["agent"].as_object().unwrap();
            for name in [
                "build",
                "plan",
                "general",
                "explore",
                "compaction",
                "title",
                "summary",
                "diff-reviewer",
                "fast",
            ] {
                assert_eq!(agents[name], model, "{arm} {name}");
            }
            assert!(!agents.keys().any(|name| name.starts_with("role-")));
            assert_eq!(bundle.models["model"], model);
            assert_eq!(bundle.models["small_model"], model);
            let runner = &bundle.runner;
            assert_eq!(runner["default_agent"], "build");
            assert_eq!(runner["agent"]["build"]["prompt"], "runner build");
            assert_eq!(runner["agent"]["fast"]["disable"], true);
            assert_eq!(runner["agent"]["general"]["permission"]["edit"], "deny");
            assert_eq!(bundle.base["agent"]["build"]["prompt"], "base build");
            assert_eq!(bundle.base["provider"], source.base["provider"]);
        }
        // Assembling one arm never changes the sources the next one reads.
        assert_eq!((source.base, source.runner), before);
    }
}

/// Tiered adds the role file's agents verbatim, with the models it sets,
/// and otherwise keeps the ordinary routing the tiers file resolves.
#[test]
fn tiered_adds_role_agents_with_the_models_the_role_file_sets() {
    let source = sources();
    let bundle = assembled(&arm_spec(), &source, "tiered");
    for key in ["model", "small_model", "provider"] {
        assert_eq!(bundle.base[key], source.base[key], "{key}");
    }
    assert_eq!(bundle.base["agent"]["build"]["prompt"], "base build");
    assert_eq!(bundle.runner["agent"]["build"]["prompt"], "runner build");
    assert_eq!(bundle.runner["default_agent"], "role-lead");
    for (name, role) in source.roles["agent"].as_object().unwrap() {
        assert_eq!(&bundle.runner["agent"][name], role, "{name}");
    }
    let expected = json!({
        "agent": {
            "build": STRONG, "general": STRONG, "fast": CHEAP,
            "role-lead": STRONG, "role-worker": CHEAP,
            "compaction": STRONG, "diff-reviewer": STRONG, "explore": CHEAP,
            "plan": STRONG, "summary": STRONG, "title": STRONG
        },
        "model": STRONG, "small_model": CHEAP
    });
    assert_eq!(bundle.models, expected);
    // The map's key order is the runner profile's; its serialization is not.
    assert_eq!(
        assemble::canonical(&bundle.models).unwrap(),
        assemble::canonical(&expected).unwrap()
    );
    // The role file's key order doesn't matter.
    let mut reordered = sources();
    let roles = reordered.roles.as_object().unwrap().clone();
    reordered.roles = Value::Object(roles.into_iter().rev().collect());
    assert_eq!(assembled(&arm_spec(), &reordered, "tiered"), bundle);
}

fn git(dir: &Path, args: &[&str]) -> String {
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@t.invalid"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// The command reads the checkout's committed files, not its worktree,
/// writes outputs that a second run reproduces and `--check` accepts, and
/// refuses to write through a symbolic link.
#[test]
fn assembly_command_reads_head_rewrites_repeatably_and_refuses_links() {
    let root = std::env::temp_dir().join(format!("eval-assemble-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (checkout, eval) = (root.join("agenthome"), root.join("eval"));
    let (spec, source) = (arm_spec(), sources());
    let inputs = [
        (&spec["source"]["base"], &source.base),
        (&spec["source"]["runner"], &source.runner),
        (&spec["source"]["tiers"], &source.tiers),
        (&spec["arms"]["tiered"]["roles"], &source.roles),
    ];
    for (path, value) in inputs {
        let path = checkout.join(path.as_str().unwrap());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, pretty_json(value).unwrap()).unwrap();
    }
    git(&checkout, &["init", "-q"]);
    git(&checkout, &["add", "."]);
    git(&checkout, &["commit", "-qm", "sources"]);
    let head = git(&checkout, &["rev-parse", "HEAD"]);
    std::fs::create_dir_all(&eval).unwrap();
    std::fs::write(eval.join("arms.json"), ARM_BUNDLES).unwrap();
    std::fs::write(eval.join("manifest.json"), MANIFEST).unwrap();

    let error = assemble::run(&checkout, &eval, true).unwrap_err();
    assert!(format!("{error:#}").contains("stale under"), "{error:#}");
    assemble::run(&checkout, &eval, false).unwrap();
    let manifest = std::fs::read(eval.join("manifest.json")).unwrap();
    let written: Value = serde_json::from_slice(&manifest).unwrap();
    assert_eq!(written["configuration"]["configRevision"], head.trim());
    // A worktree-only edit changes nothing; a repeat run rewrites the same bytes.
    std::fs::write(
        checkout.join(spec["source"]["base"].as_str().unwrap()),
        "{}",
    )
    .unwrap();
    assemble::run(&checkout, &eval, true).unwrap();
    assemble::run(&checkout, &eval, false).unwrap();
    assert_eq!(std::fs::read(eval.join("manifest.json")).unwrap(), manifest);

    let outside = root.join("outside");
    std::fs::write(&outside, "keep").unwrap();
    let bundle = eval.join("bundles/tiered/opencode.json");
    std::fs::remove_file(&bundle).unwrap();
    std::os::unix::fs::symlink(&outside, &bundle).unwrap();
    let error = assemble::run(&checkout, &eval, false).unwrap_err();
    assert!(format!("{error:#}").contains("symbolic link"), "{error:#}");
    assert_eq!(std::fs::read_to_string(&outside).unwrap(), "keep");
    std::fs::remove_dir_all(&root).unwrap();
}

/// The command's outputs are deterministic, fill only the assembled part of
/// the configuration, and keep the manifest pending and valid.
#[test]
fn assembly_outputs_are_idempotent_and_pin_a_pending_configuration() {
    let manifest: Value = serde_json::from_str(MANIFEST).unwrap();
    let files = assemble::outputs(&arm_spec(), &manifest, &sources()).unwrap();
    assert_eq!(
        files,
        assemble::outputs(&arm_spec(), &manifest, &sources()).unwrap()
    );
    let names: Vec<_> = files.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names.last(), Some(&"manifest.json"));
    for arm in ARMS {
        for file in ["opencode-runner.json", "opencode.json"] {
            assert!(names.contains(&format!("bundles/{arm}/{file}").as_str()));
        }
    }
    let written: Value = serde_json::from_slice(&files.last().unwrap().1).unwrap();
    validate_manifest(&written).unwrap();
    assert_eq!(written["status"], "pending");
    let c = &written["configuration"];
    assert_eq!(c["configRevision"], "a".repeat(40));
    assert_eq!(c["harnessRevision"], Value::Null);
    assert_eq!(c["environment"], Value::Null);
    assert!(c["roleInterface"].as_str().unwrap().ends_with(&format!(
        "/agenthome/blob/{}/roles/opencode/eval-tiered.json",
        "a".repeat(40)
    )));
    assert_eq!(
        c["costBasis"]["sha256"],
        format!("{:x}", Sha256::digest(b"price table"))
    );
    assert!(c["arms"].as_object().unwrap().keys().eq(ARMS));
    // Everything outside the configuration is untouched.
    let mut rest = written.clone();
    rest["configuration"] = manifest["configuration"].clone();
    assert_eq!(rest, manifest);
}

#[test]
fn assembly_rejects_invalid_sources_and_leaking_overrides() {
    type Edit = fn(&mut Value, &mut assemble::Sources);
    let cases: [(Edit, &str); 22] = [
        (
            |_, s| s.tiers["pools"]["praxis"]["luna"]["fallback"] = json!("sol"),
            "fallback cycle",
        ),
        (
            |_, s| s.tiers["pools"]["praxis"]["sol"]["model"] = json!("p/missing"),
            "not in opencode.json",
        ),
        (
            |_, s| s.tiers["pools"]["praxis"]["luna"]["model"] = json!(null),
            "no model on fallback path",
        ),
        (
            |a, _| a["arms"]["single-strong"]["tier"] = json!("luna"),
            "distinct baselines",
        ),
        (
            |a, _| a["arms"]["single-cheap"]["tier"] = json!("astra"),
            "unknown tier",
        ),
        (
            |a, _| {
                a["arms"]["tiered"]
                    .as_object_mut()
                    .unwrap()
                    .remove("reviewer");
            },
            "reviewer",
        ),
        (
            |_, s| s.tiers["roles"]["agent"]["explore"] = json!("sol"),
            "roles.agent.explore disagrees",
        ),
        (
            |_, s| s.runner["model"] = json!("p/spare"),
            "roles.model disagrees",
        ),
        (
            |_, s| {
                s.base["provider"]["p"]["options"]["baseURL"] =
                    json!("https://inference.example.com/v1")
            },
            "placeholder",
        ),
        (
            |_, s| s.base["provider"]["p"]["options"]["apiKey"] = json!("not-a-placeholder"),
            "placeholder",
        ),
        (
            |_, s| {
                s.base["provider"]["p"]["options"]["baseURL"] =
                    json!("https://token@inference.invalid/v1")
            },
            "credential-free",
        ),
        (
            |_, s| {
                s.base["provider"]["p"]["options"]["baseURL"] =
                    json!("http://inference.example.com\\x.invalid/v1")
            },
            "credential-free",
        ),
        (
            |_, s| {
                s.base["provider"]["p"]["options"]["headers"] = json!({"Authorization": "Bearer x"})
            },
            "headers may not enter",
        ),
        (
            |_, s| s.base["provider"]["p"]["models"]["strong"]["headers"] = json!({}),
            "headers may not enter",
        ),
        (
            |_, s| s.runner["provider"] = json!({}),
            "provider settings belong",
        ),
        (
            |_, s| {
                s.base["provider"]["p"]["models"]["strong"]
                    .as_object_mut()
                    .unwrap()
                    .remove("cost");
            },
            "model p/strong has no list price",
        ),
        (|_, s| s.base["agent"]["title"] = json!("x"), "agent title"),
        (
            |_, s| {
                s.base.as_object_mut().unwrap().remove("small_model");
                s.runner["small_model"] = json!(CHEAP);
            },
            "no top-level small_model",
        ),
        // The role file may only add role agents and the default agent.
        (|_, s| s.roles["model"] = json!(CHEAP), "expected exactly"),
        (
            |_, s| s.roles["agent"]["build"] = json!({"model": STRONG, "prompt": "x"}),
            "replace a baseline agent",
        ),
        (
            |_, s| s.roles["agent"]["role-lead"]["model"] = json!("p/spare"),
            "pool's tiers",
        ),
        (
            |_, s| s.roles["default_agent"] = json!("build"),
            "default_agent build is not a role agent",
        ),
    ];
    for (edit, expected) in cases {
        let (mut spec, mut source) = (arm_spec(), sources());
        edit(&mut spec, &mut source);
        let error = format!("{:#}", assemble::assemble(&spec, &source).unwrap_err());
        assert!(error.contains(expected), "{expected}: {error}");
    }
    let error = assemble::parse_jsonc("{\"a\": 1 // inline\n}", "x").unwrap_err();
    assert!(format!("{error:#}").contains("parse x"));
    let parsed = assemble::parse_jsonc("{\n  // note\n  \"url\": \"http://a//b\"\n}", "x");
    assert_eq!(parsed.unwrap(), json!({"url": "http://a//b"}));
}

/// The drift check `just check` runs: the checked-in bundles match the
/// manifest's digests and models without the agenthome checkout.
#[test]
fn checked_in_bundles_match_the_manifest() {
    let manifest: Value = serde_json::from_str(MANIFEST).unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    assemble::verify_bundles(&root, &manifest).unwrap();
    let edits: [fn(&mut Value); 3] = [
        |m| m["configuration"]["arms"]["tiered"]["sha256"] = json!("0".repeat(64)),
        |m| {
            m["configuration"]["arms"]["single-cheap"]["resolvedModels"] =
                m["configuration"]["arms"]["single-strong"]["resolvedModels"].clone()
        },
        |m| m["configuration"]["arms"]["tiered"]["artifact"] = json!("eval/bundles/single-strong"),
    ];
    for (i, edit) in edits.iter().enumerate() {
        let mut stale = manifest.clone();
        edit(&mut stale);
        assert!(assemble::verify_bundles(&root, &stale).is_err(), "edit {i}");
    }
}
