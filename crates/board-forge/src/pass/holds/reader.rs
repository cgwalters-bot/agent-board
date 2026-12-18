//! Read-only projection of the ranked detail cards in a pass publication.

use super::{Ask, HOLDS_MARKER, Identity, NEEDS_YOU_SCHEMA, Read, RefKind, published_among};
use crate::github::{
    AuthenticationRequired, DEFAULT_HOST, Transport, parse_github_issue, parse_github_item,
};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use time::OffsetDateTime;

const PAGE_SIZE: usize = 100;
const MAX_COUNT: usize = 10_000;

const COMMENTS_QUERY: &str = "query($owner: String!, $name: String!, $number: Int!, $limit: Int!) {
  repository(owner: $owner, name: $name) {
    issue(number: $number) {
      comments(first: $limit) {
        pageInfo { hasNextPage }
        nodes { body author { login } updatedAt lastEditedAt editor { login } }
      }
    }
  }
}";

#[derive(Debug, PartialEq, Eq)]
pub struct NeedsYou {
    pub validated_at: OffsetDateTime,
    /// False if a source was unread or the decision inventory is incomplete.
    pub complete: bool,
    pub items: Vec<Row>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Row {
    pub item: String,
    pub ask: Option<String>,
    pub waiting_since: OffsetDateTime,
}

/// Read the newest trusted holds header and its matching trusted parts.
/// A second page might contain a replacement, so do not show a stale match
/// when we cannot read the issue in one bounded query.
pub fn load(client: &impl Transport, issue: &str, publisher: &str) -> Result<NeedsYou> {
    let on = parse_github_issue(issue, None, DEFAULT_HOST)?;
    let (owner, name) = on
        .repository
        .split_once('/')
        .context("expected owner/repository")?;
    let response = client
        .graphql(
            COMMENTS_QUERY,
            json!({"owner": owner, "name": name, "number": on.number, "limit": PAGE_SIZE}),
        )
        // The transport's server diagnostics are not terminal display text.
        .map_err(|error| {
            if error.is::<AuthenticationRequired>() {
                anyhow::Error::from(AuthenticationRequired)
                    .context("GitHub refused authentication for the pass publication")
            } else {
                anyhow::anyhow!("could not read the pass publication from GitHub")
            }
        })?;
    let comments = &response["repository"]["issue"]["comments"];
    ensure!(
        comments.pointer("/pageInfo/hasNextPage") == Some(&Value::Bool(false)),
        "could not read a complete comment page for the pass publication"
    );
    let comments = comments["nodes"]
        .as_array()
        .context("expected a list of issue comments")?;
    ensure!(
        comments.len() <= PAGE_SIZE,
        "the pass publication's issue exceeds the comment read bound"
    );
    let mut bodies = Vec::new();
    let mut header = None;
    let mut unverified = None;
    for comment in comments.iter().rev() {
        if !publisher_login(comment, "/author/login", publisher) {
            continue;
        }
        let updated_at = || {
            comment["updatedAt"]
                .as_str()
                .and_then(super::parse_time)
                .context("invalid pass publication comment update time")
        };
        let Some(body) = trusted_body(comment, publisher) else {
            unverified = unverified.max(Some(updated_at()?));
            continue;
        };
        bodies.push(body);
        if body.starts_with(HOLDS_MARKER) {
            let at = updated_at()?;
            if header.is_none_or(|(previous, _)| at > previous) {
                header = Some((at, body));
            }
        }
    }
    let (at, first) = header.context("no holds snapshot published on that issue")?;
    // The publisher edits its header in place. A newer unverified comment
    // could be that header, even if its marker is gone. Don't use its body or
    // fall back to an older snapshot that could hide work.
    ensure!(
        unverified.is_none_or(|updated| updated < at),
        "the latest holds snapshot's edit provenance could not be verified"
    );
    let snapshot =
        published_among(first, &bodies).context("incomplete or invalid holds snapshot")?;
    parse(snapshot)
}

fn publisher_login(comment: &Value, path: &str, publisher: &str) -> bool {
    comment
        .pointer(path)
        .and_then(Value::as_str)
        .is_some_and(|login| login.eq_ignore_ascii_case(publisher))
}

/// Verify edit provenance for a publisher-authored comment before using its body.
/// An edit with an unknown editor is not proof of a publisher edit.
fn trusted_body<'a>(comment: &'a Value, publisher: &str) -> Option<&'a str> {
    let trusted_edit = match (comment.get("lastEditedAt")?, comment.get("editor")?) {
        (Value::Null, Value::Null) => true,
        (Value::String(_), Value::Object(_)) => {
            publisher_login(comment, "/editor/login", publisher)
        }
        _ => false,
    };
    if trusted_edit {
        comment["body"].as_str()
    } else {
        None
    }
}

