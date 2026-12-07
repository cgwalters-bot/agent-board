//! Cheap discovery is only a hint; the standalone evaluator proves permission.
use super::*;

pub(crate) const QUERY: &str = r#"query PromoteAwaiting($owner: String!, $name: String!) {
  repository(owner: $owner, name: $name) {
    pullRequests(first: 100, states: OPEN, orderBy: {field: CREATED_AT, direction: ASC}) {
      pageInfo { hasNextPage }
      nodes {
        number headRefOid isDraft author { login }
        reviews(last: 100) {
          pageInfo { hasPreviousPage }
          nodes { state author { login } commit { oid } }
        }
        comments(last: 100) {
          pageInfo { hasPreviousPage }
          nodes { body author { login } }
        }
      }
    }
  }
}"#;

/// One bounded query per fork, no per-PR gate reads for ordinary waiting PRs.
/// Truncation is an error, not evidence of no candidates.
pub(crate) fn candidates(client: &impl Transport, config: &Config, repo: &str) -> Result<Vec<u64>> {
    validate_repository(repo)?;
    let (owner, name) = repo.split_once('/').context("invalid fork")?;
    let data = client.graphql(QUERY, serde_json::json!({"owner":owner,"name":name}))?;
    let pulls = &data["repository"]["pullRequests"];
    ensure!(
        pulls["pageInfo"]["hasNextPage"] == false,
        "promotion discovery truncated for {repo}"
    );
    let nodes = pulls["nodes"]
        .as_array()
        .context("missing promotion discovery")?;
    ensure!(nodes.len() <= PAGE_SIZE, "oversized promotion discovery");
    let mut selected = BTreeSet::new();
    let mut seen = BTreeSet::new();
    for pull in nodes {
        let number = pull["number"]
            .as_u64()
            .filter(|n| *n > 0)
            .context("invalid discovery number")?;
        ensure!(seen.insert(number), "duplicate discovery number");
        let author = pull["author"]["login"]
            .as_str()
            .context("missing discovery author")?;
        if !author.eq_ignore_ascii_case(&config.bot) {
            continue;
        }
        let head = pull["headRefOid"]
            .as_str()
            .filter(|h| oid(h))
            .context("invalid discovery head")?;
        let draft = pull["isDraft"]
            .as_bool()
            .context("missing discovery draft flag")?;
        let mut rows = Vec::new();
        for key in ["reviews", "comments"] {
            ensure!(
                pull[key]["pageInfo"]["hasPreviousPage"] == false,
                "promotion {repo}#{number} {key} discovery truncated"
            );
            let nodes = pull[key]["nodes"]
                .as_array()
                .context("missing discovery evidence")?;
            ensure!(nodes.len() <= PAGE_SIZE, "oversized discovery evidence");
            rows.push(nodes);
        }
        let operator = |v: &&Value| {
            v["author"]["login"]
                .as_str()
                .is_some_and(|a| a.eq_ignore_ascii_case(&config.operator))
        };
        let approval = config.promote.as_ref().is_some_and(|p| p.on_approval)
            && draft
            && rows[0]
                .iter()
                .filter(operator)
                .rev()
                .find(|r| r["state"] != "COMMENTED")
                .is_some_and(|r| r["state"] == "APPROVED" && r["commit"]["oid"] == head);
        let command = rows[1].iter().filter(operator).any(|c| {
            c["body"]
                .as_str()
                .is_some_and(|b| command_line(b).is_ok_and(|c| c.is_some()))
        });
        if approval || command {
            selected.insert(number);
        }
    }
    Ok(selected.into_iter().collect())
}

/// What the pass summary learns of one evaluated candidate besides its line.
#[derive(Debug, Default)]
pub(crate) struct Facts {
    /// For a hold, when the operator's approval of the draft head was proved.
    pub(crate) approved_at: Option<OffsetDateTime>,
    /// The view did not check an eligible draft's approval or a possible handoff.
    pub(crate) incomplete: bool,
    /// The preview's gates passed, leaving rebase, DCO rewrite or unverified
    /// bot-fork staging. This is not a verdict from publication itself.
    pub(crate) preparing: bool,
}

pub(crate) struct Awaiting<'a> {
    config: &'a Config,
    policies: Policies,
}

impl<'a> Awaiting<'a> {
    pub(crate) fn new(config: &'a Config) -> Self {
        Self {
            config,
            policies: Policies {
                defer_transport: config.retry_transport
                    || config.promote.as_ref().is_some_and(|p| p.retry_transport),
                ..Policies::default()
            },
        }
    }

