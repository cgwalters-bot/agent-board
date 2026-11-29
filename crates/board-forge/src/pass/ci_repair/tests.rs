use super::*;
use crate::pass::lease::Dispatch;
use crate::pass::tests::config;

const DISPATCH: &str = "cgwalters-forge/tracker";
const WORK: &str = "cgwalters-forge/tar-rs";
const BOT: &str = "cgwalters-bot";
const DISPATCHES: &str = "repos/cgwalters-forge/tracker/actions/workflows/dispatch.yml/dispatches";

/// Called with the forge as the next claim commit is written: another start.
type Hook = Box<dyn FnOnce(&Forge)>;

/// `dispatchRepo`'s refs and commits (message, parent), the work
/// repository's open pull requests and each pull request's state, and what
/// a workflow dispatch is answered.
struct Forge {
    refs: RefCell<BTreeMap<String, String>>,
    commits: RefCell<BTreeMap<String, (String, Option<String>)>>,
    open: Vec<Value>,
    more: bool,
    states: BTreeMap<u64, &'static str>,
    hook: RefCell<Option<Hook>>,
    answer: u16,
    dispatched: Cell<usize>,
    /// Whether reading the claim ref fails.
    broken: bool,
}

impl Forge {
    fn new() -> Self {
        Self {
            refs: RefCell::default(),
            commits: RefCell::default(),
            open: Vec::new(),
            more: false,
            states: BTreeMap::new(),
            hook: RefCell::new(None),
            answer: 204,
            dispatched: Cell::new(0),
            broken: false,
        }
    }

    /// The forge with `repo`'s claim ref at a commit of `message`.
    fn at(self, message: &str) -> Self {
        self.commits
            .borrow_mut()
            .insert("c0".into(), (message.into(), None));
        self.refs.borrow_mut().insert(ref_name(WORK), "c0".into());
        self
    }

    /// The claim ref's commit message, if it exists.
    fn message(&self) -> Option<String> {
        let refs = self.refs.borrow();
        let sha = refs.get(&ref_name(WORK))?;
        Some(self.commits.borrow()[sha].0.clone())
    }

    fn claim(&self) -> Option<Claim> {
        serde_json::from_str(&self.message()?).ok()
    }
}

fn ok(body: Value) -> RestResponse {
    RestResponse {
        status: 200,
        etag: None,
        last_modified: None,
        link: None,
        body,
    }
}

impl Rest for Forge {
    fn get(&self, url: &str, _: Option<(&str, &str)>) -> Result<RestResponse> {
        let path = url.strip_prefix(API_ROOT).unwrap();
        let git = format!("repos/{DISPATCH}/git/");
        if path == format!("repos/{DISPATCH}") {
            return Ok(ok(json!({"private": true})));
        }
        if let Some(name) = path.strip_prefix(&format!("{git}ref/")) {
            if self.broken {
                return Ok(RestResponse {
                    status: 502,
                    ..ok(json!({"message": "Bad Gateway"}))
                });
            }
            return Ok(match self.refs.borrow().get(name) {
                Some(sha) => ok(json!({"ref": format!("refs/{name}"), "object": {"sha": sha}})),
                None => RestResponse {
                    status: 404,
                    ..ok(json!({"message": "Not Found"}))
                },
            });
        }
        if let Some(sha) = path.strip_prefix(&format!("{git}commits/")) {
            let (message, _) = self.commits.borrow()[sha].clone();
            return Ok(ok(json!({"sha": sha, "message": message})));
        }
        if path == format!("repos/{WORK}/pulls?state=open&per_page={OPEN_PULL_READS}") {
            let link = (self.more).then(|| format!("<{API_ROOT}{path}&page=2>; rel=\"next\""));
            return Ok(RestResponse {
                link,
                ..ok(Value::Array(self.open.clone()))
            });
        }
        if let Some(n) = path.strip_prefix(&format!("repos/{WORK}/pulls/")) {
            let state = self.states[&n.parse::<u64>().unwrap()];
            return Ok(ok(json!({"state": state})));
        }
        panic!("unexpected GET {path}")
    }

