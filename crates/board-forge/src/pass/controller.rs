//! The controller lease (agent-board#1436): one controller writes at a
//! time, wherever it runs, where `controllerLease` names the private
//! repository and ref that hold it. Without the setting nothing here runs.
//!
//! The lease is that ref, moved only by [`lease::write_commit`]'s
//! compare-and-swap: created where it does not exist, otherwise moved by a
//! fast forward from the commit read, so of two controllers that read the
//! same commit exactly one moves it. Its commit message records the holder,
//! a random short id that is all any line or error names, when it was taken
//! and when it expires. A controller takes it before its first request
//! after the take, renews it while it works, and releases it at the end; a
//! lease past its expiry may be taken over. It is separate from the
//! run-slot leases ([`lease`]) and the CI repair claims, whose refs it may
//! not name. A take whose answer is lost leaves a lease no one releases,
//! which holds others off until it expires.
//!
//! A lease cannot fence a GitHub write, so [`Fenced`], the transport every
//! request of the pass goes through, checks it before each write: it reads
//! the ref and finds it still at the holder's commit. Before any request,
//! once [`RENEW_SECONDS`] have passed since it was taken or last renewed, it
//! renews it from the commit it holds. Once it is lost, unreadable, or not
//! renewed [`STOP_SECONDS`] before it expires, no further write is sent, and
//! the pass fails saying how many were. A start whose send is refused after
//! its dispatch record was posted fails naming the record, which still
//! holds its plan until the plan is posted again; its run slot, where one
//! was reserved, expires. A pass that finds the lease held writes nothing to
//! the board, is skipped without saving any local file, and succeeds
//! ([`Held`]), except a `--thread` pass, which nothing runs again: it fails.
//!
//! Clocks: the holder measures its deadline on its own monotonic clock from
//! before the request that took or renewed the lease, and starts no write
//! later than [`STOP_SECONDS`] before the expiry it wrote; another
//! controller takes over only [`SKEW_SECONDS`] after that expiry by its own
//! wall clock. [`STOP_SECONDS`] exceeds [`SEND_SECONDS`], the longest one
//! GitHub request may take with its rate-limit retries, so a write already
//! checked has landed by the expiry. This assumes the machines' wall clocks
//! differ by less than [`SKEW_SECONDS`], and that the holder's machine does
//! not sleep while it holds the lease: a monotonic clock may not count a
//! suspend. A write's own read of the ref still finds a lease taken over.
use super::*;

/// Every controller lease ref is under this prefix, below `refs/`.
const REF_PREFIX: &str = "agent-board/";
/// How long a lease holds unless renewed.
pub const LEASE_SECONDS: u64 = 20 * 60;
/// Renew once this long has passed since the lease was taken or renewed.
pub const RENEW_SECONDS: u64 = 5 * 60;
/// No write starts later than this before the lease's expiry.
pub const STOP_SECONDS: u64 = 10 * 60;
/// An expired lease is taken over only this long after its expiry.
pub const SKEW_SECONDS: u64 = 60;
/// The longest one GitHub request may take: each try's time bound, and the
/// waits between its rate-limit retries.
pub const SEND_SECONDS: u64 = crate::github::RATE_LIMIT_WAIT.as_secs()
    + (crate::github::RATE_LIMIT_RETRIES as u64 + 1) * crate::github::REQUEST_SECONDS;
const _: () = assert!(STOP_SECONDS > SEND_SECONDS && RENEW_SECONDS < LEASE_SECONDS - STOP_SECONDS);
/// The requests of one [`lease::write_commit`]: the repository's
/// visibility, a tree, a commit and the ref.
const WRITE_REQUESTS: usize = 4;
/// The requests a pass keeps of its budget for the lease: two reads and a
/// write to take it, a write to release it, and one to renew it every
/// [`RENEW_SECONDS`] of the pass's time bound. Its read before each write is
/// not among them; the release line counts it.
pub const RESERVED_REQUESTS: usize =
    2 + WRITE_REQUESTS * (2 + (PASS_SECONDS_LIMIT / RENEW_SECONDS) as usize);
