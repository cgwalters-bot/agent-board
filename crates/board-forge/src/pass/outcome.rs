//! The pass outcome (`pass --passes-out`): a pass that failed, as an
//! `agent-board/passes/v1` document of one record, the shape the control
//! app's pass history reads (review `src/github/passes.ts`), written to a
//! local file the caller names. It writes nothing to the forge, carries no
//! earlier record and no error text, so it holds only typed facts the pass
//! itself decided: its run and mode, that it failed, and the starts the
//! dispatch answer confirmed. A pass with no failed operation writes none:
//! budget and time bounds cut a pass short at many sites without failing
//! it, so the pass cannot yet tell that it ran to completion.

use super::{Degradation, Mode, Report, view};
use serde_json::{Value, json};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

pub const SCHEMA: &str = "agent-board/passes/v1";

/// The starts listed, the rest counted in the record's `omitted`; the
/// reader accepts at most 20.
const MAX_STARTS: usize = 20;

/// The document for a failed pass in `mode`, `attempt` of its Actions run,
/// from `started` to `finished`, with its result. None where it had no failed
/// operation. A pass that
/// returned an error is a `failure` and lists and counts nothing, as it
/// left no report; one with a failed operation is `partial`. A preview
/// lists no starts, as it started none; an applying pass lists the
/// confirmed starts whose dispatch named its run and counts the other
/// confirmed starts, such as a dedicated review workflow's, and the
/// candidates it did not start, whose reasons it does not list.
pub fn document(
    mode: Mode<'_>,
    attempt: Option<u64>,
    (started, finished): (OffsetDateTime, OffsetDateTime),
    ran: Result<&Report, &anyhow::Error>,
) -> Option<Value> {
    let degradation = match ran {
        Ok(report) => report.degradation,
        Err(error) => error.downcast_ref::<Degradation>().copied(),
    };
    let report = ran.ok();
    let result = match report {
        None => "failure",
        Some(report) if report.failures > 0 => "partial",
        Some(_) => return None,
    };
    let (mode, run) = match mode {
        Mode::Preview => ("preview", None),
        Mode::Local => ("local", None),
        Mode::Actions(own) => ("actions", attempt.filter(|a| *a > 0).map(|a| (own, a))),
    };
    let run = run.map(
        |(own, attempt)| json!({"repository": own.repository, "id": own.id, "attempt": attempt}),
    );
    let (listed, confirmed): (&[view::Run], u64) = match (mode, report) {
        ("preview", _) | (_, None) => (&[], 0),
        (_, Some(report)) => (&report.started, report.effects.starts.values().sum()),
    };
    let starts: Vec<Value> = (listed.iter().take(MAX_STARTS))
        .map(|start| {
            let mut out = start.json();
            out["state"] = "confirmed".into();
            out
        })
        .collect();
    let not_started: usize = report.map_or(0, |r| r.not_ready.values().sum());
    let at = |t: OffsetDateTime| t.format(&Rfc3339).ok();
    let mut document = json!({
        "schema": SCHEMA,
        "published_at": at(finished),
        "retention": 1,
        "omitted": 0,
        "passes": [{
            "run": run,
            "started_at": at(started),
            "finished_at": at(finished),
            "mode": mode,
            "result": result,
            "sections": [],
            "starts": starts,
            "no_start": [],
            "candidates": null,
            "omitted": {
                "sections": 0,
                "starts": confirmed.saturating_sub(starts.len() as u64),
                "no_start": not_started,
            },
        }],
        "pools": null,
        "in_flight": null,
    });
    if let Some(cause) = degradation {
        document["passes"][0]["degraded"] = json!(cause);
    }
    Some(document)
}

#[cfg(test)]
mod tests {
    use super::super::PassRun;
    use super::*;

    fn clock() -> (OffsetDateTime, OffsetDateTime) {
        let at = |t| OffsetDateTime::parse(t, &Rfc3339).unwrap();
        (at("2026-11-05T12:00:00Z"), at("2026-11-05T12:03:00Z"))
    }

    fn own() -> PassRun {
        PassRun {
            repository: "o/runner".into(),
            id: 42,
        }
    }

