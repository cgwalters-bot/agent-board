//! The forge reads the poll makes and the state it keeps between passes.

use super::*;

/// What a decision's reason says of each failing check, around its name,
/// among its failures joined with `, `: the pass's epic focus reads it
/// back as a failing check.
pub(crate) const FAILED_CHECK: [&str; 2] = ["check ", " failed"];

/// Whether a step's `reason` names a failing check ([`FAILED_CHECK`]).
pub(crate) fn names_failed_check(reason: &str) -> bool {
    let [before, after] = FAILED_CHECK;
    (reason.split([',', ';']))
        .map(str::trim)
        .any(|part| part.starts_with(before) && part.ends_with(after))
}

/// `OWNER/REPO` as it may be put into an API path: anything else could point
/// a token-bearing request at another endpoint.
pub fn validate_repository(repo: &str) -> Result<()> {
    let valid = repo.split_once('/').is_some_and(|(owner, name)| {
        is_github_login(owner)
            && (1..=100).contains(&name.len())
            && name != "."
            && name != ".."
            && name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
    });
    ensure!(valid, "invalid repository {repo:?}: expected OWNER/REPO");
    Ok(())
}

/// What `--apply` adds to a pass: the steps are taken, not only printed.
pub struct Apply<'a, R> {
    /// Starts fix runs: the caller's token for `Config::dispatch_repo`. The
    /// bot's token (the pass's own client) does everything else.
    pub dispatcher: &'a R,
    /// The caller's workflow file in `Config::dispatch_repo` that runs a fix.
    pub workflow: String,
    /// Its `pool` input for each fix round in turn; none leaves its default.
    pub pools: Vec<String>,
    /// The ref the runs start from; none is [`DISPATCH_REF`].
    pub git_ref: Option<String>,
}

/// The pools a fix round takes in turn: `fixPools`, else `kindPools.fix`,
/// each tier as its pools.
pub(super) fn fix_pools(pools: &[String], config: &Config) -> Vec<String> {
    match pools.is_empty() {
        true => config.policy.kind_pool_choices("fix"),
        false => pace::expand(&config.policy.tiers, pools),
    }
}

/// A workflow file name, which goes into an API path with the dispatch token.
pub fn validate_workflow(name: &str) -> Result<()> {
    let valid = (1..=100).contains(&name.len())
        && (name.ends_with(".yml") || name.ends_with(".yaml"))
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c));
    ensure!(
        valid,
        "invalid workflow {name:?}: expected a file name such as dispatch.yml"
    );
    Ok(())
}

#[derive(Clone)]
pub struct RestResponse {
    pub status: u16,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    /// The raw `Link` header. A 304 may leave it out, which says nothing
    /// about the pages, so absent and present without `rel="next"` differ.
    pub link: Option<String>,
    pub body: Value,
}

/// Conditional GETs against the REST API. `validator` is a header name and value.
pub trait Rest {
    /// Local check before spending a request or preparing a dispatch. It
    /// cannot authorize a write; all its ordinary gates still apply.
    fn check_request_admission(&self) -> Result<()> {
        Ok(())
    }

    /// Before a write sent other than through this transport, such as a git
    /// push: whether it may be sent. Only a transport that fences writes,
    /// as the controller lease's does, refuses one.
    fn check_write_admission(&self) -> Result<()> {
        Ok(())
    }

    /// Requests this transport keeps of a budget for its own use, such as
    /// the controller lease's where it holds one.
    fn reserved_requests(&self) -> usize {
        0
    }

    /// Parsed expiry from this credential's first API response, never a token.
    fn token_expiration(&self) -> Option<OffsetDateTime> {
        None
    }

    /// Transport sends, including retries; none when the transport cannot count.
    fn network_requests(&self) -> Option<usize> {
        None
    }

    /// Opaque binding to the API host, representation and credential context.
    /// Implementations must never return the credential itself. A transport
    /// that opts into scoped caching must bind the live context check to the
    /// credential actually used by the ensuing GET (including retries). If it
    /// cannot prevent rotation between that check and the request, return None.
    fn cache_context(&self) -> Option<String> {
        None
    }

    /// Accounting context for subsequent run dispatches and reruns. This
    /// observes decisions only; it neither authorizes nor counts a start.
    fn start_kind(&self, _kind: &str) {}

    /// Optional pass-wide routing after the caller's eligibility checks.
    fn route_pool(&self, _rooms: Vec<(String, f64)>) -> Option<Result<String, String>> {
        None
    }

    /// Account for a previewed start; applying starts are observed at send.
    fn preview_pool_start(&self, _pool: &str) {}

