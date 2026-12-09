//! Shared promotion configuration and read-only pass visibility.
use super::*;
use crate::github::{Backoff, ReadTransportExhausted};

const MAX_BOT_AUTHOR_EMAILS: usize = 16;

/// `promote` in the configuration ([`Config::promote`]): which of our forks
/// send command-authorized pull requests to which upstream, and as whom. Configuration,
/// never a pull request's body, which anyone can edit, says where one goes.
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Promote {
    /// Permit standalone publication with --apply. Off by default so existing
    /// preview callers cannot unexpectedly publish to an upstream repository.
    #[serde(default)]
    pub publish: bool,

    /// Accept drafts as candidates, as a midstream's pull requests stay drafts,
    /// and on a draft the operator's approving review of the current head,
    /// submitted after its push, as the trigger. Off by default; `/promote`
    /// still triggers.
    #[serde(default)]
    pub on_approval: bool,

    /// Retry transient transport errors while the pass evaluates a candidate.
    /// If still unreadable, defer that candidate without failing the pass.
    #[serde(default)]
    pub retry_transport: bool,

    /// Once a fork pull request's publication is verified and its upstream
    /// pull request open, stage 2 records the hand-over in the fork pull
    /// request's receipt, says so on its source issue, and leaves upstream
    /// fixes to the bot's own upstream pull request's rounds
    /// (agent-board#1205): the one approval that published it is the only
    /// gate. The fork pull request stays open. Off by default; needs `publish`.
    #[serde(default)]
    pub follow_upstream: bool,

    /// When the fork base moved after the approved head was pushed, keep the
    /// approved cut and carry the approval only if those commits, rebased onto
    /// the upstream base they go out on, keep their verbatim patch-ids
    /// (agent-board#1345);
    /// a conflict or a changed patch still asks for a new head. Off by default.
    #[serde(default)]
    pub carry_rebased_approval: bool,

    /// Exact former Git author emails for replay and sign-off of commits with
    /// no mapped author and an expected bot committer. Empty leaves this exception off.
    #[serde(default)]
    pub bot_author_emails: Vec<String>,

    /// Legacy scope/base hints, accepted for one release. GitHub fork parent,
    /// origin=fork and bot-midstream metadata are required before use.
    #[serde(default)]
    pub forks: BTreeMap<String, Fork>,
    /// The operator's `Signed-off-by` and committer identity; required with
    /// `forks`, as a person's identity has no default.
    pub signoff: Option<Signoff>,
    /// Where contribution-policy records are read, from its default branch
    /// only; required with `forks`.
    pub policy_repository: Option<String>,
    /// The directory of the records in it; None: its top level.
    pub policy_path: Option<String>,
}

