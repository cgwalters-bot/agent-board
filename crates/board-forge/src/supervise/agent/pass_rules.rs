//! `agent.dispatchPassRules` (agent-board#1170): the executor's dispatches
//! keep to the pass's own rules. The agent's requests may be prompt-injected,
//! and without these rules it chose a sampled, scarce pool (`fable`) for
//! routine triage and started an implement the pass held at its open PR cap.
//! The rules come from the pass's config and from the holds and usage
//! snapshots it publishes where that config says, read once for each
//! execute. If they can't be read or verified, every dispatch is refused.
//! The only exception is a pass recovery ([`super::recovery_target`], which
//! preflight checks and reserves), since the pass that publishes them is
//! the one failing. The executor takes no lease and writes nothing more
//! than before.
use super::{Api, Policy, Request, judgment, millis};
use crate::pass::holds::HOLDS_MARKER;
use crate::supervise::health::{USAGE_MARKER, usage_snapshot, verified_holds};
use anyhow::{Context, Result};
use serde_json::Value;
use time::OffsetDateTime;

/// A held item's holds that the executor does not dispatch around.
const ITEM_HOLDS: &[&str] = &[
    "open-pr-cap",
    "overlap",
    "in-flight",
    "dispatched",
    "pr-open",
];
/// Holds on the whole pass, which then starts no run: at its WIP limit, or
/// out of pool room or budget.
const PASS_HOLDS: &[&str] = &["wip", "pools", "budget"];
/// The most of a hold's reason the log line quotes.
const MAX_REASON: usize = 200;
pub(super) const UNVERIFIED: &str = "held: the pass's config, holds or usage could not be verified";

/// The pass's config, and its published state or why it is unverified.
pub(super) struct Rules {
    config: crate::pass::Config,
    state: std::result::Result<State, String>,
    now: OffsetDateTime,
}

/// The pass's newest verified holds and its usage snapshot, if any.
struct State {
    holds: Vec<Value>,
    usage: Option<Value>,
}

/// Reads the rules. A config that does not read is an error, which refuses
/// the batch's dispatches; unverified state refuses all but pass repairs.
pub(super) fn read(api: &dyn Api, policy: &Policy, now: i64) -> Result<Rules> {
    let path = (policy.agent.pass_config.as_deref()).context("No agent.passConfig")?;
    let text = std::fs::read_to_string(path).with_context(|| format!("read {path}"))?;
    let config = crate::pass::Config::parse(&text).with_context(|| path.to_owned())?;
    let state = state(api, &config, now).map_err(|error| {
        // The issues may be private: their paths stay out of the log.
        eprintln!("supervise: the pass's state could not be verified: {error:#}");
        UNVERIFIED.to_owned()
    });
    let now = OffsetDateTime::from_unix_timestamp_nanos(i128::from(now) * 1_000_000)
        .context("The executor's time")?;
    Ok(Rules { config, state, now })
}

fn state(api: &dyn Api, config: &crate::pass::Config, now: i64) -> Result<State> {
    // The pass bot's comment bodies on an issue, newest edited last.
    let bodies = |repository: &str, issue: u64| -> Result<Vec<String>> {
        let mut own: Vec<Value> = judgment::paged(api, repository, issue, "comments")?
            .into_iter()
            .filter(|c| {
                c["user"]["login"]
                    .as_str()
                    .is_some_and(|l| l.eq_ignore_ascii_case(&config.bot))
            })
            .collect();
        own.sort_by_key(|c| millis(&c["updated_at"]));
        Ok(own
            .iter()
            .filter_map(|c| c["body"].as_str().map(str::to_owned))
            .collect())
    };
    let at = config
        .holds
        .as_ref()
        .context("No holds in the pass config")?;
    let held = bodies(&at.repository, at.issue)?;
    let held: Vec<&str> = held.iter().map(String::as_str).collect();
    let first = (held.iter().rev())
        .find(|b| b.starts_with(HOLDS_MARKER))
        .context("No holds snapshot")?;
    let snap = verified_holds(first, &held, now)?;
    let holds = (snap["holds"].as_array().cloned()).context("The holds snapshot has no holds")?;
    let usage = match &config.usage {
        Some(at) => (bodies(&at.repository, at.issue)?.iter())
            .rfind(|b| b.starts_with(USAGE_MARKER))
            .and_then(|b| usage_snapshot(b)),
        None => None,
    };
    Ok(State { holds, usage })
}

impl Rules {
    /// Refuses a dispatch the pass holds, naming the hold; otherwise picks
    /// its pool as the pass would.
    pub(super) fn admit(&self, r: &mut Request, policy: &Policy) -> Result<(), String> {
        if self.config.mix.contains_key(&r.pool) {
            return Err("Pool is a pass mix variant".into());
        }
        if super::recovery_target(policy, r) {
            r.chosen = Some("requested");
            return Ok(());
        }
        let state = self.state.as_ref().map_err(Clone::clone)?;
        let item = format!("{}#{}", r.repository, r.item);
        let on_item = |h: &&Value| {
            h["item"]
                .as_str()
                .is_some_and(|i| i.eq_ignore_ascii_case(&item))
        };
        for hold in &state.holds {
            let kind = hold["kind"].as_str().unwrap_or_default();
            let held = if hold["item"].is_null() {
                PASS_HOLDS.contains(&kind)
            } else {
                on_item(&hold) && ITEM_HOLDS.contains(&kind)
            };
            if held {
                return Err(format!("held: {kind}: {}", reason(hold)));
            }
        }
        // The board's Priority, which the pass publishes on a held item.
        let priority = (state.holds.iter().filter(on_item)).find_map(|h| h["priority"].as_str());
        let (pool, sampled) = crate::pass::mix::supervised(
            &self.config,
            state.usage.as_ref(),
            (priority, &r.labels),
            &r.pool,
            self.now,
        )?;
        // A variant the dispatch workflow's pools file lacks could not run.
        if sampled && policy.pools.contains(&pool) {
            r.pool = pool;
            r.chosen = Some("mix");
        } else {
            r.chosen = Some("requested");
        }
        Ok(())
    }
}

/// The pass's reason, on one line and bounded: the log counts its lines.
fn reason(hold: &Value) -> String {
    let text = hold["reason"].as_str().unwrap_or_default();
    (text.chars().take(MAX_REASON))
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}