#[derive(Deserialize)]
struct Snapshot {
    at: String,
    #[serde(default)]
    truncated: usize,
    holds: Vec<Hold>,
    needs_you: Option<List>,
}

#[derive(Deserialize)]
struct Hold {
    item: Option<String>,
    operator: bool,
}

#[derive(Deserialize)]
struct List {
    schema: String,
    complete: bool,
    validated_at: String,
    changed_at: String,
    sources: BTreeMap<String, Read>,
    #[serde(rename = "summaries")]
    _summaries: Read,
    count: usize,
    omitted: usize,
    items: Vec<Ask>,
    identities: Option<Vec<Identity>>,
}

fn parse(snapshot: Value) -> Result<NeedsYou> {
    // Only the fields needed for this view are decoded; unrelated publisher
    // extensions can evolve independently. Don't echo forge data on errors.
    let snapshot: Snapshot = serde_json::from_value(snapshot)
        .map_err(|_| anyhow::anyhow!("malformed holds snapshot or Needs you list"))?;
    let list = snapshot
        .needs_you
        .context("the pass did not publish a Needs you list")?;
    let inventory_len = list.identities.as_ref().map_or(list.items.len(), Vec::len);
    ensure!(
        list.schema == NEEDS_YOU_SCHEMA,
        "unsupported Needs you schema"
    );
    ensure!(
        super::parse_time(&snapshot.at).is_some()
            && super::parse_time(&list.changed_at).is_some()
            && !list.sources.is_empty()
            && [list.count, list.omitted, inventory_len, list.items.len()]
                .into_iter()
                .all(|n| n <= MAX_COUNT),
        "malformed Needs you list"
    );
    let validated_at =
        super::parse_time(&list.validated_at).context("invalid Needs you validation time")?;
    let complete = list.complete
        && list.count == inventory_len
        && (inventory_len != 0 || list.items.is_empty())
        && list.omitted == 0
        && list
            .sources
            .values()
            .all(|r| matches!(r, Read::Complete | Read::Off));

    // Match the control app: a newer hold inventory supersedes a carried
    // hold card, but absence from a truncated inventory proves nothing.
    let mut held = BTreeSet::new();
    let mut operator = BTreeSet::new();
    for hold in snapshot.holds {
        if let Some(item) = hold.item {
            let item = item.to_ascii_lowercase();
            if hold.operator {
                operator.insert(item.clone());
            }
            held.insert(item);
        }
    }
    let keep = |item: &str, source: &str| {
        let key = item.to_ascii_lowercase();
        !matches!(source, "epics" | "items" | "pass" | "holds")
            || operator.contains(&key)
            || (snapshot.truncated != 0 && !held.contains(&key))
    };
    let mut cards = Vec::new();
    for ask in list.items {
        let waiting_since =
            super::parse_time(&ask.waiting_since).context("invalid Needs you waiting time")?;
        ensure!(
            parse_github_item(&ask.item, None, DEFAULT_HOST).is_ok()
                && ask.item.contains('#')
                && ask.action.valid()
                && match ask.action.kind {
                    RefKind::Hold | RefKind::Comment => false,
                    RefKind::ApprovePullRequest => ask.action.head.is_some(),
                    RefKind::OperatorAction => ask.action.comment.is_some(),
                    _ => true,
                },
            "invalid Needs you item"
        );
        let text = super::one_line(&ask.ask, super::MAX_ASK).context("empty Needs you question")?;
        if keep(&ask.item, &ask.source) {
            cards.push((
                ask.key,
                Row {
                    item: ask.item,
                    ask: Some(text),
                    waiting_since,
                },
            ));
        }
    }
    let items = if let Some(identities) = list.identities {
        // As in the control app, follow the inventory order, showing a
        // shared detail once at its first member and retaining evicted cards
        // as display-only placeholders rather than looking up their targets.
        let mut details = BTreeMap::new();
        for (key, row) in cards {
            ensure!(
                details.insert(key, row).is_none(),
                "duplicate Needs you detail"
            );
        }
        let mut keys = BTreeSet::new();
        let mut shown = BTreeSet::new();
        let mut items = Vec::new();
        for identity in identities {
            let waiting_since = super::parse_time(&identity.waiting_since)
                .context("invalid Needs you inventory waiting time")?;
            ensure!(
                identity.item.contains('#')
                    && parse_github_item(&identity.item, None, DEFAULT_HOST).is_ok()
                    && !identity.key.is_empty()
                    && !identity.detail_key.is_empty()
                    && keys.insert(identity.key),
                "invalid or duplicate Needs you identity"
            );
            if keep(&identity.item, &identity.source) && shown.insert(identity.detail_key.clone()) {
                items.push(details.remove(&identity.detail_key).unwrap_or(Row {
                    item: identity.item,
                    ask: None,
                    waiting_since,
                }));
            }
        }
        items
    } else {
        cards.into_iter().map(|(_, row)| row).collect()
    };
    Ok(NeedsYou {
        validated_at,
        complete,
        items,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const RECORDING: &str = include_str!("../../../../../fixtures/needs-you-real-2026-11-03.json");
    const PUBLISHER: &str = "recorded-bot";
    const ISSUE: &str = "example/ops#1";
    const UPDATED: &str = "2026-11-03T17:42:00Z";
    const EARLIER: &str = "2026-11-03T17:41:00Z";

    enum Offline {
        Data(Value),
        Denied,
    }

    impl Transport for Offline {
        fn graphql(&self, _: &str, variables: Value) -> Result<Value> {
            assert_eq!(
                variables,
                json!({"owner": "example", "name": "ops", "number": 1, "limit": PAGE_SIZE})
            );
            match self {
                Self::Data(data) => Ok(data.clone()),
                Self::Denied => Err(AuthenticationRequired.into()),
            }
        }
    }

    fn page(comments: &[Value], has_next: bool) -> Offline {
        Offline::Data(json!({"repository": {"issue": {"comments": {
            "nodes": comments, "pageInfo": {"hasNextPage": has_next}
        }}}}))
    }

    fn offline(comments: Vec<Value>) -> Offline {
        page(&comments, false)
    }

    fn comment(login: &str, body: &str) -> Value {
        json!({"author": {"login": login}, "body": body, "updatedAt": UPDATED,
            "lastEditedAt": null, "editor": null})
    }

    fn fenced(recording: &str) -> String {
        format!("{HOLDS_MARKER}\n\n```json\n{}\n```\n", recording.trim())
    }

    #[test]
    fn reads_the_recorded_publication_in_pass_order_in_either_format() {
        let body = fenced(RECORDING);
        let plain = load(&offline(vec![comment(PUBLISHER, &body)]), ISSUE, PUBLISHER).unwrap();
        assert!(!plain.complete);
        assert_eq!(
            plain
                .items
                .iter()
                .take(3)
                .map(|r| r.item.as_str())
                .collect::<Vec<_>>(),
            [
                "cgwalters-forge/agentic-job#2110",
                "cgwalters-forge/composefs-rs#33",
                "cgwalters-forge/agentic-job#2811"
            ]
        );
        assert_eq!(plain.items[0].ask.as_deref(), Some("labelled needs-human"));
        assert_eq!(
            plain.items[0].waiting_since,
            super::super::parse_time("2026-10-30T02:55:08.848796368Z").unwrap()
        );

        let at = "2026-11-03T17:41:35.039037224Z";
        let len = super::super::encode(&body).unwrap().len();
        let chunks = super::super::split(&body, at, len.div_ceil(3)).unwrap();
        assert_eq!(chunks.len(), 3);
        let mut comments: Vec<_> = chunks
            .iter()
            .rev()
            .map(|part| comment(PUBLISHER, part))
            .collect();
        comments.insert(0, comment(PUBLISHER, &fenced("{}")));
        comments.push(comment("other", &fenced("{}")));
        assert_eq!(
            load(&page(&comments, false), ISSUE, PUBLISHER).unwrap(),
            plain
        );

        // A complete full page is fine. Only a next page or exceeding the
        // page size prevents the reader from knowing this is the newest.
        let mut full = comments.clone();
        full.resize(PAGE_SIZE, json!({}));
        assert_eq!(load(&page(&full, false), ISSUE, PUBLISHER).unwrap(), plain);
        assert!(load(&page(&full, true), ISSUE, PUBLISHER).is_err());
        assert!(
            load(&Offline::Denied, ISSUE, PUBLISHER)
                .unwrap_err()
                .is::<AuthenticationRequired>()
        );

        // A matching part from another author or another snapshot is not
        // enough, and an older header cannot stand in for the newest one.
        comments[1] = comment("other", &chunks[2]);
        comments.push(comment(
            PUBLISHER,
            &chunks[2].replace(at, "2026-11-02T17:41:35Z"),
        ));
        assert!(load(&offline(comments), ISSUE, PUBLISHER).is_err());
    }

    #[test]
    fn verifies_the_editor_of_the_recorded_header_and_each_part() {
        let body = fenced(RECORDING);
        let at = "2026-11-03T17:41:35.039037224Z";
        let len = super::super::encode(&body).unwrap().len();
        let chunks = super::super::split(&body, at, len.div_ceil(2)).unwrap();
        let comments: Vec<_> = chunks.iter().rev().map(|c| comment(PUBLISHER, c)).collect();
        assert_eq!(comments.len(), 2);
        let expected = load(&page(&comments, false), ISSUE, PUBLISHER).unwrap();
        for (index, kind) in [(1, "header"), (0, "part")] {
            for editor in [Some(json!({"login": "other"})), Some(Value::Null), None] {
                let mut edited = comments.clone();
                let updated = if kind == "part" { EARLIER } else { UPDATED };
                edited[index]["updatedAt"] = json!(updated);
                edited[index]["lastEditedAt"] = json!(updated);
                if let Some(editor) = &editor {
                    edited[index]["editor"] = editor.clone();
                } else {
                    edited[index].as_object_mut().unwrap().remove("editor");
                }
                assert!(
                    load(&offline(edited), ISSUE, PUBLISHER).is_err(),
                    "{kind}: {editor:?}"
                );
            }
            let mut edited = comments.clone();
            edited[index]["lastEditedAt"] = json!(at);
            edited[index]["editor"] = json!({"login": PUBLISHER.to_ascii_uppercase()});
            assert_eq!(load(&offline(edited), ISSUE, PUBLISHER).unwrap(), expected);
        }
    }

    #[test]
    fn does_not_fall_back_from_a_newer_unverified_header() {
        let body = fenced(RECORDING);
        let expected = load(&offline(vec![comment(PUBLISHER, &body)]), ISSUE, PUBLISHER).unwrap();
        let mut older: Value = serde_json::from_str(RECORDING).unwrap();
        older["needs_you"]["validated_at"] = json!(EARLIER);
        let mut older = comment(PUBLISHER, &fenced(&older.to_string()));
        older["updatedAt"] = json!(EARLIER);
        assert_ne!(
            load(&offline(vec![older.clone()]), ISSUE, PUBLISHER).unwrap(),
            expected
        );

        // The first-created header has since been updated in place.
        let mut newer = comment(PUBLISHER, &body);
        newer["lastEditedAt"] = json!(UPDATED);
        newer["editor"] = json!({"login": PUBLISHER});
        assert_eq!(
            load(
                &page(&[newer.clone(), older.clone()], false),
                ISSUE,
                PUBLISHER
            )
            .unwrap(),
            expected
        );
        newer["editor"] = json!({"login": "other"});
        for body in [body.as_str(), "unmarked comment"] {
            newer["body"] = json!(body);
            assert!(
                load(
                    &page(&[newer.clone(), older.clone()], false),
                    ISSUE,
                    PUBLISHER
                )
                .is_err()
            );
        }
    }

    #[test]
    fn inventory_retains_missing_details_and_shared_cards_in_rank_order() {
        let mut recorded: Value = serde_json::from_str(RECORDING).unwrap();
        let list = &mut recorded["needs_you"];
        let mut group = list["items"][0].clone();
        group["source"] = json!("reviews");
        group["action"]["type"] = json!("pull_request");
        group["group"] = json!({"reason":"waiting on promotion", "numbers":[2110, 2811]});
        list["items"] = json!([group]);
        list["identities"] = json!([
            {"item":"cgwalters-forge/composefs-rs#33", "epic":"unknown", "source":"items", "kind":"needs-human", "waiting_since":"2026-11-01T02:29:17Z"},
            {"item":"cgwalters-forge/agentic-job#2110", "epic":"unknown", "source":"reviews", "kind":"review-promote", "waiting_since":"2026-10-30T02:55:08Z"},
            {"item":"cgwalters-forge/agentic-job#2811", "epic":"unknown", "source":"reviews", "kind":"review-promote", "waiting_since":"2026-11-03T03:42:09Z", "detail_key":"cgwalters-forge/agentic-job#2110"}
        ]);
        let body = fenced(&recorded.to_string());
        let at = recorded["at"].as_str().unwrap();
        let len = super::super::encode(&body).unwrap().len();
        let comments = super::super::split(&body, at, len.div_ceil(2))
            .unwrap()
            .iter()
            .rev()
            .map(|part| comment(PUBLISHER, part))
            .collect();
        let view = load(&offline(comments), ISSUE, PUBLISHER).unwrap();
        assert_eq!(
            view.items
                .iter()
                .map(|row| (row.item.as_str(), row.ask.as_deref()))
                .collect::<Vec<_>>(),
            [
                ("cgwalters-forge/composefs-rs#33", None),
                (
                    "cgwalters-forge/agentic-job#2110",
                    Some("labelled needs-human")
                ),
            ]
        );
    }

    #[test]
    fn refuses_unusable_publications_and_drops_superseded_holds() {
        let original: Value = serde_json::from_str(RECORDING).unwrap();
        for (path, value) in [
            ("/needs_you/schema", json!("other/v1")),
            ("/needs_you/items/0/waiting_since", json!("yesterday")),
            ("/needs_you/items/0/ask", json!(42)),
        ] {
            let mut broken = original.clone();
            *broken.pointer_mut(path).unwrap() = value;
            assert!(parse(broken).is_err());
        }
        let mut superseded = original;
        superseded["holds"] =
            json!([{"item":"cgwalters-forge/agentic-job#2110", "operator":false}]);
        let view = parse(superseded).unwrap();
        assert!(
            !view
                .items
                .iter()
                .any(|row| row.item == "cgwalters-forge/agentic-job#2110")
        );
    }
}
