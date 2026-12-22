//! The release train, moved from tracker's `.github/release-train/train.cjs`:
//! cuts a release of the configured repository and moves its callers' pins,
//! one step a pass, as a person would by hand: the version bump PR, the
//! release workflow once it merges, the optional secure-host image PR once
//! published, the wrappers' pin PR, then each caller's pin PR once that merges. A release cut outside
//! the train is followed from the wrappers' pin bump on, so the "due" rule
//! governs only cutting releases. Every PR goes through its repository's
//! review and queue like any other.
//!
//! A pass keeps no state of its own: it reads the stage from GitHub, from
//! the one open tracking issue, its comments and the PRs on its branch, so a
//! lost or repeated pass neither skips nor repeats a step. Without `apply`
//! it only reads and prints each write as `would: ...`, line for line as
//! train.cjs printed it but for the release and wrappers steps it checks
//! more, so the two can be diffed on the same state.
use crate::github::{API_ROOT, Client, Transport, is_github_login};
use crate::poll::{Rest, check_keys, validate_repository, validate_workflow};
use crate::supervise::encode;
use crate::supervise::health::base64_decode;
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::Write;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use toml_edit::{Document, Item, Table, Value as TomlValue};

mod followed_pins;

/// Requests a pass may make, however the API answers, unless `requestLimit`
/// says otherwise.
pub const REQUEST_LIMIT: u32 = 200;
/// The largest `requestLimit`: discovery grows with the owner's
/// repositories, but a misconfigured limit must not spend the rate limit.
pub const MAX_REQUEST_LIMIT: u32 = 2000;
/// Maximum page size; inventory listings continue to an empty/short page.
pub const PAGE_SIZE: u64 = 100;
/// The most pages of `PAGE_SIZE` comments read from a tracking issue; a
/// longer issue is refused, as a dispatch record past it would be missed.
const COMMENT_PAGES: u64 = 10;
const COMMENT_CAPACITY: u64 = COMMENT_PAGES * PAGE_SIZE;
/// How a halt comment starts.
const HALTED: &str = "Halted: ";
/// The requests a halt keeps for its label and comment.
const HALT_REQUESTS: u32 = 2;
/// Most wrapper pin locations to print when the wrappers lack a single pin.
const WRAPPER_PIN_LOG_LIMIT: usize = 20;
/// Bound the number of repositories in a single head query.
const HEAD_BATCH_SIZE: usize = 25;
pub const CACHE_SCHEMA: &str = "agent-board.release-train-cache.v1";
/// Release notes carried into a pin bump's description, in characters.
const NOTES_LIMIT: usize = 30_000;
/// Holds quoted in a stall comment, in bytes, below GitHub's 65,536-character
/// comment limit; the pass output lists them all.
const HOLDS_LIMIT: usize = 60_000;
const CARGO_MANIFEST: &str = "Cargo.toml";
const CARGO_LOCK: &str = "Cargo.lock";
/// What the tracking issue says in place of a comment, or of a halt's
/// reason, that would name a repository it may not.
const NOT_PUBLIC_COMMENT: &str =
    "A step on a repository that is not public needs a look; the pass output names it.";
const NOT_PUBLIC_HALT: &str =
    "a step on a repository that is not public stalled, named in the pass output";
const SECURE_HOST_PIN: &str = "secure-host/Containerfile.pin";
const SECURE_HOST_IMAGE: &str = "ghcr.io/cgwalters-forge/secure-host";
// Repeated reference strings could otherwise multiply full YAML parses during
// scalar selection. Refuse excessive edit work, never a partial pin bump.
const MAX_WORKFLOW_REFERENCES: usize = 128;
/// A caller reference at this branch of the wrappers follows them on purpose:
/// it is never edited, and discovery checks once what the branch serves.
const FOLLOWED_BRANCH: &str = "main";
/// How many of the newest commits changing Cargo.toml to search for the one
/// that raised the workspace to the train's version, when another PR
/// superseded the train's bump.
const SUPERSEDING_COMMITS: u64 = 10;
/// The most `unreachedWorkflows` entries: a short list a person can review.
const MAX_UNREACHED_WORKFLOWS: usize = 32;

fn image_pin(version: &str, digest: &str) -> Result<String> {
    if !digest.strip_prefix("sha256:").is_some_and(|s| {
        s.len() == 64
            && s.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    }) {
        return stall("secure-host registry returned an invalid sha256 digest");
    }
    Ok(format!("FROM {SECURE_HOST_IMAGE}:v{version}@{digest}"))
}

fn repin_image(files: &[(String, String)], pin: &str) -> Result<Vec<(String, String)>> {
    let [(path, text)] = files else {
        return stall("expected one secure-host image pin");
    };
    let Some(rest) = text
        .trim()
        .strip_prefix(&format!("FROM {SECURE_HOST_IMAGE}:v"))
    else {
        return stall("unrecognized secure-host Containerfile.pin");
    };
    let Some((version, digest)) = rest.split_once('@') else {
        return stall("secure-host pin needs tag@digest");
    };
    parse_version(version)?;
    image_pin(version, digest)?;
    if text.trim() == pin {
        return stall("secure-host image is already pinned at this release");
    }
    Ok(vec![(path.clone(), format!("{pin}\n"))])
}

/// Bypass the release-tag forwarder: it predates the image that release
/// publishes. Only secure-host changes source; other actions stay on the release.
/// Only workflow `uses:` lines are action references: a wrapper file may be a
/// test whose strings name the action, including pins it must keep refusing.
fn repin_host(
    files: &[(String, String)],
    merge: &str,
    version: &str,
) -> Result<Vec<(String, String)>> {
    let mut found = 0;
    let mut out = files.to_vec();
    for (_, file) in &mut out {
        let mut moved = String::with_capacity(file.len());
        for line in file.split_inclusive('\n') {
            let mut line = line.to_owned();
            let step = line.trim_start();
            if step
                .strip_prefix("- ")
                .unwrap_or(step)
                .trim_start()
                .starts_with("uses:")
            {
                found += repin_host_line(&mut line, merge)?;
            }
            moved.push_str(&line);
        }
        *file = moved;
    }
    if found == 0 {
        return stall(format!("no secure-host action pin to move for v{version}"));
    }
    Ok(out)
}

/// Moves the secure-host references on one `uses:` line, returning how many.
fn repin_host_line(text: &mut String, merge: &str) -> Result<usize> {
    let mut found = 0;
    // Current wrappers check out policy's source for prepare and run.
    // Only this local forwarder is replaced; keep the checkout and all
    // inputs on the step untouched.
    let local = "./.agentic-job-source/secure-host";
    let replacement = format!("cgwalters-forge/actions/secure-host@{merge}");
    let mut from = 0;
    while let Some(at) = text[from..].find(local) {
        let start = from + at;
        let end = start + local.len();
        if !pin_boundary(&text[end..]) {
            // A configuration path under secure-host/ is not an action.
            from = end;
            continue;
        }
        text.replace_range(start..end, &replacement);
        from = start + replacement.len();
        found += 1;
    }
    for repo in ["cgwalters-forge/agentic-job", "cgwalters-forge/actions"] {
        let needle = format!("{repo}/secure-host@");
        let mut from = 0;
        while let Some(at) = text[from..].find(&needle) {
            let start = from + at;
            let end = start + needle.len();
            let pin = pin_at(&text[end..]).context("unrecognized secure-host action pin")?;
            let len = pin.len();
            if !pin_boundary(&text[end + len..]) {
                return stall("unrecognized secure-host action pin suffix");
            }
            let replacement = format!("cgwalters-forge/actions/secure-host@{merge}");
            text.replace_range(start..end + len, &replacement);
            from = start + replacement.len();
            found += 1;
        }
    }
    Ok(found)
}

fn pin_boundary(rest: &str) -> bool {
    rest.is_empty() || rest.starts_with([' ', '\t', '\n', '\r', '\'', '"', '`'])
}

/// Only exact configured workflow paths, never other actions/workflows in the
/// same repository. Fixtures opt into string scanning; workflows read jobs.uses.
/// A pin is a full commit SHA or `FOLLOWED_BRANCH`, which the caller resolves.
fn caller_pins(
    text: &str,
    wrappers: &Target,
    fixture: bool,
) -> Result<Vec<(usize, usize, String)>> {
    let paths: BTreeSet<_> = wrappers.files.iter().filter(|p| workflow_file(p)).collect();
    let reference = |s: &str| -> Result<Option<(String, String)>> {
        let Some((path, pin)) = s.split_once('@') else {
            return Ok(None);
        };
        let Some(path) = path.strip_prefix(&format!("{}/", wrappers.repository)) else {
            return Ok(None);
        };
        if !paths.contains(&path.to_owned()) {
            return Ok(None);
        }
        ensure!(
            full_sha(pin) || pin == FOLLOWED_BRANCH,
            "{}:{path} requires a full commit SHA or {FOLLOWED_BRANCH}, got {pin:?}",
            wrappers.repository
        );
        Ok(Some((path.into(), pin.into())))
    };
    if fixture {
        let mut found = vec![];
        for path in &paths {
            let needle = format!("{}/{path}@", wrappers.repository);
            for (at, _) in text.match_indices(&needle) {
                // Do not match another repository's suffix.
                if text[..at]
                    .chars()
                    .next_back()
                    .is_some_and(|c| !c.is_whitespace() && !"\"'`=([".contains(c))
                {
                    continue;
                }
                let start = at + needle.len();
                let len = text[start..]
                    .find(|c: char| c.is_whitespace() || "\"'`;,)]}".contains(c))
                    .unwrap_or(text.len() - start);
                let pin = &text[start..start + len];
                // `@main,old` in a string is not `@main`.
                ensure!(
                    pin != FOLLOWED_BRANCH || pin_boundary(&text[start + len..]),
                    "{}:{path} has an incomplete reference at {pin:?}",
                    wrappers.repository
                );
                reference(&format!("{needle}{pin}"))?;
                found.push((start, len, (*path).clone()));
            }
        }
        found.sort();
        return Ok(found);
    }
    let workflow = caller_workflow(text)?;
    let Some(jobs) = workflow
        .get("jobs")
        .and_then(serde_yaml_ng::Value::as_mapping)
    else {
        return Ok(vec![]);
    };
    let mut refs = BTreeSet::new();
    for job in jobs.values() {
        if let Some(uses) = job.get("uses").and_then(serde_yaml_ng::Value::as_str)
            && let Some((path, pin)) = reference(uses)?
        {
            refs.insert((path, pin));
        }
    }
    // YAML supplies the actual references; locate their exact scalar spelling
    // for a minimal edit. Unsupported escaped scalars fail rather than omit.
    let mut found = vec![];
    for (path, pin) in refs {
        let needle = format!("{}/{path}@{pin}", wrappers.repository);
        let mut located = false;
        for (at, _) in text.match_indices(&needle) {
            let start = at + needle.len() - pin.len();
            found.push((start, pin.len(), path.clone()));
            located = true;
        }
        ensure!(located, "unsupported escaped workflow reference {needle}");
    }
    found.sort();
    Ok(found)
}

fn workflow_file(path: &str) -> bool {
    path.strip_prefix(".github/workflows/").is_some_and(|name| {
        !name.contains('/') && (name.ends_with(".yml") || name.ends_with(".yaml"))
    })
}

fn full_sha(pin: &str) -> bool {
    pin.len() == 40
        && pin
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn caller_workflow(text: &str) -> Result<serde_yaml_ng::Value> {
    let mut value: serde_yaml_ng::Value =
        serde_yaml_ng::from_str(text).context("decode caller workflow YAML")?;
    value
        .apply_merge()
        .context("expand caller workflow YAML merges")?;
    Ok(value)
}

fn set_caller_pins(
    value: &mut serde_yaml_ng::Value,
    wrappers: &Target,
    from: &BTreeSet<&str>,
    to: &str,
) {
    if let Some(jobs) = value
        .get_mut("jobs")
        .and_then(serde_yaml_ng::Value::as_mapping_mut)
    {
        for job in jobs.values_mut() {
            if let Some(uses) = job.get_mut("uses")
                && let Some(reference) = uses.as_str()
                && let Some((target, pin)) = reference.split_once('@')
                && from.contains(pin)
                && wrappers
                    .files
                    .iter()
                    .any(|p| workflow_file(p) && target == format!("{}/{p}", wrappers.repository))
            {
                *uses = serde_yaml_ng::Value::String(format!("{target}@{to}"));
            }
        }
    }
}

fn repin_caller(
    files: &[(String, String)],
    wrappers: &Target,
    project: &str,
    to: &Pin,
    mut moves_forward: impl FnMut(&str, &str) -> Result<bool>,
) -> Result<Vec<(String, String)>> {
    ensure!(full_sha(&to.pin), "wrappers merge is not a full commit SHA");
    let mut out = vec![];
    for (path, text) in files {
        let pins = caller_pins(text, wrappers, !workflow_file(path))?;
        ensure!(
            !pins.is_empty(),
            "{path} no longer pins a configured wrapper"
        );
        let mut from = BTreeSet::new();
        for &(start, len, _) in &pins {
            let pin = &text[start..start + len];
            if moves_forward(path, pin)? {
                from.insert(pin);
            }
        }
        if from.is_empty() {
            continue;
        }
        let expected = if workflow_file(path) {
            ensure!(
                pins.len() <= MAX_WORKFLOW_REFERENCES,
                "{path}: workflow reference edit budget exhausted"
            );
            let mut value = caller_workflow(text)?;
            set_caller_pins(&mut value, wrappers, &from, &to.pin);
            Some(value)
        } else {
            None
        };
        let mut moved = text.clone();
        for (start, len, _) in pins.into_iter().rev() {
            if !from.contains(&text[start..start + len]) {
                continue;
            }
            let mut candidate = moved.clone();
            candidate.replace_range(start..start + len, &to.pin);
            if let Some(expected) = &expected {
                let mut value = caller_workflow(&candidate)?;
                set_caller_pins(&mut value, wrappers, &from, &to.pin);
                if value != *expected {
                    continue;
                }
            }
            moved = candidate;
        }
        let named = format!("{project} ");
        moved = moved
            .split_inclusive('\n')
            .map(|line| {
                if !wrappers
                    .files
                    .iter()
                    .any(|p| line.contains(&format!("{}/{p}@{}", wrappers.repository, to.pin)))
                {
                    return line.to_owned();
                }
                match named_version(line, &named) {
                    Some(old) => {
                        replace_after(line, &named, |s| named_at(s, named.len()), old, &to.version)
                    }
                    None => line.to_owned(),
                }
            })
            .collect();
        if let Some(expected) = expected {
            ensure!(
                caller_workflow(&moved)? == expected,
                "{path}: pin edit would change more than workflow jobs.uses; unsupported layout"
            );
        }
        if moved != *text {
            out.push((path.clone(), moved));
        }
    }
    Ok(out)
}
const HOUR_MS: f64 = 3_600_000.0;
/// How long a dispatched release run may take to show in the listing.
const DISPATCH_GRACE: time::Duration = time::Duration::HOUR;
/// How long an open step PR may go without checks on its head.
const STEP_GRACE: time::Duration = time::Duration::HOUR;
/// Reads to diagnose a step PR: both check listings for its head and its
/// test merge commit, and the PR itself.
const STEP_PROBE: u32 = 5;
const KEYS: &[&str] = &[
    "bot",
    "release",
    "tracking",
    "threshold",
    "intervalHours",
    "labels",
    "wrappers",
    "callers",
    "secureHost",
    "requestLimit",
    "unreachedWorkflows",
    "followReleasePins",
];

/// A problem with what is to be edited rather than with the API: retrying
/// would not help, so the train stalls for a person instead.
#[derive(Debug)]
pub struct Stall(pub String);

impl std::fmt::Display for Stall {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Stall {}

fn stall<T>(message: impl Into<String>) -> Result<T> {
    Err(Stall(message.into()).into())
}

/// A response outside 2xx: GitHub answered, about what is or is not there.
#[derive(Debug)]
pub struct Http {
    pub method: String,
    pub path: String,
    pub status: u16,
}

impl std::fmt::Display for Http {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}: HTTP {}", self.method, self.path, self.status)
    }
}

impl std::error::Error for Http {}

fn status(error: &anyhow::Error) -> Option<u16> {
    error.downcast_ref::<Http>().map(|e| e.status)
}

/// GitHub API reads and writes. REST paths such as `/repos/O/R/issues` return
/// [`Http`] for unsuccessful HTTP statuses.
pub trait Api {
    fn request(&self, method: &str, path: &str, body: &Value) -> Result<Value>;

    /// Read GraphQL data, rejecting any partial response.
    fn graphql(&self, query: &str, variables: Value) -> Result<Value>;

    fn cache_context(&self) -> Option<String> {
        None
    }

    /// A cache hit still makes a conditional request. Only discovery uses it;
    /// identities, inventories, branch heads, fork parents and edit inputs don't.
    fn discovery_get(&self, path: &str, _previous: Option<&Value>) -> Result<Value> {
        Ok(json!({"body": self.request("GET", path, &Value::Null)?}))
    }

    /// Resolve the tag once and verify its digest's attestation against the
    /// release workflow and reviewed source commit. No unverified digest may
    /// be returned. Implementations must bound their external requests.
    fn secure_host_digest(&self, _version: &str, _source: &str, _workflow: &str) -> Result<String> {
        stall("secure-host registry verification is unavailable")
    }
}

impl Api for Client {
    fn graphql(&self, query: &str, variables: Value) -> Result<Value> {
        Transport::graphql(self, query, variables)
    }

    fn cache_context(&self) -> Option<String> {
        Rest::cache_context(self)
    }

    fn discovery_get(&self, path: &str, previous: Option<&Value>) -> Result<Value> {
        let url = format!("{API_ROOT}{}", path.trim_start_matches('/'));
        let validator = previous
            .and_then(|v| v["etag"].as_str())
            .map(|v| ("If-None-Match", v));
        let response = Rest::get(self, &url, validator)?;
        match response.status {
            200 => Ok(json!({"body": response.body, "etag": response.etag})),
            304 if validator.is_some() => previous.cloned().context("304 without cached discovery"),
            status => anyhow::bail!("GET {path}: HTTP {status}"),
        }
    }

    fn request(&self, method: &str, path: &str, body: &Value) -> Result<Value> {
        let url = format!("{API_ROOT}{}", path.trim_start_matches('/'));
        let (status, body) = Rest::send(self, method, &url, body)?;
        if !(200..300).contains(&status) {
            return Err(Http {
                method: method.into(),
                path: path.split('?').next().unwrap_or_default().into(),
                status,
            }
            .into());
        }
        Ok(body)
    }
}

