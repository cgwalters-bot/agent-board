//! CI repairs (agent-board#1173, docs/job-plans.md#ci-repair-claims): with
//! the pass's `ciRepair`, an implement plan marked `ci_repair` starts only
//! under its repository's one CI repair claim, so that concurrent passes and
//! reruns cannot open sibling repairs that each leave CI red on the causes
//! the others fix. The claim is the ref `refs/agent-board/ci-repairs/HEX`
//! in `dispatchRepo`, HEX the lowercase repository name in hexadecimal (a
//! name such as `.github` is no ref component), at a commit whose message
//! is the [`Claim`]. It is written as a lease is ([`lease::write`]): created
//! where GitHub refuses it if it exists, or moved by a fast forward from the
//! commit read, so of two starts that read the same claim at most one takes
//! it. The claim is taken at the dispatch's send ([`lease::Dispatch`]), and
//! a start that sent nothing gives it back.
//!
//! The claim is the incident. Taken, it names the repair's issue and holds
//! until [`CLAIM_SECONDS`] pass; once the bot's open pull request for that
//! issue is found, the claim is bound to it by number, and from then on it
//! holds exactly as long as that pull request is open, whatever its body
//! says later. A start of another issue's repair while it holds waits on it;
//! a start or rerun of the same issue retakes it unless its pull request is
//! open. Off by default. With `ciRepairRoute`, a bot's start held on another
//! issue's open repair pull request asks one triage run to route its cause
//! into that pull request as a `fix` plan ([`Scheduler::ci_repair_route`]).
//!
//! Keep the commit message readable by older releases, which reject unknown
//! fields. A named run lives in the filename of the commit's sole tree entry.
//! The same fast-forward update publishes the message and its metadata.
//! A branch match can find a pull request even after its body is edited. A
//! miss is not evidence for releasing a claim: configured publishers can use
//! other branches.
use super::*;

/// The claims' refs, under `refs/`.
pub const CI_REPAIR_REFS: &str = "agent-board/ci-repairs";
/// How long a claim not yet bound to a pull request can hold.
pub const CLAIM_SECONDS: i64 = 24 * 60 * 60;
/// Requests a start's claim may take past its other reads: the ref, its
/// commit, the open pull requests or the bound one, and writes for taking,
/// binding, or giving back the claim. Looking for a named run takes one tree
/// read per check; recording it takes a four-request write.
pub(super) const CI_REPAIR_REQUESTS: usize = 24;
/// Open pull requests read to find a claim's: a repository with more cannot
/// show that it has none, so its claim holds.
const OPEN_PULL_READS: u64 = 100;
pub(super) const RUN_MARKER: &str = "ci-repair-run-";

/// A claim commit's message.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Claim {
    /// The repository whose CI is repaired, `OWNER/REPO`.
    pub repo: String,
    /// The repair's issue in `repo`.
    pub item: u64,
    /// The repair's pull request in `repo`, once found.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull: Option<u64>,
    pub taken_at: String,
    pub expires_at: String,
}

/// A repository's claim ref as read: its name under `refs/`, its commit
/// where it exists, and its claim where that commit is one of the
/// repository's. A commit that is no claim holds nothing.
pub struct Found {
    pub name: String,
    sha: Option<String>,
    tree: Option<String>,
    pub claim: Option<Claim>,
}

/// A claim taken for a dispatch, pinned to the exact ref generation.
#[derive(Debug)]
pub(super) struct Taken {
    claim: Claim,
    sha: String,
}

/// What a repository's claim says of a start of a CI repair there.
#[derive(Debug, PartialEq)]
pub enum Admission {
    /// Free, or the start's own issue's with no open pull request.
    Free,
    /// Another repair holds it, or the issue's own pull request is open:
    /// why; where the claim's pull request was just found, the claim bound
    /// to it; and where that open pull request is another issue's repair,
    /// its number, which a later cause may be routed into
    /// ([`Config::ci_repair_route`]).
    Held(String, Option<Claim>, Option<u64>),
}

/// The claim ref of `repo`, under `refs/`.
pub fn ref_name(repo: &str) -> String {
    let hex: String = (repo.to_ascii_lowercase().bytes())
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("{CI_REPAIR_REFS}/{hex}")
}

/// `repo`'s claim ref in `dispatchRepo`.
pub fn read(client: &impl Rest, config: &Config, repo: &str) -> Result<Found> {
    let name = ref_name(repo);
    let dispatch = &config.dispatch_repo;
    let response = client.get(&format!("{API_ROOT}repos/{dispatch}/git/ref/{name}"), None)?;
    if response.status == 404 {
        return Ok(Found {
            name,
            sha: None,
            tree: None,
            claim: None,
        });
    }
    ensure!(
        response.status == 200,
        "reading the CI repair claim of {repo}: GitHub HTTP status {}",
        response.status
    );
    let sha = text(&response.body, "/object/sha");
    ensure!(!sha.is_empty(), "CI repair claim {name} has no commit");
    let url = format!("{API_ROOT}repos/{dispatch}/git/commits/{sha}");
    let commit = client.get(&url, None)?;
    ensure!(
        commit.status == 200,
        "reading CI repair claim {name}: GitHub HTTP status {}",
        commit.status
    );
    let claim = serde_json::from_str::<Claim>(text(&commit.body, "/message"))
        .ok()
        .filter(|c| c.repo.eq_ignore_ascii_case(repo));
    Ok(Found {
        name,
        sha: Some(sha.to_owned()),
        tree: commit
            .body
            .pointer("/tree/sha")
            .and_then(Value::as_str)
            .map(str::to_owned),
        claim,
    })
}

