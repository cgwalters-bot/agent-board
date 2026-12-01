//! Compare the declared release references, not the behavior of a workflow.
//! Local reusable calls inherit the wrapper commit. A different or unreadable
//! release reference must not make a later revert look like the merged bump.

use super::*;
use serde_yaml_ng::Value as Yaml;

const MAX_REACHED_WORKFLOWS: usize = 32;
const MAX_WORKFLOW_BYTES: u64 = 256 * 1024;

#[derive(Default, PartialEq)]
struct WorkflowPins {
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
    tree: Value,
    // An entry without pins is on the active call stack.
    workflows: BTreeMap<String, Option<WorkflowPins>>,
}

impl Pass<'_> {
    pub(super) fn compare_followed_pins(&mut self, merge: &str, head: &str) -> Result<()> {
        let repo = &self.config.wrappers.repository;
        let read = |pass: &mut Self, at| {
            Walk::read(pass, at)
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
}

impl Walk<'_> {
    fn read(pass: &mut Pass<'_>, at: &str) -> Result<BTreeMap<String, Option<WorkflowPins>>> {
        let config = pass.config;
        let repo = &config.wrappers.repository;
        let tree = pass
            .workflows(repo, at)?
            .context("missing workflows tree")?;
        ensure!(full_sha(&tree), "invalid workflows tree SHA");
        let tree = pass.cached(&format!("/repos/{repo}/git/trees/{tree}"))?;
        ensure!(tree["truncated"] == false, "truncated workflows tree");
        let mut walk = Walk {
            repo,
            release: &config.release.repository,
            tree,
            workflows: BTreeMap::new(),
        };
        for root in pass.followed_roots.clone() {
            let (release, host) = walk.visit(pass, &root)?;
            ensure!(release, "no release repository pin reached from {root}");
            ensure!(
                config.secure_host.is_none() || host,
                "no secure-host pin reached from {root}"
            );
        }
        Ok(walk.workflows)
    }

    fn workflow(&self, pass: &mut Pass<'_>, path: &str) -> Result<Yaml> {
        let name = path
            .strip_prefix(".github/workflows/")
            .context("not a workflow path")?;
        let mut entries = list(&self.tree["tree"])?
            .iter()
            .filter(|e| e["path"] == name);
        let entry = entries.next().context("workflow absent from tree")?;
        ensure!(
            entries.next().is_none() && entry["type"] == "blob" && entry["mode"] == "100644",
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

    fn visit(&mut self, pass: &mut Pass<'_>, path: &str) -> Result<(bool, bool)> {
        if let Some(existing) = self.workflows.get(path) {
            let pins = existing
                .as_ref()
                .context("cycle in reusable workflow calls")?;
            return Ok((pins.release, pins.host));
        }
        ensure!(
            self.workflows.len() < MAX_REACHED_WORKFLOWS,
            "more than {MAX_REACHED_WORKFLOWS} reached workflows"
        );
        self.workflows.insert(path.to_owned(), None);
        let pins = self
            .read_workflow(pass, path)
            .with_context(|| format!("read release references in {path}"))?;
        let reached = (pins.release, pins.host);
        self.workflows.insert(path.to_owned(), Some(pins));
        Ok(reached)
    }

    fn read_workflow(&mut self, pass: &mut Pass<'_>, path: &str) -> Result<WorkflowPins> {
        let workflow = self.workflow(pass, path)?;
        let on = &workflow["on"];
        ensure!(
            on.as_str() == Some("workflow_call")
                || on.as_sequence().is_some_and(|events| events
                    .iter()
                    .any(|e| e.as_str() == Some("workflow_call")))
                || on
                    .get("workflow_call")
                    .is_some_and(|v| v.is_null() || v.is_mapping()),
            "reached workflow does not declare workflow_call"
        );
        let jobs = workflow["jobs"]
            .as_mapping()
            .context("expected workflow jobs")?;
        let mut pins = WorkflowPins::default();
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
                    let (release, host) = self.visit(pass, local)?;
                    pins.release |= release;
                    pins.host |= host;
                } else {
                    let (subpath, pin) = self
                        .release_reference(uses)
                        .context("unsupported reusable workflow call")?;
                    ensure!(
                        workflow_file(subpath) && full_sha(pin),
                        "expected a commit-pinned release workflow"
                    );
                    pins.release = true;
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
                    if ["./secure-host", "./.agentic-job-source/secure-host"].contains(&uses) {
                        anyhow::bail!(
                            "cannot establish a release pin for a local secure-host action"
                        );
                    }
                    if let Some((action, pin)) = self.release_reference(uses) {
                        ensure!(full_sha(pin), "expected a commit-pinned release action");
                        pins.release = true;
                        pins.host |= action == "secure-host";
                        refs.push(Reference::Action(uses.to_owned()));
                    } else if let Some((action, pin)) =
                        repo_reference(uses, "cgwalters-forge/actions")
                        && action == "secure-host"
                    {
                        ensure!(full_sha(pin), "expected a commit-pinned secure-host action");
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
                                pin.is_some_and(full_sha),
                                "expected a commit-pinned release checkout"
                            );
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
                            pin: pin.context("missing release checkout ref")?.to_owned(),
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

    fn release_reference<'a>(&self, uses: &'a str) -> Option<(&'a str, &'a str)> {
        repo_reference(uses, self.release)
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