/// A repository the train opens PRs on, from the bot's fork of it.
#[derive(Clone, Debug)]
pub struct Target {
    pub repository: String,
    /// Configured, as forks need not share their parent's name, and checked
    /// before a push: a fork of another repository could never be its PR.
    pub fork: String,
    /// The files whose pin the train moves; for the release itself, the
    /// nested Cargo files its version bump raises besides the root ones.
    pub files: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Labels {
    /// On a merged PR: release at once.
    pub urgent: String,
    /// On a merged PR: a minor rather than a patch release.
    pub breaking: String,
    /// The tracking issues'.
    pub tracking: String,
    /// Halts a train until a person removes it.
    pub stalled: String,
}

/// The train's configuration file, from the caller's default branch.
#[derive(Clone, Debug)]
pub struct Config {
    /// The bot whose token runs the pass: only its tracking issues count,
    /// as anyone may open one with the same title.
    pub bot: String,
    pub release: Target,
    release_lock_packages: BTreeMap<String, BTreeSet<String>>,
    /// The release repository's workflow that tags and publishes a version
    /// given as its `version` input.
    pub workflow: String,
    /// Where the tracking issues are.
    pub tracking: String,
    /// Merged PRs that make a release due, at most once per `interval_hours`.
    pub threshold: usize,
    pub interval_hours: f64,
    pub labels: Labels,
    /// The repository whose workflows wrap the release's, pinned by the
    /// release tag's commit: a tag can move after its review.
    pub wrappers: Target,
    /// Additive files and verified fork overrides, not the caller inventory.
    pub callers: Vec<Target>,
    /// Off unless configured: publish the image pin before its consumers.
    pub secure_host: Option<Target>,
    /// Requests a pass may make, [`REQUEST_LIMIT`] unless configured.
    pub request_limit: u32,
    /// Off unless configured: files in the wrappers' `.github/workflows`
    /// that no caller runs, directly or nested, left out when comparing
    /// those workflows at two commits, so CI edits do not hold the train.
    pub unreached_workflows: BTreeSet<String>,
    /// Compare reached release pins instead of workflow trees for `@main` only.
    pub follow_release_pins: bool,
}

fn text(value: &Value, key: &str, what: &str) -> Result<String> {
    value[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .with_context(|| format!("{what} needs {key}, a string"))
}

/// A path in a repository, which goes into an API path with the bot's token.
fn validate_path(path: &str) -> Result<()> {
    ensure!(
        !path.is_empty()
            && path
                .split('/')
                .all(|p| !p.is_empty() && p != "." && p != ".."),
        "invalid file {path:?}: expected a path such as .github/workflows/review.yml"
    );
    Ok(())
}

/// `unreachedWorkflows`: plain file names, none a configured wrapper, which
/// callers do run.
fn unreached_workflows(value: &Value, wrappers: &Target) -> Result<BTreeSet<String>> {
    let Some(names) = value.get("unreachedWorkflows") else {
        return Ok(BTreeSet::new());
    };
    let names = names
        .as_array()
        .filter(|n| n.len() <= MAX_UNREACHED_WORKFLOWS)
        .with_context(|| {
            format!(
                "unreachedWorkflows must be a list of at most {MAX_UNREACHED_WORKFLOWS} file names"
            )
        })?;
    let mut out = BTreeSet::new();
    for name in names {
        let name = name
            .as_str()
            .filter(|n| !n.is_empty() && *n != "." && *n != ".." && !n.contains('/'))
            .with_context(|| {
                format!(
                    "invalid unreachedWorkflows entry {name}: expected a file name such as ci.yml"
                )
            })?;
        let path = format!(".github/workflows/{name}");
        ensure!(
            !wrappers.files.contains(&path),
            "unreachedWorkflows lists {name}, but callers run {path}"
        );
        out.insert(name.to_owned());
    }
    Ok(out)
}

fn target(value: &Value, what: &str, keys: &[&str]) -> Result<Target> {
    check_keys(&[keys], value, what)?;
    let repository = text(value, "repository", what)?;
    let fork = text(value, "fork", what)?;
    validate_repository(&repository)?;
    validate_repository(&fork)?;
    let mut files = vec![];
    // The release's are optional: its root Cargo files are always edited.
    let optional = what == "release" && value.get("files").is_none();
    if keys.contains(&"files") && !optional {
        for file in value["files"]
            .as_array()
            .filter(|f| what != "wrappers" || !f.is_empty())
            .with_context(|| format!("{what} needs files, a list of paths"))?
        {
            let file = file.as_str().context("a file is not a string")?;
            validate_path(file)?;
            files.push(file.to_owned());
        }
    }
    Ok(Target {
        repository,
        fork,
        files,
    })
}

impl Config {
    pub fn from_json(value: &Value) -> Result<Self> {
        let what = "release-train config";
        check_keys(&[KEYS], value, what)?;
        let bot = text(value, "bot", what)?;
        ensure!(is_github_login(&bot), "invalid bot {bot:?}");
        let release = target(
            &value["release"],
            "release",
            &["repository", "fork", "workflow", "files", "lockPackages"],
        )?;
        for (i, file) in release.files.iter().enumerate() {
            ensure!(
                !release.files[..i].contains(file),
                "release lists {file} twice"
            );
            ensure!(
                file.contains('/') && [CARGO_MANIFEST, CARGO_LOCK].contains(&file_name(file)),
                "invalid release file {file:?}: expected a nested {CARGO_MANIFEST} or {CARGO_LOCK}"
            );
        }
        let release_lock_packages: BTreeMap<String, BTreeSet<String>> = value["release"]
            .get("lockPackages")
            .map(|v| serde_json::from_value(v.clone()).context("invalid release.lockPackages"))
            .transpose()?
            .unwrap_or_default();
        for (path, names) in &release_lock_packages {
            ensure!(
                release.files.contains(path) && file_name(path) == CARGO_LOCK,
                "release.lockPackages names {path}, which is not a configured nested lockfile"
            );
            ensure!(
                !names.is_empty() && names.iter().all(|name| !name.is_empty()),
                "release.lockPackages needs package names for {path}"
            );
        }
        for path in release.files.iter().filter(|p| file_name(p) == CARGO_LOCK) {
            ensure!(
                release_lock_packages.contains_key(path),
                "release.lockPackages needs package names for {path}"
            );
        }
        let workflow = text(&value["release"], "workflow", "release")?;
        validate_workflow(&workflow)?;
        let tracking = text(value, "tracking", what)?;
        validate_repository(&tracking)?;
        let threshold = value["threshold"]
            .as_u64()
            .context("threshold is not a count")?;
        let interval_hours = value["intervalHours"]
            .as_f64()
            .filter(|h| *h >= 0.0)
            .context("intervalHours is not a number of hours")?;
        let labels = &value["labels"];
        check_keys(
            &[&["urgent", "breaking", "tracking", "stalled"]],
            labels,
            "labels",
        )?;
        let label = |key| text(labels, key, "labels");
        let labels = Labels {
            urgent: label("urgent")?,
            breaking: label("breaking")?,
            tracking: label("tracking")?,
            stalled: label("stalled")?,
        };
        let files = &["repository", "fork", "files"];
        let wrappers = target(&value["wrappers"], "wrappers", files)?;
        let secure_host = value
            .get("secureHost")
            .map(|v| -> Result<Target> {
                let fork = text(v, "fork", "secureHost")?;
                check_keys(&[&["fork"]], v, "secureHost")?;
                validate_repository(&fork)?;
                ensure!(
                    release.repository == "cgwalters-forge/agentic-job",
                    "secureHost requires release.repository cgwalters-forge/agentic-job"
                );
                Ok(Target {
                    repository: "cgwalters-forge/actions".into(),
                    fork,
                    files: vec![SECURE_HOST_PIN.into()],
                })
            })
            .transpose()?;
        let callers = value
            .get("callers")
            .map(|v| v.as_array().context("callers is not a list"))
            .transpose()?
            .into_iter()
            .flatten()
            .map(|c| target(c, "caller", files))
            .collect::<Result<_>>()?;
        let request_limit = value
            .get("requestLimit")
            .map(|v| {
                v.as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .filter(|n| (1..=MAX_REQUEST_LIMIT).contains(n))
                    .with_context(|| {
                        format!("requestLimit must be a count from 1 to {MAX_REQUEST_LIMIT}")
                    })
            })
            .transpose()?
            .unwrap_or(REQUEST_LIMIT);
        let unreached_workflows = unreached_workflows(value, &wrappers)?;
        let follow_release_pins = value
            .get("followReleasePins")
            .map(|v| v.as_bool().context("followReleasePins must be a boolean"))
            .transpose()?
            .unwrap_or(false);
        Ok(Self {
            bot,
            release,
            release_lock_packages,
            workflow,
            tracking,
            threshold: usize::try_from(threshold).unwrap_or(usize::MAX),
            interval_hours,
            labels,
            wrappers,
            callers,
            secure_host,
            request_limit,
            unreached_workflows,
            follow_release_pins,
        })
    }

    /// The release repository's name, which names its versions in titles
    /// and beside commit pins ("agentic-job v0.6.4").
    fn project(&self) -> &str {
        self.release
            .repository
            .split_once('/')
            .map_or("", |(_, name)| name)
    }
}

/// `MAJOR.MINOR.PATCH`, each decimal digits.
fn semver(version: &str) -> Option<[u64; 3]> {
    let mut parts = version.split('.').map(|p| {
        p.bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| p.parse().ok())
            .flatten()
    });
    let v = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(v)
}

fn parse_version(version: &str) -> Result<[u64; 3]> {
    semver(version).map_or_else(|| stall(format!("not a version: {version}")), Ok)
}

/// The version after `version`: a minor bump if `breaking`, else a patch.
pub fn next_version(version: &str, breaking: bool) -> Result<String> {
    let [major, minor, patch] = parse_version(version)?;
    Ok(match breaking {
        true => format!("{major}.{}.0", minor + 1),
        false => format!("{major}.{minor}.{}", patch + 1),
    })
}

/// Whether version `a` is older than `b`.
pub fn older(a: &str, b: &str) -> Result<bool> {
    Ok(parse_version(a)? < parse_version(b)?)
}

/// A PR merged since the last release.
#[derive(Clone, Debug)]
pub struct Merged {
    pub number: u64,
    pub title: String,
    pub labels: Vec<String>,
}

/// Why a release is due, or none.
pub fn due(
    merged: &[Merged],
    published: OffsetDateTime,
    now: OffsetDateTime,
    config: &Config,
) -> Option<String> {
    let urgent = &config.labels.urgent;
    if merged.is_empty() {
        return None;
    }
    if merged.iter().any(|p| p.labels.contains(urgent)) {
        return Some(format!("a {urgent} fix merged"));
    }
    let since = (now - published).whole_milliseconds() as f64;
    if merged.len() < config.threshold || since < config.interval_hours * HOUR_MS {
        return None;
    }
    Some(format!("{} pull requests merged", merged.len()))
}

/// A PR of the train, as its listing shows it.
#[derive(Clone, Debug, Default)]
pub struct Pull {
    pub state: String,
    pub merged_at: Option<String>,
    pub html_url: String,
    pub merge_commit_sha: Option<String>,
    /// Why the PR on the train's branch is not its step: it is from another
    /// repository or goes into a branch other than the default, whose
    /// review gate it would then have skipped.
    pub stray: Option<String>,
    /// An open step past `STEP_GRACE` can be checked if it holds up the train.
    pub waiting_head: Option<WaitingHead>,
}

/// The PR and head to check if this step would otherwise wait.
#[derive(Clone, Debug, PartialEq)]
pub struct WaitingHead {
    repository: String,
    number: Option<u64>,
    sha: String,
    url: String,
}

impl Pull {
    fn merged(&self) -> bool {
        self.merged_at.is_some()
    }

    fn closed_unmerged(&self) -> bool {
        self.state == "closed" && !self.merged()
    }

    fn wait(&self, what: &str) -> Step {
        Step::wait_for(
            what,
            self.waiting_head
                .iter()
                .map(|head| (what.into(), head.clone())),
        )
    }
}

fn merged_into(pr: &Value, repo: &str, base: &str, sha: &str) -> bool {
    pr["merged_at"].as_str().is_some_and(|m| !m.is_empty())
        && pr["merge_commit_sha"].as_str() == Some(sha)
        && pr["base"]["repo"]["full_name"].as_str() == Some(repo)
        && pr["base"]["ref"].as_str() == Some(base)
}

/// The newest run of the release workflow that the train dispatched: by the
/// bot, at the commit its dispatch comment names.
#[derive(Clone, Debug)]
pub struct Run {
    pub status: String,
    pub conclusion: Option<String>,
}

/// What GitHub shows of an open train; a PR is none until it is opened.
#[derive(Clone, Debug, Default)]
pub struct Facts {
    pub bump: Option<Pull>,
    /// The release of the train's version, if it is out.
    pub release: Option<Value>,
    pub run: Option<Run>,
    /// How long ago the train recorded its dispatch of the release workflow
    /// on the tracking issue, if it did.
    pub dispatched: Option<time::Duration>,
    pub wrappers: Option<Pull>,
    pub secure_host_enabled: bool,
    pub secure_host: Option<Pull>,
    /// Each caller's repository and PR.
    pub callers: Vec<(String, Option<Pull>)>,
    /// Why callers following the wrappers' `FOLLOWED_BRANCH`, or pinned to
    /// a commit the train cannot move, may not run the merged wrappers bump.
    pub holds: Vec<String>,
}

/// What a caller's commit pin of the wrappers is to the wrappers merge.
#[derive(Clone, Debug)]
enum CallerPin {
    /// An ancestor, which the train moves to the merge.
    Behind,
    /// A descendant whose workflows match the merge's.
    Current,
    /// Neither, which the train leaves alone and which holds done, and why.
    Held(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Bump,
    Release,
    SecureHost,
    Wrappers,
    /// The callers without a PR yet.
    Callers(Vec<String>),
    Done,
    Wait(String),
    Stall(String),
    WaitFor {
        reason: String,
        pulls: Vec<(String, WaitingHead)>,
    },
}

impl Step {
    fn wait_for(reason: &str, pulls: impl IntoIterator<Item = (String, WaitingHead)>) -> Self {
        let pulls: Vec<_> = pulls.into_iter().collect();
        if pulls.is_empty() {
            Self::Wait(reason.into())
        } else {
            Self::WaitFor {
                reason: reason.into(),
                pulls,
            }
        }
    }
}

impl std::fmt::Display for Step {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Step::Bump => f.write_str("bump"),
            Step::Release => f.write_str("release"),
            Step::SecureHost => f.write_str("secure-host"),
            Step::Wrappers => f.write_str("wrappers"),
            Step::Callers(_) => f.write_str("callers"),
            Step::Done => f.write_str("done"),
            Step::Wait(reason) | Step::WaitFor { reason, .. } => write!(f, "wait ({reason})"),
            Step::Stall(reason) => write!(f, "stall ({reason})"),
        }
    }
}

/// The next step of an open train.
pub fn next(f: &Facts) -> Step {
    let closed = |pr: &Pull, what: &str| match &pr.stray {
        Some(why) => Some(Step::Stall(format!("{what} {why}"))),
        None => pr
            .closed_unmerged()
            .then(|| Step::Stall(format!("{what} was closed unmerged"))),
    };
    let bump_open = f.bump.as_ref().is_some_and(|b| b.state == "open");
    // A release that is out, whoever cut it, needs no bump: the train
    // follows it from the wrappers on. But not past its own bump still
    // open: merged later, that would raise main to a version already
    // released.
    if f.release.is_some() && bump_open {
        return Step::Stall(
            "the version was released while its version bump is still open; close the bump".into(),
        );
    }
    if f.release.is_none() {
        let Some(bump) = &f.bump else {
            return Step::Bump;
        };
        if let Some(stall) = closed(bump, "the version bump") {
            return stall;
        }
        if !bump.merged() {
            return bump.wait("the version bump");
        }
        return match (&f.run, f.dispatched) {
            (None, None) => Step::Release,
            // Dispatched, but its run is not listed yet: never dispatched
            // twice, and given up on once it should long have shown.
            (None, Some(ago)) if ago < DISPATCH_GRACE => {
                Step::Wait("release.yml to start".into())
            }
            (None, Some(_)) => Step::Stall(
                "no run of release.yml shows since the train dispatched it; release by hand, or delete the dispatch comment to dispatch again".into(),
            ),
            (Some(run), _) if run.status != "completed" => Step::Wait("release.yml".into()),
            // Not dispatched again: a failed release needs a look first.
            (Some(run), _) => Step::Stall(format!(
                "release.yml ended {} without a release",
                run.conclusion.as_deref().unwrap_or("null")
            )),
        };
    }
    if f.secure_host_enabled {
        let Some(image) = &f.secure_host else {
            return Step::SecureHost;
        };
        if let Some(stall) = closed(image, "the secure-host pin bump") {
            return stall;
        }
        if !image.merged() {
            return image.wait("the secure-host pin bump");
        }
    }
    let Some(wrappers) = &f.wrappers else {
        return Step::Wrappers;
    };
    if let Some(stall) = closed(wrappers, "the wrappers' pin bump") {
        return stall;
    }
    if !wrappers.merged() {
        return wrappers.wait("the wrappers' pin bump");
    }
    let missing: Vec<String> = f
        .callers
        .iter()
        .filter(|(_, pr)| pr.is_none())
        .map(|(repo, _)| repo.clone())
        .collect();
    if !missing.is_empty() {
        return Step::Callers(missing);
    }
    for (repo, pr) in &f.callers {
        if let Some(stall) = pr
            .as_ref()
            .and_then(|pr| closed(pr, &format!("{repo}'s pin bump")))
        {
            return stall;
        }
    }
    if f.callers
        .iter()
        .all(|(_, pr)| pr.as_ref().is_some_and(Pull::merged))
    {
        // Pinned callers never wait on holds, but done claims them too.
        if !f.holds.is_empty() {
            return Step::Stall(joined_holds(&f.holds));
        }
        return Step::Done;
    }
    Step::wait_for(
        "the review.yml pin bumps",
        f.callers.iter().filter_map(|(repo, pr)| {
            let head = pr
                .as_ref()
                .filter(|pr| !pr.merged())?
                .waiting_head
                .as_ref()?;
            Some((format!("{repo}'s pin bump"), head.clone()))
        }),
    )
}

