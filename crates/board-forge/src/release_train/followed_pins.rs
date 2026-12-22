//! Compare the declared release references, not the behavior of a workflow.
//! Local reusable calls inherit the wrapper commit. A different or unreadable
//! release reference must not make a later revert look like the merged bump.

use super::*;
use serde_yaml_ng::Value as Yaml;
use std::path::Path;

const MAX_REACHED_WORKFLOWS: usize = 32;
const MAX_WORKFLOW_BYTES: u64 = 256 * 1024;
const HOST_SMOKE: &str = ".github/workflows/secure-host.yml";

/// Absence in a successfully read listing, not an API error.
#[derive(Debug)]
pub(super) struct MissingWorkflow(&'static str);

impl std::fmt::Display for MissingWorkflow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for MissingWorkflow {}

#[derive(Default, PartialEq)]
struct WorkflowPins {
    reusable: bool,
    release: bool,
    host: bool,
    // Keep job identity and ordered occurrences, not a set of commits: a
    // change to one consumer must count even if other jobs use both commits.
    jobs: BTreeMap<String, Vec<Reference>>,
}

#[derive(PartialEq)]
enum Reference {
    Call(String, Yaml),
    Action(String),
    Checkout {
        repo: String,
        pin: String,
        path: Yaml,
    },
}

struct Walk<'a> {
    repo: &'a str,
    release: &'a str,
    compare_followers: bool,
    tree: Value,
    wrapper_pins: WrapperPins,
    // An entry without pins is on the active call stack.
    workflows: BTreeMap<String, Option<WorkflowPins>>,
}

#[derive(Default)]
pub(super) struct WrapperPins {
    pub(super) release: BTreeSet<String>,
    pub(super) uncallable: Option<String>,
    host: BTreeSet<String>,
    production_host: bool,
}

impl WrapperPins {
    pub(super) fn matches(&self, release: &str, host: Option<&str>) -> bool {
        self.release.len() == 1
            && self.release.contains(release)
            && host.is_none_or(|host| {
                self.production_host && self.host.len() == 1 && self.host.contains(host)
            })
    }
}

impl Pass<'_> {
    pub(super) fn compare_followed_pins(&mut self, merge: &str, head: &str) -> Result<()> {
        let repo = &self.config.wrappers.repository;
        let roots = self.followed_roots.clone();
        let read = |pass: &mut Self, at| {
            Walk::read(pass, at, roots.iter().map(String::as_str), true)
                .map(|walk| walk.workflows)
                .with_context(|| format!("cannot establish reached release pins for {repo}@{at}"))
        };
        let baseline = read(self, merge)?;
        if head != merge && read(self, head)? != baseline {
            self.followed = Some(Some(format!(
                "callers follow {repo}@{FOLLOWED_BRANCH}, whose reached release pins differ between {head} and the wrappers' pin bump {merge}; if they still run this release, close this issue instead"
            )));
        }
        Ok(())
    }

    /// Read the actual references in the configured wrapper workflows and
    /// their local calls, not comments or the non-workflow bump files.
    pub(super) fn wrapper_references(&mut self, at: &str) -> Result<WrapperPins> {
        let roots = self
            .config
            .wrappers
            .files
            .iter()
            .filter(|path| workflow_file(path));
        let walk = Walk::read(self, at, roots.map(String::as_str), false)?;
        Ok(walk.wrapper_pins)
    }
}