    #[test]
    fn records_failed_passes_only() {
        let own = own();
        let started = view::Run::new(
            ("o/work", 11),
            "implement",
            Some("claude"),
            ("o/runner", 7),
            None,
        );
        let mut partial = Report::default();
        partial.started.extend(started);
        partial.effects.starts.insert("implement".into(), 1);
        assert_eq!(
            partial.confirmed_dispatch_pools(),
            Some(std::collections::BTreeMap::from([("claude", 1)]))
        );
        // The second start's dispatch named no run, as a dedicated review
        // workflow's does: counted, not listed.
        partial.effects.starts.insert("review".into(), 1);
        assert_eq!(partial.confirmed_dispatch_pools(), None);
        assert_eq!(
            Report {
                failures: 1,
                ..Report::default()
            }
            .confirmed_dispatch_pools(),
            None
        );
        partial.failures = 1;
        partial.not_ready.insert("pr-open".into(), 3);
        let succeeded = Report {
            failures: 0,
            ..Report::default()
        };
        let mut preview = Report {
            failures: 1,
            ..Report::default()
        };
        // A preview started nothing, whatever it planned.
        preview.planned_starts.insert("triage".into(), 3);
        preview.started = partial.started.clone();
        let start = json!([{"item": "o/work#11", "kind": "implement", "pool": "claude",
            "run": {"repository": "o/runner", "id": 7}, "state": "confirmed"}]);
        let run = json!({"repository": "o/runner", "id": 42, "attempt": 2});
        let actions = Mode::Actions(&own);
        // (mode, attempt, report, run, result, starts, omitted starts and no-starts)
        let cases = [
            (
                actions,
                Some(2),
                Some(&partial),
                &run,
                "partial",
                &start,
                (1, 3),
            ),
            (
                actions,
                None,
                Some(&partial),
                &Value::Null,
                "partial",
                &start,
                (1, 3),
            ),
            (
                actions,
                Some(0),
                None,
                &Value::Null,
                "failure",
                &json!([]),
                (0, 0),
            ),
            (actions, Some(2), None, &run, "failure", &json!([]), (0, 0)),
            (
                Mode::Local,
                Some(2),
                None,
                &Value::Null,
                "failure",
                &json!([]),
                (0, 0),
            ),
            (
                Mode::Preview,
                None,
                Some(&preview),
                &Value::Null,
                "partial",
                &json!([]),
                (0, 0),
            ),
        ];
        let failed = anyhow::anyhow!("unrelated failure");
        for (mode, attempt, report, run, result, starts, (omitted, no_start)) in cases {
            let doc = document(mode, attempt, clock(), report.ok_or(&failed)).unwrap();
            let pass = &doc["passes"][0];
            assert_eq!(doc["schema"], SCHEMA);
            assert_eq!(doc["published_at"], "2026-11-05T12:03:00Z");
            assert_eq!(pass["started_at"], "2026-11-05T12:00:00Z");
            assert_eq!(&pass["run"], run, "{doc}");
            assert_eq!(pass["result"], result, "{doc}");
            assert_eq!(&pass["starts"], starts, "{doc}");
            assert_eq!(pass["omitted"]["starts"], omitted, "{doc}");
            assert_eq!(pass["omitted"]["no_start"], no_start, "{doc}");
        }
        for mode in [actions, Mode::Local, Mode::Preview] {
            assert_eq!(document(mode, Some(1), clock(), Ok(&succeeded)), None);
        }
    }

    #[test]
    fn credential_rejected_during_startup() {
        let error = anyhow::Error::from(Degradation::CredentialAuthenticationLost)
            .context("resolve repositories");
        let doc = document(Mode::Local, None, clock(), Err(&error)).unwrap();
        assert_eq!(doc["passes"][0]["result"], "failure");
        assert_eq!(
            doc["passes"][0]["degraded"],
            "credential-authentication-lost"
        );
        assert_eq!(doc["passes"][0]["starts"], json!([]));
    }

    #[test]
    fn bounds_listed_starts() {
        let own = own();
        let mut report = Report {
            failures: 1,
            ..Report::default()
        };
        for n in 1..=25 {
            let start = view::Run::new(("o/work", n), "fix", None, ("o/runner", n), None);
            report.started.extend(start);
        }
        report.effects.starts.insert("fix".into(), 25);
        let doc = document(Mode::Actions(&own), Some(1), clock(), Ok(&report)).unwrap();
        let pass = &doc["passes"][0];
        assert_eq!(pass["starts"].as_array().map(Vec::len), Some(MAX_STARTS));
        assert_eq!(pass["omitted"]["starts"], 5);
        assert_eq!(pass["starts"][0]["pool"], "unknown");
    }
}
