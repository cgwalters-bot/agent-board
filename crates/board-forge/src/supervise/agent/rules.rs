//! `agent.dispatchPassRules`: the executor's dispatches take the pool the
//! pass would and wait on the pass's holds, rather than running past them
//! on a scarce pool (agent-board#1170). Reads only: it takes no lease and
//! counts no shared WIP of its own; the pass's published snapshot is the
//! record of what it holds.
use super::{Choice, Policy, Request};
use crate::pass::{self, holds::HoldKind, mix};
use crate::supervise::Api;
use crate::supervise::health::{USAGE_MARKER, issue_comments, own_comments, usage_snapshot};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use time::OffsetDateTime;

/// The holds on an item that keep a dispatch off it: a run or pull request
/// already on it, or one the pass holds back by its open-PR cap or overlap.
const ITEM_HOLDS: &[HoldKind] = &[
    HoldKind::OpenPrCap,
    HoldKind::Overlap,
    HoldKind::InFlight,
    HoldKind::Dispatched,
    HoldKind::PrOpen,
];

/// The pass's holds of every new run.
const PASS_HOLDS: &[HoldKind] = &[HoldKind::Wip, HoldKind::Pools, HoldKind::Budget];

/// Pages of the usage issue's comments searched for the usage snapshot.
const USAGE_PAGES: usize = 3;

/// Pages of a repository's open pull requests counted against `openPrCap`,
/// as the pass counts them; more refuses rather than undercounts.
const OPEN_PR_PAGES: usize = 10;

/// What one execute reads once: the pass's config, its hold snapshot (or
/// why it could not be verified) and the usage snapshot, if any.
pub(super) struct Rules {
    config: pass::Config,
    holds: std::result::Result<Value, String>,
    usage: Option<Value>,
    now: OffsetDateTime,
}

impl Rules {
    /// `None` with the option off. A pass config that does not read refuses
    /// the batch; a snapshot that does not refuses each dispatch.
    pub(super) fn read(api: &dyn Api, policy: &Policy, now: i64) -> Result<Option<Self>> {
        let agent = policy.agent;
        if !agent.dispatch_pass_rules {
            return Ok(None);
        }
        let path = agent
            .pass_config
            .as_deref()
            .context("agent.dispatchPassRules needs agent.passConfig")?;
        let text = std::fs::read_to_string(path).with_context(|| format!("read {path}"))?;
        let config = pass::Config::parse(&text).with_context(|| path.to_owned())?;
        let holds = match &config.holds {
            Some(at) => crate::org_status::published_holds(
                api,
                (&at.repository, at.issue),
                &config.bot,
                now,
            )
            .and_then(|snapshot| {
                ensure!(
                    snapshot["truncated"].as_u64() == Some(0),
                    "holds snapshot is truncated"
                );
                ensure!(snapshot["holds"].is_array(), "holds snapshot has no holds");
                Ok(snapshot)
            })
            .map_err(|e| format!("{e:#}")),
            None => Err("the pass config publishes no holds".into()),
        };
        // Missing usage keeps the ordinary pool, as it does in the pass.
        let usage = policy.settings.usage.as_ref().and_then(|u| {
            let comments =
                issue_comments(api, &u.issue.repository, u.issue.issue, USAGE_PAGES).ok()?;
            own_comments(&comments, &u.bot)
                .into_iter()
                .filter_map(|c| c["body"].as_str())
                .find(|b| b.starts_with(USAGE_MARKER))
                .and_then(usage_snapshot)
        });
        let now = OffsetDateTime::from_unix_timestamp_nanos(i128::from(now) * 1_000_000)?;
        Ok(Some(Self {
            config,
            holds,
            usage,
            now,
        }))
    }