// Preserve the original holds/v1 hash input. Retry behavior changes neither
// the scope nor the meaning of a hold.
impl std::fmt::Debug for Promote {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Promote")
            .field("publish", &self.publish)
            .field("on_approval", &self.on_approval)
            .field("follow_upstream", &self.follow_upstream)
            .field("bot_author_emails", &self.bot_author_emails)
            .field("forks", &self.forks)
            .field("signoff", &self.signoff)
            .field("policy_repository", &self.policy_repository)
            .field("policy_path", &self.policy_path)
            .finish()
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fork {
    pub upstream: String,
    pub base: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Signoff {
    pub name: String,
    pub email: String,
}

impl Promote {
    pub(super) fn check(&self, config: &Config) -> Result<()> {
        // Keep the per-commit scan and the scope of this exception small.
        ensure!(
            self.bot_author_emails.len() <= MAX_BOT_AUTHOR_EMAILS,
            "promote botAuthorEmails allows at most {MAX_BOT_AUTHOR_EMAILS} entries"
        );
        ensure!(
            self.bot_author_emails.iter().all(|e| !e.trim().is_empty()),
            "promote botAuthorEmails entries must not be blank"
        );
        // A different topic would let metadata-only promotion forks evade
        // stage 2's no-merge admission while ordinary follow can still write.
        ensure!(
            config
                .midstream
                .as_ref()
                .is_none_or(|m| m.topic == "bot-midstream"),
            "promotion requires midstream.topic=bot-midstream to preserve no-merge protection"
        );
        // Without publication the poll reads no upstream CI or receipt,
        // so the switch would silently do nothing.
        ensure!(
            !self.follow_upstream || self.publish,
            "promote followUpstream needs promote publish"
        );
        let mut seen = BTreeSet::new();
        for (fork, to) in &self.forks {
            validate_repository(fork).context("promote forks")?;
            // GitHub names are case-insensitive: one fork, one destination.
            ensure!(
                seen.insert(fork.to_ascii_lowercase()),
                "promote forks names {fork} twice"
            );
            validate_repository(&to.upstream)
                .with_context(|| format!("promote forks {fork} upstream"))?;
            ensure!(
                !fork.eq_ignore_ascii_case(&to.upstream),
                "promote fork {fork} is its own upstream"
            );
            ensure!(
                !to.base.trim().is_empty(),
                "promote forks {fork} base is empty"
            );
            // A midstream's main moves only by sync from its upstream: stage 2
            // must not merge or rebase its pull requests.
            ensure!(
                !config.follow.iter().any(|r| r.eq_ignore_ascii_case(fork))
                    || config.midstream_owns(fork),
                "promote fork {fork} is also in follow without midstream ownership; a fork's pull requests are promoted, never merged"
            );
        }
        if let Some(signoff) = &self.signoff {
            ensure!(
                !signoff.name.trim().is_empty() && !signoff.email.trim().is_empty(),
                "promote signoff name and email must not be empty"
            );
        }
        if let Some(policy) = &self.policy_repository {
            validate_repository(policy).context("promote policyRepository")?;
        }
        if !self.forks.is_empty() {
            ensure!(
                self.signoff.is_some(),
                "promote signoff is required with forks: the operator's Signed-off-by"
            );
            ensure!(
                self.policy_repository.is_some(),
                "promote policyRepository is required with forks: where contribution-policy records are read"
            );
        }
        Ok(())
    }
}

/// Refuses mutations even when the surrounding pass is applying. Every read
/// still uses its Budget; the reserve prevents diagnostics starving later work.
struct Reads<'a, 'b, C> {
    client: &'a Budget<'b, C>,
    retry_transport: bool,
    exhausted: Cell<bool>,
    failed: RefCell<Option<ReadError>>,
}

struct ReadError {
    transient: bool,
    detail: String,
}

impl<C> Reads<'_, '_, C> {
    fn can_read_at(&self, at: Instant) -> bool {
        let b = self.client.bounds;
        b.left.get() > WRITE_RESERVE + b.reserve.get().max(b.kept.get())
            && at <= b.admit_by
            && b.phase_deadline.get().is_none_or(|(by, _)| at < by)
    }

    fn read<T>(&self, mut request: impl FnMut() -> Result<T>) -> Result<T> {
        let bounds = self.client.bounds;
        let mut backoff =
            Backoff::new(Some(bounds.read_deadline())).with_transport(self.retry_transport);
        loop {
            if !self.can_read_at(bounds.now()) {
                self.exhausted.set(true);
                bail!("promotion read budget spent");
            }
            match request() {
                Ok(value) => return Ok(value),
                Err(error) => {
                    if self.retry_transport
                        && !self.can_read_at(bounds.now())
                        && error.is::<crate::github::TransientTransport>()
                        && !error.is::<ReadTransportExhausted>()
                    {
                        return self.observe(Err(error.context(ReadTransportExhausted)));
                    }
                    match backoff.transport(error, bounds.now()) {
                        Ok(wait) => std::thread::sleep(wait),
                        Err(error) => return self.observe(Err(error)),
                    }
                }
            }
        }
    }

    fn failed(&self, error: ReadError) {
        let mut failed = self.failed.borrow_mut();
        // A later transient failure must not hide an earlier hard failure.
        if !error.transient || failed.as_ref().is_none_or(|e| e.transient) {
            *failed = Some(error);
        }
    }

    fn observe<T>(&self, result: Result<T>) -> Result<T> {
        if let Err(e) = &result
            && !e.is::<crate::github::NotFound>()
        {
            if budget_spent(e) {
                self.exhausted.set(true);
            } else {
                self.failed(ReadError {
                    transient: e.is::<ReadTransportExhausted>(),
                    detail: format!("{e:#}"),
                });
            }
        }
        result
    }
}

impl<C: Rest> Rest for Reads<'_, '_, C> {
    fn get(&self, url: &str, validator: Option<(&str, &str)>) -> Result<RestResponse> {
        let response = self.read(|| self.client.get(url, validator))?;
        // 404 can mean a missing policy record or optional directory. Those
        // are gate facts, not transport failures.
        if response.status != 200 && response.status != 404 {
            self.failed(ReadError {
                transient: false,
                detail: format!("GET {url}: HTTP {}", response.status),
            });
        }
        Ok(response)
    }

    fn send(&self, _: &str, _: &str, _: &Value) -> Result<(u16, Value)> {
        bail!("promotion pass view is read-only")
    }
}

impl<C: Rest + Transport> Transport for Reads<'_, '_, C> {
    fn graphql(&self, query: &str, variables: Value) -> Result<Value> {
        ensure!(!is_mutation(query), "promotion pass view is read-only");
        self.read(|| self.client.graphql(query, variables.clone()))
    }
}

/// Stage 4b's held candidates for the summary line ([`Report::promote_holds`]),
/// so an approved draft that cannot promote is not only a log line.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Holds {
    /// Passed the preview's gates, with only a preparation caveat remaining
    /// in the view ([`crate::promote::awaiting::Facts`]).
    pub preparing: usize,
    /// Held by a refusing gate: replay, policy, needs-human and the like.
    pub refused: usize,
    /// The hold with the earliest proved draft approval, ties broken
    /// by repository and number, and how long ago that was.
    pub oldest: Option<(String, u64, time::Duration)>,
    /// Some fork or candidate was not evaluated, by budget or a failed
    /// read: the counts are a floor, not proof of no other holds.
    pub incomplete: bool,
}

impl Holds {
    pub(super) fn unevaluated(config: &Config) -> Option<Self> {
        (config.pull.is_none() && crate::promote::enabled(config)).then(|| Self {
            incomplete: true,
            ..Self::default()
        })
    }

