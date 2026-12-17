//! `record_decision`: the operator's own public comment, quoted as posted
//! and linked, on an open pull request of the bot's in our space. The agent
//! names only the source; the executor reads the text, so a prompt-injected
//! agent cannot put words in the operator's mouth. The decision is one
//! comment of the bot's on the pull request; its description, which runs
//! and promotion write and merge reads for closing keywords, is left alone.
use super::*;
use crate::poll::our_space;

pub const ACTION: &str = "record_decision";

/// The hidden first line of a recorded decision, naming the source comment's
/// ID, by which the same decision is not recorded twice.
const MARKER: &str = "agent-board-decision";
/// A decision, not a transcript.
const QUOTE_LIMIT: usize = 4_000;

/// Resolve the REST comment's GraphQL node without paging its source thread.
const EDIT_RECORD: &str = r#"query($id: ID!) {
  node(id: $id) { ... on IssueComment { id url author { login } lastEditedAt editor { login } } }
}"#;

/// A comment named by its URL.
#[derive(Debug, PartialEq)]
struct Source<'a> {
    repo: &'a str,
    /// Whether the URL's route is `pull` rather than `issues`.
    pull: bool,
    number: u64,
    id: u64,
}

/// `https://github.com/OWNER/REPO/(issues|pull)/N#issuecomment-ID`.
fn source(url: &str) -> Result<Source<'_>> {
    let number =
        |s: &str| s.bytes().all(|b| b.is_ascii_digit()) && !s.starts_with('0') && !s.is_empty();
    let parsed = (|| {
        let rest = url.strip_prefix("https://github.com/")?;
        let (path, id) = rest.split_once("#issuecomment-")?;
        let parts: Vec<&str> = path.split('/').collect();
        let [owner, name, route, n] = parts.as_slice() else {
            return None;
        };
        let repo = &rest[..owner.len() + 1 + name.len()];
        (crate::supervise::word_repo(repo)
            && ["issues", "pull"].contains(route)
            && number(n)
            && number(id))
        .then(|| {
            Some(Source {
                repo,
                pull: *route == "pull",
                number: n.parse().ok()?,
                id: id.parse().ok()?,
            })
        })?
    })();
    parsed.context("A decision's source is an issue or pull request comment's URL")
}

fn marker(id: u64) -> String {
    format!("<!-- {MARKER}: {id} -->")
}

/// Validation without reads: the source's shape, and a target in our space,
/// so that nothing is ever written upstream.
pub(super) fn validate(p: &Policy, (repo, item, url): (&str, u64, &str)) -> Result<()> {
    source(url)?;
    ensure!(
        crate::supervise::word_repo(repo)
            && our_space(&p.settings.dispatch_repo, &p.settings.bot, repo)
            && (1..=(1u64 << 53) - 1).contains(&item),
        "Decisions are recorded only on pull requests in our space"
    );
    Ok(())
}