/// The message of a released lease's commit, before its holder.
const RELEASED: &str = "released by ";
/// The holder id's length in hex digits, and the most a lease may name.
const HOLDER_DIGITS: usize = 8;
/// What errors and lines call the configured repository, which is private.
const REDACTED: &str = "the lease repository";

/// `controllerLease`: where the lease is.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Setting {
    /// `OWNER/REPO`, a private repository.
    pub repository: String,
    /// The ref under `refs/`, below `agent-board/`.
    #[serde(rename = "ref")]
    pub name: String,
}

impl Setting {
    pub(super) fn check(&self) -> Result<()> {
        validate_repository(&self.repository).context("controllerLease repository")?;
        let below = self.name.strip_prefix(REF_PREFIX).unwrap_or_default();
        let valid = !below.is_empty()
            && below.split('/').all(|part| {
                !part.is_empty()
                    && part
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
            });
        ensure!(
            valid,
            "controllerLease ref must be {REF_PREFIX}NAME, of letters, digits, '-', '_' and '/'"
        );
        for taken in [lease::LEASE_REFS, ci_repair::CI_REPAIR_REFS] {
            ensure!(
                self.name != taken && !self.name.starts_with(&format!("{taken}/")),
                "controllerLease ref may not be under {taken}"
            );
        }
        Ok(())
    }
}

/// A lease commit's message.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lease {
    pub holder: String,
    pub taken_at: String,
    pub expires_at: String,
}

/// Why no further write is sent: the lease was lost or could not be read.
#[derive(Debug)]
pub struct Lost(pub String);

impl std::fmt::Display for Lost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "controller lease lost: {}; write not sent", self.0)
    }
}

impl std::error::Error for Lost {}

/// Why a check did not confirm the lease.
enum Unconfirmed {
    /// A read found that another writer moved it.
    Lost(String),
    /// It could not tell: the lease was unreadable, its renewal failed, or
    /// too little time is left before its expiry.
    Unsure(String),
}

/// Why a take found the lease held or changed by another writer: nothing was
/// written to the board, and a pass ends successfully, as there is no
/// fault. A take whose write lost the race may leave unused Git objects in
/// the lease's repository.
#[derive(Debug)]
pub struct Held(pub String);

impl std::fmt::Display for Held {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "controller lease: {}; nothing was written to the board",
            self.0
        )
    }
}

impl std::error::Error for Held {}

/// A start's run slot admission or send that the fence refused: certainly
/// not sent, unlike a lease lost once it was, as while binding its slot.
#[derive(Debug)]
pub struct Unsent;

impl std::fmt::Display for Unsent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the start was not sent")
    }
}

impl std::error::Error for Unsent {}

