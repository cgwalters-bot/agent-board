//! Offline assembly of the three arm bundles (docs/eval.md#assembling-the-arm-bundles)
//! from a pinned agenthome checkout, as agenthome's own
//! `tests/check_config.py --eval-arm` resolves them, plus the embedded
//! reviewer. It reads files and writes local artifacts; nothing is installed,
//! dispatched or sent to a provider.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Component, Path},
    process::Command as Process,
};

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Map, Value, json, ser::CompactFormatter};
use sha2::{Digest, Sha256};

use super::{ARMS, Canonical, MAX_INPUT_BYTES, pretty_json, to_json, validate_manifest};

/// The evaluation directory, relative to the repository root the command
/// runs from, so the manifest's `artifact` links name what it writes.
pub const EVAL_DIR: &str = "eval";

/// Where bundles live under the evaluation directory.
pub const BUNDLES: &str = "bundles";

pub const ARMS_FILE: &str = "arms.json";

pub const MANIFEST_FILE: &str = "manifest.json";

const BASE_FILE: &str = "opencode.json";

const RUNNER_FILE: &str = "opencode-runner.json";

/// Bundle files in `sha256sum` listing order (`-` sorts before `.`).
const BUNDLE_FILES: [&str; 2] = [RUNNER_FILE, BASE_FILE];

/// OpenCode's built-in agents, hidden helpers included, which inherit the
/// top-level model unless an arm sets theirs explicitly.
const BUILTIN_AGENTS: [&str; 7] = [
    "build",
    "plan",
    "general",
    "explore",
    "compaction",
    "title",
    "summary",
];

/// The reviewer agentic-job's implement skill installs; its frontmatter sets
/// no model, so each arm pins one.
const REVIEWER: &str = "diff-reviewer";

const ROLE_KEYS: [&str; 3] = ["$schema", "default_agent", "agent"];

/// The checked-in provider placeholders a run replaces from its environment.
const PLACEHOLDER_HOST_SUFFIX: &str = ".invalid";

const PLACEHOLDER_KEY: &str = "unused";

/// The provider settings a published bundle may carry; anything else, such
/// as headers, could hold a credential.
const PROVIDER_KEYS: [&str; 4] = ["npm", "name", "options", "models"];

const PROVIDER_OPTION_KEYS: [&str; 2] = ["baseURL", "apiKey"];

const MODEL_KEYS: [&str; 4] = ["name", "cost", "limit", "options"];

/// The list prices per million tokens `costBasis` needs for every routed model.
const PRICE_KEYS: [&str; 2] = ["input", "output"];

const FORGE: &str = "https://github.com";

/// The agenthome inputs of one assembly, as read at `revision`.
pub struct Sources {
    pub revision: String,
    pub base: Value,
    pub runner: Value,
    pub tiers: Value,
    pub roles: Value,
    /// The base file's bytes, the price table `costBasis` pins.
    pub base_bytes: Vec<u8>,
}

/// One arm's assembled files and its resolved model map.
#[derive(Debug, PartialEq)]
pub struct Bundle {
    pub base: Value,
    pub runner: Value,
    pub models: Value,
}

fn field<'a>(value: &'a Value, key: &str, what: &str) -> Result<&'a str> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|text| !text.trim().is_empty())
        .with_context(|| format!("{what}: expected nonempty string {key}"))
}

fn object<'a>(value: &'a Value, what: &str) -> Result<&'a Map<String, Value>> {
    value
        .as_object()
        .with_context(|| format!("{what}: expected an object"))
}

/// A relative path inside the checkout: `arms.json` names files to read.
fn relative(path: &str) -> Result<&str> {
    ensure!(
        Path::new(path)
            .components()
            .all(|c| matches!(c, Component::Normal(_))),
        "arms.json: source path {path:?} must stay inside the checkout"
    );
    Ok(path)
}