    fn send(&self, method: &str, url: &str, body: &Value) -> Result<(u16, Value)> {
        let path = url.strip_prefix(API_ROOT).unwrap();
        if path == DISPATCHES {
            self.dispatched.set(self.dispatched.get() + 1);
            return Ok((self.answer, json!({})));
        }
        let git = format!("repos/{DISPATCH}/git/");
        Ok(match (method, path.strip_prefix(&git).unwrap()) {
            ("POST", "trees") => (201, json!({"sha": "tree"})),
            ("POST", "commits") => {
                let hook = self.hook.borrow_mut().take();
                if let Some(hook) = hook {
                    hook(self);
                }
                let parent = body["parents"][0].as_str().map(str::to_owned);
                let mut commits = self.commits.borrow_mut();
                let sha = format!("c{}", commits.len());
                commits.insert(sha.clone(), (text(body, "/message").into(), parent));
                (201, json!({"sha": sha}))
            }
            ("POST", "refs") => {
                let name = text(body, "/ref").strip_prefix("refs/").unwrap();
                let mut refs = self.refs.borrow_mut();
                if refs.contains_key(name) {
                    return Ok((422, json!({"message": "Reference already exists"})));
                }
                refs.insert(name.into(), text(body, "/sha").into());
                (201, json!({}))
            }
            ("PATCH", name) => {
                assert_eq!(body["force"], false);
                let name = name.strip_prefix("refs/").unwrap();
                let sha = text(body, "/sha").to_owned();
                let parent = self.commits.borrow()[&sha].1.clone();
                let mut refs = self.refs.borrow_mut();
                match refs.get_mut(name) {
                    Some(at) if Some(&*at) == parent.as_ref() => *at = sha,
                    _ => return Ok((422, json!({"message": "Update is not a fast forward"}))),
                }
                (200, json!({}))
            }
            (method, path) => panic!("unexpected {method} {path}"),
        })
    }
}

/// The test configuration with `ciRepair`.
fn on() -> Config {
    config(json!({"ciRepair": true}))
}

fn now() -> OffsetDateTime {
    OffsetDateTime::parse("2026-11-29T12:00:00Z", &Rfc3339).unwrap()
}

fn issue(number: u64) -> ItemRef {
    ItemRef {
        number,
        ..crate::github::parse_github_issue(&format!("{WORK}#1"), None, DEFAULT_HOST).unwrap()
    }
}

/// A claim of `item`, taken `ago` seconds before [`now`], bound to `pull`.
fn claimed(item: u64, pull: Option<u64>, ago: i64) -> String {
    let taken = now() - time::Duration::seconds(ago);
    let claim = Claim {
        repo: WORK.into(),
        item,
        pull,
        taken_at: taken.format(&Rfc3339).unwrap(),
        expires_at: (taken + time::Duration::seconds(CLAIM_SECONDS))
            .format(&Rfc3339)
            .unwrap(),
    };
    serde_json::to_string(&claim).unwrap()
}

/// An open pull request of `author` from `branch` whose body is `body`.
fn pull(number: u64, author: &str, branch: &str, body: &str) -> Value {
    json!({"number": number, "user": {"login": author}, "head": {"ref": branch}, "body": body})
}

#[test]
fn ref_names_are_one_component_for_any_repository() {
    assert_eq!(
        ref_name("A/.github"),
        "agent-board/ci-repairs/612f2e676974687562"
    );
    assert_eq!(ref_name("a/.github"), ref_name("A/.GitHub"));
}

