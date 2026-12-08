//! Diagnostic-only catalog. See docs/pass/features-left-off.md#supported-features-left-off.
use super::*;

#[derive(Default)]
pub(super) struct Off {
    legacy: Names,
    display_only: Names,
}

#[derive(Default)]
struct Names {
    unconfigured: BTreeSet<String>,
    disabled: BTreeSet<String>,
}

// Keep the original holds/v1 hash input. New diagnostic names are classified
// for display only, not folded into the scope of saved scheduling decisions.
impl std::fmt::Debug for Off {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Off")
            .field("unconfigured", &self.legacy.unconfigured)
            .field("disabled", &self.legacy.disabled)
            .finish()
    }
}

impl Off {
    pub(super) fn summary(&self) -> String {
        let names = |legacy: &BTreeSet<String>, display: &BTreeSet<String>| {
            if legacy.is_empty() && display.is_empty() {
                "none".to_owned()
            } else {
                legacy
                    .union(display)
                    .map(String::as_str)
                    .collect::<Vec<_>>()
                    .join(", ")
            }
        };
        format!(
            "features off: unconfigured [{}]; disabled [{}]",
            names(&self.legacy.unconfigured, &self.display_only.unconfigured),
            names(&self.legacy.disabled, &self.display_only.disabled)
        )
    }
}

impl Names {
    fn classify(&mut self, source: &Value, name: String, activation: Activation) {
        let pointer = format!("/{}", name.replace('.', "/"));
        match source.pointer(&pointer) {
            None | Some(Value::Null) => {
                self.unconfigured.insert(name);
            }
            Some(value) if !activation.enabled(value) => {
                self.disabled.insert(name);
            }
            _ => {}
        }
    }
}