/// No part of an output path under `eval`, nor `eval` itself, is a symbolic
/// link, so a planted link can't redirect a write outside it.
fn check_unlinked(eval: &Path, path: &str) -> Result<()> {
    let mut current = eval.to_path_buf();
    for part in std::iter::once(None).chain(Path::new(path).components().map(Some)) {
        if let Some(part) = part {
            current.push(part);
        }
        match fs::symlink_metadata(&current) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => break,
            metadata => ensure!(
                !metadata
                    .with_context(|| format!("inspect {}", current.display()))?
                    .is_symlink(),
                "{}: refusing to write through a symbolic link",
                current.display()
            ),
        }
    }
    Ok(())
}

/// Replace the file rather than truncate it, so a hard link to it elsewhere
/// keeps its contents.
fn replace(path: &Path, bytes: &[u8]) -> Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            return Err(error).with_context(|| format!("remove {}", path.display()));
        }
        _ => {}
    }
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .with_context(|| format!("create {}", path.display()))?;
    std::io::Write::write_all(&mut file, bytes).with_context(|| format!("write {}", path.display()))
}

/// A bundle directory holds the bundle files and nothing else, so a stray
/// file can't ride along under a pinned artifact. A missing one is empty.
fn check_listing(dir: &Path) -> Result<()> {
    let entries = match fs::read_dir(dir) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        entries => entries.with_context(|| format!("read {}", dir.display()))?,
    };
    for entry in entries {
        let name = entry?.file_name();
        ensure!(
            BUNDLE_FILES.iter().any(|file| name == *file),
            "{}: unexpected {}; remove it",
            dir.display(),
            name.to_string_lossy()
        );
    }
    Ok(())
}

/// agenthome's JSONC subset: whole-line `//` comments only, never inline
/// ones, which would also strip URLs.
pub fn parse_jsonc(text: &str, what: &str) -> Result<Value> {
    let json: Vec<_> = text
        .split('\n')
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect();
    serde_json::from_str(&json.join("\n")).with_context(|| format!("parse {what}"))
}

/// Every tier's model after following fallbacks, each in the catalogue.
fn resolve_pool(tiers: &Value, pool: &str, base: &Value) -> Result<BTreeMap<String, String>> {
    let entries = tiers
        .get("pools")
        .and_then(|pools| pools.get(pool))
        .and_then(Value::as_object)
        .filter(|entries| !entries.is_empty())
        .with_context(|| format!("prompt tiers: no tiers for pool {pool}"))?;
    let nullable = |tier: &str, key: &str| -> Result<Option<&str>> {
        match entries[tier].get(key) {
            Some(Value::Null) => Ok(None),
            Some(Value::String(text)) if !text.is_empty() => Ok(Some(text)),
            _ => bail!("pool {pool}, tier {tier}: expected explicit {key} (string or null)"),
        }
    };
    let mut resolved = BTreeMap::new();
    for start in entries.keys() {
        let (mut tier, mut path, mut model) = (Some(start.as_str()), Vec::new(), None);
        while let Some(current) = tier {
            ensure!(
                !path.contains(&current),
                "pool {pool}: fallback cycle {} -> {current}",
                path.join(" -> ")
            );
            ensure!(
                entries.contains_key(current),
                "pool {pool}: unknown fallback tier {current}"
            );
            path.push(current);
            if let Some(candidate) = nullable(current, "model")? {
                let (provider, id) = candidate.split_once('/').unwrap_or((candidate, ""));
                ensure!(
                    base.pointer(&format!("/provider/{provider}/models"))
                        .and_then(Value::as_object)
                        .is_some_and(|models| models.contains_key(id)),
                    "pool {pool}, tier {current}: model {candidate} is not in {BASE_FILE}"
                );
                model.get_or_insert(candidate);
            }
            tier = nullable(current, "fallback")?;
        }
        let model = model.with_context(|| {
            format!(
                "pool {pool}: no model on fallback path {}",
                path.join(" -> ")
            )
        })?;
        resolved.insert(start.clone(), model.to_owned());
    }
    Ok(resolved)
}