    fn get(&self, url: &str, validator: Option<(&str, &str)>) -> Result<RestResponse>;
    /// A listing body the poll just revalidated with its own validator.
    fn revalidated_listing(&self, _url: &str, _body: &Value) {}

    /// Bypass every conditional cache, including a pass-wide wrapper. Claims
    /// need current pagination even when the first page's body is unchanged.
    fn get_fresh(&self, url: &str) -> Result<RestResponse> {
        self.get(url, None)
    }

    /// Evidence immediately before a write must not acquire a cached body in
    /// an enclosing transport, even when the caller supplied no validator.
    fn get_live(&self, url: &str) -> Result<RestResponse> {
        self.get(url, None)
    }
    /// A write, or a GET whose 404 is an answer; any status comes back,
    /// for the caller to judge.
    fn send(&self, method: &str, url: &str, body: &Value) -> Result<(u16, Value)>;

    /// Observe an attempted send, not a local refusal. Wrappers that enforce
    /// admission forward the observer only after their own checks pass.
    fn send_observed(
        &self,
        method: &str,
        url: &str,
        body: &Value,
        attempted: &dyn Fn(),
    ) -> Result<(u16, Value)> {
        attempted();
        self.send(method, url, body)
    }
    /// The bytes of a GET the API answers with a redirect off itself, such
    /// as an artifact's zip, at most `limit`; only the live client has it.
    fn download(&self, url: &str, _limit: u64) -> Result<Vec<u8>> {
        bail!("GET {url}: this client downloads nothing")
    }
    /// The requests the poll may still read before it reaches what the pass
    /// keeps for its later stages ([`crate::pass::AFTER_PULL_REQUESTS`]);
    /// none where nothing is kept.
    fn share_left(&self) -> Option<usize> {
        None
    }
    /// A step is under way from here (`true`) until it is done: its reads
    /// finish past the stage's share, as a claim already posted must reach
    /// its run, and run counts that bound `wip` must be whole.
    fn under_way(&self, _on: bool) {}
}

/// Which of a repository's pull requests one turn of the walk takes: the
/// share's cursor names a pull request, from which the walk goes on, and
/// those before it come last ([`walk`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Turn {
    All,
    Only(u64),
    From(u64),
    Before(u64),
}

impl Turn {
    pub(super) fn takes(self, number: u64) -> bool {
        match self {
            Turn::All => true,
            Turn::Only(n) => number == n,
            Turn::From(n) => number >= n,
            Turn::Before(n) => number < n,
        }
    }
}

/// An explicit GitHub PR (`--pull`) or thread (`--thread`) identity, not a
/// URL or an issue admission.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PullSelector {
    pub repository: String,
    pub number: u64,
}

impl std::str::FromStr for PullSelector {
    type Err = anyhow::Error;

    fn from_str(value: &str) -> Result<Self> {
        let (repository, number) = value.split_once('#').context("needs OWNER/REPO#N")?;
        validate_repository(repository)?;
        ensure!(
            !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()),
            "needs a positive number"
        );
        let number = number.parse::<u64>().context("number")?;
        ensure!(number > 0, "needs a positive number");
        Ok(Self {
            repository: repository.to_owned(),
            number,
        })
    }
}

/// `follow` in turns from `cursor`, where the last pass's share stopped
/// (`OWNER/REPO`, or `OWNER/REPO#N` for a pull request in it): from that
/// pull request on, then the repositories after it and those before it,
/// and last that repository's pull requests before it. Each pass's walk
/// takes up where the last one's stopped, however large one repository is.
pub(super) fn walk<'r>(
    follow: &BTreeSet<&'r String>,
    cursor: Option<&str>,
) -> Vec<(&'r String, Turn)> {
    let cursor = cursor.map(str::to_ascii_lowercase);
    let (at, number) = match cursor.as_deref().map(|c| c.split_once('#')) {
        Some(Some((repo, n))) => (Some(repo.to_owned()), n.parse().ok()),
        Some(None) => (cursor.clone(), None),
        None => (None, None),
    };
    let (mut before, mut after): (Vec<&String>, Vec<&String>) = follow
        .iter()
        .partition(|r| at.as_ref().is_some_and(|c| r.to_ascii_lowercase() < *c));
    before.sort_by_cached_key(|r| r.to_ascii_lowercase());
    after.sort_by_cached_key(|r| r.to_ascii_lowercase());
    let mut turns: Vec<(&String, Turn)> = Vec::new();
    let mut last = None;
    for repo in after.into_iter().chain(before) {
        match number {
            Some(n) if Some(repo.to_ascii_lowercase()) == at => {
                turns.push((repo, Turn::From(n)));
                last = Some((repo, Turn::Before(n)));
            }
            _ => turns.push((repo, Turn::All)),
        }
    }
    turns.extend(last);
    turns
}