/// What a repository's claim says of a start of issue 7's repair: free,
/// held, or held and bound to the pull request found.
#[test]
fn check_admits_one_repair_per_repository_bound_to_its_pull_request() {
    let config = on();
    let fixes = |n: u64| format!("Fixes #{n}");
    let hour = 60 * 60;
    // (case, claim commit, open pull requests, pull states, held, bound)
    type Case<'a> = (
        &'a str,
        Option<String>,
        Vec<Value>,
        Vec<(u64, &'a str)>,
        Option<&'a str>,
        Option<u64>,
    );
    let cases: Vec<Case> = vec![
        ("no claim", None, vec![], vec![], None, None),
        (
            "given back",
            Some("given back".into()),
            vec![],
            vec![],
            None,
            None,
        ),
        (
            "another repo's claim",
            Some(claimed(5, None, hour).replace(WORK, "cgwalters-forge/other")),
            vec![],
            vec![],
            None,
            None,
        ),
        (
            "pending",
            Some(claimed(5, None, hour)),
            vec![],
            vec![],
            Some("has no pull request yet"),
            None,
        ),
        (
            "lapsed",
            Some(claimed(5, None, CLAIM_SECONDS)),
            vec![],
            vec![],
            None,
            None,
        ),
        (
            "own pending",
            Some(claimed(7, None, hour)),
            vec![],
            vec![],
            None,
            None,
        ),
        (
            "found",
            Some(claimed(5, None, hour)),
            vec![
                pull(9, BOT, "dispatch/5", &fixes(5)),
                pull(8, BOT, "dispatch/x", "Part of #5"),
            ],
            vec![],
            Some("CI repair cgwalters-forge/tar-rs#8 of cgwalters-forge/tar-rs#5 is open"),
            Some(8),
        ),
        (
            "found past its lapse",
            Some(claimed(5, None, 2 * CLAIM_SECONDS)),
            vec![pull(9, BOT, "dispatch/5", &fixes(5))],
            vec![],
            Some("tar-rs#9"),
            Some(9),
        ),
        (
            "own found",
            Some(claimed(7, None, hour)),
            vec![pull(9, BOT, "dispatch/7", &fixes(7))],
            vec![],
            Some("tar-rs#9 of cgwalters-forge/tar-rs#7 is open"),
            Some(9),
        ),
        // Only the bot's, from a dispatch branch, for the claim's issue.
        (
            "not its pull request",
            Some(claimed(5, None, hour)),
            vec![
                pull(9, "visitor", "dispatch/5", &fixes(5)),
                pull(10, BOT, "main", &fixes(5)),
                pull(11, BOT, "dispatch/6", &fixes(6)),
            ],
            vec![],
            Some("has no pull request yet"),
            None,
        ),
        (
            "not its pull request, lapsed",
            Some(claimed(5, None, CLAIM_SECONDS)),
            vec![pull(9, "visitor", "dispatch/5", &fixes(5))],
            vec![],
            None,
            None,
        ),
        // Bound, the pull request decides whatever its body says now.
        (
            "bound open",
            Some(claimed(5, Some(9), 3 * CLAIM_SECONDS)),
            vec![],
            vec![(9, "open")],
            Some("tar-rs#9 of cgwalters-forge/tar-rs#5 is open"),
            None,
        ),
        (
            "own bound open",
            Some(claimed(7, Some(9), hour)),
            vec![],
            vec![(9, "open")],
            Some("tar-rs#9"),
            None,
        ),
        (
            "bound closed",
            Some(claimed(5, Some(9), hour)),
            vec![],
            vec![(9, "closed")],
            None,
            None,
        ),
    ];
    for (case, message, open, states, held, bound) in cases {
        let mut forge = Forge::new();
        if let Some(message) = &message {
            forge = forge.at(message);
        }
        forge.open = open;
        forge.states = states.into_iter().collect();
        let found = read(&forge, &config, WORK).unwrap();
        let admission = check(&forge, &config, &issue(7), &found, now()).unwrap();
        match (held, admission) {
            (None, Admission::Free) => (),
            (Some(said), Admission::Held(why, claim)) => {
                assert!(why.contains(said), "{case}: {why}");
                let claim = claim.map(|c| (c.pull, Claim { pull: None, ..c }));
                let unbound = message
                    .as_deref()
                    .and_then(|m| serde_json::from_str(m).ok());
                assert_eq!(claim.as_ref().map(|c| c.0), bound.map(Some), "{case}");
                if let Some((_, rest)) = claim {
                    assert_eq!(Some(rest), unbound, "{case}");
                }
            }
            (held, admission) => panic!("{case}: expected {held:?}, got {admission:?}"),
        }
    }
    // A list that may leave the claim's pull request out cannot free it.
    let mut forge = Forge::new().at(&claimed(5, None, CLAIM_SECONDS));
    forge.more = true;
    let found = read(&forge, &config, WORK).unwrap();
    let error = check(&forge, &config, &issue(7), &found, now()).unwrap_err();
    assert!(error.to_string().contains("more than 100"), "{error}");
}