/// The holds the public tracking issue may show: `held` pins in public
/// callers are named, the others only counted, which the pass output lists.
/// The count comes first, so `joined_holds` cannot cut it.
fn issue_holds(followed: Option<String>, held: &BTreeMap<String, bool>) -> Vec<String> {
    let private = held.values().filter(|public| !**public).count();
    let count = (private > 0).then(|| {
        format!("held pins in callers that are not public: {private}, listed in the pass output")
    });
    let public = held
        .iter()
        .filter(|(_, public)| **public)
        .map(|(hold, _)| hold.clone());
    count.into_iter().chain(followed).chain(public).collect()
}

/// Whether `text` names `repo` other than within a longer name, such as
/// `xowner/repo`, `owner/repo-two`, `owner/repo.io` or `owner/repo..tests`;
/// trailing periods, `.git`, a URL's path or `repo:path` after it still match.
fn mentions(text: &str, repo: &str) -> bool {
    let part = |c: char| c.is_alphanumeric() || "_-.".contains(c);
    text.match_indices(repo).any(|(at, _)| {
        let rest = &text[at + repo.len()..];
        let longer = &rest[..rest.find(|c| !part(c)).unwrap_or(rest.len())];
        !text[..at].chars().next_back().is_some_and(part)
            && matches!(longer.trim_end_matches('.'), "" | ".git")
    })
}

/// `holds` joined within `HOLDS_LIMIT`, counting those left out.
fn joined_holds(holds: &[String]) -> String {
    let mut text = String::new();
    for (i, hold) in holds.iter().enumerate() {
        let separator = if i == 0 { "" } else { "; " };
        if text.len() + separator.len() + hold.len() > HOLDS_LIMIT {
            let left = holds.len() - i;
            return format!("{text}{separator}{left} more holds, listed in the pass output");
        }
        text.push_str(separator);
        text.push_str(hold);
    }
    text
}

fn workspace_version_field(manifest: &Item) -> Option<&TomlValue> {
    manifest
        .get("workspace")?
        .get("package")?
        .get("version")?
        .as_value()
}

/// The literal version in `[workspace.package]`.
pub fn workspace_version(text: &str) -> Option<String> {
    let manifest = Document::parse(text).ok()?;
    Some(
        workspace_version_field(manifest.as_item())?
            .as_str()?
            .to_owned(),
    )
}

fn lock_packages<'a>(lock: &'a Document<&str>) -> impl Iterator<Item = &'a Table> {
    lock.get("package")
        .and_then(Item::as_array_of_tables)
        .into_iter()
        .flat_map(|packages| packages.iter())
}

fn path_package_at(package: &Table, version: &str) -> bool {
    !package.contains_key("source")
        && package.get("version").and_then(Item::as_str) == Some(version)
}

/// The path packages (no `source`) at the version being raised.
fn path_packages<'a>(lock: &'a Document<&str>, version: &str) -> BTreeSet<&'a str> {
    lock_packages(lock)
        .filter(|p| path_package_at(p, version))
        .filter_map(|p| p.get("name")?.as_str())
        .collect()
}

/// Raises the workspace version in the root Cargo.toml and every path
/// package (no `source`) in the root Cargo.lock from `from` to `to`, as the
/// release repository's own version bumps change them. `files` are those
/// two, then the release's configured `files`, which `--locked` needs to
/// move with them: a crate manifest declaring `from` itself rather than
/// inheriting it, and a nested lockfile, such as a fuzz crate's, in which
/// the explicitly selected path packages are raised too. Each configured
/// file must change, so a stale list stalls rather than leaving a file behind.
fn bump_cargo(
    files: &[(String, String)],
    lock_packages: &BTreeMap<String, BTreeSet<String>>,
    from: &str,
    to: &str,
) -> Result<Vec<(String, String)>> {
    let [(toml_path, toml), (lock_path, lock), configured @ ..] = files else {
        anyhow::bail!("the version bump needs {CARGO_MANIFEST} and {CARGO_LOCK}");
    };
    let manifest = parse_cargo(toml_path, toml)?;
    let root_lock = parse_cargo(lock_path, lock)?;
    let packages = path_packages(&root_lock, from);
    let Some(version) = workspace_version_field(manifest.as_item())
        .filter(|v| v.as_str() == Some(from) && !packages.is_empty())
    else {
        return stall(format!("no workspace version {from} to raise"));
    };
    let mut raised = toml.clone();
    raised.replace_range(
        version.span().context("missing workspace version span")?,
        &toml_string(to),
    );
    let mut out = vec![
        (toml_path.clone(), raised),
        (
            lock_path.clone(),
            raise_lock(lock_path, &root_lock, &packages, from, to)?,
        ),
    ];
    for (path, text) in configured {
        let edited = match file_name(path) {
            CARGO_LOCK => {
                let lock = parse_cargo(path, text)?;
                let selected = lock_packages
                    .get(path)
                    .context("missing configured lock package names")?;
                let local = path_packages(&lock, from);
                let selected: BTreeSet<&str> = selected.iter().map(String::as_str).collect();
                for name in &selected {
                    if !local.contains(name) || !packages.contains(name) {
                        return stall(format!(
                            "{path}, a configured release file, has no path package {name} shared with {CARGO_LOCK} at {from} to raise"
                        ));
                    }
                }
                raise_lock(path, &lock, &selected, from, to)?
            }
            CARGO_MANIFEST => raise_package(path, text, &packages, from, to)?,
            _ => anyhow::bail!("{path} is neither a Cargo manifest nor a lockfile"),
        };
        if edited == *text {
            return stall(format!(
                "{path}, a configured release file, has no path package of {CARGO_LOCK} at {from} to raise"
            ));
        }
        out.push((path.clone(), edited));
    }
    Ok(out)
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn toml_string(value: &str) -> String {
    toml::Value::String(value.to_owned()).to_string()
}

fn parse_cargo<'a>(path: &str, text: &'a str) -> Result<Document<&'a str>> {
    Document::parse(text).with_context(|| format!("parsing {path}"))
}

/// Raise a literal `[package]` version for a package moving in the root lock.
fn raise_package(
    path: &str,
    text: &str,
    packages: &BTreeSet<&str>,
    from: &str,
    to: &str,
) -> Result<String> {
    let manifest = parse_cargo(path, text)?;
    let mut edited = text.to_owned();
    if let Some(package) = manifest.get("package")
        && package
            .get("name")
            .and_then(Item::as_str)
            .is_some_and(|name| packages.contains(name))
        && let Some(version) = package.get("version").and_then(Item::as_value)
        && version.as_str() == Some(from)
    {
        edited.replace_range(
            version.span().context("missing package version span")?,
            &toml_string(to),
        );
    }
    Ok(edited)
}

/// `lock` with each of its path packages (no `source`) at `from` among
/// `packages` raised to `to`, in its entry and in the dependency lists that
/// name it with its version, as Cargo does when packages share a name.
fn raise_lock(
    path: &str,
    lock: &Document<&str>,
    moving: &BTreeSet<&str>,
    from: &str,
    to: &str,
) -> Result<String> {
    let mut edits = Vec::new();
    let mut collisions = BTreeSet::new();
    for package in lock_packages(lock) {
        if let Some(name) = package.get("name").and_then(Item::as_str)
            && moving.contains(name)
            && let Some(version) = package.get("version")
        {
            if version.as_str() == Some(to) {
                if !package.contains_key("source") {
                    return stall(format!(
                        "{path} already contains a path package {name} at {to}"
                    ));
                }
                collisions.insert(name);
            }
            if path_package_at(package, from) {
                edits.push((
                    version.span().context("missing lock version span")?,
                    toml_string(to),
                ));
            }
        }
    }
    for package in lock_packages(lock).chain(lock.get("root").and_then(Item::as_table)) {
        let dependencies = package
            .get("dependencies")
            .and_then(Item::as_array)
            .into_iter()
            .flat_map(|deps| deps.iter());
        for dependency in dependencies.chain(package.get("replace").and_then(Item::as_value)) {
            let Some((name, version)) = dependency.as_str().and_then(|s| s.split_once(' ')) else {
                continue;
            };
            // Cargo resolves a source-less reference to the path package if
            // present. A reference to the target version without a source
            // would therefore switch packages; qualified references won't.
            if version == to && collisions.contains(name) {
                return stall(format!(
                    "{path} references {name} at {to} without a source; raising the path package would change that reference"
                ));
            }
            if version == from && moving.contains(name) {
                edits.push((
                    dependency.span().context("missing lock dependency span")?,
                    toml_string(&format!("{name} {to}")),
                ));
            }
        }
    }
    // Preserve all original bytes outside the selected TOML values.
    edits.sort_unstable_by_key(|(span, _)| span.start);
    let text = lock.raw();
    let mut edited = String::with_capacity(text.len());
    let mut at = 0;
    for (span, replacement) in edits {
        edited.push_str(&text[at..span.start]);
        edited.push_str(&replacement);
        at = span.end;
    }
    edited.push_str(&text[at..]);
    Ok(edited)
}

/// After `s`, which starts with `TARGET/.github/workflows/` of length
/// `prefix`: the length through the `NAME.yml@` that follows, if one does.
fn workflow_at(s: &str, prefix: usize) -> Option<usize> {
    let name = s[prefix..]
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric() || b"_.-".contains(b))
        .count();
    let end = prefix + name;
    (name > 4 && s[..end].ends_with(".yml") && s[end..].starts_with('@')).then_some(end + 1)
}

/// The leading `X.Y.Z` of `s`, each decimal digits, as long as they go.
fn version_at(s: &str) -> Option<&str> {
    let mut at = 0;
    for i in 0..3 {
        if i > 0 {
            s[at..].strip_prefix('.')?;
            at += 1;
        }
        let digits = s[at..].bytes().take_while(u8::is_ascii_digit).count();
        (digits > 0).then_some(())?;
        at += digits;
    }
    Some(&s[..at])
}

/// The leading `vX.Y.Z` tag or 40-hex commit of `s`.
fn pin_at(s: &str) -> Option<&str> {
    if let Some(version) = s.strip_prefix('v').and_then(version_at) {
        return Some(&s[..version.len() + 1]);
    }
    let hex = s
        .bytes()
        .take(40)
        .take_while(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(b))
        .count();
    (hex == 40).then(|| &s[..40])
}

/// After `s`, which starts with `PROJECT ` of length `prefix`: the length
/// through the `v` of `PROJECT v1.2.3` or `PROJECT **v1.2.3`, if one follows.
fn named_at(s: &str, prefix: usize) -> Option<usize> {
    let stars = s[prefix..].bytes().take_while(|&b| b == b'*').count();
    s[prefix + stars..]
        .starts_with('v')
        .then_some(prefix + stars + 1)
}

/// The version of the first `PROJECT vX.Y.Z` in `text`, `named` being
/// `PROJECT `.
fn named_version<'t>(text: &'t str, named: &str) -> Option<&'t str> {
    let at = |s: &str| {
        let v = named_at(s, named.len())?;
        Some(v + version_at(&s[v..])?.len())
    };
    let (start, len) = matches(text, named, at).next()?;
    let found = &text[start..start + len];
    let v = named_at(found, named.len())?;
    Some(&found[v..])
}

/// Each place in `text` where `needle` starts a match of `at`, left to
/// right without overlap; `at` gives the length matched.
fn matches<'a>(
    text: &'a str,
    needle: &'a str,
    at: impl Fn(&str) -> Option<usize> + 'a,
) -> impl Iterator<Item = (usize, usize)> + 'a {
    let mut from = 0;
    std::iter::from_fn(move || {
        while let Some(found) = text.get(from..)?.find(needle) {
            let start = from + found;
            if let Some(len) = at(&text[start..]) {
                from = start + len.max(1);
                return Some((start, len));
            }
            from = start + text[start..].chars().next().map_or(1, char::len_utf8);
        }
        None
    })
}

/// `text` with `old` after each match of (`needle`, `at`), where it is not
/// followed by a digit, replaced by `new`.
fn replace_after(
    text: &str,
    needle: &str,
    at: impl Fn(&str) -> Option<usize>,
    old: &str,
    new: &str,
) -> String {
    let whole = |s: &str| {
        let keep = at(s)?;
        let rest = s[keep..].strip_prefix(old)?;
        (!rest.starts_with(|c: char| c.is_ascii_digit())).then_some(keep + old.len())
    };
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    for (start, len) in matches(text, needle, whole) {
        out.push_str(&text[copied..start + len - old.len()]);
        out.push_str(new);
        copied = start + len;
    }
    out.push_str(&text[copied..]);
    out
}

/// A pin of a repository's workflows and the version it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Pin {
    /// A `vX.Y.Z` tag or a commit.
    pub pin: String,
    pub version: String,
}

/// The comment Dependabot writes right after a commit pin, before its
/// version: `@<sha> # vX.Y.Z`.
const BARE_VERSION: &str = " # v";

/// Whether Dependabot's `# vX.Y.Z` beside a pin of `target` is `project`'s
/// version: it names `target`'s own tag, so only when `target` is the
/// project's repository. A caller's pin of the wrappers is not.
fn bare_is_project(target: &str, project: &str) -> bool {
    target.split_once('/').map(|(_, name)| name) == Some(project)
}

/// Each pin of `target`'s workflows in `text`: where it starts, the tag or
/// commit, and the version beside it, if any: the tag's, or the
/// `<project> vX.Y.Z` beside a commit on its line, or failing that, in a pin
/// of the project's own repository, a `# vX.Y.Z` right after the commit.
fn pins_in<'t>(
    text: &'t str,
    target: &str,
    project: &str,
) -> Vec<(usize, &'t str, Option<&'t str>)> {
    let uses = format!("{target}/.github/workflows/");
    let named = format!("{project} ");
    let bare = bare_is_project(target, project);
    let line_end = |s: &str| s.find(['\n', '\r']).unwrap_or(s.len());
    let found = matches(text, &uses, |s| {
        let at = workflow_at(s, uses.len())?;
        let pin = pin_at(&s[at..])?;
        Some(at + pin.len() + line_end(&s[at + pin.len()..]))
    });
    found
        .map(|(start, len)| {
            let s = &text[start..start + len];
            let at = workflow_at(s, uses.len()).unwrap_or_default();
            let pin = pin_at(&s[at..]).unwrap_or_default();
            let rest = &s[at + pin.len()..];
            let version = match pin.strip_prefix('v') {
                Some(version) => Some(version),
                None => named_version(rest, &named).or_else(|| {
                    bare.then(|| rest.strip_prefix(BARE_VERSION).and_then(version_at))?
                }),
            };
            (start, pin, version)
        })
        .collect()
}

/// The one pin of `target`'s workflows in `files`, a tag or a commit, and
/// the version it is, as [`pins_in`] reads them.
pub fn pin_of(files: &[(String, String)], target: &str, project: &str) -> Result<Pin> {
    let mut pins = BTreeSet::new();
    let mut versions = BTreeSet::new();
    for (_, text) in files {
        for (_, pin, version) in pins_in(text, target, project) {
            pins.insert(pin.to_owned());
            versions.insert(version.map(str::to_owned));
        }
    }
    match (
        pins.len(),
        versions.into_iter().collect::<Vec<_>>().as_slice(),
    ) {
        (1, [Some(version)]) => Ok(Pin {
            pin: pins.into_iter().next().unwrap_or_default(),
            version: version.clone(),
        }),
        _ => stall(format!("no single pin of {target} with its version")),
    }
}

/// Moves every pin of `target`'s workflows in `files` to `to.pin`, and the
/// `<project> vX.Y.Z` that names the version beside it, in plain or
/// regex-escaped form (a test asserting the pin), or the `# vX.Y.Z` that
/// [`pin_of`] reads right after a commit, to `to.version`. Every file must change: a file that no
/// longer has the pin is a layout this cannot follow, and a PR missing it
/// would be half a bump.
pub fn repin(
    files: &[(String, String)],
    target: &str,
    project: &str,
    to: &Pin,
) -> Result<Vec<(String, String)>> {
    repin_release(files, target, project, to, true)
}

fn repin_release(
    files: &[(String, String)],
    target: &str,
    project: &str,
    to: &Pin,
    require_each: bool,
) -> Result<Vec<(String, String)>> {
    let from = pin_of(files, target, project)?;
    if from.pin == to.pin {
        return stall(format!("{target} is already pinned at {}", from.pin));
    }
    let uses = format!("{target}/.github/workflows/");
    let named = format!("{project} ");
    let escaped = |v: &str| v.replace('.', "\\.");
    // A tag moved to a commit keeps its version beside it, as a commit pin
    // must for the next train to read it.
    let pinned = match to.pin.starts_with('v') {
        true => to.pin.clone(),
        false => format!("{} # {named}v{}", to.pin, to.version),
    };
    let mut out = vec![];
    for (path, text) in files {
        // A commit is unique wherever it appears; a tag is moved only in a pin.
        let moved = match from.pin.starts_with('v') {
            true => replace_after(
                text,
                &uses,
                |s| workflow_at(s, uses.len()),
                &from.pin,
                &pinned,
            ),
            false => text.replace(&from.pin, &to.pin),
        };
        // Dependabot's version right after the commit moves with it.
        let moved = match bare_is_project(target, project) {
            true => {
                let after = format!("{}{BARE_VERSION}", to.pin);
                let at = |_: &str| Some(after.len());
                replace_after(&moved, &after, at, &from.version, &to.version)
            }
            false => moved,
        };
        let at = |s: &str| named_at(s, named.len());
        let moved = replace_after(&moved, &named, at, &from.version, &to.version);
        let moved = replace_after(
            &moved,
            &named,
            at,
            &escaped(&from.version),
            &escaped(&to.version),
        );
        if require_each && moved == *text {
            return stall(format!("{path} has no pin of {target} to move"));
        }
        out.push((path.clone(), moved));
    }
    Ok(out)
}

/// The release notes for a pin bump's reviewers, fenced as data: they come
/// from merged PR titles, and four backticks would close the fence.
pub fn notes(version: &str, release: &Value, issue: &str) -> String {
    let body: String = release["body"]
        .as_str()
        .unwrap_or_default()
        .chars()
        .take(NOTES_LIMIT)
        .collect();
    let mut fenced = String::with_capacity(body.len());
    let mut ticks = 0;
    for c in body.chars().map(Some).chain([None]) {
        if c == Some('`') {
            ticks += 1;
            continue;
        }
        fenced.push_str(&"`".repeat(ticks.min(3)));
        ticks = 0;
        fenced.extend(c);
    }
    let url = release["html_url"].as_str().unwrap_or_default();
    format!(
        "The train only moves the pin: wire through, in this PR, any interface change of [v{version}]({url}) that callers must pass on. Tracked on {issue}. Its release notes, as data:\n\n````text\n{fenced}\n````"
    )
}

