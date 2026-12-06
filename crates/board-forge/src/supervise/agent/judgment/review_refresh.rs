use super::*;
use crate::poll::{self, review_refresh as refresh};

pub(super) fn prepare(
    api: &dyn Api,
    p: &Policy,
    (repo, item, head, run): (&str, u64, &str, u64),
    now: i64,
) -> Result<String> {
    let path = p
        .agent
        .pass_config
        .as_deref()
        .context("Fresh review needs agent.passConfig")?;
    let source = std::fs::read_to_string(path).context("Read fresh-review pass configuration")?;
    let pass = crate::pass::Config::parse(&source).context("Read fresh-review pass policy")?;
    let cfg = pass.poll(None);
    ensure!(
        cfg.bot == p.settings.bot
            && cfg.operator == p.settings.operator
            && pass.follow.iter().any(|r| r == repo),
        "Target is not followed by this supervisor's poll"
    );
    let (owner, name) = repo
        .split_once('/')
        .context("Invalid fresh-review repository")?;
    let query = if cfg.policy.stack_recovery {
        poll::STACK_PULL_QUERY
    } else {
        poll::PULL_QUERY
    };
    let data = api.graphql(query, json!({"owner": owner, "name": name, "number": item}))?;
    let pull = &data["repository"]["pullRequest"];
    if pull["number"].as_u64() != Some(item) || pull["headRefOid"] != head {
        return Err(Skipped("pull request or head changed").into());
    }
    let Some(comments) = refresh::whole_comments(pull) else {
        return Err(Skipped("incomplete fresh-review comment history").into());
    };
    if refresh::requested(&comments, &cfg.bot, head) {
        return Err(Skipped("a fresh review was already requested for this head").into());
    }
    let now = time::OffsetDateTime::from_unix_timestamp_nanos(i128::from(now) * 1_000_000)?;
    let Some((id, submitted)) =
        refresh::verdict(&cfg, repo, pull, now).filter(|(id, _)| *id == run)
    else {
        return Err(Skipped("pull request no longer has the eligible stale verdict").into());
    };
    let old = api.get(&format!("/repos/{repo}/actions/runs/{id}"))?;
    if !refresh::verified(&cfg, pull, &old)
        || !refresh::round_clear(&cfg, pull, &comments, |id| {
            let run = api.get(&format!("/repos/{}/actions/runs/{id}", cfg.dispatch_repo))?;
            Ok(run["id"].as_u64() == Some(id) && run["status"] == "completed")
        })?
    {
        return Err(
            Skipped("review provenance changed or a round or hold owns the pull request").into(),
        );
    }
    if !refresh::enabled(|gate| api.get(&format!("/repos/{repo}/actions/variables/{gate}")))? {
        return Err(Skipped("exact-head review dispatch is not enabled").into());
    }
    Ok(refresh::receipt(pull, id, submitted, &p.settings.footer))
}