    #[cfg(test)]
    pub(crate) fn reason(
        &mut self,
        client: &(impl Rest + Transport),
        repo: &str,
        number: u64,
        now: OffsetDateTime,
    ) -> Result<String> {
        self.observe(client, repo, number, now).0
    }

    /// The candidate's diagnostic and the facts used by the pass summary.
    /// The summary must not make reads of its own (including receipt lookups)
    /// or it can take budget from this candidate or later pass stages.
    pub(crate) fn observe(
        &mut self,
        client: &(impl Rest + Transport),
        repo: &str,
        number: u64,
        now: OffsetDateTime,
    ) -> (Result<String>, Facts) {
        let mut facts = Facts::default();
        let result = self
            .reason_impl(client, repo, number, now, &mut facts)
            .map_err(|e| {
                if e.is::<Held>() || e.is::<NotSelected>() {
                    e
                } else {
                    read_failure(e)
                }
            });
        if !result.as_ref().is_err_and(|e| e.is::<Held>()) {
            facts.approved_at = None;
        }
        (result, facts)
    }

    fn reason_impl(
        &mut self,
        client: &(impl Rest + Transport),
        repo: &str,
        number: u64,
        now: OffsetDateTime,
        facts: &mut Facts,
    ) -> Result<String> {
        let legacy = self
            .config
            .promote
            .as_ref()
            .context("promote configuration")?
            .forks
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(repo))
            .map(|(_, target)| target);
        let pull = get(client, &format!("repos/{repo}/pulls/{number}"))?;
        ensure!(pull["number"] == number, "promotion pull identity mismatch");
        hold!(!crate::mirror::is_mirror(&pull), "{}", crate::mirror::CAUSE);
        for path in [
            "/state",
            "/body",
            "/title",
            "/user/login",
            "/head/sha",
            "/head/ref",
            "/head/repo/full_name",
            "/head/repo/owner/login",
        ] {
            ensure!(
                pull.pointer(path).is_some_and(Value::is_string),
                "missing promotion pull field {path}"
            );
        }
        ensure!(pull["draft"].is_boolean(), "missing promotion draft flag");
        let metadata = get(client, &format!("repos/{repo}"))?;
        let target = super::target(&metadata, repo, legacy)?
            .context("repository lacks midstream metadata")?;
        let mut observed = DraftApproval::Unchecked;
        let evaluated = evaluate_noting(
            client,
            self.config,
            (repo, number),
            &pull,
            (
                observed_network(&metadata, &target.upstream)?,
                &target.upstream,
            ),
            now,
            Some(&mut observed),
        );
        match observed {
            DraftApproval::Unchecked => {
                facts.incomplete = pull["state"] == "open"
                    && pull["draft"] == true
                    && pull["user"]["login"]
                        .as_str()
                        .is_some_and(|login| login.eq_ignore_ascii_case(&self.config.bot))
                    && self.config.promote.as_ref().is_some_and(|p| p.on_approval);
            }
            DraftApproval::PublicationUnchecked => facts.incomplete = true,
            DraftApproval::Verified(at) => facts.approved_at = Some(at),
            DraftApproval::Absent => {}
        }
        let (command, _) = evaluated?;
        let (gate, permission) = assess(
            client,
            self.config,
            repo,
            &pull,
            &target,
            &command,
            &mut self.policies,
        )?;
        permission.map_err(GateFailure::into_error)?;
        match gate {
            Gates::Promoted(line) => {
                facts.incomplete = false;
                Ok(line)
            }
            Gates::Ready {
                signoffs,
                behind,
                fork_only,
                direct,
                ..
            } => {
                // Classify the existing preview holds, without adding any
                // publication checks that could change the view's outcome.
                facts.preparing = true;
                hold!(behind == 0, "needs publication rebase (behind_by={behind})");
                hold!(
                    direct,
                    "needs publication rebase (skipping {fork_only} fork commits)"
                );
                hold!(signoffs == 0, "DCO sign-off rewrite required");
                hold!(
                    !pull["head"]["repo"]["owner"]["login"]
                        .as_str()
                        .is_some_and(|o| o.eq_ignore_ascii_case(&self.config.bot)),
                    "bot-fork staging unverified"
                );
                Ok("ready to publish".into())
            }
        }
    }
}