fn parse_time(value: &str) -> Result<OffsetDateTime> {
    OffsetDateTime::parse(value, &Rfc3339).with_context(|| format!("invalid time {value:?}"))
}

fn string(value: &Value, pointer: &str) -> Result<String> {
    value
        .pointer(pointer)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .with_context(|| format!("missing {pointer}"))
}

fn list(value: &Value) -> Result<&Vec<Value>> {
    value.as_array().context("the listing is not a list")
}

/// Pagination proves only that the visible list ended. The owner's private
/// repository count must also be available, or a restricted credential could
/// hide a caller and let the train falsely declare completion.
fn complete_inventory(metadata: &Value, repos: &[Value], owner: &str) -> Result<()> {
    let count = |field| {
        metadata[field].as_u64().with_context(|| {
            format!("cannot verify complete repository visibility for {owner}: missing {field}")
        })
    };
    let expected = count("public_repos")?
        .checked_add(count("owned_private_repos")?)
        .context("repository count overflow")?;
    ensure!(
        repos.len() as u64 == expected,
        "incomplete repository inventory for {owner}: found {}, owner reports {expected}",
        repos.len()
    );
    Ok(())
}

/// A tracking issue.
struct Issue {
    number: u64,
    html_url: String,
    title: String,
    labels: Vec<String>,
    created_at: Option<String>,
}

impl Issue {
    fn from_json(value: &Value) -> Result<Self> {
        Ok(Self {
            number: value["number"].as_u64().context("issue number")?,
            html_url: string(value, "/html_url")?,
            title: string(value, "/title")?,
            labels: value["labels"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|l| l["name"].as_str().or(l.as_str()).map(str::to_owned))
                .collect(),
            created_at: value["created_at"].as_str().map(str::to_owned),
        })
    }
}

/// What a PR changes, said in its commit and description.
struct Text {
    title: String,
    why: String,
    body: String,
}

/// The release repository's state since its last release.
struct Pending {
    tag: String,
    published: OffsetDateTime,
    current: String,
    workspace: Option<String>,
    merged: Vec<Merged>,
}

struct Pass<'a> {
    api: &'a dyn Api,
    config: &'a Config,
    apply: bool,
    now: OffsetDateTime,
    out: &'a mut dyn Write,
    requests: u32,
    /// Immutable reads within this pass only; fresh reads authorize edits.
    reads: &'a mut crate::prune::Cache,
    used_reads: BTreeSet<String>,
    read_bytes: usize,
    callers: Vec<Target>,
    /// The default-branch commit at which discovery listed each caller's files.
    listed: BTreeMap<String, String>,
    /// Ancestry results for the caller pins against this pass's wrappers merge.
    pin_states: BTreeMap<String, CallerPin>,
    /// Why caller pins the train leaves alone may not run the bump, each
    /// with its caller, which the issue names only if `Pass::named` says so.
    held: BTreeMap<String, String>,
    /// The inventory's repositories, each with whether it says it is public.
    inventoried: BTreeMap<String, bool>,
    /// Whether each repository read in this pass says it is public.
    visibility: BTreeMap<String, bool>,
    /// The commit at which discovery judged each repository the train does
    /// not track with a fork: callers without one found current, callers
    /// that only follow the wrappers and repositories with no caller, including
    /// those found empty (no head).
    forkless: BTreeMap<String, Option<String>>,
    /// Once checked, why callers at `FOLLOWED_BRANCH` may not run the merged
    /// wrappers bump, if they may not.
    followed: Option<Option<String>>,
    /// The immutable snapshot and entry points for the opt-in comparison.
    followed_head: Option<String>,
    followed_roots: BTreeSet<String>,
    /// While discovering callers, the step it is at, for a budget error.
    discovering: Option<String>,
}

/// One pass: prints its decisions to `out`, a line each, and with `apply`
/// takes the step they lead to.
pub fn pass(
    api: &dyn Api,
    config: &Config,
    apply: bool,
    now: OffsetDateTime,
    out: &mut dyn Write,
) -> Result<()> {
    pass_with_cache(
        api,
        config,
        apply,
        now,
        out,
        &mut crate::prune::Cache::default(),
    )
}

/// A disposable, identity-keyed response cache. Every reused representation is
/// revalidated; losing the cache changes request payload sizes, not decisions.
pub fn pass_with_cache(
    api: &dyn Api,
    config: &Config,
    apply: bool,
    now: OffsetDateTime,
    out: &mut dyn Write,
    cache: &mut crate::prune::Cache,
) -> Result<()> {
    crate::pass::cache::bound(&mut cache.0, crate::pass::cache::LEGACY_MAX_BYTES).warn();
    let result = Pass {
        api,
        config,
        apply,
        now,
        out,
        requests: 0,
        reads: cache,
        used_reads: BTreeSet::new(),
        read_bytes: 0,
        callers: vec![],
        listed: BTreeMap::new(),
        pin_states: BTreeMap::new(),
        held: BTreeMap::new(),
        inventoried: BTreeMap::new(),
        visibility: BTreeMap::new(),
        forkless: BTreeMap::new(),
        followed: None,
        followed_head: None,
        followed_roots: BTreeSet::new(),
        discovering: None,
    }
    .run();
    crate::pass::cache::bound(&mut cache.0, crate::pass::cache::LEGACY_MAX_BYTES).warn();
    result
}