/// A fresh random holder id.
pub fn holder() -> Result<String> {
    let mut bytes = [0; HOLDER_DIGITS / 2];
    getrandom::fill(&mut bytes).map_err(|e| anyhow::anyhow!("controller lease holder id: {e}"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn seconds(n: u64) -> time::Duration {
    time::Duration::seconds(n as i64)
}

/// `error`, without the private repository's name, still marked where it
/// is a credential's authentication loss.
fn redact(error: &anyhow::Error, setting: &Setting) -> anyhow::Error {
    let redacted = anyhow::anyhow!(format!("{error:#}").replace(&setting.repository, REDACTED));
    match error.is::<Degradation>() {
        true => redacted.context(Degradation::CredentialAuthenticationLost),
        false => redacted,
    }
}

/// The lease ref's commit, none where the ref does not exist.
fn read_ref(
    client: &impl Rest,
    setting: &Setting,
    requests: &Cell<usize>,
) -> Result<Option<String>> {
    let url = format!(
        "{API_ROOT}repos/{}/git/ref/{}",
        setting.repository, setting.name
    );
    requests.set(requests.get() + 1);
    // The live client answers a missing ref with an error, a recording with
    // its status.
    let response = match client.get(&url, None) {
        Err(error) if error.is::<crate::github::NotFound>() => return Ok(None),
        Err(error) => return Err(redact(&error, setting).context("reading the controller lease")),
        Ok(response) if response.status == 404 => return Ok(None),
        Ok(response) => response,
    };
    ensure!(
        response.status == 200,
        "reading the controller lease: GitHub HTTP status {}",
        response.status
    );
    let sha = text(&response.body, "/object/sha");
    ensure!(!sha.is_empty(), "the controller lease ref has no commit");
    Ok(Some(sha.to_owned()))
}

/// The lease commit `sha` holds, none where its holder released it. A
/// commit that is neither is an error, as is a holder that is not a short id.
fn read_lease(
    client: &impl Rest,
    setting: &Setting,
    sha: &str,
    requests: &Cell<usize>,
) -> Result<Option<Lease>> {
    let url = format!("{API_ROOT}repos/{}/git/commits/{sha}", setting.repository);
    requests.set(requests.get() + 1);
    let commit = client
        .get(&url, None)
        .map_err(|e| redact(&e, setting).context("reading the controller lease's commit"))?;
    ensure!(
        commit.status == 200,
        "reading the controller lease's commit: GitHub HTTP status {}",
        commit.status
    );
    let message = text(&commit.body, "/message");
    if message.starts_with(RELEASED) {
        return Ok(None);
    }
    let lease = serde_json::from_str(message)
        .ok()
        .filter(|l: &Lease| {
            (1..=HOLDER_DIGITS).contains(&l.holder.len())
                && l.holder.bytes().all(|c| c.is_ascii_alphanumeric())
        })
        .context("the controller lease's commit is neither a lease nor a release")?;
    Ok(Some(lease))
}

/// Moves the lease ref from `parent` to a commit of `message`: its commit,
/// or none where another writer moved it first.
fn write(
    client: &impl Rest,
    setting: &Setting,
    parent: Option<&str>,
    message: &str,
    requests: &Cell<usize>,
) -> Result<Option<String>> {
    requests.set(requests.get() + WRITE_REQUESTS);
    let at = (setting.name.as_str(), parent);
    lease::write_commit(client, &setting.repository, at, message, None)
        .map_err(|e| redact(&e, setting))
}

/// A lease this controller holds, and what its writes did under it.
pub struct Controller {
    setting: Setting,
    lease: RefCell<Lease>,
    sha: RefCell<String>,
    /// From before the request that took or last renewed it.
    renewed: Cell<Instant>,
    lost: RefCell<Option<String>>,
    /// Why a check before a local save could not confirm it, which skips
    /// that save and every later one but not the release.
    unsaved: RefCell<Option<String>>,
    admitted: Cell<usize>,
    refused: Cell<usize>,
    /// Its own requests, outside the pass's request budget: at most one a
    /// write, a renewal's every [`RENEW_SECONDS`], and its take and release.
    requests: Cell<usize>,
    /// What taking it said.
    pub line: String,
}

impl Controller {
    /// Takes the lease as `holder`, where it is free, released or expired
    /// [`SKEW_SECONDS`] ago; a [`Held`] error says who holds it until when,
    /// or that another writer changed it first, which may have deleted it. A
    /// writer other than the pass takes it here, sends its requests through
    /// [`Fenced`], and gives it back with [`Controller::release`]. `setting`
    /// is checked here, before any request, whichever configuration it
    /// came from.
    pub fn take(client: &impl Rest, setting: &Setting, holder: &str) -> Result<Self> {
        setting.check()?;
        let started = Instant::now();
        let now = OffsetDateTime::now_utc();
        let requests = Cell::new(0);
        let sha = read_ref(client, setting, &requests)?;
        let held = match &sha {
            Some(sha) => read_lease(client, setting, sha, &requests)?,
            None => None,
        };
        let mut line = format!("controller lease: taken as {holder}");
        if let Some(held) = &held {
            let expires = OffsetDateTime::parse(&held.expires_at, &Rfc3339)
                .context("the controller lease's expiry is not a time")?;
            if expires + seconds(SKEW_SECONDS) > now {
                let why = format!("held by {} until {}", held.holder, held.expires_at);
                return Err(Held(why).into());
            }
            line.push_str(&format!(
                ", over {}'s lease that expired {}",
                held.holder, held.expires_at
            ));
        }
        let lease = Lease {
            holder: holder.to_owned(),
            taken_at: lease::stamp(now)?,
            expires_at: lease::stamp(now + seconds(LEASE_SECONDS))?,
        };
        let message = serde_json::to_string(&lease)?;
        let written = write(client, setting, sha.as_deref(), &message, &requests)
            .context("taking the controller lease")?
            .ok_or_else(|| Held("another writer changed it first".into()))?;
        Ok(Self {
            setting: setting.clone(),
            lease: RefCell::new(lease),
            sha: RefCell::new(written),
            renewed: Cell::new(started),
            lost: RefCell::new(None),
            unsaved: RefCell::new(None),
            admitted: Cell::new(0),
            refused: Cell::new(0),
            requests,
            line,
        })
    }

    /// Before each write: whether it may be sent. Once refused, every
    /// later write is too.
    pub fn check(&self, client: &impl Rest) -> Result<()> {
        if self.lost.borrow().is_none()
            && let Err(Unconfirmed::Lost(why) | Unconfirmed::Unsure(why)) = self.confirm(client)
        {
            *self.lost.borrow_mut() = Some(why);
        }
        if let Some(why) = self.lost.borrow().as_ref() {
            self.refused.set(self.refused.get() + 1);
            return Err(Lost(why.clone()).into());
        }
        self.admitted.set(self.admitted.get() + 1);
        Ok(())
    }

    /// Before each local save: whether it may be written. Only a read that
    /// finds another writer moved it loses the lease; one that cannot tell
    /// skips the save and leaves the release to try, as a pass that saved
    /// nothing would.
    pub(super) fn may_save(&self, client: &impl Rest) -> bool {
        if self.lost.borrow().is_some() || self.unsaved.borrow().is_some() {
            return false;
        }
        match self.confirm(client) {
            Ok(()) => true,
            Err(Unconfirmed::Lost(why)) => {
                *self.lost.borrow_mut() = Some(why);
                false
            }
            Err(Unconfirmed::Unsure(why)) => {
                *self.unsaved.borrow_mut() = Some(why);
                false
            }
        }
    }

    /// Before any request: renews it once that is due, so a pass that
    /// reads long before it writes keeps it.
    pub fn keep(&self, client: &impl Rest) {
        let elapsed = self.renewed.get().elapsed();
        if self.lost.borrow().is_none()
            && elapsed >= Duration::from_secs(RENEW_SECONDS)
            && elapsed < Duration::from_secs(LEASE_SECONDS - STOP_SECONDS)
            && let Err(Unconfirmed::Lost(why) | Unconfirmed::Unsure(why)) = self.renew(client)
        {
            *self.lost.borrow_mut() = Some(why);
        }
    }

    /// Why it no longer holds, if it does not.
    pub fn lost(&self) -> Option<String> {
        self.lost.borrow().clone()
    }

    /// Whether a write may still start: [`STOP_SECONDS`] before its expiry.
    fn in_time(&self) -> std::result::Result<(), String> {
        let elapsed = self.renewed.get().elapsed();
        if elapsed >= Duration::from_secs(LEASE_SECONDS - STOP_SECONDS) {
            return Err(format!(
                "not renewed {STOP_SECONDS} seconds before its expiry"
            ));
        }
        Ok(())
    }

    fn confirm(&self, client: &impl Rest) -> std::result::Result<(), Unconfirmed> {
        let in_time = || self.in_time().map_err(Unconfirmed::Unsure);
        in_time()?;
        if self.renewed.get().elapsed() >= Duration::from_secs(RENEW_SECONDS) {
            self.renew(client)?;
            // Its requests may have taken long enough to use the margin.
            return in_time();
        }
        let unreadable = |e: anyhow::Error| format!("unreadable: {e:#}");
        let sha = read_ref(client, &self.setting, &self.requests)
            .map_err(|e| Unconfirmed::Unsure(unreadable(e)))?;
        if sha.as_deref() == Some(self.sha.borrow().as_str()) {
            // So may the read's, with its retries.
            return in_time();
        }
        // The ref moved, so it is lost whatever its commit says.
        let lease = match &sha {
            Some(sha) => read_lease(client, &self.setting, sha, &self.requests),
            None => Ok(None),
        };
        Err(Unconfirmed::Lost(match lease {
            Ok(Some(lease)) => format!("{} holds it", lease.holder),
            Ok(None) => "another writer released or deleted it".into(),
            Err(e) => unreadable(e),
        }))
    }

    fn renew(&self, client: &impl Rest) -> std::result::Result<(), Unconfirmed> {
        let started = Instant::now();
        let now = OffsetDateTime::now_utc();
        let mut lease = self.lease.borrow().clone();
        let expires = lease::stamp(now + seconds(LEASE_SECONDS));
        let unsure = Unconfirmed::Unsure;
        lease.expires_at = expires.map_err(|e| unsure(format!("{e:#}")))?;
        let message = serde_json::to_string(&lease).map_err(|e| unsure(e.to_string()))?;
        let parent = self.sha.borrow().clone();
        match write(
            client,
            &self.setting,
            Some(&parent),
            &message,
            &self.requests,
        ) {
            Ok(Some(sha)) => {
                *self.sha.borrow_mut() = sha;
                *self.lease.borrow_mut() = lease;
                self.renewed.set(started);
                Ok(())
            }
            Ok(None) => Err(Unconfirmed::Lost(
                "another writer moved it before its renewal".into(),
            )),
            Err(e) => Err(unsure(format!("renewing it failed: {e:#}"))),
        }
    }

    /// Gives it back unless lost: what that did. Another writer that moved it
    /// since its last check, as a takeover does, is an error: it no longer
    /// held what it thought it did.
    pub fn release(&self, client: &impl Rest) -> Result<String> {
        let holder = self.lease.borrow().holder.clone();
        if self.lost.borrow().is_some() {
            return Ok(format!(
                "controller lease: not released by {holder}, as it was lost"
            ));
        }
        let parent = self.sha.borrow().clone();
        let message = format!("{RELEASED}{holder}");
        let moved = write(
            client,
            &self.setting,
            Some(&parent),
            &message,
            &self.requests,
        )
        .context("releasing the controller lease")?
        .is_none();
        let (admitted, requests) = (self.admitted.get(), self.requests.get());
        let after = format!("after {admitted} write(s) and {requests} lease request(s)");
        ensure!(
            !moved,
            "controller lease: another writer moved it before {holder} released it, {after}"
        );
        Ok(format!("controller lease: released by {holder} {after}"))
    }

    /// Where it was lost: why, and how many writes were admitted under it
    /// and how many were refused.
    fn lost_line(&self) -> Option<String> {
        self.lost().map(|why| {
            format!(
                "controller lease lost: {why}; {} write(s) admitted under it, {} refused",
                self.admitted.get(),
                self.refused.get()
            )
        })
    }

    /// The pass's report with what the lease did: taken, released, and,
    /// where it was lost, a failure saying how many writes were admitted
    /// under it and how many were refused, or where a save was skipped as
    /// it could not be confirmed, a failure saying so.
    pub(super) fn finish(&self, client: &impl Rest, ran: Result<Report>) -> Result<Report> {
        let released = self.release(client);
        let lost = self.lost_line();
        let mut report = match ran {
            Ok(report) => report,
            Err(error) => {
                let error = match lost {
                    Some(lost) => error.context(lost),
                    None => error,
                };
                return Err(match released {
                    Ok(_) => error,
                    Err(also) => error.context(format!("{also:#}")),
                });
            }
        };
        report.prepend_lines(vec![self.line.clone()]);
        if let Some(lost) = lost {
            report.failure(lost);
        } else if let Some(why) = self.unsaved.borrow().as_ref() {
            report.failure(format!(
                "controller lease not confirmed before saving: {why}; local files from then on not saved"
            ));
        }
        match released {
            Ok(line) => report.lines.push(line),
            Err(error) => report.failure(format!("{error:#}")),
        }
        Ok(report)
    }
}

/// What a writer other than the pass did: its work's result, none where
/// another holder had the lease, and the lease's own lines before and
/// after it.
pub struct Leased<T> {
    pub before: Vec<String>,
    pub ran: Option<T>,
    pub after: Vec<String>,
    /// Where the work succeeded but the lease was lost on the way or its
    /// release failed: why the command fails once it has reported what the
    /// work did, as [`Controller::finish`] keeps a pass's report.
    pub failure: Option<anyhow::Error>,
}

impl Leased<Vec<String>> {
    /// The work's lines between the lease's, and its failure.
    pub fn lines(self) -> (Vec<String>, Option<anyhow::Error>) {
        let lines = [self.before, self.ran.unwrap_or_default(), self.after].concat();
        (lines, self.failure)
    }
}

/// Runs `work`, a writer other than the pass (agent-board#1492), with its
/// requests through [`Fenced`]: where `setting` is set, only once it took
/// the lease, which it releases at the end. Finding it held, it runs nothing
/// and says who holds it until when; it does not wait, as a pass may hold
/// it for many minutes. A lease lost on the way, even where `work` carried
/// on past a refused write, or a failed release, fails it, saying how many
/// writes were admitted; where `work` succeeded, its result is kept beside
/// that [`Leased::failure`].
pub fn hold<C: Rest, T>(
    client: &C,
    setting: Option<&Setting>,
    work: impl FnOnce(&Fenced<'_, C, C>) -> Result<T>,
) -> Result<Leased<T>> {
    let controller = match setting {
        None => None,
        Some(setting) => {
            match holder().and_then(|holder| Controller::take(client, setting, &holder)) {
                Err(error) if error.is::<Held>() => {
                    return Ok(Leased {
                        before: vec![error.to_string()],
                        ran: None,
                        after: vec![],
                        failure: None,
                    });
                }
                taken => Some(taken?),
            }
        }
    };
    let lease = controller.as_ref().map(|held| (held, client));
    let ran = work(&Fenced {
        inner: client,
        lease,
    });
    let Some(held) = &controller else {
        return Ok(Leased {
            before: vec![],
            ran: Some(ran?),
            after: vec![],
            failure: None,
        });
    };
    let released = held.release(client);
    let lost = held.lost_line();
    let value = match ran {
        Ok(value) => value,
        Err(error) => {
            let error = match lost {
                Some(lost) => error.context(lost),
                None => error,
            };
            return Err(match released {
                Ok(_) => error,
                Err(also) => error.context(format!("{also:#}")),
            });
        }
    };
    let (after, also) = match released {
        Ok(line) => (vec![line], None),
        Err(error) => (vec![], Some(error)),
    };
    let failure = match (lost, also) {
        (Some(lost), Some(also)) => Some(anyhow::anyhow!(lost).context(format!("{also:#}"))),
        (Some(lost), None) => Some(anyhow::anyhow!(lost)),
        (None, also) => also,
    };
    Ok(Leased {
        before: vec![held.line.clone()],
        ran: Some(value),
        after,
        failure,
    })
}

/// A transport that checks the controller lease before each write it
/// sends, a REST request other than a GET or a GraphQL mutation, and keeps
/// it renewed before any request. `lease` reads and writes the lease with
/// its client, outside the fence. Without a lease it only passes requests on.
pub struct Fenced<'a, C, L> {
    pub inner: &'a C,
    pub lease: Option<(&'a Controller, &'a L)>,
}

impl<C, L: Rest> Fenced<'_, C, L> {
    fn admit(&self, write: bool) -> Result<()> {
        match self.lease {
            Some((controller, client)) if write => controller.check(client),
            Some((controller, client)) => {
                controller.keep(client);
                Ok(())
            }
            None => Ok(()),
        }
    }
}

impl<C: Rest, L: Rest> Rest for Fenced<'_, C, L> {
    fn check_request_admission(&self) -> Result<()> {
        self.inner.check_request_admission()
    }

    fn check_write_admission(&self) -> Result<()> {
        self.admit(true)?;
        self.inner.check_write_admission()
    }

    fn reserved_requests(&self) -> usize {
        let own = self.lease.map_or(0, |_| RESERVED_REQUESTS);
        own + self.inner.reserved_requests()
    }

    fn token_expiration(&self) -> Option<OffsetDateTime> {
        self.inner.token_expiration()
    }

    fn network_requests(&self) -> Option<usize> {
        self.inner.network_requests()
    }

    fn cache_context(&self) -> Option<String> {
        self.inner.cache_context()
    }

    fn revalidated_listing(&self, url: &str, body: &Value) {
        self.inner.revalidated_listing(url, body);
    }

    fn share_left(&self) -> Option<usize> {
        self.inner.share_left()
    }

    fn under_way(&self, on: bool) {
        self.inner.under_way(on);
    }

    fn route_pool(&self, rooms: Vec<(String, f64)>) -> Option<Result<String, String>> {
        self.inner.route_pool(rooms)
    }

    fn start_kind(&self, kind: &str) {
        self.inner.start_kind(kind);
    }

    fn preview_pool_start(&self, pool: &str) {
        self.inner.preview_pool_start(pool);
    }

    fn get(&self, url: &str, validator: Option<(&str, &str)>) -> Result<RestResponse> {
        self.admit(false)?;
        self.inner.get(url, validator)
    }

    fn get_fresh(&self, url: &str) -> Result<RestResponse> {
        self.admit(false)?;
        self.inner.get_fresh(url)
    }

    fn get_live(&self, url: &str) -> Result<RestResponse> {
        self.admit(false)?;
        self.inner.get_live(url)
    }

    fn send(&self, method: &str, url: &str, body: &Value) -> Result<(u16, Value)> {
        self.admit(method != "GET")?;
        self.inner.send(method, url, body)
    }

    fn send_observed(
        &self,
        method: &str,
        url: &str,
        body: &Value,
        attempted: &dyn Fn(),
    ) -> Result<(u16, Value)> {
        self.admit(method != "GET")?;
        self.inner.send_observed(method, url, body, attempted)
    }

    fn download(&self, url: &str, limit: u64) -> Result<Vec<u8>> {
        self.admit(false)?;
        self.inner.download(url, limit)
    }
}

impl<C: Transport, L: Rest> Transport for Fenced<'_, C, L> {
    fn graphql(&self, query: &str, variables: Value) -> Result<Value> {
        self.admit(is_mutation(query))?;
        self.inner.graphql(query, variables)
    }

    fn graphql_once(
        &self,
        query: &str,
        variables: &mut dyn FnMut() -> Result<Value>,
    ) -> Result<Value> {
        self.admit(true)?;
        self.inner.graphql_once(query, &mut || {
            let variables = variables()?;
            // A guarded read can renew the lease and discover that it was
            // lost. Check the local fence without another network round trip.
            if let Some((controller, _)) = self.lease
                && let Some(why) = controller.lost.borrow().as_ref()
            {
                controller.refused.set(controller.refused.get() + 1);
                return Err(Lost(why.clone()).into());
            }
            Ok(variables)
        })
    }
}

impl<C: crate::github::GraphQl, L: Rest> crate::github::GraphQl for Fenced<'_, C, L> {
    async fn graphql(&self, query: &str, variables: Value) -> Result<Value> {
        self.admit(is_mutation(query))?;
        self.inner.graphql(query, variables).await
    }
}

impl<C: Broker, L> Broker for Fenced<'_, C, L> {
    fn usage(&self, url: &str) -> Result<Value> {
        self.inner.usage(url)
    }

    fn grant(&self, url: &str) -> Result<Value> {
        self.inner.grant(url)
    }
}

#[cfg(test)]
mod tests;