#[derive(Clone, Copy)]
enum Activation {
    Bool,
    Positive,
    Nonempty,
    Present,
    Triage,
    Is(&'static str),
}

impl Activation {
    fn enabled(self, value: &Value) -> bool {
        match self {
            Self::Bool => value == true,
            Self::Positive => value.as_u64().is_some_and(|n| n > 0),
            Self::Nonempty => match value {
                Value::Array(v) => !v.is_empty(),
                Value::Object(v) => !v.is_empty(),
                _ => false,
            },
            Self::Present => true,
            Self::Triage => value == true || value.is_object(),
            Self::Is(on) => value == on,
        }
    }
}

pub(super) fn classify(source: &Value) -> Result<Off> {
    use Activation::*;
    // Legacy holds/v1 names. Add new diagnostics to display_only below.
    let mut catalog = BTreeMap::new();
    for name in [
        "notifications",
        "issueIntake",
        "shuffleWalk",
        "reserveScheduling",
        "poolHeadroom",
        "publicState",
        "skipActiveWork",
        "idleReplan",
        "existingChildPlans",
        "researchPlans",
        "fixPlans",
        "sessionPlans",
        "stackHeld",
        "ciRepair",
        "triageClose",
        "replanInvalid",
        "replanClosedTarget",
        "operatorQuestionsOnly",
        "reserveOperator",
        "assignHolds",
        "readFreeHolds",
        "scheduleRestReads",
        "leanReads",
        "reuseGraphqlItems",
        "bodyPlans",
        "leases",
        "reruns",
        "reapOverdueRuns",
        "cleanupHistory",
        "topDown",
        "usage.probe",
        "holds.needsYou",
        "holds.approvalEvidence",
        "holds.actNow",
        "holds.passView",
        "holds.today",
        "holds.epicFocus",
        "epics.close",
        "epics.inWorkRepositories",
        "sessions.apply",
        "promote.onApproval",
        "promote.followUpstream",
        "revisit.repairQuestions",
    ] {
        catalog.insert(name.to_owned(), Bool);
    }
    for name in [
        "authored",
        "openPrCap",
        "overlapRecoveryHours",
        "intakeLookbackDays",
        "triageFollowUpDays",
        "triageReplans",
        "replanAfterDays",
        "changeSweepHours",
        "epics.heldPlanHours",
    ] {
        catalog.insert(name.to_owned(), Positive);
    }
    for name in ["mix", "follow", "promote.botAuthorEmails"] {
        catalog.insert(name.to_owned(), Nonempty);
    }
    for name in [
        "midstream",
        "revisit",
        "forgejoIntake",
        "sweep",
        "sessions",
        "maintain",
        "overlap",
        "holds",
        "holds.patExpiry",
        "holds.proposals",
        "holds.drafts",
        "decisions",
        "starts",
        "direction",
        "cost",
        "requestShare",
        "requestWindow",
        "epics",
        "epics.focus",
        "store",
        "livingStatus",
        "sessions.compareAfter",
    ] {
        catalog.insert(name.to_owned(), Present);
    }
    catalog.insert("triage".to_owned(), Triage);

    // Share the poll's typed option metadata, but not its configuration/tuning
    // fields. quietWaits has a working default; directionFirst is inert in pass.
    let options = serde_json::to_value(poll::PrOptions::default())?;
    for (name, default) in options.as_object().context("PR option metadata")? {
        ensure!(
            poll::POLL_OPTIONS.contains(&name.as_str()),
            "unknown PR option {name}"
        );
        if default == false
            && !matches!(
                name.as_str(),
                "directionFirst"
                    | "recoverAutoMergeQueue"
                    | "baseFailures"
                    | "stopRepeatedEmpty"
                    | "landableFirst"
                    | "fixRecommendations"
                    | "waitRunnerTimeouts"
                    | "runReports"
            )
        {
            catalog.insert(format!("pr.{name}"), Bool);
        }
    }
    for (name, activation) in [
        ("pr.rebaseRounds", Positive),
        ("pr.staleDays", Positive),
        ("pr.stalledHeadReports", Positive),
        ("pr.stalledHeadDiagnoses", Positive),
        ("pr.mergeQueue", Present),
        ("pr.reviewTurn", Present),
        ("pr.reviewPools", Nonempty),
        ("pr.reviewDispatchRepositories", Nonempty),
        ("pr.maintainers", Nonempty),
        ("pr.draftReviewRepositories", Nonempty),
        ("pr.operatorPaths", Nonempty),
    ] {
        catalog.insert(name.to_owned(), activation);
    }

    let forgejo = source["board"]["forge"] == "forgejo";
    // Positive allowlist of implemented Forgejo features: accepting a field is
    // not evidence that this forge implements it (notably PR follow-up).
    const FORGEJO: &[&str] = &[
        "triage",
        "triageFollowUpDays",
        "triageClose",
        "leases",
        "reruns",
        "revisit",
        "forgejoIntake",
        "sweep",
        "holds",
        "holds.needsYou",
        "epics",
        "epics.close",
        "epics.inWorkRepositories",
    ];
    let mut off = Off::default();
    for (name, activation) in catalog {
        if (forgejo && !FORGEJO.contains(&name.as_str())) || (!forgejo && name == "forgejoIntake") {
            continue;
        }
        off.legacy.classify(source, name, activation);
    }
    if !forgejo {
        for name in [
            "holds.memoEpicActivity",
            "maintain.today",
            "operatorIntakeFirst",
            "stopOnAuthenticationLoss",
            "pr.baseFailures",
            "pr.fixRecommendations",
            "pr.landableFirst",
            "pr.recoverAutoMergeQueue",
            "pr.runReports",
            "pr.stopRepeatedEmpty",
            "pr.waitRunnerTimeouts",
            "promote.carryRebasedApproval",
            "promote.retryTransport",
            "replanIndependentPr",
            "retryTransport",
        ] {
            off.display_only.classify(source, name.to_owned(), Bool);
        }
        off.display_only
            .classify(source, "pr.stopLapses".to_owned(), Positive);
    }
    // Both forges' passes print their report the same way.
    off.display_only
        .classify(source, "operationFailures".to_owned(), Is("warn"));
    Ok(off)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supported_catalog_semantics() {
        for (value, enabled) in [
            (json!(false), false),
            (json!(true), true),
            (json!({}), true),
        ] {
            assert_eq!(Activation::Triage.enabled(&value), enabled);
        }
        let github = classify(&json!({})).unwrap().legacy;
        assert!(github.unconfigured.contains("openPrCap"));
        assert!(github.unconfigured.contains("reuseGraphqlItems"));
        assert!(github.unconfigured.contains("pr.agentRecovery"));
        assert!(github.unconfigured.contains("pr.reviewTurn"));
        assert!(!github.unconfigured.contains("replanIndependentPr"));
        let configured = classify(&json!({"pr": {"reviewTurn": {}}})).unwrap().legacy;
        assert!(!configured.unconfigured.contains("pr.reviewTurn"));
        assert!(!configured.disabled.contains("pr.reviewTurn"));
        assert!(github.unconfigured.contains("promote.botAuthorEmails"));
        for (emails, disabled) in [
            (json!([]), true),
            (json!(["former@example.invalid"]), false),
        ] {
            let github = classify(&json!({"promote": {"botAuthorEmails": emails}}))
                .unwrap()
                .legacy;
            assert!(!github.unconfigured.contains("promote.botAuthorEmails"));
            assert_eq!(
                github.disabled.contains("promote.botAuthorEmails"),
                disabled
            );
        }
        assert!(!github.unconfigured.contains("pr.quietWaits"));
        assert!(!github.unconfigured.contains("pr.fixRounds"));
        assert!(!github.unconfigured.contains("forgejoIntake"));
        let forgejo = classify(&json!({"board": {"forge": "forgejo"}}))
            .unwrap()
            .legacy;
        assert!(forgejo.unconfigured.contains("forgejoIntake"));
        assert!(forgejo.unconfigured.contains("triage"));
        assert!(!forgejo.unconfigured.iter().any(|n| n.starts_with("pr.")));
        assert!(!forgejo.unconfigured.contains("openPrCap"));
        let mut source = json!({"operator": "op", "bot": "bot", "dispatchRepo": "o/caller",
            "dispatchWorkflow": "dispatch.yml", "board": {"forge": "forgejo",
            "url": "https://forge.example/", "tokenEnv": "FORGEJO_TOKEN",
            "repositories": ["o/r"], "membership": "open", "recorders": [1, 2]}});
        let summary = Config::parse(&source.to_string())
            .unwrap()
            .off_feature_summary();
        assert_eq!(
            summary,
            "features off: unconfigured [epics, epics.close, epics.inWorkRepositories, forgejoIntake, holds, holds.needsYou, leases, operationFailures, reruns, revisit, sweep, triage, triageClose, triageFollowUpDays]; disabled [none]"
        );
        source["holds"] = json!({"repository": "o/private", "issue": 1, "passView": false});
        assert!(
            format!("{:#}", Config::parse(&source.to_string()).unwrap_err())
                .contains("unsupported_capability: holds.passView")
        );
        assert!(!github.unconfigured.contains("promote.publish"));
        // Defensive classifier behavior doesn't weaken Config's no-null rule.
        assert!(
            classify(&json!({"openPrCap": null}))
                .unwrap()
                .legacy
                .unconfigured
                .contains("openPrCap")
        );
        let on = classify(&json!({"triage": {}, "overlap": {}, "mix": {"variant": {}}, "pr": {"agentRecovery": true}})).unwrap().legacy;
        for name in ["triage", "overlap", "mix", "pr.agentRecovery"] {
            assert!(!on.unconfigured.contains(name) && !on.disabled.contains(name));
        }
        for (value, unconfigured, disabled) in [
            (None, true, false),
            (Some("fail"), false, true),
            (Some("warn"), false, false),
        ] {
            let source = value.map_or(json!({}), |v| json!({"operationFailures": v}));
            let off = classify(&source).unwrap().display_only;
            assert_eq!(off.unconfigured.contains("operationFailures"), unconfigured);
            assert_eq!(off.disabled.contains("operationFailures"), disabled);
        }
    }
}