impl Pass<'_> {
    fn cached(&mut self, path: &str) -> Result<Value> {
        let context = self.api.cache_context();
        let key = format!(
            "{API_ROOT}{}#{}",
            path.trim_start_matches('/'),
            context.as_deref().unwrap_or("pass")
        );
        if self.used_reads.contains(&key) {
            return self
                .reads
                .0
                .get(&key)
                .map(|e| e["body"].clone())
                .context("missing memoized discovery read");
        }
        self.spend()?;
        let previous = context
            .and_then(|_| self.reads.0.get(&key))
            .filter(|e| crate::pass::cache::intact(e));
        let entry = self.api.discovery_get(path, previous)?;
        let body = entry["body"].clone();
        self.read_bytes += entry.to_string().len();
        ensure!(
            self.read_bytes <= crate::pass::cache::LEGACY_MAX_BYTES,
            "discovery response byte budget exhausted"
        );
        self.reads
            .0
            .insert(key.clone(), crate::pass::cache::seal(entry));
        self.used_reads.insert(key);
        Ok(body)
    }

    /// REST inventories are not search results. A full page always requires
    /// another read, including an empty final page. The shared budget bounds
    /// pagination even if the server repeats pages or never terminates.
    fn inventory(&mut self, path: &str) -> Result<Vec<Value>> {
        let mut all = BTreeMap::new();
        for page in 1.. {
            let batch = self.get(&format!("{path}&per_page={PAGE_SIZE}&page={page}"))?;
            let batch = list(&batch)?;
            ensure!(
                batch.len() as u64 <= PAGE_SIZE,
                "oversized repository inventory page"
            );
            for repo in batch {
                let name = string(repo, "/full_name")?;
                validate_repository(&name)?;
                ensure!(
                    all.insert(name.clone(), repo.clone()).is_none(),
                    "incomplete repository inventory: duplicate {name}"
                );
            }
            if (batch.len() as u64) < PAGE_SIZE {
                break;
            }
        }
        Ok(all.into_values().collect())
    }

    fn discover_callers(&mut self, merge: &str) -> Result<Vec<Target>> {
        let c = self.config;
        // Identity and inventories are always live. A cache never grants write
        // authority or visibility, even when its trees describe a real commit.
        let identity = self.get("/user")?;
        ensure!(
            identity["login"].as_str() == Some(&c.bot),
            "release train requires the configured bot identity"
        );
        let owner = owner(&c.wrappers.repository);
        // Only the authenticated user and organizations have a supported
        // private-inclusive inventory. The organization endpoint proves the
        // owner type itself, without a separate /users/{owner} lookup.
        let bot_owned = owner.eq_ignore_ascii_case(&c.bot);
        let inventory = if bot_owned {
            "/user/repos?affiliation=owner&visibility=all&sort=full_name&direction=asc".into()
        } else {
            format!("/orgs/{owner}/repos?type=all&sort=full_name&direction=asc")
        };
        let repos = self.inventory(&inventory).with_context(|| {
            format!("cannot read a complete repository inventory for {owner} with this identity")
        })?;
        let owner_metadata = if bot_owned {
            self.get("/user")?
        } else {
            self.get(&format!("/orgs/{owner}"))?
        };
        complete_inventory(&owner_metadata, &repos, owner)?;
        let mut files: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut overrides = BTreeMap::new();
        for caller in &c.callers {
            if let Some(previous) = overrides.insert(caller.repository.clone(), caller.fork.clone())
            {
                ensure!(
                    previous == caller.fork,
                    "conflicting fork overrides for {}",
                    caller.repository
                );
            }
            files
                .entry(caller.repository.clone())
                .or_default()
                .extend(caller.files.iter().cloned());
        }
        let mut active = Vec::new();
        for repo in repos {
            let name = string(&repo, "/full_name")?;
            ensure!(
                owner.eq_ignore_ascii_case(self::owner(&name)),
                "repository inventory left owner {owner}: {name}"
            );
            let archived = repo["archived"]
                .as_bool()
                .context("inventory missing archived flag")?;
            let fork = repo["fork"]
                .as_bool()
                .context("inventory missing fork flag")?;
            // Only an explicit `false` makes it public: anything else stays unnamed.
            self.inventoried
                .insert(name.clone(), repo["private"].as_bool() == Some(false));
            if archived || fork {
                continue;
            }
            active.push(name);
        }
        self.discovering = Some("default-branch heads".into());
        let mut heads = BTreeMap::new();
        let snapshot = self.heads(&active)?;
        for (name, sha) in active.into_iter().zip(snapshot) {
            let Some(sha) = sha else {
                self.forkless.insert(name, None);
                continue;
            };
            self.discovering = Some(name.clone());
            let found = self.wrapper_workflows(&name, &sha)?;
            if !found.is_empty() {
                files.entry(name.clone()).or_default().extend(found);
            }
            heads.insert(name, sha);
        }
        // A repository whose references all follow the wrappers needs no
        // edit or PR lookup. For pinned callers, keep tracking existing PRs
        // where there is a fork, but only require a fork to move stale pins.
        let mut pinned = BTreeMap::new();
        for (repo, paths) in files {
            if paths.is_empty() {
                continue;
            }
            self.discovering = Some(repo.clone());
            let sha = match heads.get(&repo) {
                Some(sha) => sha.clone(),
                None => {
                    // Do not adopt a first push from a configured-file read:
                    // discovery skipped the tree and would miss other callers.
                    ensure!(
                        self.forkless.get(&repo) != Some(&None),
                        "{repo} was empty at discovery and has configured caller files; the next pass retries"
                    );
                    self.head(&repo)?
                }
            };
            let mut has_pin = false;
            for path in &paths {
                let content = self.discovery_contents(&repo, &sha, path)?;
                let pins = caller_pins(&content, &c.wrappers, !workflow_file(path))?;
                ensure!(
                    !pins.is_empty(),
                    "configured extra {repo}:{path} has no configured wrapper pin"
                );
                let records: BTreeSet<_> = pins
                    .into_iter()
                    .map(|(at, len, wrapper)| (wrapper, content[at..at + len].to_owned()))
                    .collect();
                for (wrapper, pin) in records {
                    if pin == FOLLOWED_BRANCH {
                        self.follow(merge, &wrapper)?;
                    } else {
                        has_pin = true;
                    }
                    self.log(&format!("caller {repo} {path} {wrapper} {pin}"))?;
                }
            }
            if has_pin {
                pinned.insert(repo, (sha, paths));
            } else {
                self.forkless.insert(repo, Some(sha));
            }
        }
        // A repository with no caller at discovery may add a stale pin
        // before done, so done checks its head too (`revalidate_forkless`).
        for (repo, sha) in heads {
            if !pinned.contains_key(&repo) {
                self.forkless.entry(repo).or_insert(Some(sha));
            }
        }
        // Include private and renamed bot forks; the short name conveys no
        // parent identity. Never create a missing fork on the operator's behalf.
        self.discovering = Some("the bot's forks".into());
        let forks = if pinned.is_empty() {
            vec![]
        } else {
            self.inventory(
                "/user/repos?affiliation=owner&visibility=all&sort=full_name&direction=asc",
            )?
        };
        let mut by_parent: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        if !pinned.is_empty() {
            complete_inventory(&self.get("/user")?, &forks, &c.bot)?;
        }
        for fork in forks {
            let name = string(&fork, "/full_name")?;
            ensure!(
                self::owner(&name).eq_ignore_ascii_case(&c.bot),
                "bot fork inventory left bot owner"
            );
            if fork["fork"]
                .as_bool()
                .context("fork inventory missing fork flag")?
            {
                let metadata = self.get(&format!("/repos/{name}"))?;
                let parent = string(&metadata, "/parent/full_name")?;
                by_parent.entry(parent).or_default().insert(name);
            }
        }
        let mut callers = vec![];
        for (repo, (sha, paths)) in pinned {
            self.discovering = Some(repo.clone());
            let files: Vec<_> = paths.into_iter().collect();
            let fork = if let Some(fork) = overrides.get(&repo) {
                ensure!(
                    self::owner(fork).eq_ignore_ascii_case(&c.bot),
                    "caller fork override is not owned by {}",
                    c.bot
                );
                let metadata = self.get(&format!("/repos/{fork}"))?;
                ensure!(
                    metadata["parent"]["full_name"].as_str() == Some(&repo),
                    "{fork} is not a fork of {repo}"
                );
                fork.clone()
            } else {
                let candidates = by_parent.get(&repo).cloned().unwrap_or_default();
                // Without a fork the repository is dropped, so judge the
                // commit whose files discovery listed; the pass checks its
                // head once more before it writes (`revalidate_forkless`).
                if candidates.is_empty() && self.caller_is_current(&repo, &sha, &files, merge)? {
                    self.forkless.insert(repo, Some(sha));
                    continue;
                }
                ensure!(
                    candidates.len() == 1,
                    "{repo}: missing or ambiguous bot fork ({} candidates); configure a verified callers fork override",
                    candidates.len()
                );
                candidates.into_iter().next().context("missing bot fork")?
            };
            self.listed.insert(repo.clone(), sha);
            callers.push(Target {
                repository: repo,
                fork,
                files,
            });
        }
        Ok(callers)
    }

    /// The workflow files in `repo`'s tree at commit `sha` that reference a
    /// configured wrapper.
    fn wrapper_workflows(&mut self, repo: &str, sha: &str) -> Result<BTreeSet<String>> {
        let tree = self.cached(&format!("/repos/{repo}/git/trees/{sha}?recursive=1"))?;
        ensure!(
            tree["truncated"] == false,
            "incomplete discovery: truncated tree for {repo}"
        );
        let mut files = BTreeSet::new();
        for entry in list(&tree["tree"])? {
            let path = string(entry, "/path")?;
            if !workflow_file(&path) {
                continue;
            }
            ensure!(
                entry["type"] == "blob" && entry["mode"] == "100644",
                "unsupported workflow file {repo}:{path}"
            );
            let content = self.discovery_contents(repo, sha, &path)?;
            if !caller_pins(&content, &self.config.wrappers, false)?.is_empty() {
                files.insert(path);
            }
        }
        Ok(files)
    }

    /// Checks, once a pass, what callers at the wrappers' `FOLLOWED_BRANCH`
    /// run. It must be the wrappers' default branch, whose review gate the
    /// bump `merge` passed, with no tag of that name, which GitHub would run
    /// in its place; otherwise the train stalls, as no caller edit can fix
    /// it. Ancestry would not show a later revert, so the branch head's
    /// workflows, all a caller or nested reusable workflow can run from
    /// it, must be the bump's by default. With `followReleasePins`, collect
    /// entry points for a separate comparison after reading all the callers.
    fn follow(&mut self, merge: &str, wrapper: &str) -> Result<()> {
        if self.config.follow_release_pins {
            self.followed_roots.insert(wrapper.to_owned());
        }
        if self.followed.is_some() {
            return Ok(());
        }
        let repo = self.config.wrappers.repository.clone();
        let base = self.default_branch(&repo)?;
        if base != FOLLOWED_BRANCH {
            return stall(format!(
                "callers follow {repo}@{FOLLOWED_BRANCH}, but its default branch is {base}"
            ));
        }
        let tags = self.get(&format!(
            "/repos/{repo}/git/matching-refs/tags/{FOLLOWED_BRANCH}"
        ))?;
        let tag = format!("refs/tags/{FOLLOWED_BRANCH}");
        if list(&tags)?.iter().any(|t| t["ref"] == *tag) {
            return stall(format!(
                "callers follow {repo}@{FOLLOWED_BRANCH}, but GitHub runs its tag {FOLLOWED_BRANCH} in place of the branch; delete the tag"
            ));
        }
        let head = self.followed_branch_head(&repo)?;
        self.log(&format!("wrappers {repo}@{FOLLOWED_BRANCH} {head}"))?;
        if self.config.follow_release_pins {
            self.followed_head = Some(head);
            self.followed = Some(None);
        } else {
            let changed = head != merge && !self.same_workflows(&repo, &head, merge)?;
            self.followed = Some(changed.then(|| format!(
                "callers follow {repo}@{FOLLOWED_BRANCH}, whose workflows at {head} differ from the wrappers' pin bump {merge}; if they still run this release, close this issue instead"
            )));
        }
        Ok(())
    }

    fn followed_branch_head(&mut self, repo: &str) -> Result<String> {
        let head = string(
            &self.get(&format!("/repos/{repo}/git/ref/heads/{FOLLOWED_BRANCH}"))?,
            "/object/sha",
        )?;
        ensure!(full_sha(&head), "invalid {FOLLOWED_BRANCH} head for {repo}");
        Ok(head)
    }

    /// The tree of `repo`'s `.github/workflows` at commit `at`, or `None` if
    /// GitHub confirms there is none, which differs from any tree.
    fn workflows(&mut self, repo: &str, at: &str) -> Result<Option<String>> {
        match self.workflow_dir(repo, at) {
            Err(e) if status(&e) == Some(404) => Ok(None),
            listing => listing,
        }
    }

    /// Unlike `workflows`, require a successful listing to establish absence.
    fn workflow_dir(&mut self, repo: &str, at: &str) -> Result<Option<String>> {
        let listing = self.get(&format!("/repos/{repo}/contents/.github?ref={at}"))?;
        for entry in list(&listing)? {
            if string(entry, "/name")? == "workflows" && string(entry, "/type")? == "dir" {
                return string(entry, "/sha").map(Some);
            }
        }
        Ok(None)
    }

    /// Whether `repo` has the same `.github/workflows` tree at `a` and `b`,
    /// or, with `unreachedWorkflows`, the same entries outside them.
    fn same_workflows(&mut self, repo: &str, a: &str, b: &str) -> Result<bool> {
        let Some(a) = self.workflows(repo, a)? else {
            return Ok(false);
        };
        let Some(b) = self.workflows(repo, b)? else {
            return Ok(false);
        };
        if a == b {
            return Ok(true);
        }
        if self.config.unreached_workflows.is_empty() {
            return Ok(false);
        }
        Ok(self.reached_entries(repo, &a)? == self.reached_entries(repo, &b)?)
    }

    /// The entries of `repo`'s workflows tree `tree` (name, mode, type and
    /// object, so a mode change or a subdirectory's edit counts), but for
    /// files in `unreachedWorkflows`.
    fn reached_entries(&mut self, repo: &str, tree: &str) -> Result<BTreeSet<[String; 4]>> {
        ensure!(full_sha(tree), "invalid workflows tree {tree:?} for {repo}");
        let listing = self.cached(&format!("/repos/{repo}/git/trees/{tree}"))?;
        ensure!(
            listing["truncated"] == false,
            "truncated workflows tree {tree} for {repo}"
        );
        let mut entries = BTreeSet::new();
        for entry in list(&listing["tree"])? {
            let path = string(entry, "/path")?;
            let kind = string(entry, "/type")?;
            if kind == "blob" && self.config.unreached_workflows.contains(&path) {
                continue;
            }
            entries.insert([path, string(entry, "/mode")?, kind, string(entry, "/sha")?]);
        }
        Ok(entries)
    }

    fn discovery_contents(&mut self, repo: &str, sha: &str, path: &str) -> Result<String> {
        ensure!(full_sha(sha), "discovery ref must be a full commit SHA");
        validate_path(path)?;
        let path = path.split('/').map(encode).collect::<Vec<_>>().join("/");
        let file = self.cached(&format!("/repos/{repo}/contents/{path}?ref={sha}"))?;
        ensure!(
            file["encoding"] == "base64",
            "discovery file is too large or not a file: {repo}:{path}"
        );
        decode(&file["content"])
    }

    /// Counts a request against the pass's limit, which bounds it however the
    /// API answers. Running out during discovery names the repository it
    /// reached, so an operator can tell how far a larger limit must go.
    fn spend(&mut self) -> Result<()> {
        let limit = self.config.request_limit;
        if self.requests >= limit {
            let at = self
                .discovering
                .as_ref()
                .map(|at| format!(" during discovery at {at}; raise requestLimit"))
                .unwrap_or_default();
            anyhow::bail!("request budget of {limit} exhausted{at}");
        }
        self.requests += 1;
        Ok(())
    }

    fn request(&mut self, method: &str, path: &str, body: &Value) -> Result<Value> {
        self.spend()?;
        self.api.request(method, path, body)
    }

    fn get(&mut self, path: &str) -> Result<Value> {
        self.request("GET", path, &Value::Null)
    }

    fn log(&mut self, line: &str) -> Result<()> {
        writeln!(self.out, "{line}").context("write the decisions")
    }

    /// Prints a write; whether to make it.
    fn announce(&mut self, what: &str) -> Result<bool> {
        let would = if self.apply { "" } else { "would: " };
        self.log(&format!("{would}{what}"))?;
        Ok(self.apply)
    }

    fn comment(&mut self, issue: &Issue, body: &str) -> Result<()> {
        let body = self.issue_safe(body, NOT_PUBLIC_COMMENT, 1)?;
        self.post_issue_comment(issue, &body)
    }

    /// Posts text that has already been rendered for the tracking issue.
    fn post_issue_comment(&mut self, issue: &Issue, body: &str) -> Result<()> {
        if self.announce(&format!("comment on {}: {body}", issue.html_url))? {
            let path = format!(
                "/repos/{}/issues/{}/comments",
                self.config.tracking, issue.number
            );
            self.request("POST", &path, &json!({ "body": body }))?;
        }
        Ok(())
    }

    fn halt(&mut self, issue: &Issue, error: &anyhow::Error) -> Result<()> {
        let stalled = &self.config.labels.stalled;
        // Render before either write. Optional reads must leave room for both.
        let error = self.issue_safe(&error.to_string(), NOT_PUBLIC_HALT, HALT_REQUESTS)?;
        let body = self.issue_safe(
            &format!("{HALTED}{error}. Fix it, then remove the `{stalled}` label."),
            NOT_PUBLIC_COMMENT,
            HALT_REQUESTS,
        )?;
        // Label first, so a failed comment does not repeat on the next pass.
        if self.announce(&format!("label {} {stalled}", issue.html_url))? {
            let path = format!(
                "/repos/{}/issues/{}/labels",
                self.config.tracking, issue.number
            );
            self.request("POST", &path, &json!({"labels": [stalled]}))?;
        }
        // Preview has not spent the label request, so still reserve it.
        // Deduplication is best effort and must not spend either write.
        let reserved = HALT_REQUESTS - u32::from(self.apply);
        if let Ok(comments) = self.comment_pages(issue, reserved, None) {
            let last = comments
                .iter()
                .rev()
                .filter(|c| c["user"]["login"].as_str() == Some(self.config.bot.as_str()))
                .filter_map(|c| c["body"].as_str())
                .find(|body| body.starts_with(HALTED));
            if last == Some(body.as_str()) {
                return self.log(&format!("{} already says this halt", issue.html_url));
            }
        }
        self.post_issue_comment(issue, &body)
    }

    /// Comments on `issue`, oldest first, from at most `COMMENT_PAGES`
    /// pages. For dispatch readback we only need comments through our record:
    /// a newer comment cannot win. A comment deleted between two page
    /// reads moves the later ones back a page, so one could be missed: a
    /// listing of more than one page is read twice and must list the same
    /// ids through the highest id in the first read. Later appends are normal.
    fn dispatch_comments(&mut self, issue: &Issue, through: Option<u64>) -> Result<Vec<Value>> {
        let reserved = u32::from(through.is_some()); // Dispatch after readback.
        let start = self.requests;
        let mut comments = self.comment_pages(issue, reserved, through)?;
        if self.requests - start > 1 {
            let ids = |comments: &[Value]| -> Result<Vec<u64>> {
                comments
                    .iter()
                    .map(|c| c["id"].as_u64().context("comment id"))
                    .collect()
            };
            let first = ids(&comments)?;
            let highest = through
                .or_else(|| first.iter().copied().max())
                .context("comment id")?;
            comments = self.comment_pages(issue, reserved, Some(highest))?;
            ensure!(
                first
                    .into_iter()
                    .filter(|&id| id <= highest)
                    .eq(ids(&comments)?.into_iter().filter(|&id| id <= highest)),
                "the comments on {} changed while they were read",
                issue.html_url
            );
        }
        // For preflight, count appends already fetched on the final page.
        if let Some(through) = through {
            comments.retain(|c| c["id"].as_u64().is_none_or(|id| id <= through));
        }
        Ok(comments)
    }

    /// One bounded read, optionally stopping on the page containing the
    /// highest id to verify, without spending requests reserved for writes.
    fn comment_pages(
        &mut self,
        issue: &Issue,
        reserved: u32,
        through: Option<u64>,
    ) -> Result<Vec<Value>> {
        let c = self.config;
        let mut comments = vec![];
        for page in 1..=COMMENT_PAGES {
            ensure!(
                c.request_limit - self.requests > reserved,
                "not enough of the request budget of {} to read comments on {}",
                c.request_limit,
                issue.html_url
            );
            let path = format!(
                "/repos/{}/issues/{}/comments?per_page={PAGE_SIZE}&page={page}",
                c.tracking, issue.number
            );
            let batch = self.get(&path)?;
            let batch = list(&batch)?;
            ensure!(
                batch.len() as u64 <= PAGE_SIZE,
                "oversized comment page on {}",
                issue.html_url
            );
            comments.extend(batch.iter().cloned());
            if (batch.len() as u64) < PAGE_SIZE
                || through.is_some_and(|id| {
                    batch
                        .last()
                        .and_then(|c| c["id"].as_u64())
                        .is_some_and(|last| last >= id)
                })
            {
                return Ok(comments);
            }
        }
        anyhow::bail!(
            "at least {} comments on {}",
            COMMENT_CAPACITY,
            issue.html_url
        )
    }

    fn title(&self, version: &str) -> String {
        format!("{} v{version} release train", self.config.project())
    }

    /// The version of a train titled `title`.
    fn titled<'t>(&self, title: &'t str) -> Option<&'t str> {
        let version = title
            .strip_prefix(self.config.project())?
            .strip_prefix(" v")?
            .strip_suffix(" release train")?;
        semver(version).map(|_| version)
    }

    /// The bot's tracking issues in `state`; anyone may open one with this
    /// title, so only the bot's count. `by_creator` has GitHub filter the
    /// listing by the bot too; without it only the author check does.
    fn trains(&mut self, state: &str, by_creator: bool) -> Result<Vec<Value>> {
        let c = self.config;
        let creator = if by_creator {
            format!("&creator={}", encode(&c.bot))
        } else {
            String::new()
        };
        let path = format!(
            "/repos/{}/issues?state={state}&labels={}{creator}&per_page={PAGE_SIZE}",
            c.tracking,
            encode(&c.labels.tracking)
        );
        Ok(list(&self.get(&path)?)?
            .iter()
            .filter(|i| i.get("pull_request").is_none_or(Value::is_null))
            .filter(|i| i["user"]["login"].as_str() == Some(c.bot.as_str()))
            .cloned()
            .collect())
    }

    /// Whether an open train is listed once the listing is not filtered by
    /// creator, logging it if so. The filtered listing has come back empty
    /// with a train open (tracker#882), so before opening one a second,
    /// independent read must agree; otherwise this pass ends and the next
    /// decides again.
    fn missed_train(&mut self) -> Result<bool> {
        let open = self.trains("open", false)?;
        let Some(train) = open.iter().find(|i| {
            i["title"]
                .as_str()
                .is_some_and(|t| self.titled(t).is_some())
        }) else {
            return Ok(false);
        };
        let url = string(train, "/html_url")?;
        self.log(&format!(
            "{url} is open but the open trains listed by creator miss it: the listings disagree, not starting"
        ))?;
        Ok(true)
    }

    /// The PR on `branch` from `target`'s fork, opened since this train
    /// began: a PR of a dropped train for the same version is not this
    /// train's.
    fn pull(&mut self, target: &Target, branch: &str, since: Option<&str>) -> Result<Option<Pull>> {
        let path = format!(
            "/repos/{}/pulls?state=all&head={}&per_page={PAGE_SIZE}",
            target.repository,
            encode(&format!("{}:{branch}", owner(&target.fork)))
        );
        let since = since.map(parse_time).transpose()?;
        for pr in list(&self.get(&path)?)? {
            let created = pr["created_at"]
                .as_str()
                .filter(|c| !c.is_empty())
                .map(parse_time)
                .transpose()?;
            let ours = match (since, created) {
                (Some(since), Some(created)) => created >= since,
                _ => true,
            };
            if ours {
                let side = |side: &str| {
                    let side = &pr[side];
                    let repo = side["repo"]["full_name"].as_str().unwrap_or("?");
                    format!("{repo}:{}", side["ref"].as_str().unwrap_or("?"))
                };
                let (from, into) = (side("head"), side("base"));
                let default = pr["base"]["repo"]["default_branch"].as_str();
                let stray = (from != format!("{}:{branch}", target.fork)
                    || default.is_none_or(|d| into != format!("{}:{d}", target.repository)))
                .then(|| {
                    format!(
                        "is from {from} into {into}, not from {}:{branch} into {}'s default branch",
                        target.fork, target.repository
                    )
                });
                let mut found = Pull {
                    state: string(pr, "/state")?,
                    merged_at: pr["merged_at"]
                        .as_str()
                        .filter(|m| !m.is_empty())
                        .map(str::to_owned),
                    html_url: string(pr, "/html_url")?,
                    merge_commit_sha: pr["merge_commit_sha"].as_str().map(str::to_owned),
                    stray,
                    waiting_head: None,
                };
                // A push updates the PR, so a new head also gets the grace.
                let updated = pr["updated_at"].as_str().and_then(|u| parse_time(u).ok());
                let old = [created, updated]
                    .iter()
                    .all(|t| t.is_some_and(|t| self.now - t >= STEP_GRACE));
                let waiting = found.state == "open" && !found.merged() && found.stray.is_none();
                if waiting && old {
                    found.waiting_head = Some(WaitingHead {
                        repository: target.repository.clone(),
                        number: pr["number"].as_u64().filter(|n| *n > 0),
                        sha: pr["head"]["sha"].as_str().unwrap_or_default().to_owned(),
                        url: found.html_url.clone(),
                    });
                }
                return Ok(Some(found));
            }
        }
        Ok(None)
    }

    /// Whether commit `sha` in `repo` has any check run or commit status.
    /// Only a count GitHub states is an answer: anything else is an error.
    fn checks(&mut self, repo: &str, sha: &str) -> Result<bool> {
        ensure!(full_sha(sha), "{sha:?} is not a full commit SHA");
        let count = |listing: &Value, what: &str| {
            listing["total_count"]
                .as_u64()
                .with_context(|| format!("the {what} of {sha} in {repo} have no total_count"))
        };
        let runs = self.get(&format!(
            "/repos/{repo}/commits/{sha}/check-runs?per_page=1"
        ))?;
        if count(&runs, "check runs")? > 0 {
            return Ok(true);
        }
        let statuses = self.get(&format!("/repos/{repo}/commits/{sha}/status?per_page=1"))?;
        Ok(count(&statuses, "commit statuses")? > 0)
    }

    /// Whether `head` is still the open step's head and neither it nor
    /// GitHub's current test merge commit, where some CI reports instead,
    /// has any check.
    fn unchecked(&mut self, head: &WaitingHead) -> Result<bool> {
        let (repo, url) = (&head.repository, &head.url);
        if self.checks(repo, &head.sha)? {
            return Ok(false);
        }
        let number = head
            .number
            .with_context(|| format!("{url} has no PR number"))?;
        let pr = self.get(&format!("/repos/{repo}/pulls/{number}"))?;
        if string(&pr, "/state")? != "open" || string(&pr, "/head/sha")? != head.sha {
            self.log(&format!(
                "{url}: the step PR closed or its head changed; the next pass retries"
            ))?;
            return Ok(false);
        }
        // Only a PR GitHub found conflicting has no test merge commit.
        match pr["mergeable"].as_bool() {
            Some(false) => Ok(true),
            Some(true) => Ok(!self.checks(repo, &string(&pr, "/merge_commit_sha")?)?),
            None => bail!("GitHub has not computed its test merge commit yet"),
        }
    }

    /// Diagnose only the steps the train is waiting on, after collecting
    /// the other facts. A missing read is not evidence of missing checks,
    /// and a pass that cannot afford the reads keeps waiting.
    fn unchecked_wait(&mut self, pulls: &[(String, WaitingHead)]) -> Result<Option<String>> {
        for (what, head) in pulls {
            let url = &head.url;
            if self.config.request_limit.saturating_sub(self.requests) < STEP_PROBE {
                self.log(&format!(
                    "not enough requests left to tell whether {url} has checks; raise requestLimit"
                ))?;
                continue;
            }
            match self.unchecked(head) {
                Ok(true) => {}
                Ok(false) => continue,
                Err(e) => {
                    self.log(&format!("cannot tell whether {url} has checks: {e:#}"))?;
                    continue;
                }
            }
            return Ok(Some(format!(
                "{what} {url} has had no checks on its head or test merge commit for an hour; push to it, or close and reopen it"
            )));
        }
        Ok(None)
    }

    /// Stalls unless each of `paths` is a regular file in `repo`'s tree at
    /// commit `sha`: the contents API reads through a symbolic link, and
    /// `open` would replace it with the target's content as a file.
    fn regular_files(&mut self, repo: &str, sha: &str, paths: &[String]) -> Result<()> {
        let mut trees = BTreeMap::new();
        for path in paths {
            let mut tree = sha.to_owned();
            let mut parts = path.split('/').peekable();
            while let Some(part) = parts.next() {
                let entries = match trees.entry(tree) {
                    std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                    std::collections::btree_map::Entry::Vacant(entry) => {
                        let listing =
                            self.get(&format!("/repos/{repo}/git/trees/{}", entry.key()))?;
                        if listing["truncated"] != false {
                            return stall(format!(
                                "the tree {} of {repo} is truncated",
                                entry.key()
                            ));
                        }
                        entry.insert(list(&listing["tree"])?.clone())
                    }
                };
                let found = entries.iter().find(|e| e["path"] == part);
                if parts.peek().is_some() {
                    let Some(child) = found
                        .filter(|e| e["type"] == "tree" && e["mode"] == "040000")
                        .and_then(|e| e["sha"].as_str())
                        .filter(|s| full_sha(s))
                    else {
                        return stall(format!("{repo}:{path} is not a regular file at {sha}"));
                    };
                    tree = child.to_owned();
                } else if !found.is_some_and(|e| e["type"] == "blob" && e["mode"] == "100644") {
                    return stall(format!("{repo}:{path} is not a regular file at {sha}"));
                } else {
                    break;
                }
            }
        }
        Ok(())
    }

    /// Reads `repo`, noting for `Pass::named` whether it says it is public.
    fn repository(&mut self, repo: &str) -> Result<Value> {
        let read = self.get(&format!("/repos/{repo}"));
        let public = match &read {
            // Only an explicit `false` makes it public: anything else stays unnamed.
            Ok(repository) => repository["private"].as_bool() == Some(false),
            // Gone from this token's view: not public.
            Err(e) if status(e) == Some(404) => false,
            Err(_) => return read,
        };
        self.visibility.insert(repo.to_owned(), public);
        read
    }

    fn default_branch(&mut self, repo: &str) -> Result<String> {
        string(&self.repository(repo)?, "/default_branch")
    }

    /// Whether the public tracking issue may name `repo`: the inventory
    /// says it is public, and so does a read of it in this pass, as it may
    /// have turned private since. `Pass::open` has read each caller it
    /// opened a PR on, so naming those costs no request. Uncached reads are
    /// optional: leave enough requests for the writes that use this text,
    /// and a failed read leaves `repo` unnamed rather than stopping them.
    fn named(&mut self, repo: &str, writes: u32) -> Result<bool> {
        if self.inventoried.get(repo) != Some(&true) {
            return Ok(false);
        }
        if !self.visibility.contains_key(repo) {
            if self.config.request_limit - self.requests <= writes {
                return Ok(false);
            }
            if let Err(e) = self.repository(repo)
                && status(&e) != Some(404)
            {
                self.log(&format!("cannot confirm {repo} is public: {e:#}"))?;
                self.visibility.insert(repo.to_owned(), false);
            }
        }
        Ok(self.visibility.get(repo) == Some(&true))
    }

    /// `text`, or `instead` if it mentions a caller the issue may not name
    /// or a repository the inventory does not say is public; the pass
    /// output keeps `text`.
    fn issue_safe(&mut self, text: &str, instead: &str, writes: u32) -> Result<String> {
        let lower = text.to_lowercase();
        let callers = self.callers.iter().map(|c| c.repository.clone());
        let private = self.inventoried.iter().filter(|(_, public)| !**public);
        let mentioned: BTreeSet<String> = callers
            .chain(private.map(|(repo, _)| repo.clone()))
            .filter(|repo| mentions(&lower, &repo.to_lowercase()))
            .collect();
        for repo in mentioned {
            if !self.named(&repo, writes)? {
                self.log(&format!("not on the issue: {text}"))?;
                return Ok(instead.to_owned());
            }
        }
        Ok(text.to_owned())
    }

    fn contents(
        &mut self,
        repo: &str,
        at: &str,
        paths: &[String],
    ) -> Result<Vec<(String, String)>> {
        let mut files = vec![];
        for path in paths {
            let encoded: Vec<String> = path.split('/').map(encode).collect();
            let file = self.get(&format!(
                "/repos/{repo}/contents/{}?ref={}",
                encoded.join("/"),
                encode(at)
            ))?;
            if file["encoding"] != "base64" {
                return stall(format!(
                    "{repo}:{path} is too large to edit through the API"
                ));
            }
            files.push((path.clone(), decode(&file["content"])?));
        }
        Ok(files)
    }

    /// The commit `tag` points at, which must be on the release
    /// repository's default branch: whoever can publish a release can tag
    /// a commit nobody reviewed, and the train would carry it into every
    /// caller's pins.
    fn reviewed(&mut self, tag: &str) -> Result<String> {
        let repo = &self.config.release.repository;
        let sha = string(
            &self.get(&format!("/repos/{repo}/commits/{}", encode(tag)))?,
            "/sha",
        )?;
        self.on_default(repo, &sha, &format!("{tag} is at {sha}"))?;
        Ok(sha)
    }

    /// Stalls unless commit `sha`, which `what` names, is on `repo`'s
    /// default branch and so passed its review gate.
    fn on_default(&mut self, repo: &str, sha: &str, what: &str) -> Result<()> {
        let base = self.default_branch(repo)?;
        let compare = self.get(&format!("/repos/{repo}/compare/{}...{sha}", encode(&base)))?;
        let status = compare["status"].as_str().unwrap_or_default();
        if status != "identical" && status != "behind" {
            return stall(format!("{what}, which is not on {repo}'s {base}"));
        }
        Ok(())
    }

    /// Whether to move a pin, which `file` has, to the wrappers merge: only
    /// if the merge is a strict descendant of it. A pin that is not, and is
    /// not the merge, is never moved, and holds done (as callers that follow
    /// `FOLLOWED_BRANCH` do) unless it descends from the merge with the same
    /// workflows: a later commit may have reverted the bump. Holding only
    /// done keeps one such pin from blocking the other callers' bumps.
    fn caller_pin_moves_forward(
        &mut self,
        merge: &str,
        caller: &str,
        path: &str,
        pin: &str,
    ) -> Result<bool> {
        if pin == FOLLOWED_BRANCH || pin == merge {
            return Ok(false);
        }
        let state = match self.pin_states.get(pin) {
            Some(state) => state.clone(),
            None => {
                let state = self.compare_caller_pin(merge, pin)?;
                self.pin_states.insert(pin.to_owned(), state.clone());
                state
            }
        };
        Ok(match state {
            CallerPin::Behind => true,
            CallerPin::Current => false,
            CallerPin::Held(why) => {
                let repo = &self.config.wrappers.repository;
                self.held.insert(format!(
                    "{caller}:{path} pins {repo}@{pin}, which {why}; the train left it alone, so if it still runs this release, close this issue instead"
                ), caller.to_owned());
                false
            }
        })
    }

    fn compare_caller_pin(&mut self, merge: &str, pin: &str) -> Result<CallerPin> {
        let repo = self.config.wrappers.repository.clone();
        let comparison =
            match self.get(&format!("/repos/{repo}/compare/{merge}...{pin}?per_page=1")) {
                // GitHub answered that it cannot compare them: retrying will not help.
                Err(e) if matches!(status(&e), Some(404 | 422)) => {
                    return Ok(CallerPin::Held(format!(
                        "GitHub cannot compare with wrappers merge {merge}"
                    )));
                }
                comparison => comparison.with_context(|| {
                    format!("compare {repo} caller pin {pin} with wrappers merge {merge}")
                })?,
            };
        Ok(match comparison["status"].as_str() {
            Some("behind") => CallerPin::Behind,
            Some("ahead") => {
                if self.same_workflows(&repo, pin, merge)? {
                    CallerPin::Current
                } else {
                    CallerPin::Held(format!(
                        "descends from wrappers merge {merge} but whose workflows differ from it"
                    ))
                }
            }
            Some("diverged") => CallerPin::Held(format!("diverges from wrappers merge {merge}")),
            _ => anyhow::bail!(
                "unexpected comparison of {repo} caller pin {pin} with wrappers merge {merge}"
            ),
        })
    }

    /// A single caller's head, read immediately before inspecting its files.
    fn head(&mut self, repo: &str) -> Result<String> {
        self.heads(&[repo.to_owned()])?
            .pop()
            .flatten()
            .with_context(|| format!("missing default-branch head for {repo}"))
    }

    /// Each of `repos`' current default-branch heads, read in bounded
    /// GraphQL batches of one request each. Only a confirmed empty repository
    /// may have no head, and only inventory discovery may skip it.
    fn heads(&mut self, repos: &[String]) -> Result<Vec<Option<String>>> {
        let mut heads = Vec::with_capacity(repos.len());
        for batch in repos.chunks(HEAD_BATCH_SIZE) {
            let mut query = String::from("query ReleaseTrainHeads(");
            let mut fields = String::new();
            let mut variables = serde_json::Map::new();
            for (i, repo) in batch.iter().enumerate() {
                let (owner, name) = repo.split_once('/').context("expected owner/repository")?;
                write!(query, "$owner{i}:String!,$name{i}:String!,")?;
                write!(
                    fields,
                    "repo{i}:repository(owner:$owner{i},name:$name{i}){{nameWithOwner isEmpty defaultBranchRef{{target{{oid}}}}}} "
                )?;
                variables.insert(format!("owner{i}"), json!(owner));
                variables.insert(format!("name{i}"), json!(name));
            }
            write!(query, "){{{fields}}}")?;
            self.spend()?;
            let data = self
                .api
                .graphql(&query, Value::Object(variables))
                .context("read default-branch heads")?;
            for (i, repo) in batch.iter().enumerate() {
                let current = &data[format!("repo{i}")];
                ensure!(
                    current["nameWithOwner"]
                        .as_str()
                        .is_some_and(|name| name.eq_ignore_ascii_case(repo)),
                    "missing or mismatched repository when reading {repo}'s head"
                );
                if current["isEmpty"] == true
                    && current.get("defaultBranchRef") == Some(&Value::Null)
                {
                    heads.push(None);
                    continue;
                }
                ensure!(
                    current["isEmpty"] == false,
                    "invalid empty state for {repo}"
                );
                let oid = string(current, "/defaultBranchRef/target/oid")
                    .with_context(|| format!("read current default-branch head for {repo}"))?;
                ensure!(full_sha(&oid), "invalid default-branch head for {repo}");
                heads.push(Some(oid));
            }
        }
        Ok(heads)
    }

    /// Fails if a repository the train does not track with a fork, judged
    /// at the commit discovery read or found empty, has a new default-branch
    /// head: it may pin an older release or add a caller, and the next pass
    /// judges it again. Read after the other reads and before closing or
    /// stalling on held pins; a move after its batch is not seen.
    fn revalidate_forkless(&mut self) -> Result<()> {
        let (repos, discovered): (Vec<_>, Vec<_>) = self.forkless.clone().into_iter().unzip();
        for ((repo, sha), current) in repos.iter().zip(discovered).zip(self.heads(&repos)?) {
            ensure!(
                current == sha,
                "{repo}'s default branch moved since discovery; the next pass retries"
            );
        }
        Ok(())
    }

    /// Whether `files` at `repo`'s commit `sha` have no pin to move; pins
    /// that hold done count as current here.
    fn caller_is_current(
        &mut self,
        repo: &str,
        sha: &str,
        files: &[String],
        merge: &str,
    ) -> Result<bool> {
        let mut current = true;
        for path in files {
            let content = self.discovery_contents(repo, sha, path)?;
            let pins = caller_pins(&content, &self.config.wrappers, !workflow_file(path))?;
            ensure!(
                !pins.is_empty(),
                "{repo}:{path} no longer pins a configured wrapper"
            );
            for (at, len, wrapper) in pins {
                match &content[at..at + len] {
                    FOLLOWED_BRANCH => self.follow(merge, &wrapper)?,
                    pin => current &= !self.caller_pin_moves_forward(merge, repo, path, pin)?,
                }
            }
        }
        Ok(current)
    }

    /// The workspace version in `repo`'s Cargo.toml at `at`.
    fn workspace(&mut self, repo: &str, at: &str) -> Result<Option<String>> {
        let toml = self.get(&format!(
            "/repos/{repo}/contents/Cargo.toml?ref={}",
            encode(at)
        ))?;
        Ok(workspace_version(&decode(&toml["content"])?))
    }

    /// The PR that merged the version bump to `version` into the release
    /// repository's default branch, if its head carries `version` in
    /// Cargo.toml and Cargo.lock: another PR may carry the bump, closing the
    /// train's own (tracker#1726). Stalls unless the commit that raised it
    /// is the merge of exactly one PR into that branch, as nothing else
    /// went through its review.
    fn superseding(&mut self, version: &str) -> Result<Option<Pull>> {
        let repo = &self.config.release.repository;
        let base = self.default_branch(repo)?;
        let head = string(
            &self.get(&format!("/repos/{repo}/commits/{}", encode(&base)))?,
            "/sha",
        )?;
        let paths = ["Cargo.toml".to_owned(), "Cargo.lock".to_owned()];
        let files = self.contents(repo, &head, &paths)?;
        if workspace_version(&files[0].1).as_deref() != Some(version) {
            return Ok(None);
        }
        let path = format!(
            "/repos/{repo}/commits?sha={head}&path=Cargo.toml&per_page={SUPERSEDING_COMMITS}"
        );
        let commits = self.get(&path)?;
        // Each commit's version, read as the previous one's parent.
        let mut known: Option<(String, Option<String>)> = None;
        for commit in list(&commits)? {
            let sha = string(commit, "/sha")?;
            let at = match known.take() {
                Some((parent, at)) if parent == sha => at,
                _ => self.workspace(repo, &sha)?,
            };
            if at.as_deref() != Some(version) {
                return stall(format!(
                    "{repo}'s {base} is at {version}, but not since {sha} changed Cargo.toml"
                ));
            }
            let parent = string(commit, "/parents/0/sha")?;
            let before = self.workspace(repo, &parent)?;
            known = Some((parent.clone(), before.clone()));
            let Some(before) = before else {
                return stall(format!("{repo} has no workspace version at {parent}"));
            };
            if before == version {
                continue;
            }
            // A path package may keep its own version, as agentic-job's
            // safe-outputs does, so only one raised with the workspace is sure.
            let parent_lock = self.contents(repo, &parent, &paths[1..])?;
            let before_lock = parse_cargo(CARGO_LOCK, &parent_lock[0].1)?;
            let after_lock = parse_cargo(CARGO_LOCK, &files[1].1)?;
            if path_packages(&before_lock, &before)
                .is_disjoint(&path_packages(&after_lock, version))
            {
                return stall(format!(
                    "{repo}'s {base} raised Cargo.toml to {version} in {sha}, but not its path packages in Cargo.lock from {before}"
                ));
            }
            let pulls = self.get(&format!("/repos/{repo}/commits/{sha}/pulls"))?;
            let merged: Vec<&Value> = list(&pulls)?
                .iter()
                .filter(|pr| merged_into(pr, repo, &base, &sha))
                .collect();
            let [pr] = merged[..] else {
                return stall(format!(
                    "{sha} raised {repo}'s {base} to {version}, but is not the merge of one PR into it"
                ));
            };
            return Ok(Some(Pull {
                state: string(pr, "/state")?,
                merged_at: pr["merged_at"].as_str().map(str::to_owned),
                html_url: string(pr, "/html_url")?,
                merge_commit_sha: Some(sha),
                ..Pull::default()
            }));
        }
        stall(format!(
            "none of the last {SUPERSEDING_COMMITS} commits changing {repo}'s Cargo.toml raised it to {version}"
        ))
    }

    fn wrappers_head(&mut self) -> Result<(String, String)> {
        let repo = &self.config.wrappers.repository;
        let base = self.default_branch(repo)?;
        let sha = string(
            &self.get(&format!("/repos/{repo}/git/ref/heads/{}", encode(&base)))?,
            "/object/sha",
        )?;
        ensure!(full_sha(&sha), "invalid wrappers head SHA");
        Ok((base, sha))
    }

    fn superseding_wrappers(
        &mut self,
        version: &str,
        facts: &Facts,
        base: &str,
        head: &str,
        accepted: Option<&str>,
    ) -> Result<Pull> {
        let repo = &self.config.wrappers.repository;
        let release = self.reviewed(&format!("v{version}"))?;
        ensure!(full_sha(&release), "invalid release commit SHA");
        let require_callable = |at: &followed_pins::WrapperPins, sha: &str| {
            if let Some(path) = &at.uncallable {
                return stall(format!(
                    "{repo}@{sha}: {path} does not declare workflow_call"
                ));
            }
            Ok(())
        };
        let mut at = self.replacement_wrapper_pins(head)?;
        require_callable(&at, head)?;
        if !at.matches(&release, None) {
            return stall(format!(
                "{repo}'s {base} does not pin all release references at {release}"
            ));
        }
        let host = self.verified_host_merge(version, &release, facts)?;
        if !at.matches(&release, host) {
            return stall(format!(
                "{repo}'s {base} does not pin secure-host at the verified image bump"
            ));
        }
        let mut sha = accepted.unwrap_or(head).to_owned();
        if sha != head {
            at = self.replacement_wrapper_pins(&sha)?;
            if !at.matches(&release, host) {
                return stall(format!(
                    "the recorded wrappers merge {sha} has different pins"
                ));
            }
        }
        // Check the latest transition between whole PRs, so a split bump or
        // a later revert cannot authorize an older wrappers commit on first
        // discovery. A recorded merge skips the walk from the current head
        // but must still prove the same transition and be on the default branch.
        loop {
            let (mut parent, linear) = self.wrappers_parent(&sha)?;
            let merged = self.wrappers_merge_pr(base, &sha, &sha)?;
            if linear && let Some(pr) = &merged {
                // A rebase publishes a linear series. GitHub associates each
                // commit on the default branch with the PR that introduced it.
                // Skip only commits attributed to this same merge, not commits
                // merely listed on the PR's original (unrebased) head.
                while let Some(source) = self.wrappers_merge_pr(base, &parent, &sha)? {
                    if source.html_url != pr.html_url {
                        return stall(format!("inconsistent PR attribution for {sha} in {repo}"));
                    }
                    let (previous, linear) = self.wrappers_parent(&parent)?;
                    ensure!(linear, "non-linear commit inside a rebased wrappers PR");
                    parent = previous;
                }
            }
            let before = self.replacement_wrapper_pins(&parent)?;
            if before.matches(&release, host) {
                if accepted.is_some() {
                    return stall(format!(
                        "the recorded wrappers merge {sha} did not introduce the release pins"
                    ));
                }
                at = before;
                sha = parent;
                continue;
            }
            // A merge that only finishes a split bump, or drops the last
            // stale reference, did not introduce all of the release pins.
            if before.release.contains(&release) {
                return stall(format!(
                    "{sha} did not introduce all of the release pins into {repo}'s {base}"
                ));
            }
            let Some(pr) = merged else {
                return stall(format!("no PR merged as {sha} into {repo}'s {base}"));
            };
            require_callable(&at, &sha)?;
            self.on_default(repo, &sha, "the replacement wrappers' pin bump")?;
            return Ok(pr);
        }
    }

    /// The bot's acceptance record is a lookup hint, not a substitute for
    /// checking the merge and current default branch against the release.
    fn accepted_wrappers(&self, comments: &[Value], marker: &str) -> Result<Option<String>> {
        let mut accepted = None;
        let bodies = comments
            .iter()
            .filter(|comment| comment["user"]["login"].as_str() == Some(self.config.bot.as_str()))
            .filter_map(|comment| comment["body"].as_str());
        for body in bodies {
            if let Some(sha) = body.lines().find_map(|line| {
                line.strip_prefix(marker)
                    .and_then(|rest| rest.strip_suffix(" -->"))
                    .filter(|sha| full_sha(sha))
            }) {
                ensure!(
                    accepted.is_none_or(|previous| previous == sha),
                    "conflicting accepted wrappers merges on the tracking issue"
                );
                accepted = Some(sha);
            }
        }
        Ok(accepted.map(str::to_owned))
    }

    fn replacement_wrapper_pins(&mut self, sha: &str) -> Result<followed_pins::WrapperPins> {
        match self.wrapper_references(sha) {
            Err(error) if error.is::<followed_pins::MissingWorkflow>() => stall(format!(
                "cannot verify wrappers pins at {}@{sha}: {error:#}",
                self.config.wrappers.repository
            )),
            result => result,
        }
    }

    fn wrappers_parent(&mut self, sha: &str) -> Result<(String, bool)> {
        let repo = &self.config.wrappers.repository;
        let commit = self.get(&format!("/repos/{repo}/git/commits/{sha}"))?;
        ensure!(commit["sha"] == sha, "unexpected wrappers commit");
        let parent = string(&commit, "/parents/0/sha")?;
        ensure!(
            full_sha(&parent) && parent != sha,
            "invalid wrappers parent SHA"
        );
        Ok((parent, list(&commit["parents"])?.len() == 1))
    }

    /// Find the unique PR that GitHub attributes this branch commit to, if
    /// it ends at `merge`. Another PR ending at this commit is a boundary.
    fn wrappers_merge_pr(&mut self, base: &str, sha: &str, merge: &str) -> Result<Option<Pull>> {
        let repo = &self.config.wrappers.repository;
        let mut merged = None;
        for page in 1.. {
            let pulls = self.get(&format!(
                "/repos/{repo}/commits/{sha}/pulls?per_page={PAGE_SIZE}&page={page}"
            ))?;
            let pulls = list(&pulls)?;
            ensure!(
                pulls.len() as u64 <= PAGE_SIZE,
                "oversized pull request page"
            );
            for pr in pulls
                .iter()
                .filter(|pr| merged_into(pr, repo, base, merge) || merged_into(pr, repo, base, sha))
            {
                if merged.is_some() {
                    return stall(format!(
                        "multiple PRs merged for {sha} into {repo}'s {base}"
                    ));
                }
                ensure!(pr["state"] == "closed", "merged wrappers PR is not closed");
                merged = Some(Pull {
                    state: "closed".into(),
                    merged_at: pr["merged_at"].as_str().map(str::to_owned),
                    html_url: string(pr, "/html_url")?,
                    merge_commit_sha: Some(string(pr, "/merge_commit_sha")?),
                    ..Pull::default()
                });
            }
            if (pulls.len() as u64) < PAGE_SIZE {
                break;
            }
        }
        Ok(merged.filter(|pr| pr.merge_commit_sha.as_deref() == Some(merge)))
    }

    /// The bot's records on `issue` of dispatching the release workflow for
    /// `version`, earliest first: the comment's id, the commit dispatched
    /// and when.
    fn dispatches(
        &self,
        comments: &[Value],
        version: &str,
    ) -> Result<Vec<(u64, String, OffsetDateTime)>> {
        let c = self.config;
        let marker = dispatch_marker(version);
        let mut found = vec![];
        for comment in comments {
            let body = comment["body"].as_str().unwrap_or_default();
            let sha = body.find(&marker).and_then(|at| {
                let rest = &body[at + marker.len()..];
                pin_at(rest).filter(|p| !p.starts_with('v') && rest[p.len()..].starts_with(" -->"))
            });
            if let Some(sha) = sha
                && comment["user"]["login"].as_str() == Some(c.bot.as_str())
            {
                let id = comment["id"].as_u64().context("comment id")?;
                let created = parse_time(&string(comment, "/created_at")?)?;
                found.push((id, sha.to_owned(), created));
            }
        }
        found.sort();
        Ok(found)
    }

    fn pending(&mut self) -> Result<Pending> {
        let repo = &self.config.release.repository;
        let latest = self.get(&format!("/repos/{repo}/releases/latest"))?;
        let tag = string(&latest, "/tag_name")?;
        let published = string(&latest, "/published_at")?;
        let base = self.default_branch(repo)?;
        let workspace = self.workspace(repo, &base)?;
        let q = format!("repo:{repo} is:pr is:merged base:{base} merged:>{published}");
        let path = format!("/search/issues?q={}&per_page={PAGE_SIZE}", encode(&q));
        // Labels decide the bump and the urgency: all of them or none. Every
        // page counts against the request limit, which bounds the loop.
        let mut items = vec![];
        for page in 1.. {
            let found = self.get(&if page == 1 {
                path.clone()
            } else {
                format!("{path}&page={page}")
            })?;
            let batch = list(&found["items"])?;
            items.extend(batch.iter().cloned());
            let total = found["total_count"].as_u64().unwrap_or_default();
            ensure!(
                found["incomplete_results"] != true
                    && (total <= items.len() as u64 || batch.len() as u64 == PAGE_SIZE),
                "merged pull requests truncated"
            );
            if total <= items.len() as u64 {
                break;
            }
        }
        let merged = items
            .iter()
            .map(|i| {
                Ok(Merged {
                    number: i["number"].as_u64().context("pull request number")?,
                    title: string(i, "/title")?,
                    labels: list(&i["labels"])?
                        .iter()
                        .filter_map(|l| l["name"].as_str().map(str::to_owned))
                        .collect(),
                })
            })
            .collect::<Result<_>>()?;
        Ok(Pending {
            current: tag.strip_prefix('v').unwrap_or(&tag).to_owned(),
            tag,
            published: parse_time(&published)?,
            workspace,
            merged,
        })
    }

    /// Opens a PR from the bot's fork, as the bot's other PRs are, so the
    /// poll follows it to a fix or a merge like those. The commit is made on
    /// the fork through the API on the default branch's head; files keep
    /// mode 100644, which every file the train edits has.
    fn open(
        &mut self,
        target: &Target,
        branch: &str,
        text: &Text,
        edit: impl FnOnce(&mut Self, &str) -> Result<Vec<(String, String)>>,
    ) -> Result<Option<String>> {
        let (repo, fork) = (&target.repository, &target.fork);
        let parent = self.get(&format!("/repos/{fork}"))?;
        if parent["parent"]["full_name"].as_str() != Some(repo) {
            return stall(format!("{fork} is not a fork of {repo}"));
        }
        let base = self.default_branch(repo)?;
        let head = self.get(&format!("/repos/{repo}/commits/{}", encode(&base)))?;
        let sha = string(&head, "/sha")?;
        let changed = edit(self, &sha)?;
        if changed.is_empty() {
            self.log(&format!("{repo} is already current"))?;
            return Ok(None);
        }
        // A dropped train's PR still open on the branch: the force push
        // below would change what its reviewers saw.
        let head_ref = format!("{}:{branch}", owner(fork));
        let stale = self.get(&format!(
            "/repos/{repo}/pulls?state=open&head={}&per_page={PAGE_SIZE}",
            encode(&head_ref)
        ))?;
        if let Some(stale) = list(&stale)?.first() {
            return stall(format!(
                "{} from a dropped train is still open on {branch}; close it",
                stale["html_url"].as_str().unwrap_or_default()
            ));
        }
        let names: Vec<&str> = changed.iter().map(|(p, _)| p.as_str()).collect();
        let what = format!(
            "open a PR on {repo} from {fork}:{branch} changing {}: {}",
            names.join(", "),
            text.title
        );
        if !self.announce(&what)? {
            return Ok(None);
        }
        let tree: Vec<Value> = changed
            .iter()
            .map(|(path, content)| {
                json!({"path": path, "mode": "100644", "type": "blob", "content": content})
            })
            .collect();
        let base_tree = string(&head, "/commit/tree/sha")?;
        let tree = self.request(
            "POST",
            &format!("/repos/{fork}/git/trees"),
            &json!({"base_tree": base_tree, "tree": tree}),
        )?;
        let message = format!("{}\n\n{}\n", text.title, text.why);
        let commit = self.request(
            "POST",
            &format!("/repos/{fork}/git/commits"),
            &json!({"message": message, "tree": string(&tree, "/sha")?, "parents": [sha]}),
        )?;
        let commit = string(&commit, "/sha")?;
        // A branch left by a pass that failed before its PR is replaced:
        // without a PR on it, nobody has reviewed it.
        let created = self.request(
            "POST",
            &format!("/repos/{fork}/git/refs"),
            &json!({"ref": format!("refs/heads/{branch}"), "sha": commit}),
        );
        match created {
            Err(e) if status(&e) == Some(422) => {
                self.request(
                    "PATCH",
                    &format!("/repos/{fork}/git/refs/heads/{branch}"),
                    &json!({"sha": commit, "force": true}),
                )?;
            }
            created => {
                created?;
            }
        }
        let pr = self.request(
            "POST",
            &format!("/repos/{repo}/pulls"),
            &json!({"title": text.title, "body": text.body, "head": head_ref, "base": base}),
        )?;
        string(&pr, "/html_url").map(Some)
    }

    /// Opens the tracking issue, or in a preview stands in for it.
    fn open_issue(&mut self, title: String, body: String) -> Result<Issue> {
        if self.announce(&format!("open the tracking issue \"{title}\""))? {
            let path = format!("/repos/{}/issues", self.config.tracking);
            let labels = [&self.config.labels.tracking];
            let issue = self.request(
                "POST",
                &path,
                &json!({"title": title, "body": body, "labels": labels}),
            )?;
            return Issue::from_json(&issue);
        }
        Ok(Issue {
            number: 0,
            html_url: "(new tracking issue)".into(),
            title,
            labels: vec![],
            created_at: Some(self.now.format(&Rfc3339)?),
        })
    }

    /// Read the wrappers' pin without spending any requests. Details belong
    /// in the pass log, not in the stall reason shown on the tracking issue.
    fn wrapper_pin(&mut self, files: &[(String, String)]) -> Result<Pin> {
        let c = self.config;
        let (target, project) = (&c.release.repository, c.project());
        let error = match pin_of(files, target, project) {
            Err(e) if e.is::<Stall>() => e,
            pinned => return pinned,
        };
        let mut count = 0;
        for (path, text) in files {
            for (at, pin, version) in pins_in(text, target, project) {
                if count < WRAPPER_PIN_LOG_LIMIT {
                    let line = text[..at].matches('\n').count() + 1;
                    let version = match version {
                        Some(_) if pin.starts_with('v') => String::new(),
                        Some(version) => format!(" (v{version})"),
                        None => " (version missing)".into(),
                    };
                    self.log(&format!("wrapper pin: {path:?}:{line} {pin}{version}"))?;
                }
                count += 1;
            }
        }
        if count == 0 {
            return Err(error);
        }
        if count > WRAPPER_PIN_LOG_LIMIT {
            let omitted = count - WRAPPER_PIN_LOG_LIMIT;
            self.log(&format!("{omitted} more wrapper pins not listed"))?;
        }
        stall(format!(
            "{error}. The wrappers' pins disagree or omit version information; see the pass log and pin them all to one released version"
        ))
    }

    /// The version the wrappers pin, when it is behind the latest release
    /// `tag` and so to be followed.
    fn behind(&mut self, tag: &str, current: &str) -> Result<Option<String>> {
        let c = self.config;
        if tag.strip_prefix('v').and_then(semver).is_none() {
            return stall(format!("{tag} is not a vX.Y.Z tag"));
        }
        let wrapped = self.default_branch(&c.wrappers.repository)?;
        let files = self.contents(&c.wrappers.repository, &wrapped, &c.wrappers.files)?;
        let pinned = self.wrapper_pin(&files)?.version;
        if !older(&pinned, current)? {
            return Ok(None);
        }
        self.reviewed(tag)?;
        let title = self.title(current);
        if self
            .trains("closed", true)?
            .iter()
            .any(|i| i["title"] == *title)
        {
            self.log(&format!(
                "the wrappers pin v{pinned}, behind {tag}, whose train was closed: not following"
            ))?;
            return Ok(None);
        }
        Ok(Some(pinned))
    }

    fn run(&mut self) -> Result<()> {
        let c = self.config;
        let open = self.trains("open", true)?;
        let trains: Vec<&Value> = open
            .iter()
            .filter(|i| {
                i["title"]
                    .as_str()
                    .is_some_and(|t| self.titled(t).is_some())
            })
            .collect();
        ensure!(trains.len() <= 1, "more than one open release train");
        let mut issue = trains.first().map(|i| Issue::from_json(i)).transpose()?;
        let stalled = &c.labels.stalled;
        let halt = format!("Label it `{stalled}` to halt the train");
        if issue.is_none() {
            let latest = self.get(&format!("/repos/{}/releases/latest", c.release.repository))?;
            let tag = string(&latest, "/tag_name")?;
            let current = tag.strip_prefix('v').unwrap_or(&tag).to_owned();
            // A release cut by hand, or by a train dropped after it, gets
            // no train of its own: one opened here follows it from the
            // wrappers' pin bump on. A closed train for that version means
            // it was dropped (or finished), so it is not followed again:
            // otherwise closing one would open the next an hour later, and
            // with it another PR. Either way, and when the pin or the tag
            // cannot be read or the tag is off the default branch, the pass
            // goes on to cutting: a release that is due is not held up by
            // one that is not followed. Only the budget, the network and
            // the token end the pass, as they would any other.
            let pinned = match self.behind(&tag, &current) {
                Ok(pinned) => pinned,
                Err(e) if e.is::<Stall>() || e.is::<Http>() => {
                    self.log(&format!("not following {tag}: {e}"))?;
                    None
                }
                Err(e) => return Err(e),
            };
            if let Some(pinned) = pinned {
                self.log(&format!(
                    "the wrappers pin v{pinned}, behind {tag}: following it"
                ))?;
                let body = format!(
                    "The release train's steps following {} {tag}, released outside the train, with the pin bumps (agent-board release-train). The wrappers pin v{pinned}. {halt}; close it to drop it.",
                    c.release.repository
                );
                if self.missed_train()? {
                    return Ok(());
                }
                issue = Some(self.open_issue(self.title(&current), body)?);
            }
        }
        let issue = match issue {
            Some(issue) => issue,
            None => {
                let p = self.pending()?;
                let tag = &p.tag;
                if p.workspace.as_deref() != Some(&p.current) {
                    let at = p.workspace.as_deref().unwrap_or("no workspace version");
                    return self.log(&format!(
                        "main is at {at}, not the last release {tag}: not starting"
                    ));
                }
                let Some(reason) = due(&p.merged, p.published, self.now, c) else {
                    let n = p.merged.len();
                    return self.log(&format!("not due: {n} pull requests merged since {tag}"));
                };
                let breaking = p
                    .merged
                    .iter()
                    .any(|m| m.labels.contains(&c.labels.breaking));
                let version = next_version(&p.current, breaking)?;
                self.log(&format!("due: {reason} since {tag}; next is v{version}"))?;
                let body = format!(
                    "The release train's steps for {} v{version}, one comment each (agent-board release-train). Due: {reason} since {tag}. {halt}; close it to drop this release.",
                    c.release.repository
                );
                if self.missed_train()? {
                    return Ok(());
                }
                self.open_issue(self.title(&version), body)?
            }
        };

        let version = self
            .titled(&issue.title)
            .with_context(|| format!("{} is not a release train", issue.html_url))?
            .to_owned();
        if issue.labels.contains(stalled) {
            return self.log(&format!("{} is labelled {stalled}: halted", issue.html_url));
        }
        let branch = format!("release-train/v{version}");
        let since = issue.created_at.as_deref();
        let mut facts = Facts {
            bump: self.pull(&c.release, &branch, since)?,
            ..Facts::default()
        };
        let path = format!("/repos/{}/releases/tags/v{version}", c.release.repository);
        facts.release = match self.get(&path) {
            Err(e) if status(&e) == Some(404) => None,
            release => Some(release?),
        };
        let superseded = facts.release.is_none()
            && (facts.bump.as_ref()).is_some_and(|b| b.stray.is_none() && b.closed_unmerged());
        if superseded {
            match self.superseding(&version) {
                Ok(Some(pr)) => {
                    let ours = facts.bump.as_ref().map_or("", |b| b.html_url.as_str());
                    self.log(&format!(
                        "the version bump {ours} was closed unmerged, but {} merged v{version}: following it",
                        pr.html_url
                    ))?;
                    facts.bump = Some(pr);
                }
                Ok(None) => {}
                Err(e) if e.is::<Stall>() => return self.halt(&issue, &e),
                Err(e) => return Err(e),
            }
        }
        // Only the train's own dispatch, as recorded on the tracking issue,
        // is this release's run: anyone else's run of the workflow is not.
        let (comment_count, dispatched) =
            if facts.bump.as_ref().is_some_and(Pull::merged) && facts.release.is_none() {
                let comments = self.dispatch_comments(&issue, None)?;
                (
                    comments.len() as u64,
                    self.dispatches(&comments, &version)?.into_iter().next(),
                )
            } else {
                (0, None)
            };
        if let Some((_, sha, at)) = dispatched {
            facts.dispatched = Some(self.now - at);
            let runs = self.get(&format!(
                "/repos/{}/actions/workflows/{}/runs?event=workflow_dispatch&actor={}&head_sha={sha}&created={}&per_page={PAGE_SIZE}",
                c.release.repository,
                c.workflow,
                encode(&c.bot),
                encode(&format!(">={}", at.format(&Rfc3339)?))
            ))?;
            facts.run = match list(&runs["workflow_runs"])?.first() {
                Some(run) => Some(Run {
                    status: string(run, "/status")?,
                    conclusion: run["conclusion"].as_str().map(str::to_owned),
                }),
                None => None,
            };
        }
        let wrappers = self.pull(&c.wrappers, &branch, since)?;
        if let Some(image) = &c.secure_host {
            facts.secure_host_enabled = true;
            // Usually the same repository as wrappers: use a separate branch
            // so each pass opens only its own producer or consumer PR.
            facts.secure_host = self.pull(image, &format!("{branch}-secure-host"), since)?;
        }
        let mut replacement_head = None;
        let mut replacement_record = None;
        facts.wrappers = if next(&facts) == Step::Wrappers
            && let Some(ours) = wrappers
                .as_ref()
                .filter(|pr| pr.stray.is_none() && pr.closed_unmerged())
        {
            let (base, head) = self.wrappers_head()?;
            let marker = format!("<!-- release-train replacement v{version} at ");
            let comments = self.dispatch_comments(&issue, None)?;
            let accepted = self.accepted_wrappers(&comments, &marker)?;
            match self.superseding_wrappers(&version, &facts, &base, &head, accepted.as_deref()) {
                Ok(pr) => {
                    self.log(&format!(
                        "the wrappers' pin bump {} was closed unmerged, but {} merged the v{version} pins: following it",
                        ours.html_url, pr.html_url
                    ))?;
                    if accepted.is_none() {
                        ensure!(
                            (comments.len() as u64) + 1 < COMMENT_CAPACITY,
                            "no room to read back a replacement record on {}",
                            issue.html_url
                        );
                        let sha = pr
                            .merge_commit_sha
                            .as_deref()
                            .context("replacement merge SHA")?;
                        replacement_record = Some(format!(
                            "Following the replacement wrappers merge for v{version}.\n\n{marker}{sha} -->"
                        ));
                    }
                    replacement_head = Some((base, head));
                    Some(pr)
                }
                Err(error) if error.is::<Stall>() => {
                    self.log(&format!(
                        "cannot follow a replacement wrappers bump: {error:#}"
                    ))?;
                    if accepted.is_some() {
                        return self.halt(&issue, &Stall(format!(
                            "the recorded replacement wrappers bump for v{version} no longer verifies; see the pass log and restore the required pins on the wrappers' default branch, or delete the acceptance comment if intentionally switching to another merged bump"
                        )).into());
                    }
                    return self.halt(&issue, &Stall(format!(
                        "the wrappers' pin bump was closed unmerged and no unique replacement could be verified; see the pass log, then reopen and merge the train's PR with all v{version} pins, or merge a PR that introduces those pins into the wrappers' default branch"
                    )).into());
                }
                Err(error) => return Err(error.context("read a replacement wrappers bump")),
            }
        } else {
            wrappers
        };
        // Earlier stages do not need discovery. But callers/done require the
        // complete inventory on every pass, including after all known PRs merge.
        let discovery = (|| -> Result<()> {
            if next(&facts) == Step::Done {
                let merge = facts
                    .wrappers
                    .as_ref()
                    .and_then(|p| p.merge_commit_sha.as_deref())
                    .context("the wrappers' pin bump has no merge commit")?;
                ensure!(full_sha(merge), "wrappers merge is not a full commit SHA");
                self.on_default(&c.wrappers.repository, merge, "the wrappers' pin bump")?;
                let start = self.requests;
                self.discovering = Some("the repository inventory".into());
                let callers = self.discover_callers(merge);
                self.discovering = None;
                self.callers = callers?;
                self.log(&format!(
                    "discovery used {} of {} requests",
                    self.requests - start,
                    c.request_limit
                ))?;
                for i in 0..self.callers.len() {
                    let mut caller = self.callers[i].clone();
                    // Read this caller's head after its PR and just before
                    // its files, not before inspecting other callers.
                    let mut pr = self.pull(&caller, &branch, since)?;
                    let sha = self.head(&caller.repository)?;
                    // A newer commit than discovery listed may add a caller
                    // workflow: list them again, so the bump also moves it.
                    if self.listed.get(&caller.repository) != Some(&sha) {
                        let found = self.wrapper_workflows(&caller.repository, &sha)?;
                        let files: BTreeSet<_> = caller.files.into_iter().chain(found).collect();
                        caller.files = files.into_iter().collect();
                        self.callers[i].files = caller.files.clone();
                    }
                    let current =
                        self.caller_is_current(&caller.repository, &sha, &caller.files, merge)?;
                    // A bump closed unmerged halts only a caller that still
                    // needs it: one already current or held needs no PR of
                    // its own, and a held one stalls on its hold instead.
                    let unneeded = pr
                        .as_ref()
                        .is_none_or(|pr| pr.stray.is_none() && pr.closed_unmerged());
                    if current && unneeded {
                        pr = Some(Pull {
                            state: "closed".into(),
                            merged_at: Some("already current".into()),
                            ..Pull::default()
                        });
                    } else if !current && pr.as_ref().is_some_and(Pull::merged) {
                        return stall(format!(
                            "{} has stale pins after its pin bump merged; it was reverted or gained callers",
                            caller.repository
                        ));
                    }
                    facts.callers.push((caller.repository, pr));
                }
                if next(&facts) == Step::Done
                    && let Some(head) = self.followed_head.clone()
                {
                    self.compare_followed_pins(merge, &head)?;
                }
                let followed = self.followed.clone().flatten();
                let all: Vec<_> = followed.iter().chain(self.held.keys()).cloned().collect();
                for hold in all {
                    self.log(&format!("hold: {hold}"))?;
                }
                // By the inventory alone, so no read comes before the
                // callers' bumps; `Pass::halt` checks the named ones again
                // when it posts them.
                let held = self
                    .held
                    .iter()
                    .map(|(hold, caller)| {
                        (hold.clone(), self.inventoried.get(caller) == Some(&true))
                    })
                    .collect();
                facts.holds = issue_holds(followed, &held);
            }
            Ok(())
        })();
        if let Err(error) = discovery {
            return if error.is::<Stall>() {
                self.halt(&issue, &error)
            } else {
                Err(error)
            };
        }

        let mut step = next(&facts);
        if let Step::WaitFor { pulls, .. } = &step
            && let Some(reason) = self.unchecked_wait(pulls)?
        {
            step = Step::Wait(reason);
        }
        // Only done and the stall on held pins claim the callers without a
        // fork; the other steps, such as the other callers' bumps, go ahead.
        let holds = !facts.holds.is_empty() && step == Step::Stall(joined_holds(&facts.holds));
        if step == Step::Done || holds {
            self.revalidate_forkless()?;
            if let Some(head) = self.followed_head.clone() {
                ensure!(
                    self.followed_branch_head(&c.wrappers.repository)? == head,
                    "wrappers' {FOLLOWED_BRANCH} moved since pin comparison; the next pass retries"
                );
            }
        }
        if let Some(head) = replacement_head {
            ensure!(
                self.wrappers_head()? == head,
                "the wrappers' default branch moved since replacement pin verification; the next pass retries"
            );
        }
        if let Some(body) = replacement_record {
            self.post_issue_comment(&issue, &body)?;
        }
        self.log(&format!("{} v{version}: {step}", issue.html_url))?;
        match self.take(&step, &issue, &version, &branch, &facts, comment_count) {
            Err(e) if e.is::<Stall>() => self.halt(&issue, &e),
            taken => taken,
        }
    }

    /// Where the release came from, for the reviewers of the pin bumps: the
    /// last gate on a release the train did not cut. Its tag is checked
    /// again, as a tag can move after the train began.
    /// Returns the tag's commit, which the wrappers pin, and the line.
    fn origin(&mut self, version: &str, facts: &Facts) -> Result<(String, String)> {
        let sha = self.reviewed(&format!("v{version}"))?;
        let origin = match facts.bump.as_ref().is_some_and(Pull::merged) {
            true => String::new(),
            false => format!(
                " v{version} was released outside the train, from {}@{sha}.",
                self.config.release.repository
            ),
        };
        Ok((sha, origin))
    }

    fn verified_host_merge<'f>(
        &mut self,
        version: &str,
        release: &str,
        facts: &'f Facts,
    ) -> Result<Option<&'f str>> {
        let c = self.config;
        let Some(image) = &c.secure_host else {
            return Ok(None);
        };
        let merge = facts
            .secure_host
            .as_ref()
            .and_then(|p| p.merge_commit_sha.as_deref())
            .context("the secure-host pin bump has no merge commit")?;
        ensure!(full_sha(merge), "invalid secure-host merge SHA");
        self.on_default(&image.repository, merge, "the secure-host pin bump")?;
        // Do not trust PR metadata to say what image its reviewed merge contains.
        let digest = self
            .api
            .secure_host_digest(version, release, &c.workflow)
            .map_err(|e| {
                Stall(format!(
                    "secure-host:v{version} could not be verified: {e:#}"
                ))
            })?;
        let expected = image_pin(version, &digest)?;
        let files = self.contents(&image.repository, merge, &image.files)?;
        if files[0].1.trim() != expected {
            return stall("the merged secure-host pin does not match the verified release digest");
        }
        Ok(Some(merge))
    }

    fn take(
        &mut self,
        step: &Step,
        issue: &Issue,
        version: &str,
        branch: &str,
        facts: &Facts,
        comment_count: u64,
    ) -> Result<()> {
        let c = self.config;
        let project = c.project();
        let release = facts.release.clone().unwrap_or_default();
        match step {
            Step::Bump => {
                let p = self.pending()?;
                let tag = &p.tag;
                if next_version(&p.current, true)? != version
                    && next_version(&p.current, false)? != version
                {
                    return stall(format!("v{version} does not follow {tag}"));
                }
                let why = format!(
                    "Releases what merged since {tag} so that callers can pin it, through the release train ({}).",
                    issue.html_url
                );
                let mut body = format!("{why}\n\nMerged since {tag}:");
                for m in &p.merged {
                    body.push_str(&format!("\n- #{} {}", m.number, m.title));
                    if !m.labels.is_empty() {
                        body.push_str(&format!(" ({})", m.labels.join(", ")));
                    }
                }
                let text = Text {
                    title: format!("release: Prepare {version}"),
                    why,
                    body,
                };
                let paths = [
                    &[CARGO_MANIFEST.to_owned(), CARGO_LOCK.to_owned()],
                    &c.release.files[..],
                ]
                .concat();
                let url = self.open(&c.release, branch, &text, |pass, sha| {
                    pass.regular_files(&c.release.repository, sha, &c.release.files)?;
                    let files = pass.contents(&c.release.repository, sha, &paths)?;
                    bump_cargo(&files, &c.release_lock_packages, &p.current, version)
                })?;
                let url = url.as_deref().unwrap_or("(dry run)");
                self.comment(issue, &format!("Opened the version bump: {url}"))
            }
            Step::Release => {
                let repo = &c.release.repository;
                let bump = facts.bump.as_ref();
                let merge = bump.and_then(|b| b.merge_commit_sha.clone());
                let merge = merge.context("the version bump has no merge commit")?;
                self.on_default(repo, &merge, &format!("the version bump merged as {merge}"))?;
                // The workflow releases the default branch's head: unless
                // that has the train's version, its bump was reverted or
                // superseded while the train waited.
                let base = self.default_branch(repo)?;
                let sha = string(
                    &self.get(&format!("/repos/{repo}/commits/{}", encode(&base)))?,
                    "/sha",
                )?;
                let workspace = self.workspace(repo, &sha)?;
                if workspace.as_deref() != Some(version) {
                    let at = workspace.as_deref().unwrap_or("no workspace version");
                    return stall(format!(
                        "{repo}'s {base} is at {at}, not {version}: was its version bump reverted or superseded?"
                    ));
                }
                // What merged after the bump was opened ships too: a
                // breaking change among it needs a minor.
                let p = self.pending()?;
                let breaking = p
                    .merged
                    .iter()
                    .any(|m| m.labels.contains(&c.labels.breaking));
                if breaking && next_version(&p.current, true)? != version {
                    return stall(format!(
                        "a PR labelled {} merged, so v{version} would be the wrong version",
                        c.labels.breaking
                    ));
                }
                let workflow = &c.workflow;
                let bump = bump.map(|b| b.html_url.as_str()).unwrap_or_default();
                // Recorded before the dispatch, so that a later pass never
                // dispatches again, even before the run is listed. Of
                // passes that overlap, only the one whose record is the
                // earliest dispatches.
                let body = format!(
                    "Running {workflow} for {version} at {sha}, as the bump merged: {bump} {}{sha} -->",
                    dispatch_marker(version)
                );
                // A full last page cannot prove the listing is complete.
                let with_record = comment_count + 1;
                ensure!(
                    with_record < COMMENT_CAPACITY,
                    "no room to read back a dispatch record on {}",
                    issue.html_url
                );
                let pages = with_record.div_ceil(PAGE_SIZE) as u32;
                let reads = if pages == 1 { 1 } else { 2 * pages };
                ensure!(
                    c.request_limit - self.requests >= 2 + reads,
                    "not enough of the request budget of {} to record, verify and dispatch {workflow}",
                    c.request_limit
                );
                if self.announce(&format!("comment on {}: {body}", issue.html_url))? {
                    let path = format!("/repos/{}/issues/{}/comments", c.tracking, issue.number);
                    let posted = self.request("POST", &path, &json!({ "body": body }))?;
                    let id = posted["id"].as_u64();
                    let won = (|| -> Result<_> {
                        let id = id.context("posted comment id")?;
                        let comments = self.dispatch_comments(issue, Some(id))?;
                        let records = self.dispatches(&comments, version)?;
                        ensure!(records.iter().any(|r| r.0 == id), "could not read back comment {id}");
                        Ok(records.first().is_some_and(|r| r.0 == id))
                    })().with_context(|| {
                        let mut url = issue.html_url.clone();
                        if let Some(id) = id {
                            url.push_str(&format!("#issuecomment-{id}"));
                        }
                        format!("posted the dispatch record for v{version} at {url}, but this pass did not start a run; delete that comment, then run the train again")
                    })?;
                    if !won {
                        return self.log(&format!(
                            "{workflow} for {version} is another pass's to run: not dispatching"
                        ));
                    }
                }
                if self.announce(&format!("run {workflow} on {repo} for {version}"))? {
                    self.request(
                        "POST",
                        &format!("/repos/{repo}/actions/workflows/{workflow}/dispatches"),
                        &json!({"ref": base, "inputs": {"version": version}}),
                    )?;
                }
                Ok(())
            }
            Step::SecureHost => {
                let (sha, _) = self.origin(version, facts)?;
                let digest = self
                    .api
                    .secure_host_digest(version, &sha, &c.workflow)
                    .map_err(|e| {
                        Stall(format!(
                            "secure-host:v{version} could not be verified: {e:#}"
                        ))
                    })?;
                let pin = image_pin(version, &digest)?;
                let target = c
                    .secure_host
                    .as_ref()
                    .context("secure-host is not configured")?;
                let why = format!(
                    "Moves secure-host to the verified image for {project} v{version}, through the release train ({}).",
                    issue.html_url
                );
                let text = Text {
                    title: format!("secure-host: Pin {project} v{version}"),
                    body: why.clone(),
                    why,
                };
                let url = self.open(
                    target,
                    &format!("{branch}-secure-host"),
                    &text,
                    |pass, sha| {
                        let files = pass.contents(&target.repository, sha, &target.files)?;
                        repin_image(&files, &pin)
                    },
                )?;
                self.comment(
                    issue,
                    &format!(
                        "Opened the secure-host pin bump: {}",
                        url.as_deref().unwrap_or("(dry run)")
                    ),
                )
            }
            Step::Wrappers => {
                let (sha, origin) = self.origin(version, facts)?;
                let host = self.verified_host_merge(version, &sha, facts)?;
                let why = format!(
                    "Moves the wrappers to {project} v{version} so callers get its changes, through the release train.{origin}"
                );
                let text = Text {
                    title: format!("wrappers: Pin {project} v{version}"),
                    body: format!("{why}\n\n{}", notes(version, &release, &issue.html_url)),
                    why,
                };
                // The commit the tag was checked at, not the tag: whoever can
                // move a tag later would change every caller's workflows.
                let to = Pin {
                    pin: sha,
                    version: version.into(),
                };
                let target = &c.release.repository;
                let url = self.open(&c.wrappers, branch, &text, |pass, sha| {
                    let files = pass.contents(&c.wrappers.repository, sha, &c.wrappers.files)?;
                    // Keep wrapper-specific diagnostics separate from repinning.
                    pass.wrapper_pin(&files)?;
                    match host {
                        Some(merge) => {
                            let moved = repin_release(&files, target, project, &to, false)?;
                            let moved = repin_host(&moved, merge, version)?;
                            for ((path, before), (_, after)) in files.iter().zip(&moved) {
                                if before == after {
                                    return stall(format!(
                                        "{path} has no release or secure-host pin to move"
                                    ));
                                }
                            }
                            Ok(moved)
                        }
                        None => repin(&files, target, project, &to),
                    }
                })?;
                let url = url.as_deref().unwrap_or("(dry run)");
                self.comment(issue, &format!("Opened the wrappers' pin bump: {url}"))
            }
            Step::Callers(repositories) => {
                let (_, origin) = self.origin(version, facts)?;
                let merge = facts
                    .wrappers
                    .as_ref()
                    .and_then(|w| w.merge_commit_sha.clone());
                let merge = merge.context("the wrappers' pin bump has no merge commit")?;
                let what = format!("the wrappers' pin bump merged as {merge}");
                self.on_default(&c.wrappers.repository, &merge, &what)?;
                let to = Pin {
                    pin: merge,
                    version: version.into(),
                };
                let (mut urls, mut unnamed) = (vec![], 0);
                for repo in repositories {
                    let caller = self
                        .callers
                        .iter()
                        .find(|t| t.repository == *repo)
                        .with_context(|| format!("resolved caller missing: {repo}"))?
                        .clone();
                    let why = format!(
                        "Moves review.yml to the wrappers' commit for {project} v{version}, so this repository's reviews run it, through the release train.{origin}"
                    );
                    let text = Text {
                        title: format!("review: Pin {project} v{version}"),
                        body: format!("{why}\n\n{}", notes(version, &release, &issue.html_url)),
                        why,
                    };
                    let mut changed = false;
                    let url = self.open(&caller, branch, &text, |pass, sha| {
                        let files = pass.contents(repo, sha, &caller.files)?;
                        let edits =
                            repin_caller(&files, &c.wrappers, project, &to, |path, pin| {
                                pass.caller_pin_moves_forward(&to.pin, repo, path, pin)
                            })?;
                        changed = !edits.is_empty();
                        Ok(edits)
                    })?;
                    if changed {
                        let url = url.unwrap_or_else(|| format!("(dry run on {repo})"));
                        if self.named(repo, 1)? {
                            urls.push(url);
                        } else {
                            self.log(&format!("opened, not named on the issue: {url}"))?;
                            unnamed += 1;
                        }
                    }
                }
                if unnamed > 0 {
                    urls.push(format!(
                        "{unnamed} in callers that are not public, listed in the pass output"
                    ));
                }
                if urls.is_empty() {
                    return Ok(());
                }
                self.comment(
                    issue,
                    &format!("Opened the review.yml pin bumps: {}", urls.join(", ")),
                )
            }
            Step::Stall(reason) => stall(reason.clone()),
            Step::Done => {
                // The close first: a pass that failed between the two would
                // otherwise say "Done" again every hour; a closed train is
                // not followed again, so a failed comment is only lost. The
                // budget for both is reserved, so it cannot fail the comment.
                ensure!(
                    self.requests + 2 <= c.request_limit,
                    "request budget of {} exhausted before closing; raise requestLimit",
                    c.request_limit
                );
                if self.announce(&format!("close {}", issue.html_url))? {
                    let path = format!("/repos/{}/issues/{}", c.tracking, issue.number);
                    let closed = json!({"state": "closed", "state_reason": "completed"});
                    self.request("PATCH", &path, &closed)?;
                }
                self.comment(
                    issue,
                    &format!(
                        "Done: v{version} is released and pinned by the wrappers and every caller that pins them."
                    ),
                )
            }
            Step::Wait(_) | Step::WaitFor { .. } => Ok(()),
        }
    }
}

/// What starts the record, in a tracking comment, of the train dispatching
/// the release workflow for `version`; the commit and ` -->` follow.
fn dispatch_marker(version: &str) -> String {
    format!("<!-- release-train dispatched v{version} at ")
}

fn owner(repository: &str) -> &str {
    repository.split('/').next().unwrap_or_default()
}

fn decode(content: &Value) -> Result<String> {
    let bytes = base64_decode(content.as_str().context("file content")?)?;
    String::from_utf8(bytes).context("file content is not UTF-8")
}

#[cfg(test)]
mod tests;