fn agents(config: &Value) -> Option<&Map<String, Value>> {
    config.get("agent").and_then(Value::as_object)
}

fn configured_model<'a>(config: &'a Value, name: &str) -> Option<&'a str> {
    agents(config)?.get(name)?.get("model")?.as_str()
}

/// The ordinary configuration must already route as the tiers file says;
/// assembly never repairs a disagreement into one arm only.
fn check_roles(sources: &Sources, resolved: &BTreeMap<String, String>) -> Result<()> {
    let roles = sources.tiers.get("roles").context("prompt tiers: roles")?;
    let tier = |value: Option<&Value>, what: &str| -> Result<&str> {
        value
            .and_then(Value::as_str)
            .and_then(|tier| resolved.get(tier))
            .map(String::as_str)
            .with_context(|| format!("prompt tiers: roles.{what} names no known tier"))
    };
    for key in ["model", "small_model"] {
        let configured = sources
            .runner
            .get(key)
            .or_else(|| sources.base.get(key))
            .and_then(Value::as_str);
        ensure!(
            configured == Some(tier(roles.get(key), key)?),
            "prompt tiers: roles.{key} disagrees with {BASE_FILE}"
        );
    }
    for (name, value) in object(roles.get("agent").unwrap_or(&Value::Null), "roles.agent")? {
        let configured = configured_model(&sources.runner, name)
            .or_else(|| configured_model(&sources.base, name));
        ensure!(
            configured == Some(tier(Some(value), &format!("agent.{name}"))?),
            "prompt tiers: roles.agent.{name} disagrees with the configured model"
        );
    }
    Ok(())
}

/// An `http(s)` URL whose host is a placeholder and which carries no
/// userinfo, query or fragment that could hold a credential, nor a
/// backslash, escape or whitespace a URL parser might read as another host.
fn placeholder_url(url: &str) -> bool {
    let Some(rest) = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
    else {
        return false;
    };
    let authority = rest.split('/').next().unwrap_or_default();
    !url.contains(['@', '?', '#', '\\', '%'])
        && !url.contains(char::is_whitespace)
        && authority
            .split(':')
            .next()
            .is_some_and(|host| host.ends_with(PLACEHOLDER_HOST_SUFFIX))
}

fn only_keys(value: &Value, allowed: &[&str], what: &str) -> Result<()> {
    for key in object(value, what)?.keys() {
        ensure!(
            allowed.contains(&key.as_str()),
            "{what}: {key} may not enter a published bundle (allowed: {allowed:?})"
        );
    }
    Ok(())
}

/// Bundles are published: a real inference address, key or provider header
/// must never enter one, so provider settings are allowlisted, only the
/// checked-in placeholders pass, and they stay in the base file alone.
pub fn check_placeholders(base: &Value, runner: &Value) -> Result<()> {
    ensure!(
        runner.get("provider").is_none(),
        "{RUNNER_FILE}: provider settings belong in {BASE_FILE}"
    );
    for (name, provider) in object(base.get("provider").unwrap_or(&Value::Null), "provider")? {
        let what = format!("provider {name}");
        only_keys(provider, &PROVIDER_KEYS, &what)?;
        let options = provider.get("options");
        if let Some(options) = options {
            only_keys(options, &PROVIDER_OPTION_KEYS, &format!("{what} options"))?;
        }
        for (id, model) in object(
            provider.get("models").unwrap_or(&Value::Null),
            &format!("{what} models"),
        )? {
            only_keys(model, &MODEL_KEYS, &format!("{what} model {id}"))?;
        }
        let url = options
            .and_then(|o| o.get("baseURL"))
            .and_then(Value::as_str);
        ensure!(
            url.is_some_and(placeholder_url),
            "{what}: baseURL must be a credential-free {PLACEHOLDER_HOST_SUFFIX} placeholder"
        );
        let key = options.and_then(|o| o.get("apiKey"));
        ensure!(
            key.is_none_or(|key| key == PLACEHOLDER_KEY),
            "{what}: apiKey must be the {PLACEHOLDER_KEY:?} placeholder"
        );
    }
    Ok(())
}

