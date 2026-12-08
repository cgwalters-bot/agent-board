//! `agent-board why`: what blocks each of the bot's open pull requests, from
//! the steps in the pass's state store ([`crate::store::steps`]), with no
//! forge reads. It follows each `open-pr-cap` wait's `blocked_by` to the
//! root of its chain and groups the pull requests by what holds that root.
//!
//! Display only: the store comes from an Actions cache that unrelated jobs
//! can write (docs/pass/state-store.md#the-state-store), so nothing here
//! steers a pass.
use crate::poll::{PROMOTE_KIND, names_failed_check};
use crate::store::{self, Step, Waiting};
use anyhow::{Result, anyhow};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

pub const WHY_SCHEMA: &str = "agent-board/why/v1";

/// The `--json` fields.
pub const FIELDS: &[&str] = &["schema", "written", "notice", "groups"];

/// The most `blocked_by` links followed from one pull request: a chain the
/// pass writes is one repository's older pull requests, so a longer one
/// is a store's damage, not a walk to finish.
pub const CHAIN_DEPTH: usize = 64;

/// Said with every answer.
pub const NOTICE: &str = "display only: the store comes from an Actions cache that unrelated jobs can write (docs/pass/state-store.md#the-state-store), and no pass decision reads it";

/// What holds the root of a chain, in the order the groups print.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Cause {
    /// The step waits on the operator ([`crate::poll::Wait::kind`]).
    OperatorReview,
    /// Its reason names a failed check.
    FailingCheck,
    /// It waits on an observed active run.
    RunInFlight,
    /// A midstream draft waiting for promotion ([`PROMOTE_KIND`]).
    Promotion,
    /// Anything else: its action and reason say what.
    Other,
    /// The chain loops; its root is the cycle's first pull request.
    Cycle,
    /// The chain names a pull request the store has no step for: merged,
    /// closed or not walked since.
    Missing,
    /// The chain is longer than [`CHAIN_DEPTH`].
    TooDeep,
}

impl Cause {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::OperatorReview => "operator-review",
            Self::FailingCheck => "failing-check",
            Self::RunInFlight => "run-in-flight",
            Self::Promotion => "promotion",
            Self::Other => "other",
            Self::Cycle => "cycle",
            Self::Missing => "missing",
            Self::TooDeep => "too-deep",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::OperatorReview => "operator review",
            Self::FailingCheck => "a failing check",
            Self::RunInFlight => "a run in flight",
            Self::Promotion => "a midstream draft waiting for promotion",
            Self::Other => "other",
            Self::Cycle => "a blocked_by cycle",
            Self::Missing => "a pull request the store has no step for",
            Self::TooDeep => "a chain longer than the depth bound",
        }
    }
}

/// What holds `step` itself, from its typed fields: its operator wait
/// first, then whether it waits on an active run, then a failed check its reason
/// names, as the poll writes it ([`crate::poll::FAILED_CHECK`]).
pub fn cause(step: &Step) -> Cause {
    match step.operator.as_deref() {
        Some(PROMOTE_KIND) => return Cause::Promotion,
        Some(kind) if kind != crate::stop::SUPERVISOR_LABEL => return Cause::OperatorReview,
        _ => {}
    }
    if step.waiting == Waiting::Run {
        Cause::RunInFlight
    } else if names_failed_check(&step.reason) {
        Cause::FailingCheck
    } else {
        Cause::Other
    }
}

/// Stored text without control or bidirectional formatting characters,
/// which a forged row could use to move the terminal's cursor, start a
/// line of its own or reorder one.
pub fn clean(text: &str) -> String {
    (text.chars())
        .filter(|c| !c.is_control() && !crate::poll::is_bidi_control(*c))
        .collect()
}

/// A pull request key's sort key: repository, number, then the key.
type Order<'a> = (&'a str, u64, &'a str);

/// Pull request keys in repository, then number, order.
fn order(key: &str) -> Order<'_> {
    match key.rsplit_once('#') {
        Some((repo, number)) => (repo, number.parse().unwrap_or(u64::MAX), key),
        None => (key, u64::MAX, key),
    }
}