    pub(super) fn note(
        &mut self,
        (repo, number): (&str, u64),
        facts: &crate::promote::awaiting::Facts,
        now: OffsetDateTime,
    ) {
        let Some(at) = facts.approved_at else {
            return;
        };
        if facts.preparing {
            self.preparing += 1;
        } else {
            self.refused += 1;
        }
        let age = now - at;
        let older = self.oldest.as_ref().is_none_or(|(r, n, a)| {
            (std::cmp::Reverse(age), repo, number) < (std::cmp::Reverse(*a), r.as_str(), *n)
        });
        if older {
            self.oldest = Some((repo.to_owned(), number, age));
        }
    }

    /// `, promote held 2 (publication prep 1, refused 1), oldest
    /// OWNER/REPO#N approved 3d04h ago`, or nothing where every candidate was
    /// evaluated and none is held.
    pub fn summary(&self) -> String {
        let held = self.preparing + self.refused;
        if held == 0 && !self.incomplete {
            return String::new();
        }
        let incomplete = if self.incomplete {
            "; evaluation incomplete"
        } else {
            ""
        };
        let oldest = self
            .oldest
            .as_ref()
            .map(|(repo, number, age)| {
                let seconds = age.whole_seconds().max(0);
                let age = if seconds < 86_400 {
                    crate::org_status::duration(seconds)
                } else {
                    format!("{}d{:02}h", seconds / 86_400, seconds % 86_400 / 3600)
                };
                format!(", oldest {repo}#{number} approved {age} ago")
            })
            .unwrap_or_default();
        format!(
            ", promote held {held} (publication prep {}, refused {}{incomplete}){oldest}",
            self.preparing, self.refused
        )
    }
}

impl<C: Rest + Transport> Scheduler<'_, C> {
    pub(super) fn promote(&mut self) {
        let (lines, failures, holds) = view(&self.client, self.config, self.now);
        if holds.as_ref().is_some_and(|holds| holds.incomplete)
            && let Some(why) = self.client.bounds.phase_expired()
        {
            self.line(format!("promote: visibility incomplete; {why}"));
        }
        self.report.promote_holds = holds;
        debug_assert_eq!(
            failures,
            lines
                .iter()
                .filter(|line| line.starts_with("promote error:"))
                .count()
        );
        for line in lines {
            if line.starts_with("promote error:") {
                self.report.failure(line);
            } else {
                self.line(line);
            }
        }
    }
}

