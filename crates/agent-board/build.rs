//! Releases supply their version before the tag exists. Rebuilding that tag
//! gets the same version from Git without changing Cargo package metadata.

#[path = "src/release_version.rs"]
mod release_version;

use std::{env, io, path::Path, process::Command};

const RELEASE_VERSION: &str = "AGENT_BOARD_RELEASE_VERSION";

fn git(args: &[&str]) -> Option<String> {
    // Cargo runs build scripts from the crate root. Name the workspace's Git
    // directory (or linked-worktree gitfile) so Git never searches its parents.
    let out = Command::new("git")
        .args(["-C", "../..", "--git-dir=.git", "--work-tree=."])
        .args(args)
        .output()
        .ok()?;
    out.status.success().then_some(())?;
    String::from_utf8(out.stdout).ok()
}

fn tagged_version() -> Option<String> {
    // Resolve both worktree-local HEAD and the shared refs through Git.
    let paths = git(&[
        "rev-parse",
        "--path-format=absolute",
        "--git-path",
        "HEAD",
        "--git-path",
        "refs",
        "--git-path",
        "packed-refs",
    ])?;
    for path in paths.lines().filter(|path| Path::new(path).exists()) {
        println!("cargo:rerun-if-changed={path}");
    }
    let tag = git(&[
        "describe",
        "--tags",
        "--exact-match",
        "--match",
        "v[0-9]*.[0-9]*.[0-9]*",
    ])?;
    let version = tag.trim_end_matches(['\r', '\n']).strip_prefix('v')?;
    release_version::parse(version)?;
    Some(version.to_owned())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/release_version.rs");
    println!("cargo:rerun-if-env-changed={RELEASE_VERSION}");
    let version = match env::var(RELEASE_VERSION) {
        Ok(version) if release_version::parse(&version).is_some() => version,
        Ok(_) => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{RELEASE_VERSION} must be MAJOR.MINOR.PATCH"),
            )
            .into());
        }
        Err(env::VarError::NotPresent) => {
            tagged_version().unwrap_or_else(|| format!("{}-dev", env!("CARGO_PKG_VERSION")))
        }
        Err(err) => return Err(err.into()),
    };
    println!("cargo:rustc-env=AGENT_BOARD_VERSION={version}");
    Ok(())
}