/// Use the high bits of a golden-ratio Weyl sequence, rather than slot mod
/// count. A fixed stride through slots then sweeps the range even when the
/// stride and the count share a factor. Call only with a nonempty inventory.
pub(super) fn clock_start_index(now: OffsetDateTime, count: usize) -> usize {
    const GOLDEN_RATIO_STEP: u64 = 0x9e37_79b9_7f4a_7c15;
    let slot = now
        .unix_timestamp()
        .div_euclid(crate::pass::authored::SLOT_MINUTES * 60);
    let phase = (slot as u64).wrapping_mul(GOLDEN_RATIO_STEP);
    ((u128::from(phase) * count as u128) >> u64::BITS) as usize
}

/// A cache-only caller loses both cursors. Vary the first repository by
/// clock until the caller can carry the actual cut forward.
pub(super) fn clock_walk_start(
    follow: &BTreeSet<&String>,
    state: &State,
    now: OffsetDateTime,
) -> Option<String> {
    if follow.len() < 2 || state.share_cursor.is_some() || state.action_first_cursor.is_some() {
        return None;
    }
    let mut names: Vec<_> = follow.iter().map(|r| r.to_ascii_lowercase()).collect();
    names.sort_unstable();
    names.dedup();
    let start = clock_start_index(now, names.len());
    Some(names.swap_remove(start))
}

/// A share cursor: a repository, or a pull request in one.
pub(super) fn share_cursor(value: &str) -> bool {
    match value.split_once('#') {
        Some((repo, n)) => {
            validate_repository(repo).is_ok()
                && n.bytes().all(|b| b.is_ascii_digit())
                && n.parse::<u64>().is_ok_and(|n| n > 0)
        }
        None => validate_repository(value).is_ok(),
    }
}