/// The root of `start`'s chain and what holds it, borrowed from `steps`
/// (or `start`): a root shared by many chains is not copied for each.
pub fn resolve<'a>(steps: &'a BTreeMap<String, Step>, start: &'a str) -> (&'a str, Cause) {
    let mut chain = vec![start];
    let mut at = start;
    loop {
        let Some(step) = steps.get(at) else {
            return (at, Cause::Missing);
        };
        let Some(next) = step.blocked_by.as_deref() else {
            return (at, cause(step));
        };
        if let Some(from) = chain.iter().position(|key| *key == next) {
            let first = chain[from..].iter().min_by_key(|key| order(key));
            return (first.copied().unwrap_or(next), Cause::Cycle);
        }
        if chain.len() > CHAIN_DEPTH {
            return (at, Cause::TooDeep);
        }
        chain.push(next);
        at = next;
    }
}

/// One root and the pull requests whose chains end at it.
#[derive(Debug, PartialEq, Eq)]
pub struct Group {
    pub cause: Cause,
    pub root: String,
    /// The root's step, where the store has one.
    pub step: Option<Step>,
    /// In repository, then number, order; the root is not among them.
    pub behind: Vec<String>,
}

/// Every stored pull request, grouped by its chain's root, the groups in
/// [`Cause`] order and then by root.
pub fn groups(steps: &BTreeMap<String, Step>) -> Vec<Group> {
    let mut groups: BTreeMap<(Cause, Order), Vec<&str>> = BTreeMap::new();
    let roots: Vec<_> = steps
        .keys()
        .map(|key| (key.as_str(), resolve(steps, key)))
        .collect();
    for &(key, (root, cause)) in &roots {
        let behind = groups.entry((cause, order(root))).or_default();
        if key != root {
            behind.push(key);
        }
    }
    groups
        .into_iter()
        .map(|((cause, (_, _, root)), mut behind)| {
            behind.sort_by_key(|key| order(key));
            Group {
                cause,
                root: root.to_owned(),
                step: steps.get(root).cloned(),
                behind: behind.into_iter().map(str::to_owned).collect(),
            }
        })
        .collect()
}

/// The answer for one store.
#[derive(Debug, PartialEq, Eq)]
pub struct Why {
    pub written: Option<OffsetDateTime>,
    pub groups: Vec<Group>,
}

/// Read the steps beside the store at `path`, read only; a missing or
/// unusable database is an error, never rebuilt. Its diagnostic is
/// [`clean`]ed whole: SQLite's own messages can quote stored text.
pub fn read(path: &Path) -> Result<Why> {
    let stored = store::steps(path).map_err(|error| {
        let steps = store::steps_path(path);
        let hint = if std::fs::symlink_metadata(&steps).is_err() {
            "; fetch the pass's store artifact or run an applying pass"
        } else {
            ""
        };
        anyhow!(clean(&format!(
            "steps {}: {error:#}{hint}",
            steps.display()
        )))
    })?;
    Ok(Why {
        written: stored.written,
        groups: groups(&stored.steps),
    })
}

impl Why {
    fn written(&self) -> String {
        (self.written)
            .and_then(|at| at.format(&Rfc3339).ok())
            .unwrap_or_else(|| "unknown".into())
    }

    /// Stored strings are [`clean`]ed here too: JSON escapes only C0
    /// controls, and `--jq` prints a selected string raw.
    pub fn to_json(&self) -> Value {
        let groups: Vec<_> = (self.groups.iter())
            .map(|g| {
                let step = g.step.as_ref().map(|s| {
                    json!({
                        "head": clean(&s.head),
                        "action": clean(&s.action),
                        "reason": clean(&s.reason),
                        "ran": s.ran,
                        "waiting": s.waiting.as_str(),
                        "since": s.since.and_then(|at| at.format(&Rfc3339).ok()),
                        "operator": s.operator.as_deref().map(clean),
                        "blocked_by": s.blocked_by.as_deref().map(clean),
                    })
                });
                let behind: Vec<_> = g.behind.iter().map(|key| clean(key)).collect();
                json!({
                    "cause": g.cause.as_str(),
                    "root": clean(&g.root),
                    "step": step,
                    "behind": behind,
                })
            })
            .collect();
        json!({
            "schema": WHY_SCHEMA,
            "written": self.written.and_then(|at| at.format(&Rfc3339).ok()),
            "notice": NOTICE,
            "groups": groups,
        })
    }

