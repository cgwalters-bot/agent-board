//! A fix run's structured recommendation (agent-board#1189), in the format
//! tracker#1898's fix profile writes into its one `add_comment` when it
//! leaves a blocker, beside the reasoned `noop` or `missing_data` a run that
//! pushes nothing must also send. [`PollPolicy::fix_recommendations`] reads
//! it only from the checked report of the exact completed run the stop is
//! about ([`Pass::empty_fix_reason`]), never from a comment on the pull
//! request: the bot's login is no provenance. The comment must carry the
//! profile's banner, which the wrapper's advisory check also requires, and
//! name the pull request and the head that run left unchanged. It is quoted
//! as advisory text in the stop's one post and grants nothing: no rewrite,
//! split, close, rebase, bounds change or operator question follows from it.
use anyhow::{Result, bail, ensure};
use serde::Deserialize;
use serde_json::{Map, Value};

/// The producer's schema.
pub const RECOMMENDATION_SCHEMA: &str = "agent-board/recommendation/v1";

/// The info string of the fenced block that carries it.
const FENCE: &str = "```agent-board-recommendation";

/// The fix profile's first line of the comment, followed by a blank line.
pub const BANNER: &str = "Fix run report:";

/// Where the stop's quote of a recommendation starts, after the run's
/// reason. A run's excerpt escapes its colons, so it cannot forge this; it
/// has no backtick or angle bracket, which the supervisor's reader refuses.
pub const RECOMMENDS: &str = " Recommends (advisory): ";

/// The actions the producer may choose, of which exactly one.
pub const RECOMMENDATION_ACTIONS: &[&str] = &[
    "narrow_text",
    "split",
    "close_superseded",
    "rebase",
    "needs_permission",
    "operator_question",
];

/// The longest reason accepted: one plain sentence, not a report. The stop
/// quotes an excerpt within its own bound.
pub const RECOMMENDATION_REASON_BYTES: usize = 500;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Recommendation {
    schema: String,
    pr: u64,
    head: String,
    action: String,
    reason: String,
    // Required, and never quoted: no action is taken on it yet.
    #[serde(rename = "detail")]
    _detail: Map<String, Value>,
}

/// An accepted recommendation, for the stop to quote.
#[derive(Debug, PartialEq)]
pub struct Advisory {
    /// One of [`RECOMMENDATION_ACTIONS`], so the poll's own text.
    pub action: &'static str,
    /// The run's sentence, still to be excerpted.
    pub reason: String,
}