#[test]
fn claim_takes_a_free_ref_atomically_and_binds_a_holder() {
    let config = on();
    // Absent, it is created; lapsed, moved.
    for forge in [
        Forge::new(),
        Forge::new().at(&claimed(5, None, CLAIM_SECONDS)),
    ] {
        let taken = claim(&forge, &config, &issue(7), now()).unwrap().unwrap();
        assert_eq!((taken.item, taken.pull), (7, None));
        assert_eq!(forge.claim(), Some(taken.clone()));
        // A second start sees it held.
        let why = claim(&forge, &config, &issue(8), now())
            .unwrap()
            .unwrap_err();
        assert!(why.contains("tar-rs#7, claimed"), "{why}");
        // The start that sent nothing gives it back, and only its own.
        unclaim(&forge, &config, &taken, "given back").unwrap();
        assert_eq!(forge.message().as_deref(), Some("given back"));
        forge.refs.borrow_mut().insert(ref_name(WORK), "c0".into());
        forge
            .commits
            .borrow_mut()
            .insert("c0".into(), (claimed(9, None, 0), None));
        unclaim(&forge, &config, &taken, "given back").unwrap();
        assert_eq!(forge.claim().map(|c| c.item), Some(9));
    }
    // Of two starts that read it free, the one that writes second gets none.
    let forge = Forge::new();
    *forge.hook.borrow_mut() = Some(Box::new(|forge: &Forge| {
        let config = on();
        claim(forge, &config, &issue(5), now()).unwrap().unwrap();
    }));
    let why = claim(&forge, &config, &issue(7), now())
        .unwrap()
        .unwrap_err();
    assert!(why.contains("another start took"), "{why}");
    assert_eq!(forge.claim().map(|c| c.item), Some(5));
    // A holder whose pull request is found is bound to it.
    let mut forge = Forge::new().at(&claimed(5, None, 60));
    forge.open = vec![pull(9, BOT, "dispatch/5", "Closes #5")];
    let why = claim(&forge, &config, &issue(7), now())
        .unwrap()
        .unwrap_err();
    assert!(why.contains("tar-rs#9"), "{why}");
    let bound = forge.claim().unwrap();
    assert_eq!((bound.item, bound.pull), (5, Some(9)));
}

/// The dispatch takes the claim at its send, sends nothing past another
/// repair, and gives the claim back where GitHub turned the start down.
#[test]
fn dispatch_claims_at_the_send_and_gives_back_an_unsent_claim() {
    let config = on();
    let url = format!("{API_ROOT}{DISPATCHES}");
    for (answer, kept) in [(204, true), (422, false)] {
        let mut forge = Forge::new();
        forge.answer = answer;
        let item = issue(7);
        let dispatch = Dispatch {
            ci_repair: true,
            ..Dispatch::new((&forge, &forge), &config, (&item, "claude"), now())
        };
        let (status, _) = dispatch.send("POST", &url, &json!({})).unwrap();
        assert_eq!((status, forge.dispatched.get()), (answer, 1));
        assert_eq!(forge.claim().is_some(), kept, "{answer}");
    }
    // Held by another repair, or with a claim that cannot be read, it sends
    // nothing and is refused, so the plan's records are released.
    let item = issue(7);
    for (broken, said) in [(false, "tar-rs#5, claimed"), (true, "HTTP status 502")] {
        let mut forge = Forge::new().at(&claimed(5, None, 60));
        forge.broken = broken;
        let dispatch = Dispatch {
            ci_repair: true,
            ..Dispatch::new((&forge, &forge), &config, (&item, "claude"), now())
        };
        let error = dispatch.send("POST", &url, &json!({})).unwrap_err();
        assert!(error.is::<plan::Refused>(), "{error:#}");
        let message = error.to_string();
        assert!(message.starts_with("CI repair admission: "), "{message}");
        assert!(message.contains(said), "{message}");
        assert_eq!(forge.dispatched.get(), 0);
        assert!(!dispatch.sent.get());
    }
    // Off, the dispatch reads and writes no claim.
    let forge = Forge::new().at(&claimed(5, None, 60));
    let dispatch = Dispatch::new((&forge, &forge), &config, (&item, "claude"), now());
    dispatch.send("POST", &url, &json!({})).unwrap();
    assert_eq!(forge.dispatched.get(), 1);
}
