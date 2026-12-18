//! A controller lease ref for the commands' tests: in a private repository,
//! moved only by GitHub's fast forward, as `lease::write_commit` sends it.
use anyhow::{Context, Result};
use board_forge::github::API_ROOT;
use board_forge::poll::RestResponse;
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

pub(crate) const LEASE_REPO: &str = "cgwalters-forge/tracker";

pub(crate) const LEASE_REF: &str = "agent-board/controller";

/// The lease's `controllerLease` setting.
pub(crate) fn setting() -> Value {
    json!({"repository": LEASE_REPO, "ref": LEASE_REF})
}

#[derive(Default)]
pub(crate) struct LeaseRef {
    /// The ref's commit, and each commit's message and parent.
    pub head: RefCell<Option<String>>,
    commits: RefCell<BTreeMap<String, (String, Option<String>)>>,
    /// Whether a write moved it.
    pub taken: Cell<bool>,
}

impl LeaseRef {
    /// A lease `holder` took a minute ago for ten more.
    pub fn held_by(holder: &str) -> Self {
        let lease = Self::default();
        lease.take_over(holder);
        lease
    }

    /// Moves the ref to `holder`'s lease, taken a minute ago for ten more,
    /// as another writer may.
    pub fn take_over(&self, holder: &str) {
        let now = time::OffsetDateTime::now_utc();
        let stamp = |at: time::OffsetDateTime| {
            at.format(&time::format_description::well_known::Rfc3339)
                .unwrap()
        };
        let held = json!({"holder": holder, "taken_at": stamp(now - time::Duration::minutes(1)),
            "expires_at": stamp(now + time::Duration::minutes(10))});
        let sha = self.commit(held.to_string(), self.head.borrow().clone());
        *self.head.borrow_mut() = Some(sha);
    }

    /// Whether a holder other than [`RIVAL`] has it now.
    fn owned(&self) -> bool {
        let Some(head) = self.head.borrow().clone() else {
            return false;
        };
        let message = self.commits.borrow()[&head].0.clone();
        serde_json::from_str::<Value>(&message)
            .is_ok_and(|lease| lease["holder"].as_str().is_some_and(|h| h != RIVAL))
    }

    pub fn commit(&self, message: String, parent: Option<String>) -> String {
        let mut commits = self.commits.borrow_mut();
        let sha = format!("c{}", commits.len());
        commits.insert(sha.clone(), (message, parent));
        sha
    }

    /// The message of the ref's commit.
    pub fn message(&self) -> String {
        let head = self.head.borrow().clone().unwrap();
        self.commits.borrow()[&head].0.clone()
    }

    /// Whether `url` is the lease repository's.
    pub fn owns(url: &str) -> bool {
        url.starts_with(&format!("{API_ROOT}repos/{LEASE_REPO}"))
    }

    pub fn get(&self, url: &str) -> Result<RestResponse> {
        let path = url
            .strip_prefix(&format!("{API_ROOT}repos/{LEASE_REPO}"))
            .context(url.to_owned())?;
        let body = match path {
            "" => json!({"private": true}),
            _ if path == format!("/git/ref/{LEASE_REF}") => match self.head.borrow().as_ref() {
                Some(sha) => json!({"object": {"sha": sha}}),
                None => anyhow::bail!(board_forge::github::NotFound),
            },
            _ => {
                let sha = path
                    .strip_prefix("/git/commits/")
                    .context(path.to_owned())?;
                json!({"message": self.commits.borrow()[sha].0})
            }
        };
        Ok(RestResponse {
            status: 200,
            etag: None,
            last_modified: None,
            link: None,
            body,
        })
    }

    pub fn send(&self, method: &str, url: &str, body: &Value) -> Result<(u16, Value)> {
        let path = url
            .strip_prefix(&format!("{API_ROOT}repos/{LEASE_REPO}/git"))
            .context(url.to_owned())?;
        let parent = |sha: &str| self.commits.borrow()[sha].1.clone();
        let moved = (422, json!({"message": "Update is not a fast forward"}));
        Ok(match (method, path) {
            ("POST", "/trees") => (201, json!({"sha": "tree"})),
            ("POST", "/commits") => {
                let parent = body["parents"][0].as_str().map(str::to_owned);
                let message = body["message"].as_str().unwrap().to_owned();
                (201, json!({"sha": self.commit(message, parent)}))
            }
            ("POST", "/refs") if self.head.borrow().is_none() => {
                *self.head.borrow_mut() = body["sha"].as_str().map(str::to_owned);
                self.taken.set(true);
                (201, json!({}))
            }
            ("PATCH", _) => {
                let sha = body["sha"].as_str().unwrap();
                if parent(sha) != *self.head.borrow() {
                    return Ok(moved);
                }
                *self.head.borrow_mut() = Some(sha.to_owned());
                self.taken.set(true);
                (200, json!({}))
            }
            _ => anyhow::bail!("unexpected {method} {url}"),
        })
    }
}