/// Every model an arm routes to has list prices in the catalogue, so the
/// pinned `costBasis` can price each run.
fn check_priced(base: &Value, models: &Value) -> Result<()> {
    let routed = models["agent"]
        .as_object()
        .into_iter()
        .flat_map(Map::values)
        .chain([&models["model"], &models["small_model"]]);
    for model in routed.filter_map(Value::as_str) {
        let (provider, id) = model.split_once('/').unwrap_or((model, ""));
        let cost = base
            .get("provider")
            .and_then(|p| p.get(provider))
            .and_then(|p| p.get("models"))
            .and_then(|m| m.get(id))
            .and_then(|m| m.get("cost"));
        ensure!(
            PRICE_KEYS
                .iter()
                .all(|key| cost.and_then(|c| c.get(key)).is_some_and(Value::is_number)),
            "{BASE_FILE}: model {model} has no list price {PRICE_KEYS:?} for costBasis"
        );
    }
    Ok(())
}

/// The role file adds agents and the default agent; it may neither route
/// top-level models or providers nor replace a baseline agent's prompt.
fn role_agents<'a>(
    sources: &'a Sources,
    resolved: &BTreeMap<String, String>,
) -> Result<&'a Map<String, Value>> {
    let roles = object(&sources.roles, "role file")?;
    ensure!(
        roles.keys().map(String::as_str).collect::<BTreeSet<_>>() == BTreeSet::from(ROLE_KEYS),
        "role file: expected exactly {ROLE_KEYS:?}"
    );
    let added = object(&roles["agent"], "role file agent")?;
    ensure!(!added.is_empty(), "role file: no role agents");
    for (name, agent) in added {
        ensure!(
            name != REVIEWER
                && !BUILTIN_AGENTS.contains(&name.as_str())
                && agents(&sources.base).is_none_or(|a| !a.contains_key(name))
                && agents(&sources.runner).is_none_or(|a| !a.contains_key(name)),
            "role file: {name} would replace a baseline agent"
        );
        let model = agent.get("model").and_then(Value::as_str);
        ensure!(
            model.is_some_and(|model| resolved.values().any(|m| m == model)),
            "role file: {name} must set a model one of the pool's tiers resolves to"
        );
    }
    let default = field(&sources.roles, "default_agent", "role file")?;
    ensure!(
        added.contains_key(default),
        "role file: default_agent {default} is not a role agent"
    );
    Ok(added)
}

/// The arm's resolved models, read back from its assembled files: every
/// agent the runner profile routes, then the top-level models.
pub fn resolved_models(base: &Value, runner: &Value) -> Result<Value> {
    let mut map = Map::new();
    for (name, agent) in agents(runner).context("runner profile: no agents")? {
        let model = agent
            .get("model")
            .and_then(Value::as_str)
            .with_context(|| format!("runner profile: agent {name} has no explicit model"))?;
        map.insert(name.clone(), json!(model));
    }
    let top = |key: &str| {
        runner
            .get(key)
            .or_else(|| base.get(key))
            .and_then(Value::as_str)
            .with_context(|| format!("bundle: no {key}"))
    };
    Ok(json!({"agent": map, "model": top("model")?, "small_model": top("small_model")?}))
}

/// The canonical serialization `resolvedModels` records: sorted keys, no
/// whitespace, as the manifest digest spells JSON.
pub fn canonical(value: &Value) -> Result<String> {
    to_json(&Canonical(value), CompactFormatter)
}