/// The one write that records the decision, read now: a comment on a
/// followed repository's pull request of the bot's, or on a draft of the
/// bot's in a midstream fork. [`Skipped`] where the decision is recorded
/// already.
pub(super) fn ready(
    api: &dyn Api,
    p: &Policy,
    (repo, item, url): (&str, u64, &str),
) -> Result<(&'static str, String, Value)> {
    let s = p.settings;
    validate(p, (repo, item, url))?;
    let reference @ Source {
        repo: from,
        number,
        id,
        ..
    } = source(url)?;
    let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
    let pull = api.get(&format!("/repos/{repo}/pulls/{item}"))?;
    ensure!(
        pull["number"] == item
            && pull["state"] == "open"
            && pull["user"]["login"]
                .as_str()
                .is_some_and(|l| same(l, &s.bot)),
        "Not an open pull request of the bot's"
    );
    let metadata = api.get(&format!("/repos/{repo}"))?;
    ensure!(
        metadata["full_name"]
            .as_str()
            .is_some_and(|r| same(r, repo)),
        "The repository could not be read"
    );
    let midstream = match metadata["fork"].as_bool() {
        Some(false) => false,
        // Promotion's own admission: a topic-admitted fork of its parent.
        Some(true) => {
            crate::promote::target(&metadata, repo, None)?
                .context("A fork that is not an admitted midstream takes no decision")?;
            true
        }
        None => bail!("The repository's fork flag could not be read"),
    };
    if midstream {
        ensure!(
            pull["draft"] == true,
            "A midstream pull request takes a decision only as a draft"
        );
    } else {
        ensure!(
            s.follow.iter().any(|r| same(r, repo)),
            "Repository outside supervisor policy"
        );
    }
    // Another repository's comment would be quoted from where this
    // repository's visibility says nothing, and the quote's link would
    // mention the pull request there.
    ensure!(
        same(from, repo),
        "The source is not in the pull request's repository"
    );
    ensure!(
        metadata["private"] == false && metadata["visibility"] == "public",
        "The source is not public"
    );
    let comment = api.get(&format!("/repos/{from}/issues/comments/{id}"))?;
    // REST times cannot tell an edit in the same second; GitHub's edit
    // record can. Require the exact comment and its thread, not just null
    // edit fields (which would also be absent if the node didn't resolve).
    let node_id = comment["node_id"]
        .as_str()
        .filter(|id| !id.is_empty())
        .context("The source comment has no node ID")?;
    let data = api.graphql(EDIT_RECORD, json!({"id": node_id}))?;
    let node = &data["node"];
    let unedited = node["id"] == node_id
        && node["url"]
            .as_str()
            .and_then(|url| source(url).ok())
            .is_some_and(|c| {
                same(c.repo, from) && c.pull == reference.pull && c.number == number && c.id == id
            })
        && node["author"]["login"]
            .as_str()
            .is_some_and(|l| same(l, &s.operator))
        && node.get("lastEditedAt").is_some_and(Value::is_null)
        && node.get("editor").is_some_and(Value::is_null);
    ensure!(
        unedited
            && comment["id"] == id
            && comment["user"]["login"]
                .as_str()
                .is_some_and(|l| same(l, &s.operator))
            && comment["user"]["type"] == "User"
            && comment["created_at"].is_string()
            && comment["updated_at"] == comment["created_at"]
            && comment["issue_url"]
                == format!("https://api.github.com/repos/{from}/issues/{number}"),
        "The source is not the operator's unedited comment there"
    );
    let quote = comment["body"].as_str().unwrap_or_default().trim();
    // Only the operator's own comment ties the decision to the pull request:
    // it is on it, or names it. The bot's runs write the description's
    // `Part of` and `Closes` lines, so those tie nothing.
    ensure!(
        number == item || crate::stack::names_pull(quote, repo, item),
        "The source is neither on the pull request nor names it"
    );
    // No fence to break out of the quote's, no marker the poll, a dispatch's
    // admission or promotion would read as a record of its own.
    text(quote, QUOTE_LIMIT, true, &s.footer)?;
    ensure!(
        ![MARKER, crate::promote::handoff::FENCE]
            .iter()
            .any(|m| quote.contains(m))
            && !crate::input::is_supervisor_note(quote),
        "The quote holds a protocol marker"
    );
    let mark = marker(id);
    let recorded = paged(api, repo, item, "comments")?.iter().any(|c| {
        c["user"]["login"].as_str().is_some_and(|l| same(l, &s.bot))
            && c["body"].as_str().is_some_and(|b| b.contains(&mark))
    });
    if recorded {
        return Err(Skipped("the decision is recorded already").into());
    }
    // In a code block, nothing in it links, mentions or renders, and each
    // line's `> ` keeps a `Part of` line from reading as a source line.
    let quoted: Vec<String> = quote.lines().map(|l| format!("> {l}")).collect();
    let block = format!(
        "{mark}\nQuoted from `{}`'s comment {url}, as posted:\n\n```text\n{}\n```",
        s.operator,
        quoted.join("\n")
    );
    Ok((
        "POST",
        format!("/repos/{repo}/issues/{item}/comments"),
        json!({"body": signed(&block, None, &s.footer)}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_source_is_only_a_comment_url() {
        for (url, repo, pull, number, id) in [
            (
                "https://github.com/example/project/issues/5#issuecomment-77",
                "example/project",
                false,
                5,
                77,
            ),
            (
                "https://github.com/example/project/pull/6#issuecomment-78",
                "example/project",
                true,
                6,
                78,
            ),
            // A repository named `pull` is not a pull request's route.
            (
                "https://github.com/example/pull/issues/7#issuecomment-79",
                "example/pull",
                false,
                7,
                79,
            ),
        ] {
            let expected = Source {
                repo,
                pull,
                number,
                id,
            };
            assert_eq!(source(url).unwrap(), expected, "{url}");
        }
        for bad in [
            "https://github.com/example/project/issues/5",
            "https://github.com/example/project/issues/5#issuecomment-",
            "https://github.com/example/project/issues/05#issuecomment-7",
            "https://github.com/example/project/discussions/5#issuecomment-7",
            "https://github.com/example/project/issues/5/x#issuecomment-7",
            "https://example.com/example/project/issues/5#issuecomment-7",
            "http://github.com/example/project/issues/5#issuecomment-7",
            "https://github.com/example/project/issues/5#issuecomment-7x",
            "https://github.com/a b/project/issues/5#issuecomment-7",
        ] {
            assert!(source(bad).is_err(), "{bad}");
        }
    }
}