/// Unreadable or unrecognized metadata does not establish a named run.
fn named_run(client: &impl Rest, config: &Config, tree: &str) -> Option<u64> {
    if tree.is_empty() {
        return None;
    }
    let url = format!("{API_ROOT}repos/{}/git/trees/{tree}", config.dispatch_repo);
    let response = client.get(&url, None).ok()?;
    if response.status != 200 || response.body["truncated"] != false {
        return None;
    }
    let [entry] = response.body["tree"].as_array()?.as_slice() else {
        return None;
    };
    if entry["type"] != "blob" || entry["mode"] != "100644" {
        return None;
    }
    let id = entry["path"].as_str()?.strip_prefix(RUN_MARKER)?;
    id.parse::<u64>()
        .ok()
        .filter(|run| *run > 0 && run.to_string() == id)
}

/// Prefer the named run's publication branch to issue links in the body.
/// A list that may be incomplete is an error.
fn repair_pull(
    client: &impl Rest,
    repo: &str,
    item: u64,
    run: Option<u64>,
    bot: &str,
) -> Result<Option<u64>> {
    let url = format!("{API_ROOT}repos/{repo}/pulls?state=open&per_page={OPEN_PULL_READS}");
    let response = client.get(&url, None)?;
    ensure!(
        response.status == 200,
        "listing the open pull requests of {repo}: GitHub HTTP status {}",
        response.status
    );
    let list = (response.body.as_array()).context("open pull requests are not a list")?;
    ensure!(
        response.link.as_deref().and_then(next_link).is_none(),
        "{repo} has more than {OPEN_PULL_READS} open pull requests; its CI repair's cannot be found"
    );
    let branch = run.map(|run| format!("{IMPLEMENT_BRANCH_PREFIX}{run}"));
    Ok(list
        .iter()
        .filter_map(|p| {
            let head = text(p, "/head/ref");
            if !text(p, "/user/login").eq_ignore_ascii_case(bot)
                || !head.starts_with(stack::STACK_BRANCH_PREFIX)
            {
                return None;
            }
            let exact = branch.as_deref() == Some(head);
            let body = text(p, "/body");
            if exact || stack::closes(body, repo, item) || stack::part_of(body, repo, item) {
                p["number"].as_u64().map(|number| (!exact, number))
            } else {
                None
            }
        })
        .min()
        .map(|(_, number)| number))
}

/// Whether pull request `pull` of `repo` is open.
fn pull_open(client: &impl Rest, repo: &str, pull: u64) -> Result<bool> {
    let response = client.get(&format!("{API_ROOT}repos/{repo}/pulls/{pull}"), None)?;
    ensure!(
        response.status == 200,
        "reading CI repair pull request {repo}#{pull}: GitHub HTTP status {}",
        response.status
    );
    Ok(response.body["state"] == "open")
}

/// What `found`, the claim of `item`'s repository, says at `now` of a start
/// of a CI repair of `item`. Reads, writes nothing.
pub fn check(
    client: &impl Rest,
    config: &Config,
    item: &ItemRef,
    found: &Found,
    now: OffsetDateTime,
) -> Result<Admission> {
    let Some(claim) = &found.claim else {
        return Ok(Admission::Free);
    };
    let repo = &item.repository;
    let holder = format!("{repo}#{}", claim.item);
    let (pull, bound) = match claim.pull {
        Some(pull) => (pull_open(client, repo, pull)?.then_some(pull), None),
        None => {
            let run = found
                .tree
                .as_deref()
                .and_then(|tree| named_run(client, config, tree));
            match repair_pull(client, repo, claim.item, run, &config.bot)? {
                Some(pull) => {
                    let bound = Claim {
                        pull: Some(pull),
                        ..claim.clone()
                    };
                    (Some(pull), Some(bound))
                }
                None => {
                    let lapsed =
                        at(&Value::from(claim.expires_at.as_str())).is_none_or(|e| e <= now);
                    if lapsed || claim.item == item.number {
                        return Ok(Admission::Free);
                    }
                    let why = format!(
                        "the CI repair of {holder}, claimed {}, has no pull request yet; its claim lapses {}",
                        claim.taken_at, claim.expires_at
                    );
                    return Ok(Admission::Held(why, None, None));
                }
            }
        }
    };
    Ok(match pull {
        // Its pull request closed: that incident is over.
        None => Admission::Free,
        Some(pull) => Admission::Held(
            format!("CI repair {repo}#{pull} of {holder} is open; later causes belong there"),
            bound,
            (claim.item != item.number).then_some(pull),
        ),
    })
}