/// What a writing command finds of the controller lease.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Found {
    /// No `controllerLease`: it takes none.
    Off,
    Free,
    /// Another holder has it for ten more minutes.
    Held,
    /// Free, until another holder takes it over right after this many of
    /// the command's writes.
    Lost(usize),
}

impl Found {
    pub const ALL: [Self; 3] = [Self::Off, Self::Free, Self::Held];

    pub fn forge(self, reads: BTreeMap<String, Value>) -> Forge {
        Forge {
            lease: match self {
                Self::Held => LeaseRef::held_by(RIVAL),
                Self::Off | Self::Free | Self::Lost(_) => LeaseRef::default(),
            },
            reads,
            writes: RefCell::default(),
            lost_after: match self {
                Self::Lost(n) => Some(n),
                _ => None,
            },
        }
    }

    /// Asserts what a command that printed `out` and ended `done` did: off,
    /// it made `writes` writes and left the lease alone; free, it made them
    /// each while it held the lease, and released it; held, it wrote nothing
    /// and said who holds it; lost, it made no write once it lost the lease,
    /// and failed saying so.
    pub fn assert_done(self, forge: &Forge, out: &str, done: Result<()>, writes: usize) {
        let writes = match self {
            Self::Held => 0,
            Self::Lost(n) => n,
            Self::Off | Self::Free => writes,
        };
        let made = forge.writes.borrow();
        assert_eq!(made.len(), writes, "{self:?}: {out}: {made:?}");
        let owned = made.iter().all(|(_, _, owned)| *owned);
        match self {
            Self::Off => {
                done.unwrap();
                assert!(forge.lease.head.borrow().is_none());
            }
            Self::Free => {
                done.unwrap();
                assert!(owned, "{made:?}");
                let message = forge.lease.message();
                assert!(message.starts_with("released by "), "{message}");
            }
            Self::Held => {
                done.unwrap();
                assert!(!forge.lease.taken.get());
                let held = format!("controller lease: held by {RIVAL} until ");
                assert!(out.starts_with(&held), "{out}");
                assert_eq!(out.lines().count(), 1, "{out}");
            }
            Self::Lost(_) => {
                assert!(owned, "{made:?}");
                let error = format!("{:#}", done.unwrap_err());
                assert!(error.contains("controller lease"), "{error}");
                assert!(forge.lease.message().contains(RIVAL));
            }
        }
    }
}

/// The other holder's id.
const RIVAL: &str = "rival1";

/// A forge of recorded reads, each answering the URLs that start with its
/// key where no longer key does, that answers and records every write, beside the lease ref. A
/// command takes it by reference, so that a test can read it afterwards.
#[derive(Default)]
pub(crate) struct Forge {
    pub lease: LeaseRef,
    pub reads: BTreeMap<String, Value>,
    /// Each write other than the lease's: its method and URL, and whether
    /// the command held the lease as it was sent.
    pub writes: RefCell<Vec<(String, String, bool)>>,
    /// After how many writes [`RIVAL`] takes the lease over.
    lost_after: Option<usize>,
}

impl board_forge::poll::Rest for &Forge {
    fn get(&self, url: &str, _: Option<(&str, &str)>) -> Result<RestResponse> {
        if LeaseRef::owns(url) {
            return self.lease.get(url);
        }
        let body = (self.reads.iter())
            .filter(|(key, _)| url.starts_with(key.as_str()))
            .max_by_key(|(key, _)| key.len())
            .with_context(|| format!("unrecorded {url}"))?
            .1;
        Ok(RestResponse {
            status: 200,
            etag: None,
            last_modified: None,
            link: None,
            body: body.clone(),
        })
    }

    fn send(&self, method: &str, url: &str, body: &Value) -> Result<(u16, Value)> {
        if LeaseRef::owns(url) {
            return self.lease.send(method, url, body);
        }
        let mut writes = self.writes.borrow_mut();
        writes.push((method.to_owned(), url.to_owned(), self.lease.owned()));
        if self.lost_after == Some(writes.len()) {
            self.lease.take_over(RIVAL);
        }
        Ok((201, json!({"id": 1})))
    }
}

impl board_forge::github::Transport for &Forge {
    fn graphql(&self, query: &str, _: Value) -> Result<Value> {
        anyhow::bail!("unrecorded GraphQL {query}")
    }
}