/// The `rel="next"` URL of a `Link` header.
pub fn next_link(link: &str) -> Option<String> {
    link.split(',').find_map(|part| {
        let (target, params) = part.trim().split_once(';')?;
        params
            .split(';')
            .any(|p| p.trim() == r#"rel="next""#)
            .then(|| target.trim().strip_prefix('<')?.strip_suffix('>'))
            .flatten()
            .map(str::to_owned)
    })
}

/// A REST write GitHub answered with a status its step does not allow.
#[derive(Debug)]
pub struct Refused {
    pub status: u16,
    pub(super) message: String,
}

impl Refused {
    /// Whether sending the same write again cannot succeed: what it writes
    /// to is gone or disabled (an issue tracker turned off answers 410). A
    /// rate limit, an outage or a 422, which GitHub also answers for a
    /// temporary spam restriction, is not.
    pub fn permanent(error: &anyhow::Error) -> bool {
        error
            .downcast_ref::<Self>()
            .is_some_and(|refused| matches!(refused.status, 404 | 410))
    }
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Refused {}

// Older readers drop this non-URL advisory entry as a disposable cache miss
// without losing the search cursor or queued threads on rollback.
pub(super) const INTAKE_RETRY_CACHE_KEY: &str = "intake-retry-order";

/// What a pass keeps for the next one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub interval_seconds: i64,
    /// Disposable responses only; cursors and pending asks are not scoped away.
    pub response_scope: Option<String>,
    /// Configuration and response scope for the pass's derived holds.
    pub hold_scope: Option<String>,
    /// Responses by URL: `etag`, `last_modified`, `next` and `body`.
    pub responses: BTreeMap<String, Value>,
    /// Raw pass GET responses, separate from the poll's slimmed bodies.
    pub pass_responses: BTreeMap<String, Value>,
    /// Where the search for the operator's comments resumes ([`comments`]):
    /// like the cache, losing it costs requests, as the claims on the threads
    /// keep a comment from being acted on twice.
    pub operator_cursor: Option<String>,
    /// The page of the cursor's search that the next pass reads from, past
    /// the first; none for the first.
    pub operator_page: Option<u64>,
    /// The pass's intake: as `operator_page`, of the cursor's search of the
    /// bot's own items ([`comments::SEARCHES`]).
    pub intake_page: Option<u64>,
    /// The pass's intake: as `operator_page`, of the cursor's search of the
    /// operator's reviews naming the bot ([`comments::SEARCHES`]).
    pub review_page: Option<u64>,
    /// The pass's intake: searched threads whose operator direction waits
    /// for a midstream fork, `OWNER/REPO#N` to the `updated_at` it read,
    /// retried when capacity permits ([`comments::INTAKE_WAITING_LIMIT`]). Losing them
    /// loses the retry until the thread is updated again; the claims still
    /// keep a comment from being acted on twice.
    pub intake_waiting: BTreeMap<String, String>,
    /// Waiting threads in priority order for the larger retry.
    pub intake_retry_order: Vec<String>,
    /// The pass's intake: operator direction whose write GitHub refused for
    /// good ([`Refused::permanent`]), `OWNER/REPO#N/ANCHOR-ID`, oldest first,
    /// at most [`comments::INTAKE_REFUSED_LIMIT`]: left to a person, never
    /// tried again, however often the thread is found. Losing it costs one
    /// more refused write a comment.
    pub intake_refused: Vec<String>,
    /// Receipts of admitted operator direction, for the holds snapshot
    /// ([`direction`]); they report and never admit work.
    pub operator_direction: direction::Direction,
    /// `lockCollaboratorItems` ([`lock`]): the open, unlocked items whose
    /// input check refused them, `OWNER/REPO#N` to the `updated_at` it read,
    /// which go to the back of the next pass's queue until they change.
    pub lock_refused: BTreeMap<String, String>,
    /// `quietWaits` ([`quiet`]): `OWNER/REPO#N`, lower case, to the last
    /// whole read that left it waiting on the operator alone, at most
    /// [`quiet::QUIET_LIMIT`]. A pass without the option, or another
    /// response scope ([`Self::bind_responses`]), drops them; losing them
    /// costs each pull request one whole read.
    pub quiet_waits: BTreeMap<String, quiet::Quiet>,
    /// Diagnostic-only age, keyed by the digest of a complete component.
    pub overlap_recovery: BTreeMap<String, OverlapObservation>,
    /// `repositoriesPerPass`: the followed repository the next pass's
    /// envelope starts from ([`board_core::admission`]); none starts over.
    /// Only an applying pass moves it, and a pass without the option drops
    /// it. Losing it only starts the round of the repositories again.
    pub follow_cursor: Option<String>,
    /// Where the last applying pass's request share ran out
    /// ([`Rest::share_left`]), `OWNER/REPO` or the pull request `OWNER/REPO#N`
    /// it did not walk: the next pass walks from it ([`walk`]), so that the
    /// same pull requests are not left out every pass. None walks in order.
    /// Losing it only starts the walk over.
    pub share_cursor: Option<String>,
    /// The next own-space repository to screen under `actionFirst`, separate
    /// from the decision cut so false positives cannot stall discovery.
    pub action_first_cursor: Option<String>,
    /// Unfinished per-repository decisions, retained even when discovery
    /// screens a disjoint batch on the next pass.
    pub action_first_positions: BTreeMap<String, u64>,
    /// The last candidate `OWNER/REPO#N` visited before stage 4 stopped
    /// for budget: the next pass's
    /// scan resumes after it, so that the stops of a few passes cover the
    /// board. None scans in order. Losing it only starts the scan over.
    pub scan_cursor: Option<String>,
    /// Seed of the unfinished scheduling scan, absent for a clock-ordered scan.
    pub scan_seed: Option<u64>,
    /// The pass's `leanReads` ([`crate::pass::lean`]): stage 4's holds held
    /// again while the board shows their candidates unchanged, by issue key,
    /// at most [`crate::pass::lean::CARRY_LIMIT`]. They hold and never
    /// start; a pass without the option, or another response scope, drops
    /// them. Losing them costs each candidate one whole read.
    pub carried_holds: BTreeMap<String, crate::pass::lean::Carried>,
    /// Repository updated-issue watermarks; discovery only, never authority.
    pub issue_intake: BTreeMap<String, String>,
    /// Optional holds descendant context left unread at the publication share.
    /// Reporting only; these item names never authorize work.
    pub holds_pending: Vec<String>,
    pub holds_summary_cursor: Option<String>,
    /// `notifications` ([`notify`]): the time the next listing starts at,
    /// and where the last one had pages left, the time it goes on before,
    /// for up to [`notify::NOTIFY_PAGES`]. Losing them costs requests: the
    /// claims, and threads marked read, keep a thread from being acted on
    /// twice.
    pub notify_since: Option<String>,
    pub notify_before: Option<String>,
    /// The pass's maintain stage today ([`crate::pass::maintain::Day`]),
    /// which the pass, not the poll, keeps. Losing it costs a day's
    /// searches and listings again.
    pub maintain: Option<crate::pass::maintain::Day>,
    /// The pass's `authored` ([`crate::pass::authored`]): the repository the
    /// next pass's turn of those the search added starts from, which the
    /// pass, not the poll, keeps, as `follow_cursor` is kept. Losing it only
    /// starts their round again.
    pub authored_cursor: Option<String>,
    /// The pass's `changeSweepHours` ([`crate::pass`]): when its pull
    /// request walk last visited every pull request. Here, in the trusted
    /// state, rather than in the store with the watermarks, so that a forged
    /// store cannot put the next full walk off. Losing it walks in full.
    pub changes_swept: Option<String>,
    /// Scoped cross-pass full-walk coverage; trusted like changes_swept.
    pub changes_sweep: Option<crate::pass::changed::Sweep>,
    /// The changes diff's watermarks, which the caller reads from the store
    /// and never from this file: not serialized.
    pub changes: Option<crate::changes::diff::State>,
    /// `publicState`'s positions, which the caller reads from and writes to
    /// its own file and never this one: not serialized.
    pub public: Option<crate::pass::public_state::Position>,
}

impl State {
    /// Discard responses and derived holds on a fetch scope change.
    /// In particular, pending intake and fairness cursors must survive cache loss.
    pub fn bind_responses(&mut self, scope: &str) {
        if let Some(line) = self.rebind_line(scope) {
            eprintln!("{line}");
            self.responses.clear();
            self.pass_responses.clear();
            // Decided using a different fetch context or representation.
            self.hold_scope = None;
            self.quiet_waits.clear();
            self.carried_holds.clear();
            self.response_scope = Some(scope.to_owned());
        }
    }

    /// Why [`Self::bind_responses`] drops the responses, or none if it keeps
    /// them: counts only, never the scope digest. Telling which scope input
    /// changed would need new state fields, which the previous binary's
    /// strict decoding rejects on rollback.
    pub(crate) fn rebind_line(&self, scope: &str) -> Option<String> {
        let why = match self.response_scope.as_deref() {
            Some(kept) if kept == scope => return None,
            None => "absent",
            Some(_) => "changed",
        };
        Some(format!(
            "cache: response scope {why}; cold reads, dropping {} responses and {} pass responses",
            self.responses.len(),
            self.pass_responses.len()
        ))
    }

    /// Discard scoped responses where no credential context can confirm the
    /// scope: a 304 is not an identity check. Other state survives, as above.
    pub fn unbind_responses(&mut self) {
        if self.response_scope.take().is_some() {
            eprintln!("cache: no credential context to confirm the response scope; cold reads");
            self.responses.clear();
            self.pass_responses.clear();
            self.hold_scope = None;
            self.quiet_waits.clear();
            self.carried_holds.clear();
        }
    }

    pub fn from_json(value: &Value) -> Result<Self> {
        let object = value.as_object().context("poll state is not an object")?;
        ensure!(
            object.get("schema").and_then(Value::as_str) == Some(POLL_STATE_SCHEMA),
            "unsupported poll state schema (expected {POLL_STATE_SCHEMA}); the file is a cache and may be deleted"
        );
        for key in object.keys() {
            ensure!(
                [
                    "schema",
                    "interval_seconds",
                    "responses",
                    "pass_responses",
                    "response_scope",
                    "operator_cursor",
                    "operator_page",
                    "intake_page",
                    "review_page",
                    "intake_waiting",
                    "intake_refused",
                    "operator_direction",
                    "lock_refused",
                    "quiet_waits",
                    "overlap_recovery",
                    "follow_cursor",
                    "share_cursor",
                    "action_first_cursor",
                    "action_first_positions",
                    "scan_cursor",
                    "scan_seed",
                    "carried_holds",
                    "issue_intake",
                    "holds_pending",
                    "holds_summary_cursor",
                    "notify_since",
                    "notify_before",
                    "maintain",
                    "authored_cursor",
                    "changes_swept",
                    "changes_sweep",
                    // Read no more: the pass reads the live epics itself.
                    "authored_priority"
                ]
                .contains(&key.as_str()),
                "unknown poll state field {key}"
            );
        }
        let interval_seconds = object
            .get("interval_seconds")
            .and_then(Value::as_i64)
            .filter(|s| (MIN_INTERVAL_SECONDS..=MAX_INTERVAL_SECONDS).contains(s))
            .context("poll state interval_seconds is missing or out of bounds")?;
        // Keep the existing on-disk field so older binaries can read durable
        // state and treat the combined scope as a cold cache on rollback.
        let scope = object.get("response_scope").and_then(Value::as_str);
        let signed = scope.is_some();
        let (response_scope, hold_scope) = match scope {
            Some(scope) => match scope.split_once(':') {
                Some((responses, holds)) => (Some(responses), Some(holds)),
                None => (Some(scope), None),
            },
            None => (None, None),
        };
        let mut responses = object
            .get("responses")
            .and_then(Value::as_object)
            .into_iter()
            .flat_map(|responses| responses.iter())
            .filter(|(key, _)| key.as_str() != INTAKE_RETRY_CACHE_KEY)
            .filter_map(|(url, entry)| {
                if !crate::pass::cache::admissible(url, entry, signed) {
                    eprintln!("cache: invalid disposable response discarded; cold read");
                    return None;
                }
                Some((url.clone(), entry.clone()))
            })
            .collect::<BTreeMap<_, _>>();
        let response_limit = if signed {
            crate::pass::cache::MAX_BYTES
        } else {
            crate::pass::cache::LEGACY_MAX_BYTES
        };
        let evicted = !crate::pass::cache::bound(&mut responses, response_limit)
            .evicted
            .is_empty();
        if evicted || !object.get("responses").is_some_and(Value::is_object) {
            eprintln!("cache: missing, oversized or evicted disposable responses; cold reads");
        }
        let pass_responses: BTreeMap<String, Value> = object
            .get("pass_responses")
            .map(|v| serde_json::from_value(v.clone()))
            .transpose()
            .context("invalid pass response cache")?
            .unwrap_or_default();
        ensure!(
            pass_responses.len() <= crate::pass::STATE_RESPONSES,
            "too many cached pass responses"
        );
        for (url, entry) in &pass_responses {
            ensure!(
                url.starts_with(API_ROOT) && entry.get("body").is_some(),
                "invalid cached pass response"
            );
        }
        let time = |key: &str| {
            object
                .get(key)
                .map(|c| {
                    c.as_str()
                        .filter(|c| OffsetDateTime::parse(c, &Rfc3339).is_ok())
                        .map(str::to_owned)
                        .with_context(|| format!("poll state {key} is not a time"))
                })
                .transpose()
        };
        let operator_cursor = time("operator_cursor")?;
        let page = |key: &str| {
            object
                .get(key)
                .map(|p| {
                    p.as_u64()
                        .filter(|p| (2..=comments::OPERATOR_PAGE_LIMIT).contains(p))
                        .with_context(|| format!("poll state {key} is out of bounds"))
                })
                .transpose()
        };
        let operator_page = page("operator_page")?;
        let intake_page = page("intake_page")?;
        let review_page = page("review_page")?;
        let intake_waiting: BTreeMap<String, String> = match object.get("intake_waiting") {
            None => BTreeMap::new(),
            Some(waiting) => serde_json::from_value(waiting.clone())
                .context("poll state intake_waiting is not an object of strings")?,
        };
        ensure!(
            intake_waiting.len() <= comments::INTAKE_WAITING_LIMIT,
            "poll state intake_waiting holds over {} threads",
            comments::INTAKE_WAITING_LIMIT
        );
        for (item, updated) in &intake_waiting {
            let valid = item.split_once('#').is_some_and(|(repo, number)| {
                validate_repository(repo).is_ok()
                    && number.bytes().all(|b| b.is_ascii_digit())
                    && number.parse::<u64>().is_ok_and(|n| n > 0)
            });
            ensure!(valid, "poll state intake_waiting item {item:?}");
            ensure!(
                OffsetDateTime::parse(updated, &Rfc3339).is_ok(),
                "poll state intake_waiting time for {item}"
            );
        }
        let mut seen = BTreeSet::new();
        let intake_retry_order = object
            .get("responses")
            .and_then(|responses| responses.get(INTAKE_RETRY_CACHE_KEY))
            .and_then(Value::as_array)
            .filter(|order| order.len() <= comments::INTAKE_WAITING_LIMIT)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|key| intake_waiting.contains_key(*key) && seen.insert(*key))
            .map(str::to_owned)
            .collect();
        let intake_refused: Vec<String> = match object.get("intake_refused") {
            None => Vec::new(),
            Some(refused) => serde_json::from_value(refused.clone())
                .context("poll state intake_refused is not a list of strings")?,
        };
        let operator_direction: direction::Direction = match object.get("operator_direction") {
            None => direction::Direction::default(),
            Some(value) => {
                serde_json::from_value(value.clone()).context("poll state operator_direction")?
            }
        };
        operator_direction.validate()?;
        ensure!(
            intake_refused.len() <= comments::INTAKE_REFUSED_LIMIT,
            "poll state intake_refused holds over {} comments",
            comments::INTAKE_REFUSED_LIMIT
        );
        for entry in &intake_refused {
            ensure!(
                comments::refused_entry(entry),
                "poll state intake_refused entry {entry:?}"
            );
        }
        let lock_refused = match object.get("lock_refused") {
            None => BTreeMap::new(),
            Some(refused) => refused
                .as_object()
                .context("poll state lock_refused is not an object")?
                .iter()
                .map(|(item, updated)| {
                    let valid = item.split_once('#').is_some_and(|(repo, number)| {
                        validate_repository(repo).is_ok() && number.parse::<u64>().is_ok()
                    });
                    ensure!(valid, "poll state lock_refused item {item:?}");
                    let updated = updated
                        .as_str()
                        .filter(|u| OffsetDateTime::parse(u, &Rfc3339).is_ok())
                        .context("poll state lock_refused time")?;
                    Ok((item.clone(), updated.to_owned()))
                })
                .collect::<Result<_>>()?,
        };
        let quiet_waits = quiet::from_json(object.get("quiet_waits"))?;
        let overlap_recovery = overlap_recovery::from_json(object.get("overlap_recovery"))?;
        let cursor = |key: &str| {
            object
                .get(key)
                .map(|c| {
                    c.as_str()
                        .filter(|c| validate_repository(c).is_ok())
                        .map(str::to_owned)
                        .with_context(|| format!("poll state {key} is not a repository"))
                })
                .transpose()
        };
        let follow_cursor = cursor("follow_cursor")?;
        let action_first_cursor = cursor("action_first_cursor")?;
        let action_first_positions: BTreeMap<String, u64> = object
            .get("action_first_positions")
            .map(|v| serde_json::from_value(v.clone()))
            .transpose()
            .context("poll state action_first_positions is not a repository-to-PR map")?
            .unwrap_or_default();
        ensure!(
            action_first_positions.iter().all(|(repo, n)| {
                validate_repository(repo).is_ok() && repo == &repo.to_ascii_lowercase() && *n > 0
            }),
            "poll state action_first_positions contains an invalid repository or PR number"
        );
        let share_cursor = (object.get("share_cursor"))
            .map(|c| {
                c.as_str()
                    .filter(|c| share_cursor(c))
                    .map(str::to_owned)
                    .context("poll state share_cursor is not a repository or a pull request")
            })
            .transpose()?;
        let scan_cursor = (object.get("scan_cursor"))
            .map(|c| {
                c.as_str()
                    .filter(|c| c.contains('#') && self::share_cursor(c))
                    .map(str::to_owned)
                    .context("poll state scan_cursor is not an issue")
            })
            .transpose()?;
        let scan_seed = object
            .get("scan_seed")
            .map(|seed| seed.as_u64().context("poll state scan_seed is not a u64"))
            .transpose()?;
        ensure!(
            scan_seed.is_none() || scan_cursor.is_some(),
            "poll state scan_seed requires scan_cursor"
        );
        let carried_holds = crate::pass::lean::from_json(object.get("carried_holds"))?;
        let authored_cursor = cursor("authored_cursor")?;
        let issue_intake: BTreeMap<String, String> = object
            .get("issue_intake")
            .map(|v| serde_json::from_value(v.clone()))
            .transpose()
            .context("poll state issue_intake is not a map")?
            .unwrap_or_default();
        ensure!(
            issue_intake.len() <= POLL_REPOSITORY_LIMIT,
            "too many issue intake watermarks"
        );
        for (repo, at) in &issue_intake {
            validate_repository(repo).context("issue intake repository")?;
            OffsetDateTime::parse(at, &Rfc3339).context("issue intake watermark")?;
        }
        let holds_summary_cursor = object
            .get("holds_summary_cursor")
            .map(|c| {
                c.as_str()
                    .filter(|c| c.contains('#') && self::share_cursor(c))
                    .map(str::to_owned)
                    .context("poll state holds_summary_cursor is not an issue")
            })
            .transpose()?;
        let holds_pending: Vec<String> = object
            .get("holds_pending")
            .map(|v| serde_json::from_value(v.clone()))
            .transpose()
            .context("poll state holds_pending is not a list of issues")?
            .unwrap_or_default();
        ensure!(
            holds_pending.len() <= crate::pass::HOLDS_PENDING_LIMIT
                && holds_pending
                    .iter()
                    .all(|i| i.contains('#') && self::share_cursor(i)),
            "poll state holds_pending is too large or contains an invalid issue"
        );
        let notify_since = time("notify_since")?;
        let notify_before = time("notify_before")?;
        let changes_swept = time("changes_swept")?;
        let maintain = (object.get("maintain"))
            .map(crate::pass::maintain::Day::from_json)
            .transpose()?;
        Ok(Self {
            response_scope: response_scope.map(str::to_owned),
            hold_scope: hold_scope
                .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
                .map(str::to_owned),
            interval_seconds,
            responses,
            pass_responses,
            operator_cursor,
            operator_page,
            intake_page,
            review_page,
            intake_waiting,
            intake_retry_order,
            intake_refused,
            operator_direction,
            lock_refused,
            quiet_waits,
            overlap_recovery,
            follow_cursor,
            share_cursor,
            action_first_cursor,
            action_first_positions,
            scan_cursor,
            scan_seed,
            carried_holds,
            issue_intake,
            holds_pending,
            holds_summary_cursor,
            notify_since,
            notify_before,
            maintain,
            authored_cursor,
            changes_swept,
            // Corrupt/missing progress is a cold full walk. The pass also
            // checks scope, bounds and clock before trusting its coverage.
            changes_sweep: object
                .get("changes_sweep")
                .and_then(|v| serde_json::from_value(v.clone()).ok()),
            changes: None,
            public: None,
        })
    }

    pub fn to_json(&self) -> Value {
        let mut state = json!({
            "schema": POLL_STATE_SCHEMA,
            "interval_seconds": self.interval_seconds,
            "responses": self.responses,
        });
        if !self.pass_responses.is_empty() {
            state["pass_responses"] = json!(self.pass_responses);
        }
        if let Some(scope) = &self.response_scope {
            state["response_scope"] = match &self.hold_scope {
                Some(holds) => format!("{scope}:{holds}").into(),
                None => scope.as_str().into(),
            };
        }
        if let Some(cursor) = &self.operator_cursor {
            state["operator_cursor"] = cursor.as_str().into();
        }
        if let Some(page) = self.operator_page {
            state["operator_page"] = page.into();
        }
        if let Some(page) = self.intake_page {
            state["intake_page"] = page.into();
        }
        if let Some(page) = self.review_page {
            state["review_page"] = page.into();
        }
        if !self.intake_waiting.is_empty() {
            state["intake_waiting"] = json!(self.intake_waiting);
        }
        if !self.intake_retry_order.is_empty() {
            state["responses"][INTAKE_RETRY_CACHE_KEY] = json!(self.intake_retry_order);
        }
        if !self.intake_refused.is_empty() {
            state["intake_refused"] = json!(self.intake_refused);
        }
        if self.operator_direction != direction::Direction::default() {
            state["operator_direction"] = json!(self.operator_direction);
        }
        if !self.lock_refused.is_empty() {
            state["lock_refused"] = json!(self.lock_refused);
        }
        if !self.quiet_waits.is_empty() {
            state["quiet_waits"] = json!(self.quiet_waits);
        }
        if !self.overlap_recovery.is_empty() {
            state["overlap_recovery"] = json!(self.overlap_recovery);
        }
        if let Some(cursor) = &self.follow_cursor {
            state["follow_cursor"] = cursor.as_str().into();
        }
        if let Some(cursor) = &self.share_cursor {
            state["share_cursor"] = cursor.as_str().into();
        }
        if let Some(cursor) = &self.action_first_cursor {
            state["action_first_cursor"] = cursor.as_str().into();
        }
        if !self.action_first_positions.is_empty() {
            state["action_first_positions"] = json!(self.action_first_positions);
        }
        if let Some(cursor) = &self.scan_cursor {
            state["scan_cursor"] = cursor.as_str().into();
            if let Some(seed) = self.scan_seed {
                state["scan_seed"] = seed.into();
            }
        }
        if !self.carried_holds.is_empty() {
            state["carried_holds"] = json!(self.carried_holds);
        }
        if !self.issue_intake.is_empty() {
            state["issue_intake"] = json!(self.issue_intake);
        }
        if !self.holds_pending.is_empty() {
            state["holds_pending"] = json!(self.holds_pending);
        }
        if let Some(cursor) = &self.holds_summary_cursor {
            state["holds_summary_cursor"] = json!(cursor);
        }
        if let Some(since) = &self.notify_since {
            state["notify_since"] = since.as_str().into();
        }
        if let Some(before) = &self.notify_before {
            state["notify_before"] = before.as_str().into();
        }
        if let Some(day) = &self.maintain {
            state["maintain"] = json!(day);
        }
        if let Some(cursor) = &self.authored_cursor {
            state["authored_cursor"] = cursor.as_str().into();
        }
        if let Some(swept) = &self.changes_swept {
            state["changes_swept"] = swept.as_str().into();
        }
        if let Some(sweep) = &self.changes_sweep {
            state["changes_sweep"] = json!(sweep);
        }
        state
    }
}
