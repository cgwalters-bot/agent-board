//! `agent.dispatchPassRules` (agent-board#1170): the executor's dispatches
//! keep to the pass's own rules. The agent's requests may be prompt-injected,
//! and without these rules it chose a sampled, scarce pool (`fable`) for
//! routine triage and started an implement the pass held at its open PR cap.
//! The rules come from the pass's config and from the holds and usage
//! snapshots it publishes where that config says, read once for each
//! execute, each comment used checked as the bot's as it last edited it.
//! If they can't be read or verified, every dispatch is refused.
//! The only exception is a pass recovery ([`super::recovery_target`], which
//! preflight checks and reserves), since the pass that publishes them is
//! the one failing. The executor takes no lease and writes nothing more
//! than before.
use super::{Api, Policy, Request, judgment, millis};
use crate::pass::holds::{HOLDS_MARKER, PART_MARKER, assemble_from, published};
use crate::pass::needs::{EDITS_QUERY, bot_last_edited};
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
    let state = state(api, &config, now).map_err(|stage| {
        // A fixed stage only: the issues may be private, and stderr is as
        // public as the log, so no error chain or path is printed.
        eprintln!("supervise: the pass's state could not be verified: {stage}");
        UNVERIFIED.to_owned()
    });
    let now = OffsetDateTime::from_unix_timestamp_nanos(i128::from(now) * 1_000_000)
        .context("The executor's time")?;
    Ok(Rules { config, state, now })
}

/// The pass bot's comments on an issue, newest edited last.
fn own_comments(
    api: &dyn Api,
    bot: &str,
    repository: &str,
    issue: u64,
) -> Result<Vec<Value>, &'static str> {
    let comments = judgment::paged(api, repository, issue, "comments");
    let mut own: Vec<Value> = (comments.map_err(|_| "comments read")?.into_iter())
        .filter(|c| {
            c["user"]["login"]
                .as_str()
                .is_some_and(|l| l.eq_ignore_ascii_case(bot))
        })
        .collect();
    own.sort_by_key(|c| millis(&c["updated_at"]));
    Ok(own)
}

/// The holds snapshot, from its header comment and the parts it used, and
/// the usage snapshot where the pass config sets one, which must then be
/// there. Each comment used must be the bot's as it last edited it, as the
/// pass checks those it carries over: anyone who may edit the bot's
/// comments could otherwise veto dispatches or steer them onto a variant.
/// Errors are fixed stage names, for the public log.
fn state(api: &dyn Api, config: &crate::pass::Config, now: i64) -> Result<State, &'static str> {
    let body = |c: &Value| c["body"].as_str().unwrap_or_default().to_owned();
    let at = config.holds.as_ref().ok_or("no holds location")?;
    let held = own_comments(api, &config.bot, &at.repository, at.issue)?;
    let first = (held.iter().rev())
        .find(|c| body(c).starts_with(HOLDS_MARKER))
        .ok_or("no holds snapshot")?;
    let parts: Vec<&Value> = (held.iter())
        .filter(|c| body(c).starts_with(PART_MARKER))
        .collect();
    let bodies: Vec<String> = parts.iter().map(|c| body(c)).collect();
    let bodies: Vec<&str> = bodies.iter().map(String::as_str).collect();
    let (whole, used) = assemble_from(&body(first), &bodies).ok_or("holds parts")?;
    let snap = verified_holds(published(&whole), now).map_err(|_| "incomplete or stale holds")?;
    let holds = (snap["holds"].as_array().cloned()).ok_or("holds list")?;
    let mut checked: Vec<&Value> = vec![first];
    checked.extend(used.iter().map(|&n| parts[n]));
    let other;
    let usage = match &config.usage {
        Some(u) => {
            // One read where both snapshots share an issue.
            let comments = if (u.repository.as_str(), u.issue) == (at.repository.as_str(), at.issue)
            {
                &held
            } else {
                other = own_comments(api, &config.bot, &u.repository, u.issue)?;
                &other
            };
            let comment = (comments.iter().rev())
                .find(|c| body(c).starts_with(USAGE_MARKER))
                .ok_or("no usage snapshot")?;
            checked.push(comment);
            Some(usage_snapshot(&body(comment)).ok_or("usage snapshot")?)
        }
        None => None,
    };
    for comment in checked {
        let id = comment["node_id"].as_str().ok_or("comment node id")?;
        let edits = api.graphql(EDITS_QUERY, serde_json::json!({"id": id}));
        let node = edits.map_err(|_| "comment edits read")?;
        (bot_last_edited(&node["node"], &config.bot).then_some(())).ok_or("edited by another")?;
    }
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
            // The kind alone: the snapshot may be private and the log
            // public, and a reason can name other items or usage.
            if held {
                return Err(format!("held: {kind}"));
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
        // A variant the dispatch workflow's pools file lacks, or the kind's
        // `kindPools` excludes, could not run.
        if sampled && policy.allows(&r.kind, &pool) {
            r.pool = pool;
            r.chosen = Some("mix");
        } else {
            r.chosen = Some("requested");
        }
        Ok(())
    }
}
