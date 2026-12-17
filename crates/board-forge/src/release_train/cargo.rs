//! `release.cargo`: the version bump finds the manifests that declare a
//! moving package's version themselves in the release commit's recursive
//! tree listing, instead of needing them listed in `release.files`.
//!
//! Nothing from the release runs: the root lockfile names the path packages
//! that move, and a manifest counts as the root workspace's unless a nearer
//! ancestor's manifest, or its own, has a `[workspace]` table, so nested
//! workspaces' same-named crates keep their versions. Whatever this cannot
//! tell apart stalls, and listing the manifest in `release.files` decides it.

use super::*;

/// Manifests a bump may read besides the configured files, one request each.
pub(super) const RELEASE_MANIFESTS: usize = 64;

/// The `Cargo.toml` paths in `listing`, the release commit's recursive tree,
/// other than the `known` ones already read. Stalls on a truncated listing,
/// a manifest that is not a regular file for `open` to replace, or more than
/// [`RELEASE_MANIFESTS`].
pub(super) fn manifests(listing: &Value, known: &[String]) -> Result<Vec<String>> {
    if listing["truncated"] != false {
        return stall("the release tree's listing is truncated");
    }
    let mut found = vec![];
    for entry in list(&listing["tree"])? {
        let path = string(entry, "/path")?;
        if entry["type"] != "blob" || file_name(&path) != CARGO_MANIFEST || known.contains(&path) {
            continue;
        }
        if entry["mode"] != "100644" {
            return stall(format!("{path} is not a regular file"));
        }
        found.push(path);
    }
    if found.len() > RELEASE_MANIFESTS {
        return stall(format!(
            "the release tree has {} manifests to read, over {RELEASE_MANIFESTS}",
            found.len()
        ));
    }
    Ok(found)
}

/// Stalls unless the `left` requests cover reading `found` manifests,
/// opening the bump and commenting on it, so running out never leaves a
/// branch without its PR.
pub(super) fn afford(left: u32, found: usize) -> Result<()> {
    let needed = u32::try_from(found)
        .unwrap_or(u32::MAX)
        .saturating_add(OPEN_REQUESTS + 1);
    if left < needed {
        return stall(format!(
            "reading {found} more manifests and opening the bump needs {needed} requests, {left} left; raise requestLimit"
        ));
    }
    Ok(())
}

/// Each of the `found` manifests, read beside the bump's `files` (the root
/// manifest and lockfile, then the configured files), that the root
/// workspace raises: its literal `[package]` version is `from` and its name
/// a path package of the root lockfile at `from`, raised to `to`.
pub(super) fn raise_members(
    files: &[(String, String)],
    found: &[(String, String)],
    from: &str,
    to: &str,
) -> Result<Vec<(String, String)>> {
    let [_, (lock_path, lock), configured @ ..] = files else {
        anyhow::bail!("the version bump needs {CARGO_MANIFEST} and {CARGO_LOCK}");
    };
    let lock = parse_cargo(lock_path, lock)?;
    let packages = path_packages(&lock, from);
    let mut workspaces = BTreeSet::new();
    let manifests = files.iter().chain(found);
    for (path, text) in manifests.filter(|(path, _)| file_name(path) == CARGO_MANIFEST) {
        if parse_cargo(path, text)?.contains_key("workspace") {
            workspaces.insert(directory(path));
        }
    }
    // A moving package's name, by the configured manifests declaring it and
    // the found ones in the root workspace, whatever their version: an
    // excluded copy declaring `from` beside a member that inherits it must
    // not be raised in the member's place.
    let mut listed = BTreeSet::new();
    let mut declared: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    let mut candidates = vec![];
    for (path, text) in configured.iter().chain(found) {
        if file_name(path) != CARGO_MANIFEST {
            continue;
        }
        let manifest = parse_cargo(path, text)?;
        let package = manifest.get("package");
        let Some(name) = package
            .and_then(|p| p.get("name"))
            .and_then(Item::as_str)
            .filter(|name| packages.contains(name))
        else {
            continue;
        };
        if configured.iter().any(|(p, _)| p == path) {
            listed.insert(name.to_owned());
            continue;
        }
        let edited = raise_package(path, text, &packages, from, to)?;
        if edited != *text && package.and_then(|p| p.get("workspace")).is_some() {
            return stall(format!(
                "{path} declares {name} at {from} and names its workspace; list it in release.files if the root's"
            ));
        }
        if !in_root(path, &workspaces) {
            continue;
        }
        declared.entry(name.to_owned()).or_default().push(path);
        if edited != *text {
            candidates.push((name.to_owned(), path.clone(), edited));
        }
    }
    let mut raised = vec![];
    for (name, path, edited) in candidates {
        if listed.contains(&name) {
            continue;
        }
        if let Some([first, second, ..]) = declared.get(&name).map(Vec::as_slice) {
            return stall(format!(
                "{first} and {second} both declare {name} in the root workspace; list the right one in release.files"
            ));
        }
        raised.push((path, edited));
    }
    Ok(raised)
}

fn directory(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

/// Whether the nearest of the `workspaces` directories at or above `path`'s
/// is the root.
fn in_root(path: &str, workspaces: &BTreeSet<&str>) -> bool {
    let mut dir = directory(path);
    while !dir.is_empty() && !workspaces.contains(dir) {
        dir = directory(dir);
    }
    dir.is_empty()
}