pub fn assemble(spec: &Value, sources: &Sources) -> Result<BTreeMap<&'static str, Bundle>> {
    let pool = field(&spec["source"], "pool", "arms.json source")?;
    let resolved = resolve_pool(&sources.tiers, pool, &sources.base)?;
    let tier_model = |arm: &str, key: &str| -> Result<String> {
        let tier = field(&spec["arms"][arm], key, &format!("arms.json {arm}"))?;
        resolved
            .get(tier)
            .cloned()
            .with_context(|| format!("arms.json {arm}: unknown tier {tier}"))
    };
    let strong = tier_model(ARMS[0], "tier")?;
    let cheap = tier_model(ARMS[1], "tier")?;
    ensure!(
        strong != cheap,
        "evaluation requires distinct baselines: both resolve to {strong}"
    );
    // Unconfigured built-ins inherit the base's model in tiered.
    for key in ["model", "small_model"] {
        ensure!(
            sources.base.get(key).is_some_and(Value::is_string),
            "{BASE_FILE}: no top-level {key}"
        );
    }
    check_roles(sources, &resolved)?;
    check_placeholders(&sources.base, &sources.runner)?;
    for (config, what) in [(&sources.base, BASE_FILE), (&sources.runner, RUNNER_FILE)] {
        object(config, what)?;
        if let Some(agent) = config.get("agent") {
            for (name, entry) in object(agent, what)? {
                object(entry, &format!("{what}: agent {name}"))?;
            }
        }
    }
    let roles = role_agents(sources, &resolved)?;
    let mut bundles = BTreeMap::new();
    for arm in ARMS {
        let mut base = sources.base.clone();
        let mut runner = sources.runner.clone();
        let single = match arm {
            "tiered" => {
                runner["default_agent"] = sources.roles["default_agent"].clone();
                let agent = runner
                    .as_object_mut()
                    .context("runner profile")?
                    .entry("agent")
                    .or_insert_with(|| json!({}));
                for (name, role) in roles {
                    agent[name] = role.clone();
                }
                None
            }
            _ => {
                let model = if arm == ARMS[0] { &strong } else { &cheap };
                for config in [&mut base, &mut runner] {
                    config["model"] = json!(model);
                    config["small_model"] = json!(model);
                }
                Some(model.clone())
            }
        };
        let reviewer = match &single {
            Some(model) => model.clone(),
            None => tier_model(arm, "reviewer")?,
        };
        let names: BTreeSet<String> = agents(&base)
            .into_iter()
            .chain(agents(&runner))
            .flat_map(|agents| agents.keys().cloned())
            .chain(BUILTIN_AGENTS.map(str::to_owned))
            .chain([REVIEWER.to_owned()])
            .collect();
        let top = base["model"].clone();
        for name in names {
            let selected = match (&single, name.as_str()) {
                (Some(model), _) => json!(model),
                (None, REVIEWER) => json!(reviewer),
                (None, _) => configured_model(&runner, &name)
                    .or_else(|| configured_model(&base, &name))
                    .map_or_else(|| top.clone(), |model| json!(model)),
            };
            let agent = runner
                .as_object_mut()
                .context("runner profile")?
                .entry("agent")
                .or_insert_with(|| json!({}));
            let entry = agent
                .as_object_mut()
                .context("runner profile agent")?
                .entry(name.clone())
                .or_insert_with(|| json!({}));
            ensure!(entry.is_object(), "agent {name}: expected an object");
            entry["model"] = selected.clone();
            if let Some(configured) = base
                .get_mut("agent")
                .and_then(|agents| agents.get_mut(&name))
            {
                configured["model"] = selected;
            }
        }
        let models = resolved_models(&base, &runner)?;
        check_priced(&base, &models).with_context(|| arm.to_owned())?;
        bundles.insert(
            arm,
            Bundle {
                base,
                runner,
                models,
            },
        );
    }
    Ok(bundles)
}

/// A bundle file as written: `JSON.stringify(value, null, 2)` and a newline.
fn file_text(value: &Value) -> Result<String> {
    Ok(pretty_json(value)? + "\n")
}