impl<'a> Walk<'a> {
    fn read<'r>(
        pass: &mut Pass<'a>,
        at: &str,
        roots: impl IntoIterator<Item = &'r str>,
        compare_followers: bool,
    ) -> Result<Self> {
        let config = pass.config;
        let repo = &config.wrappers.repository;
        let tree = if compare_followers {
            pass.workflows(repo, at)?
        } else {
            pass.workflow_dir(repo, at)?
        }
        .ok_or(MissingWorkflow("missing workflows tree"))?;
        ensure!(full_sha(&tree), "invalid workflows tree SHA");
        let tree = pass.cached(&format!("/repos/{repo}/git/trees/{tree}"))?;
        ensure!(tree["truncated"] == false, "truncated workflows tree");
        let mut walk = Self {
            repo,
            release: &config.release.repository,
            compare_followers,
            tree,
            wrapper_pins: WrapperPins::default(),
            workflows: BTreeMap::new(),
        };
        for root in roots {
            // The standalone smoke job isn't a caller entry point. A local
            // workflow call, even to that file, still requires workflow_call.
            let called = compare_followers || !walk.is_host_smoke(root);
            let (release, host) = walk.visit(pass, root, called)?;
            if compare_followers {
                ensure!(release, "no release repository pin reached from {root}");
                ensure!(
                    config.secure_host.is_none() || host,
                    "no secure-host pin reached from {root}"
                );
            }
        }
        Ok(walk)
    }

    fn workflow(&self, pass: &mut Pass<'_>, path: &str) -> Result<Yaml> {
        let name = path
            .strip_prefix(".github/workflows/")
            .context("not a workflow path")?;
        let mut found = None;
        for entry in list(&self.tree["tree"])? {
            let path = entry["path"]
                .as_str()
                .context("missing workflow tree entry path")?;
            if path == name {
                ensure!(found.is_none(), "expected one regular workflow file");
                found = Some(entry);
            }
        }
        let entry = found.ok_or(MissingWorkflow("workflow absent from tree"))?;
        ensure!(
            entry["type"] == "blob" && entry["mode"] == "100644",
            "expected one regular workflow file"
        );
        let sha = string(entry, "/sha")?;
        ensure!(full_sha(&sha), "invalid workflow blob SHA");
        let file = pass.cached(&format!("/repos/{}/git/blobs/{sha}", self.repo))?;
        let size = file["size"]
            .as_u64()
            .context("missing workflow blob size")?;
        ensure!(
            size <= MAX_WORKFLOW_BYTES,
            "workflow blob exceeds byte bound"
        );
        ensure!(
            file["encoding"] == "base64" && file["sha"] == sha,
            "incomplete workflow blob"
        );
        let contents = decode(&file["content"])?;
        ensure!(contents.len() as u64 == size, "incomplete workflow blob");
        caller_workflow(&contents)
    }

    fn is_host_smoke(&self, path: &str) -> bool {
        path == HOST_SMOKE && self.repo == "cgwalters-forge/actions"
    }

    fn visit(&mut self, pass: &mut Pass<'_>, path: &str, called: bool) -> Result<(bool, bool)> {
        if !self.workflows.contains_key(path) {
            ensure!(
                self.workflows.len() < MAX_REACHED_WORKFLOWS,
                "more than {MAX_REACHED_WORKFLOWS} reached workflows"
            );
            self.workflows.insert(path.to_owned(), None);
            let pins = self
                .read_workflow(pass, path)
                .with_context(|| format!("read release references in {path}"))?;
            self.workflows.insert(path.to_owned(), Some(pins));
        }
        let pins = self
            .workflows
            .get(path)
            .and_then(Option::as_ref)
            .context("cycle in reusable workflow calls")?;
        if called && !pins.reusable && self.wrapper_pins.uncallable.is_none() {
            self.wrapper_pins.uncallable = Some(path.to_owned());
        }
        Ok((pins.release, pins.host))
    }

    fn read_workflow(&mut self, pass: &mut Pass<'_>, path: &str) -> Result<WorkflowPins> {
        let workflow = self.workflow(pass, path)?;
        let on = &workflow["on"];
        let reusable = on.as_str() == Some("workflow_call")
            || on
                .as_sequence()
                .is_some_and(|events| events.iter().any(|e| e.as_str() == Some("workflow_call")))
            || on
                .get("workflow_call")
                .is_some_and(|v| v.is_null() || v.is_mapping());
        ensure!(
            !self.compare_followers || reusable,
            "reached workflow does not declare workflow_call"
        );
        // Only the standalone smoke workflow checks the action out from its
        // own repository. Reusable wrappers execute in the caller's checkout.
        let host_smoke = self.is_host_smoke(path) && !reusable && on.get("workflow_call").is_none();
        let jobs = workflow["jobs"]
            .as_mapping()
            .context("expected workflow jobs")?;
        let mut pins = WorkflowPins {
            reusable,
            ..WorkflowPins::default()
        };
        for (id, job) in jobs {
            let id = id.as_str().context("expected workflow job name")?;
            let job = job.as_mapping().context("expected workflow job mapping")?;
            let mut refs = Vec::new();
            if let Some(uses) = job.get("uses") {
                let uses = uses
                    .as_str()
                    .context("expected literal reusable workflow reference")?;
                ensure!(
                    !job.contains_key("steps"),
                    "reusable workflow job also has steps"
                );
                if let Some(local) = uses.strip_prefix("./").filter(|p| workflow_file(p)) {
                    let (release, host) = self.visit(pass, local, true)?;
                    pins.release |= release;
                    pins.host |= host;
                } else if let Some((subpath, pin)) = repo_reference(uses, self.release) {
                    ensure!(
                        workflow_file(subpath) && (!self.compare_followers || full_sha(pin)),
                        "expected a commit-pinned release workflow"
                    );
                    self.wrapper_pins.release.insert(pin.to_owned());
                    pins.release = true;
                } else {
                    ensure!(
                        !self.compare_followers,
                        "unsupported reusable workflow call"
                    );
                }
                let policy = job.get("with").and_then(|with| with.get("policy"));
                refs.push(Reference::Call(
                    uses.to_owned(),
                    policy.cloned().unwrap_or(Yaml::Null),
                ));
            } else {
                let steps = job
                    .get("steps")
                    .and_then(Yaml::as_sequence)
                    .context("expected job steps")?;
                for step in steps {
                    let step = step
                        .as_mapping()
                        .context("expected workflow step mapping")?;
                    let Some(uses) = step.get("uses") else {
                        continue;
                    };
                    let uses = uses.as_str().context("expected literal action reference")?;
                    if uses.strip_prefix("./").is_some_and(|path| {
                        let path = Path::new(path);
                        path == Path::new("secure-host")
                            || path == Path::new(".agentic-job-source/secure-host")
                    }) {
                        ensure!(
                            !self.compare_followers,
                            "cannot establish a release pin for a local secure-host action"
                        );
                        // Treat all unpinned host action references as
                        // mismatches, except the smoke test of the local action.
                        if !host_smoke || uses != "./secure-host" {
                            self.wrapper_pins.host.insert(String::new());
                        }
                    }
                    if let Some((action, pin)) = repo_reference(uses, self.release) {
                        ensure!(
                            !self.compare_followers || full_sha(pin),
                            "expected a commit-pinned release action"
                        );
                        self.wrapper_pins.release.insert(pin.to_owned());
                        pins.release = true;
                        pins.host |= action == "secure-host";
                        if action == "secure-host" {
                            self.wrapper_pins.host.insert(String::new());
                        }
                        refs.push(Reference::Action(uses.to_owned()));
                    } else if let Some((action, pin)) =
                        repo_reference(uses, "cgwalters-forge/actions")
                        && action == "secure-host"
                    {
                        ensure!(
                            !self.compare_followers || full_sha(pin),
                            "expected a commit-pinned secure-host action"
                        );
                        self.wrapper_pins.host.insert(pin.to_owned());
                        self.wrapper_pins.production_host |= !host_smoke;
                        pins.host = true;
                        refs.push(Reference::Action(uses.to_owned()));
                    } else if let Some(with) = step.get("with")
                        && repo_reference(uses, "actions/checkout")
                            .is_some_and(|(path, _)| path.is_empty())
                    {
                        let repo = with["repository"].as_str().unwrap_or_default();
                        let pin = with["ref"].as_str();
                        if repo.eq_ignore_ascii_case(self.release) {
                            ensure!(
                                !self.compare_followers || pin.is_some_and(full_sha),
                                "expected a commit-pinned release checkout"
                            );
                            self.wrapper_pins
                                .release
                                .insert(pin.unwrap_or_default().to_owned());
                            pins.release = true;
                        } else if with["path"].as_str() == Some(".agentic-job-source") {
                            ensure!(
                                repo == "${{ fromJSON(inputs.policy).source-repository }}"
                                    && pin == Some("${{ fromJSON(inputs.policy).source-sha }}"),
                                "unsupported policy-selected release checkout"
                            );
                        } else {
                            continue;
                        }
                        refs.push(Reference::Checkout {
                            repo: repo.to_owned(),
                            pin: pin.unwrap_or_default().to_owned(),
                            path: with["path"].clone(),
                        });
                    }
                }
            }
            if !refs.is_empty() {
                pins.jobs.insert(id.to_owned(), refs);
            }
        }
        Ok(pins)
    }
}

/// A recognized repository with a missing ref still belongs to the comparison.
fn repo_reference<'a>(uses: &'a str, repo: &str) -> Option<(&'a str, &'a str)> {
    let (path, pin) = uses.split_once('@').unwrap_or((uses, ""));
    let (owner, rest) = path.split_once('/')?;
    let (name, subpath) = rest.split_once('/').unwrap_or((rest, ""));
    let (repo_owner, repo_name) = repo.split_once('/')?;
    (owner.eq_ignore_ascii_case(repo_owner) && name.eq_ignore_ascii_case(repo_name))
        .then_some((subpath, pin))
}
