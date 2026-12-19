//! Select a release version and find the tag for release notes. Adapted from
//! cgwalters-forge/agentic-job's crates/agentic-job/src/bin/release-check.rs.
//! Reads tag names, never executes them. A bound prevents accepting a truncated
//! inventory; malformed or non-increasing v* tags are rejected.

#[path = "../release_version.rs"]
mod release_version;

use anyhow::{Context, Result, bail, ensure};
use release_version::{Version, parse};
use std::io::Read;

const MAX_INPUT_BYTES: u64 = 1 << 20;

fn latest_tag(tags: &str) -> Result<Option<(Version, &str)>> {
    let mut newest = None;
    for (tag, number) in tags.lines().filter_map(|t| Some((t, t.strip_prefix('v')?))) {
        let Some(v) = parse(number) else {
            bail!("tag {tag:?} is not vMAJOR.MINOR.PATCH");
        };
        newest = newest.max(Some((v, tag)));
    }
    Ok(newest)
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [requested] = args.as_slice() else {
        bail!("usage: git tag --list 'v*' | release-check VERSION (empty selects next patch)");
    };
    let wanted = if requested.is_empty() {
        None
    } else {
        Some(parse(requested).with_context(|| format!("{requested:?} is not MAJOR.MINOR.PATCH"))?)
    };

    let mut tags = String::new();
    std::io::stdin()
        .take(MAX_INPUT_BYTES + 1)
        .read_to_string(&mut tags)
        .context("reading tags")?;
    ensure!(
        tags.len() as u64 <= MAX_INPUT_BYTES,
        "more than {MAX_INPUT_BYTES} bytes of tags"
    );

    let latest = latest_tag(&tags)?;
    let version = if let Some(wanted) = wanted {
        if let Some((v, tag)) = latest {
            ensure!(wanted > v, "{requested} is not newer than {tag}");
        }
        requested.to_owned()
    } else {
        let ((major, minor, patch), _) =
            latest.context("set an explicit version for the first release")?;
        let patch = patch
            .checked_add(1)
            .context("next patch version is out of range")?;
        format!("{major}.{minor}.{patch}")
    };

    let previous = latest.map_or("", |(_, tag)| tag);
    println!("{version} {previous}");
    Ok(())
}