/// Binds `found`'s claim to its pull request as `bound`: whether it did,
/// not where another write moved it first.
pub fn bind(client: &impl Rest, config: &Config, found: &Found, bound: &Claim) -> Result<bool> {
    let sha = (found.sha.as_deref()).context("an absent claim has no pull request to bind")?;
    let message = serde_json::to_string(bound)?;
    lease::write(
        client,
        &config.dispatch_repo,
        (&found.name, Some(sha)),
        &message,
    )
}

/// Takes the claim of `item`'s repository at `now` for a start of a CI
/// repair of `item`: the claim, or why there is none. A claim whose pull
/// request it finds is bound to it on the way; a lost race leaves that to
/// the next reader.
pub(super) fn claim(
    client: &impl Rest,
    config: &Config,
    item: &ItemRef,
    now: OffsetDateTime,
) -> Result<std::result::Result<Taken, String>> {
    let found = read(client, config, &item.repository)?;
    if let Admission::Held(why, bound, _) = check(client, config, item, &found, now)? {
        // The start waits either way; binding is the next reader's to retry.
        let failed = bound.and_then(|bound| bind(client, config, &found, &bound).err());
        return Ok(Err(match failed {
            Some(error) => format!("{why}; binding its claim failed: {error:#}"),
            None => why,
        }));
    }
    let claim = Claim {
        repo: item.repository.clone(),
        item: item.number,
        pull: None,
        taken_at: now.format(&Rfc3339)?,
        expires_at: (now + time::Duration::seconds(CLAIM_SECONDS)).format(&Rfc3339)?,
    };
    let message = serde_json::to_string(&claim)?;
    let at = (found.name.as_str(), found.sha.as_deref());
    match lease::write_commit(client, &config.dispatch_repo, at, &message, None)? {
        Some(sha) => Ok(Ok(Taken { claim, sha })),
        None => Ok(Err(format!(
            "another start took the CI repair claim of {} first",
            item.repository
        ))),
    }
}

/// Record a fresh dispatch's run if the original claim still holds. A lost
/// race leaves the claim's existing fallback intact.
pub(super) fn record_run(
    client: &impl Rest,
    config: &Config,
    taken: &Taken,
    run: u64,
) -> Result<()> {
    let message = serde_json::to_string(&taken.claim)?;
    lease::write_commit(
        client,
        &config.dispatch_repo,
        (&ref_name(&taken.claim.repo), Some(&taken.sha)),
        &message,
        Some(&format!("{RUN_MARKER}{run}")),
    )?;
    Ok(())
}

/// Gives back `claim`, taken by a start that sent nothing, saying `why`,
/// unless it moved since.
pub(super) fn unclaim(client: &impl Rest, config: &Config, taken: &Taken, why: &str) -> Result<()> {
    let found = read(client, config, &taken.claim.repo)?;
    if found.sha.as_deref() == Some(&taken.sha) {
        lease::write(
            client,
            &config.dispatch_repo,
            (&found.name, Some(&taken.sha)),
            why,
        )?;
    }
    Ok(())
}

impl<C: Rest + Transport> Scheduler<'_, C> {
    /// The hold of a start of `plan` on `dest` while its repository's claim
    /// says it waits ([`check`]), read before its recheck so that a preview
    /// holds it too; the dispatch's send takes the claim. An applying pass
    /// binds a claim whose pull request it finds, as one write step, and
    /// the hold says so. With the hold, another issue's open repair pull
    /// request that holds the claim, which a start may route its cause into
    /// ([`Self::ci_repair_route`]).
    pub(super) fn ci_repair_hold(
        &self,
        dest: &ItemRef,
        plan: &plan::JobPlan,
    ) -> Result<Option<(Hold, Option<u64>)>> {
        if !(self.config.ci_repair && plan.ci_repair) {
            return Ok(None);
        }
        let found = read(&self.client, self.config, &dest.repository)?;
        let Admission::Held(why, bound, open) =
            check(&self.client, self.config, dest, &found, self.now)?
        else {
            return Ok(None);
        };
        let Some(bound) = bound else {
            return Ok(Some((Hold::new(HoldKind::WaitingOn, why), open)));
        };
        let said = match self.caps.check(Kind::Write) {
            Some(held) => format!("{held}: its claim is not bound"),
            None if !self.apply => {
                self.caps.count(Kind::Write);
                "a preview does not bind its claim".to_owned()
            }
            None => {
                self.caps.count(Kind::Write);
                match bind(&self.client, self.config, &found, &bound) {
                    Ok(true) => "its claim is bound to it".to_owned(),
                    Ok(false) => "its claim moved before it was bound".to_owned(),
                    Err(error) => format!("binding its claim failed: {error:#}"),
                }
            }
        };
        let held = Hold::new(HoldKind::WaitingOn, format!("{why}; {said}"));
        Ok(Some((held, open)))
    }
}

#[cfg(test)]
pub(super) mod tests;
