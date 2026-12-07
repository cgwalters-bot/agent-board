//! `agent.dispatchPassRules`: the executor's dispatches take the pool the
//! pass would and wait on the pass's holds, rather than running past them
//! on a scarce pool (agent-board#1170). Reads only: it takes no lease and
//! counts no shared WIP of its own; the pass's published snapshot is the
//! record of what it holds.
//!
//! The snapshot and usage live in a private repository and the executor's
//! log is public, so a refusal names only fixed text, a hold's kind, pool
//! names and counts: never a hold's reason or a read's error.
use super::{Choice, Policy, Request};
use crate::pass::{self, holds::HoldKind, mix};
use crate::supervise::{Api, Reads};
use anyhow::{Context, Result};
use serde_json::{Value, json};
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

/// An issue's boards and its Priority on each, as the pass reads its Status
/// for [`pass::board_item`].
const PRIORITY_QUERY: &str = r#"query($owner: String!, $name: String!, $number: Int!, $field: String!) {
  repository(owner: $owner, name: $name) { issue(number: $number) {
    projectItems(first: 20) {
      nodes {
        project { number owner { ... on Organization { login } ... on User { login } } }
        priority: fieldValueByName(name: $field) { ... on ProjectV2ItemFieldSingleSelectValue { name } }
      }
      totalCount
    }
  } }
}"#;

/// What one execute reads once: the pass's config, its verified hold
/// snapshot, if any, and its usage snapshot, if any.
pub(super) struct Rules {
    config: pass::Config,
    holds: Option<Value>,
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
        let holds = config
            .holds
            .as_ref()
            .and_then(|at| {
                crate::org_status::published_holds(
                    api,
                    (&at.repository, at.issue),
                    &config.bot,
                    now,
                )
                .ok()
            })
            .filter(|s| s["truncated"].as_u64() == Some(0) && s["holds"].is_array());
        let now = OffsetDateTime::from_unix_timestamp_nanos(i128::from(now) * 1_000_000)?;
        // From where the pass reads it; none holds every pool it paces.
        let usage = pass::paced_usage(&Reads(api), &config, now).ok().flatten();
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
        let Some(snapshot) = &self.holds else {
            return Some("held: no verified holds snapshot".into());
        };
        // A pass failure's fix goes past the open-PR cap, as the pass's
        // `harness-repair` bugs do. Only a dispatch preflight checks as pass
        // recovery: the agent may give its reason to any request.
        let past_cap = super::recovery_target(policy, r);
        for hold in self.entries(snapshot) {
            let named = |kinds: &[HoldKind]| {
                kinds
                    .iter()
                    .find(|k| hold["kind"].as_str() == Some(k.name()))
                    .copied()
            };
            let applies = if hold["item"].is_null() {
                named(PASS_HOLDS)
            } else {
                named(ITEM_HOLDS)
                    .filter(|k| self.on(hold, r) && !(past_cap && *k == HoldKind::OpenPrCap))
            };
            if let Some(kind) = applies {
                return Some(format!("held: {}", kind.name()));
            }
        }
        // The pass holds a start on a pool it paces without room before any
        // draw, even where another pool has room.
        if let Some(settings) = self.config.pool(&r.pool)
            && pass::room(self.usage.as_ref(), &r.pool, settings, self.now).is_err()
        {
            return Some(format!("held: pools ({})", r.pool));
        }
        let cap = self.config.open_pr_cap?;
        if r.kind != "implement" || past_cap {
            return None;
        }
        match pass::pressure::count(&Reads(api), &r.repository, &self.config.bot) {
            Ok(open) if open < cap => None,
            Ok(open) => Some(format!("held: open-pr-cap ({open}/{cap})")),
            Err(_) => Some("held: open-pr-cap (unreadable)".into()),
        }
    }

    /// The pool `r` starts on: its own, or a variant the pass's draw gives
    /// for the item's `issue` labels and its Priority on the pass's board,
    /// where `r`'s kind may start on it.
    pub(super) fn choose(
        &self,
        api: &dyn Api,
        policy: &Policy,
        r: &Request,
        issue: &Value,
    ) -> Choice {
        let labels: Option<Vec<String>> = issue["labels"].as_array().and_then(|ls| {
            ls.iter()
                .map(|l| l["name"].as_str().map(str::to_owned))
                .collect()
        });
        let requested = Choice {
            pool: r.pool.clone(),
            why: "requested".into(),
        };
        let Some(labels) = labels else {
            return requested;
        };
        let priority = self.priority(api, r);
        let pool = mix::sample(
            &self.config,
            self.usage.as_ref(),
            (priority.as_deref(), &labels),
            r.pool.clone(),
            self.now,
        );
        // The draw is held to the request's own pool authorization.
        match pool != r.pool && policy.allows(&r.kind, &pool) {
            true => Choice {
                pool,
                why: "mix".into(),
            },
            false => requested,
        }
    }

    /// `r`'s item's Priority on the pass's board, where every board it is
    /// on was read.
    fn priority(&self, api: &dyn Api, r: &Request) -> Option<String> {
        let board = self.config.github_board()?;
        let (owner, name) = r.repository.split_once('/')?;
        let variables = json!({"owner": owner, "name": name, "number": r.item,
            "field": board.priority_field});
        let data = api.graphql(PRIORITY_QUERY, variables).ok()?;
        let items = &data["repository"]["issue"]["projectItems"];
        let nodes = items["nodes"].as_array()?;
        if items["totalCount"].as_u64() != Some(nodes.len() as u64) {
            return None;
        }
        let item = pass::board_item(nodes, board)?;
        item.pointer("/priority/name")?.as_str().map(str::to_owned)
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