fn sha256(bytes: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// The bundle digest: SHA-256 of its `sha256sum` listing, so
/// `(cd eval/bundles/ARM && sha256sum opencode-runner.json opencode.json) | sha256sum`
/// reproduces it.
pub fn bundle_digest(files: &[(&str, Vec<u8>)]) -> String {
    let listing: String = files
        .iter()
        .map(|(name, bytes)| format!("{}  {name}\n", sha256(bytes)))
        .collect();
    sha256(listing)
}

fn bundle_files(bundle: &Bundle) -> Result<Vec<(&'static str, Vec<u8>)>> {
    BUNDLE_FILES
        .iter()
        .map(|&name| {
            let value = if name == RUNNER_FILE {
                &bundle.runner
            } else {
                &bundle.base
            };
            Ok((name, file_text(value)?.into_bytes()))
        })
        .collect()
}

fn blob(repository: &str, revision: &str, path: &str) -> String {
    format!("{FORGE}/{repository}/blob/{revision}/{path}")
}

/// The manifest's `configuration`: the harness and environment stay null
/// until the runner probe records them.
pub fn configuration(
    spec: &Value,
    sources: &Sources,
    bundles: &BTreeMap<&str, Bundle>,
) -> Result<Value> {
    let source = &spec["source"];
    let repository = field(source, "repository", "arms.json source")?;
    let base = field(source, "base", "arms.json source")?;
    let roles = field(&spec["arms"]["tiered"], "roles", "arms.json tiered")?;
    let mut arms = Map::new();
    for arm in ARMS {
        let bundle = &bundles[arm];
        arms.insert(
            arm.to_owned(),
            json!({
                "artifact": format!("{EVAL_DIR}/{BUNDLES}/{arm}"),
                "sha256": bundle_digest(&bundle_files(bundle)?),
                "resolvedModels": canonical(&bundle.models)?,
            }),
        );
    }
    Ok(json!({
        "configRevision": sources.revision,
        "harnessRevision": null,
        "roleInterface": blob(repository, &sources.revision, roles),
        "environment": null,
        "costBasis": {
            "artifact": blob(repository, &sources.revision, base),
            "sha256": sha256(&sources.base_bytes),
        },
        "arms": arms,
    }))
}

/// Run git so the revision alone names the bytes read: replacement refs
/// can't substitute objects and a partial clone can't fetch missing ones.
fn git(checkout: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let output = Process::new("git")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_NO_LAZY_FETCH", "1")
        .arg("-C")
        .arg(checkout)
        .args(args)
        .output()
        .context("run git")?;
    ensure!(
        output.status.success(),
        "git {}: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(output.stdout)
}

/// Read the files `arms.json` names from the checkout's HEAD commit, not
/// its worktree, so `configRevision` names the bytes actually read.
pub fn read_sources(spec: &Value, checkout: &Path) -> Result<Sources> {
    let source = &spec["source"];
    let path = |key: &str| -> Result<&str> { relative(field(source, key, "arms.json source")?) };
    let roles = relative(field(&spec["arms"]["tiered"], "roles", "arms.json tiered")?)?;
    let paths = [path("base")?, path("runner")?, path("tiers")?, roles];
    let revision = git(checkout, &["rev-parse", "--verify", "HEAD^{commit}"])?;
    let revision = String::from_utf8(revision)
        .context("git rev-parse output")?
        .trim()
        .to_owned();
    let [base, runner, tiers, roles] = paths.map(|path| -> Result<(Vec<u8>, Value)> {
        let bytes = git(checkout, &["show", &format!("{revision}:{path}")])?;
        ensure!(
            bytes.len() as u64 <= MAX_INPUT_BYTES,
            "{path}: input exceeds 4 MiB"
        );
        let text = String::from_utf8(bytes.clone()).with_context(|| format!("{path}: UTF-8"))?;
        Ok((bytes, parse_jsonc(&text, path)?))
    });
    let (base_bytes, base) = base?;
    Ok(Sources {
        revision,
        base,
        runner: runner?.1,
        tiers: tiers?.1,
        roles: roles?.1,
        base_bytes,
    })
}

/// Every file the assembly owns under `eval`, with its expected contents,
/// the manifest last so a failed write never leaves it naming new bundles
/// over old files.
pub fn outputs(
    spec: &Value,
    manifest: &Value,
    sources: &Sources,
) -> Result<Vec<(String, Vec<u8>)>> {
    let bundles = assemble(spec, sources)?;
    let mut manifest = manifest.clone();
    manifest["configuration"] = configuration(spec, sources, &bundles)?;
    validate_manifest(&manifest).context("assembled manifest")?;
    let mut files = Vec::new();
    for (arm, bundle) in &bundles {
        for (name, bytes) in bundle_files(bundle)? {
            files.push((format!("{BUNDLES}/{arm}/{name}"), bytes));
        }
    }
    files.push((MANIFEST_FILE.to_owned(), file_text(&manifest)?.into_bytes()));
    Ok(files)
}

/// Write the bundles and manifest configuration under `eval`, or with
/// `check` compare them and write nothing.
pub fn run(checkout: &Path, eval: &Path, check: bool) -> Result<()> {
    let spec = super::read_json(&eval.join(ARMS_FILE))?;
    let manifest = super::read_json(&eval.join(MANIFEST_FILE))?;
    let sources = read_sources(&spec, checkout)?;
    let files = outputs(&spec, &manifest, &sources)?;
    for (path, _) in &files {
        check_unlinked(eval, path)?;
    }
    for arm in ARMS {
        check_listing(&eval.join(BUNDLES).join(arm))?;
    }
    if check {
        let stale: Vec<_> = files
            .iter()
            .filter(|(path, bytes)| fs::read(eval.join(path)).ok().as_ref() != Some(bytes))
            .map(|(path, _)| path.as_str())
            .collect();
        ensure!(
            stale.is_empty(),
            "stale under {}: {}; rerun without --check",
            eval.display(),
            stale.join(", ")
        );
        return Ok(());
    }
    for (path, bytes) in files {
        let path = eval.join(path);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
        }
        replace(&path, &bytes)?;
    }
    Ok(())
}

/// The drift check: the checked-in bundles hold exactly their two files,
/// in written form, with the digests and models the manifest records and
/// only placeholder provider settings. Runs without the agenthome checkout.
#[cfg(test)]
pub fn verify_bundles(root: &Path, manifest: &Value) -> Result<()> {
    let arms = &manifest["configuration"]["arms"];
    for arm in ARMS {
        let pinned = &arms[arm];
        let artifact = field(pinned, "artifact", arm)?;
        ensure!(
            artifact == format!("{EVAL_DIR}/{BUNDLES}/{arm}"),
            "{arm}: unexpected artifact {artifact}"
        );
        let dir = root.join(artifact);
        check_listing(&dir)?;
        let mut files = Vec::new();
        let mut values = BTreeMap::new();
        for name in BUNDLE_FILES {
            let path = dir.join(name);
            let bytes = fs::read(&path).with_context(|| format!("read {}", path.display()))?;
            let value: Value =
                serde_json::from_slice(&bytes).with_context(|| format!("parse {arm}/{name}"))?;
            ensure!(
                file_text(&value)?.as_bytes() == bytes,
                "{arm}/{name}: not in written form"
            );
            values.insert(name, value);
            files.push((name, bytes));
        }
        let (base, runner) = (&values[BASE_FILE], &values[RUNNER_FILE]);
        check_placeholders(base, runner).with_context(|| arm.to_owned())?;
        ensure!(
            pinned["sha256"] == bundle_digest(&files),
            "{arm}: bundle digest differs from the manifest"
        );
        ensure!(
            pinned["resolvedModels"] == canonical(&resolved_models(base, runner)?)?,
            "{arm}: resolvedModels differs from the bundle"
        );
    }
    Ok(())
}