/// The one recommendation in `body`, a checked `add_comment`'s, if it names
/// pull request `pr` at `head`. An error says why it was refused.
pub fn advisory(body: &str, pr: u64, head: &str) -> Result<Advisory> {
    let mut lines = body.lines();
    ensure!(
        lines.next() == Some(BANNER) && lines.next() == Some(""),
        "recommendation comment does not start with the fix report banner"
    );
    let mut blocks = body
        .lines()
        .enumerate()
        .filter(|(_, line)| line.trim_end() == FENCE);
    let Some((start, _)) = blocks.next() else {
        bail!("no recommendation block");
    };
    ensure!(
        blocks.next().is_none(),
        "more than one recommendation block"
    );
    let mut json = String::new();
    let mut closed = false;
    for line in body.lines().skip(start + 1) {
        if line.trim_end() == "```" {
            closed = true;
            break;
        }
        json.push_str(line);
        json.push('\n');
    }
    ensure!(closed, "unclosed recommendation block");
    // Serde's message may quote the agent's keys; the pass log gets none.
    let Ok(r) = serde_json::from_str::<Recommendation>(&json) else {
        bail!("recommendation is not the schema's JSON object");
    };
    ensure!(
        r.schema == RECOMMENDATION_SCHEMA,
        "recommendation schema is not {RECOMMENDATION_SCHEMA}"
    );
    ensure!(r.pr == pr, "recommendation names another pull request");
    ensure!(r.head == head, "recommendation names another head");
    let Some(action) = RECOMMENDATION_ACTIONS
        .iter()
        .find(|action| **action == r.action)
    else {
        bail!(
            "recommendation action is not one of {}",
            RECOMMENDATION_ACTIONS.join(", ")
        );
    };
    let reason = r.reason.trim();
    ensure!(!reason.is_empty(), "recommendation has no reason");
    ensure!(
        reason.len() <= RECOMMENDATION_REASON_BYTES,
        "recommendation reason exceeds {RECOMMENDATION_REASON_BYTES} bytes"
    );
    Ok(Advisory {
        action,
        reason: reason.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const HEAD: &str = "488f45ebacd03a8bc88dceb3d703a5322850ce77";

    fn block(value: &Value) -> String {
        format!(
            "{BANNER}\n\nThe description claims more than the patch.\n\n{FENCE}\n{value}\n```\n"
        )
    }

    #[test]
    fn only_one_well_formed_recommendation_for_the_pull_request_and_head() {
        let good = json!({"schema":RECOMMENDATION_SCHEMA,"pr":470,"head":HEAD,"action":"narrow_text",
            "reason":"The PR description claims work this patch no longer does.","detail":{}});
        let with = |key: &str, value: Value| {
            let mut v = good.clone();
            v[key] = value;
            block(&v)
        };
        let without = |key: &str| {
            let mut v = good.clone();
            v.as_object_mut().unwrap().remove(key);
            block(&v)
        };
        let reason = "The PR description claims work this patch no longer does.";
        for (case, body, expected) in [
            ("the producer's format", block(&good), Ok(reason)),
            (
                "action-specific detail",
                with("detail", json!({"into": 2})),
                Ok(reason),
            ),
            (
                "no banner",
                block(&good).replacen(&format!("{BANNER}\n\n"), "", 1),
                Err("does not start with the fix report banner"),
            ),
            (
                "a banner without its blank line",
                block(&good).replacen("\n\n", "\n", 1),
                Err("does not start with the fix report banner"),
            ),
            (
                "a banner after other text",
                format!("Hello.\n{}", block(&good)),
                Err("does not start with the fix report banner"),
            ),
            (
                "no block",
                format!("{BANNER}\n\nJust prose."),
                Err("no recommendation block"),
            ),
            (
                "two blocks",
                format!("{}{}", block(&good), block(&good)),
                Err("more than one recommendation block"),
            ),
            (
                "unclosed",
                format!("{BANNER}\n\n{FENCE}\n{good}\n"),
                Err("unclosed recommendation block"),
            ),
            (
                "not JSON",
                block(&json!("x")),
                Err("not the schema's JSON object"),
            ),
            (
                "unknown field",
                with("extra", json!(1)),
                Err("not the schema's JSON object"),
            ),
            // Nothing of the agent's text reaches the pass log's error line.
            (
                "a key with a line break",
                with("x\nforged: line", json!(1)),
                Err("not the schema's JSON object"),
            ),
            (
                "missing detail",
                without("detail"),
                Err("not the schema's JSON object"),
            ),
            (
                "null detail",
                with("detail", Value::Null),
                Err("not the schema's JSON object"),
            ),
            (
                "another schema",
                with("schema", json!("agent-board/recommendation/v2")),
                Err("recommendation schema is not"),
            ),
            (
                "another pull request",
                with("pr", json!(469)),
                Err("another pull request"),
            ),
            (
                "a stale head",
                with("head", json!("a".repeat(40))),
                Err("another head"),
            ),
            (
                "an unknown action",
                with("action", json!("merge")),
                Err("action is not one of"),
            ),
            (
                "an empty reason",
                with("reason", json!(" ")),
                Err("no reason"),
            ),
            (
                "a long reason",
                with("reason", json!("x".repeat(RECOMMENDATION_REASON_BYTES + 1))),
                Err("reason exceeds"),
            ),
        ] {
            let got = advisory(&body, 470, HEAD).map_err(|e| format!("{e:#}"));
            match (got, expected) {
                (Ok(got), Ok(expected)) => assert_eq!(
                    got,
                    Advisory {
                        action: "narrow_text",
                        reason: expected.into()
                    },
                    "{case}"
                ),
                (Err(got), Err(expected)) => {
                    assert!(got.contains(expected), "{case}: {got}");
                    assert!(
                        !got.contains('\n') && !got.contains("forged"),
                        "{case}: {got}"
                    );
                }
                (got, expected) => panic!("{case}: {got:?}, expected {expected:?}"),
            }
        }
    }
}