/// The view's lines, its failures, and its holds where promotion is on.
pub(super) fn view<C: Rest + Transport>(
    client: &Budget<'_, C>,
    config: &Config,
    now: OffsetDateTime,
) -> (Vec<String>, usize, Option<Holds>) {
    let mut lines = Vec::new();
    let mut failures = 0;
    if !crate::promote::enabled(config) {
        return (vec!["promote: off".into()], 0, None);
    }
    let mut holds = Holds {
        incomplete: !config.deferred_midstreams.is_empty(),
        ..Holds::default()
    };
    let unknown = || Holds::unevaluated(config);
    let mut reads = Reads {
        client,
        retry_transport: false,
        exhausted: Cell::new(false),
        failed: RefCell::new(None),
    };
    let forks = match crate::promote::targets(&reads, config) {
        Ok(forks) => forks,
        Err(_) if reads.exhausted.get() => {
            let line = "promote: discovery incomplete (budget)".into();
            return (vec![line], 0, unknown());
        }
        Err(error) => {
            let line = format!("promote error: discovery: {error:#}");
            return (vec![line], 1, unknown());
        }
    };
    let mut candidates = Vec::new();
    {
        for repo in forks.keys() {
            match crate::promote::awaiting::candidates(&reads, config, repo) {
                Ok(numbers) => candidates.extend(numbers.into_iter().map(|n| (repo.as_str(), n))),
                Err(e) => {
                    if reads.exhausted.get() {
                        lines.push(format!(
                            "promote: discovery incomplete (budget); fork {repo} not evaluated"
                        ));
                        holds.incomplete = true;
                        break;
                    }
                    failures += 1;
                    holds.incomplete = true;
                    lines.push(format!("promote error: {repo}: {e:#}"));
                    reads.failed.borrow_mut().take();
                }
            }
        }
    }
    reads.retry_transport = config.promote.as_ref().is_some_and(|p| p.retry_transport);
    let mut evaluator = crate::promote::awaiting::Awaiting::new(config);
    for (i, (repo, number)) in candidates.iter().enumerate() {
        let (result, facts) = evaluator.observe(&reads, repo, *number, now);
        holds.incomplete |= facts.incomplete;
        if reads.exhausted.get() {
            lines.push(format!(
                "promote: {} candidate(s) not evaluated (budget)",
                candidates.len() - i
            ));
            holds.incomplete = true;
            break;
        }
        if result
            .as_ref()
            .err()
            .is_some_and(|e| e.is::<crate::promote::NotSelected>())
            && reads.failed.borrow().is_none()
        {
            continue;
        }
        let failed = reads.failed.borrow_mut().take().or_else(|| {
            result
                .as_ref()
                .err()
                .filter(|e| e.is::<crate::promote::ReadFailure>())
                .map(|e| ReadError {
                    transient: false,
                    detail: format!("{e:#}"),
                })
        });
        if let Some(ReadError { transient, detail }) = failed {
            holds.incomplete = true;
            if transient {
                lines.push(format!(
                    "promote skipped {repo}#{number}: {detail}; try next pass"
                ));
            } else {
                failures += 1;
                lines.push(format!("promote error: {repo}#{number}: {detail}"));
            }
        } else {
            holds.note((repo, *number), &facts, now);
            let reason = result.unwrap_or_else(|e| format!("{e:#}"));
            lines.push(format!("promote awaiting {repo}#{number}: {reason}"));
        }
    }
    (lines, failures, Some(holds))
}