    pub fn text(&self) -> String {
        let mut out = format!("steps recorded {}; {NOTICE}\n", self.written());
        if self.groups.is_empty() {
            out.push_str("no pull request steps recorded\n");
        }
        let mut cause = None;
        for group in &self.groups {
            if cause != Some(group.cause) {
                out.push_str(&format!("{}:\n", group.cause.title()));
                cause = Some(group.cause);
            }
            let root = clean(&group.root);
            match &group.step {
                Some(step) => out.push_str(&format!(
                    "  {root} {}: {}\n",
                    clean(&step.action),
                    clean(&step.reason)
                )),
                None => out.push_str(&format!("  {root}: no step stored\n")),
            }
            if !group.behind.is_empty() {
                let behind: Vec<_> = group.behind.iter().map(|key| clean(key)).collect();
                out.push_str(&format!("    behind it: {}\n", behind.join(", ")));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(waiting: Waiting, operator: Option<&str>, reason: &str, by: Option<&str>) -> Step {
        Step {
            head: "abc".into(),
            action: "wait".into(),
            reason: reason.into(),
            ran: false,
            waiting,
            since: None,
            operator: operator.map(Into::into),
            blocked_by: by.map(Into::into),
        }
    }

    fn cap(older: &str) -> Step {
        let reason = format!("open-pr-cap: land {older} first; overlapping paths");
        step(Waiting::Person, None, &reason, Some(older))
    }

    #[test]
    fn causes() {
        for (step, expected) in [
            (
                step(Waiting::Person, Some("needs-human"), "x", None),
                Cause::OperatorReview,
            ),
            (
                step(Waiting::Person, Some("approve"), "x", None),
                Cause::OperatorReview,
            ),
            (
                step(Waiting::Person, Some(PROMOTE_KIND), "x", None),
                Cause::Promotion,
            ),
            (
                step(
                    Waiting::Followed,
                    Some(crate::stop::SUPERVISOR_LABEL),
                    "x",
                    None,
                ),
                Cause::Other,
            ),
            (
                step(Waiting::Run, None, "fix round 1 is running", None),
                Cause::RunInFlight,
            ),
            (
                step(
                    Waiting::Person,
                    None,
                    "check build failed; not approved, so fix round 1 of 2",
                    None,
                ),
                Cause::FailingCheck,
            ),
            (
                step(
                    Waiting::Person,
                    None,
                    "review requested changes, check lint failed",
                    None,
                ),
                Cause::FailingCheck,
            ),
            (
                step(Waiting::Person, None, "recheck x failed", None),
                Cause::Other,
            ),
            (
                step(
                    Waiting::Unreviewed,
                    None,
                    "no approving review of the head yet",
                    None,
                ),
                Cause::Other,
            ),
            (
                step(Waiting::Queue, None, "ahead in the merge queue", None),
                Cause::Other,
            ),
        ] {
            assert_eq!(cause(&step), expected, "{step:?}");
        }
    }

    /// Chains resolve to their root: through several hops to an operator
    /// review, around a cycle to its first pull request, to a pull request
    /// the store has no step for, and no further than [`CHAIN_DEPTH`].
    #[test]
    fn chains() {
        let review = step(
            Waiting::Person,
            Some("needs-human"),
            "operator review pending",
            None,
        );
        let deep: Vec<(String, Step)> = (1..=CHAIN_DEPTH as u64 + 2)
            .map(|n| (format!("o/deep#{n}"), cap(&format!("o/deep#{}", n + 1))))
            .collect();
        type Case = (
            &'static str,
            Vec<(String, Step)>,
            &'static str,
            (&'static str, Cause),
        );
        let cases: Vec<Case> = vec![
            (
                "multi-hop to an operator review",
                vec![
                    ("o/r#3333".into(), review.clone()),
                    ("o/r#3340".into(), cap("o/r#3333")),
                    ("o/r#3350".into(), cap("o/r#3340")),
                    ("o/r#3360".into(), cap("o/r#3350")),
                ],
                "o/r#3360",
                ("o/r#3333", Cause::OperatorReview),
            ),
            (
                "cycle",
                vec![
                    ("o/r#9".into(), cap("o/r#10")),
                    ("o/r#10".into(), cap("o/r#11")),
                    ("o/r#11".into(), cap("o/r#10")),
                ],
                "o/r#9",
                ("o/r#10", Cause::Cycle),
            ),
            (
                "self cycle",
                vec![("o/r#4".into(), cap("o/r#4"))],
                "o/r#4",
                ("o/r#4", Cause::Cycle),
            ),
            (
                "dangling blocked_by",
                vec![("o/r#5".into(), cap("o/r#2"))],
                "o/r#5",
                ("o/r#2", Cause::Missing),
            ),
            ("too deep", deep, "o/deep#1", ("o/deep#65", Cause::TooDeep)),
        ];
        for (name, steps, start, (root, cause)) in cases {
            let steps: BTreeMap<_, _> = steps.into_iter().collect();
            assert_eq!(resolve(&steps, start), (root, cause), "{name}");
        }
    }

    /// A forged row's control characters cannot start a line of its own,
    /// in the text or in any string the JSON (and so `--jq`) carries.
    #[test]
    fn output_is_clean() {
        let reason = "x\n\u{1b}[2Koperator review:\n  o/r#1 wait: \u{202e}forged\u{9b}2K\u{7f}";
        let mut forged = step(Waiting::Person, Some("op\u{1b}"), reason, None);
        forged.head = "abc\u{2066}".into();
        let steps = [
            ("o/r#1\r".into(), forged),
            ("o/r#2\u{9b}".into(), cap("o/r#1\r")),
        ]
        .into();
        let why = Why {
            written: None,
            groups: groups(&steps),
        };
        assert_eq!(
            why.text(),
            format!(
                "steps recorded unknown; {NOTICE}\noperator review:\n  o/r#1 wait: x[2Koperator review:  o/r#1 wait: forged2K\n    behind it: o/r#2\n"
            )
        );
        let json = why.to_json();
        let group = &json["groups"][0];
        assert_eq!(group["root"], "o/r#1");
        assert_eq!(group["behind"], json!(["o/r#2"]));
        assert_eq!(group["step"]["head"], "abc");
        assert_eq!(group["step"]["operator"], "op");
        assert_eq!(
            group["step"]["reason"],
            "x[2Koperator review:  o/r#1 wait: forged2K"
        );
    }

    /// A planted schema object's name, which SQLite quotes in its error,
    /// reaches the diagnostic without its control characters.
    #[test]
    fn diagnostic_is_clean() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pass.db");
        let at = OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap();
        store::record_steps(&path, &store::Steps::default(), at).unwrap();
        let connection = rusqlite::Connection::open(store::steps_path(&path)).unwrap();
        connection
            .execute_batch(
                "PRAGMA writable_schema = ON;
                 INSERT INTO sqlite_schema VALUES
                   ('table', char(27) || '[2Kx', char(27) || '[2Kx', 0, 'forged');",
            )
            .unwrap();
        drop(connection);
        let error = format!("{:#}", read(&path).unwrap_err());
        assert!(error.contains("[2Kx"), "{error}");
        assert_eq!(error, clean(&error));
    }

    /// Every pull request lands in its root's group, the groups and the
    /// pull requests behind each in a stable order.
    #[test]
    fn grouped() {
        let steps: BTreeMap<String, Step> = [
            (
                "o/r#3333",
                step(Waiting::Person, Some("needs-human"), "review", None),
            ),
            ("o/r#3340", cap("o/r#3333")),
            ("o/r#10000", cap("o/r#3340")),
            ("o/r#900", cap("o/r#3333")),
            (
                "o/a#7",
                step(Waiting::Run, None, "fix round 1 is running", None),
            ),
            ("o/a#8", cap("o/a#2")),
        ]
        .into_iter()
        .map(|(key, step)| (key.to_owned(), step))
        .collect();
        let got: Vec<_> = groups(&steps)
            .into_iter()
            .map(|g| (g.cause, g.root, g.step.is_some(), g.behind))
            .collect();
        let behind = |keys: &[&str]| keys.iter().map(|k| (*k).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            got,
            [
                (
                    Cause::OperatorReview,
                    "o/r#3333".into(),
                    true,
                    behind(&["o/r#900", "o/r#3340", "o/r#10000"])
                ),
                (Cause::RunInFlight, "o/a#7".into(), true, behind(&[])),
                (Cause::Missing, "o/a#2".into(), false, behind(&["o/a#8"])),
            ]
        );
    }
}