    /// Why `r` must not start, if it must not: its pool is a variant the
    /// pass samples, or the pass holds it.
    pub(super) fn refusal(&self, api: &dyn Api, policy: &Policy, r: &Request) -> Option<String> {
        if self.config.mix.contains_key(&r.pool) {
            return Some("Pool is a pass mix variant".into());
        }
        let snapshot = match &self.holds {
            Ok(snapshot) => snapshot,
            Err(error) => return Some(format!("held: no verified holds snapshot ({error})")),
        };
        // A pass failure's fix goes past the open-PR cap, as the pass's
        // `harness-repair` bugs do. Only a dispatch preflight checks as pass
        // recovery: the agent may give its reason to any request.
        let past_cap = super::recovery_target(policy, r);
        for hold in self.entries(snapshot) {
            let Some(kind) = hold["kind"].as_str() else {
                continue;
            };
            let named = |kinds: &[HoldKind]| kinds.iter().any(|k| k.name() == kind);
            let applies = if hold["item"].is_null() {
                named(PASS_HOLDS)
            } else {
                self.on(hold, r)
                    && named(ITEM_HOLDS)
                    && !(past_cap && kind == HoldKind::OpenPrCap.name())
            };
            if applies {
                let reason = hold["reason"].as_str().unwrap_or_default();
                return Some(format!("held: {kind}: {reason}"));
            }
        }
        let cap = self.config.open_pr_cap?;
        if r.kind != "implement" || past_cap {
            return None;
        }
        match open_bot_pulls(api, &r.repository, &self.config.bot) {
            Ok(open) if open < cap => None,
            Ok(open) => Some(format!("held: open-pr-cap ({open}/{cap})")),
            Err(error) => Some(format!("held: open-pr-cap: {error:#}")),
        }
    }

    /// The pool `r` starts on: its own, or a variant the pass's draw gives
    /// for the item's `issue` labels and its board Priority in the snapshot,
    /// where the pools file has it.
    pub(super) fn choose(&self, policy: &Policy, r: &Request, issue: &Value) -> Choice {
        let labels: Option<Vec<String>> = issue["labels"].as_array().and_then(|ls| {
            ls.iter()
                .map(|l| l["name"].as_str().map(str::to_owned))
                .collect()
        });
        let priority = self.holds.as_ref().ok().and_then(|snapshot| {
            self.entries(snapshot)
                .filter(|h| self.on(h, r))
                .find_map(|h| h["priority"].as_str())
        });
        let requested = Choice {
            pool: r.pool.clone(),
            why: "requested".into(),
        };
        let Some(labels) = labels else {
            return requested;
        };
        match mix::sample(
            &self.config,
            self.usage.as_ref(),
            (priority, &labels),
            r.pool.clone(),
            self.now,
        ) {
            (pool, Some(condition)) if policy.pools.contains(&pool) => Choice {
                pool,
                why: format!("mix: {condition}"),
            },
            _ => requested,
        }
    }

    fn entries<'a>(&self, snapshot: &'a Value) -> impl Iterator<Item = &'a Value> {
        snapshot["holds"].as_array().into_iter().flatten()
    }

    /// Whether `hold` is on `r`'s item.
    fn on(&self, hold: &Value, r: &Request) -> bool {
        hold["item"]
            .as_str()
            .is_some_and(|i| i.eq_ignore_ascii_case(&format!("{}#{}", r.repository, r.item)))
    }
}

/// `bot`'s open pull requests in `repo`, read in full.
fn open_bot_pulls(api: &dyn Api, repo: &str, bot: &str) -> Result<usize> {
    let mut open = vec![];
    for page in 1..=OPEN_PR_PAGES {
        let pulls = api.get(&format!(
            "/repos/{repo}/pulls?state=open&per_page=100&page={page}"
        ))?;
        let pulls = pulls.as_array().context("open PRs are not an array")?;
        open.extend(pulls.iter().cloned());
        if pulls.len() < 100 {
            return pass::pressure::census(&open, bot);
        }
    }
    anyhow::bail!("open PR count exceeds {OPEN_PR_PAGES} pages")
}
