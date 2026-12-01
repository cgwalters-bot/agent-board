//! Read-only inbox context. Unread parentage is unknown, never “none”.
use super::*;
use holds::{EpicActivity, EpicChain};

const RUN_HOURS: i64 = 48;
const COMMENT_DAYS: i64 = 7;
/// GitHub permits up to 100 identities in one cheap validation read.
const BATCH_SIZE: usize = 100;
// A matching issue version is not a guarantee that all comment changes are
// reflected in it. Bound how long optional activity can lag a full read.
const MEMO_AGE: time::Duration = time::Duration::hours(4);
const COMMENT_LIMIT: usize = 100;

pub(in crate::pass) const CHAIN_FIELDS: &str = r#"
  __typename
  ... on Issue {
    issueState: state labels(first: 100) { nodes { name } totalCount }
    parent { number repository { nameWithOwner } }
  }
  ... on PullRequest {
    pullRequestState: state labels(first: 100) { nodes { name } totalCount }
    closingIssuesReferences(first: 2) { nodes { number repository { nameWithOwner } } totalCount }
  }
"#;
macro_rules! context_fields {
    () => {
        r#"number state repository { nameWithOwner }
        labels(first: 50) { nodes { name } totalCount }
        parent { number repository { nameWithOwner } }
        subIssues(first: 100) { nodes { number repository { nameWithOwner } } totalCount }
        closedByPullRequestsReferences(first: 1, includeClosedPrs: false) { totalCount }"#
    };
}

pub(in crate::pass) const CONTEXT_QUERY: &str = concat!(
    r#"query($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) {
    issueOrPullRequest(number: $number) {
      ... on Issue {
        "#,
    context_fields!(),
    r#"
        comments(last: 100) { nodes { author { login } createdAt body } totalCount }
      }
      ... on PullRequest {
        closingIssuesReferences(first: 100) { nodes { number repository { nameWithOwner } } totalCount }
      }
    }
  }
}"#
);

pub(in crate::pass) fn versioned_context_query() -> String {
    CONTEXT_QUERY.replacen(
        "number state repository",
        "id updatedAt number state repository",
        1,
    )
}

#[derive(Deserialize, Serialize)]
enum CommentActivity {
    Operator(String),
    Run(u64),
}

#[derive(Deserialize, Serialize)]
struct ActivityComments {
    events: Vec<CommentActivity>,
    complete: bool,
}

impl ActivityComments {
    fn read(node: &Value, operator: &str, bot: &str) -> Result<Self> {
        let comments = node["comments"]["nodes"]
            .as_array()
            .context("missing comments")?;
        let mut evidence = Self {
            events: Vec::new(),
            complete: node["comments"]["totalCount"].as_u64() == Some(comments.len() as u64),
        };
        for comment in comments {
            let author = comment["author"]["login"].as_str();
            if is(author, &[operator])
                && let Some(at) = comment["createdAt"].as_str()
                && OffsetDateTime::parse(at, &Rfc3339).is_ok()
            {
                evidence
                    .events
                    .push(CommentActivity::Operator(at.to_owned()));
            }
            let body = comment["body"].as_str().unwrap_or_default();
            if is(author, &[bot])
                && body.starts_with(&format!("<!-- {}:", plan::DISPATCH_MARKER))
                && let Some(run) = super::super::epics::record_run(body)
            {
                evidence.events.push(CommentActivity::Run(run));
            }
        }
        Ok(evidence)
    }

    fn version(node: &Value, issue: &ItemRef) -> Option<Value> {
        if key(&reference(node)?) != key(issue) {
            return None;
        }
        let id = node["id"]
            .as_str()
            .filter(|id| !id.is_empty() && id.len() <= 128)?;
        let at = node["updatedAt"].as_str()?;
        OffsetDateTime::parse(at, &Rfc3339).ok()?;
        let count = node["comments"]["totalCount"].as_u64()?;
        (count <= COMMENT_LIMIT as u64).then(|| json!([id, at, count]))
    }

    fn eligible(entry: &Value, now: OffsetDateTime) -> Option<()> {
        let read = OffsetDateTime::parse(entry["read_at"].as_str()?, &Rfc3339).ok()?;
        let updated = OffsetDateTime::parse(entry["version"][1].as_str()?, &Rfc3339).ok()?;
        (cache::version_predates_read(updated, read) && now >= read && now - read < MEMO_AGE)
            .then_some(())
    }

    fn hit(entry: &Value, version: &Value, now: OffsetDateTime) -> Option<Self> {
        if &entry["version"] != version {
            return None;
        }
        Self::eligible(entry, now)?;
        let evidence: Self = serde_json::from_value(entry["body"].clone()).ok()?;
        let count = version[2].as_u64()? as usize;
        (evidence.complete && evidence.events.len() <= 2 * count).then_some(evidence)
    }
}

#[derive(Default)]
pub(super) struct Node {
    pub(super) parent: Option<String>,
    pub(super) live: bool,
    children: Vec<String>,
    why: BTreeSet<String>,
    complete: bool,
}

pub(super) fn reference(node: &Value) -> Option<ItemRef> {
    let repository = node["repository"]["nameWithOwner"].as_str()?;
    validate_repository(repository).ok()?;
    let number = node["number"].as_u64().filter(|n| *n > 0)?;
    Some(on_github(repository, number))
}

fn recent(at: Option<&str>, now: OffsetDateTime, window: time::Duration) -> bool {
    at.and_then(|s| OffsetDateTime::parse(s, &Rfc3339).ok())
        .is_some_and(|at| at <= now && now - at <= window)
}

fn chain(start: &str, nodes: &BTreeMap<String, Node>) -> EpicChain {
    let mut current = Some(start.to_owned());
    let mut seen = BTreeSet::new();
    let mut epics = Vec::new();
    while let Some(at) = current {
        if !seen.insert(at.clone()) {
            return EpicChain::default();
        }
        let Some(node) = nodes.get(&at) else {
            return EpicChain::default();
        };
        if node.live {
            epics.push(at);
        }
        current = node.parent.clone();
    }
    EpicChain {
        epic: epics.first().cloned().unwrap_or_else(|| "none".into()),
        top_epic: epics.last().cloned().unwrap_or_else(|| "none".into()),
    }
}

/// Use every validated ancestor, not just the two endpoints exposed to v2
/// consumers. Missing ancestry cannot invent membership in the focus epic.
pub(super) fn focus_items(
    list: &NeedsYou,
    nodes: &BTreeMap<String, Value>,
    focus: Option<&str>,
) -> BTreeSet<String> {
    let Some(focus) = focus else {
        return BTreeSet::new();
    };
    list.items
        .iter()
        .filter(|ask| {
            let mut at = Some(ask.item.to_ascii_lowercase());
            let mut seen = BTreeSet::new();
            while let Some(current) = at {
                if !seen.insert(current.clone()) {
                    break;
                }
                if current.eq_ignore_ascii_case(focus) {
                    return true;
                }
                let Some(node) = nodes.get(&current) else {
                    break;
                };
                let parent = match node.get("closingIssuesReferences") {
                    Some(closing)
                        if closing["totalCount"].as_u64() == Some(1)
                            && closing["nodes"].as_array().is_some_and(|n| n.len() == 1) =>
                    {
                        &closing["nodes"][0]
                    }
                    Some(_) => break,
                    None => &node["parent"],
                };
                at = reference(parent).map(|p| key(&p));
            }
            false
        })
        .map(|ask| ask.key.clone())
        .collect()
}

fn activity(at: &str, nodes: &BTreeMap<String, Node>) -> EpicActivity {
    let mut pending = vec![at.to_owned()];
    let mut seen = BTreeSet::new();
    let mut why = BTreeSet::new();
    let mut complete = true;
    while let Some(key) = pending.pop() {
        if !seen.insert(key.clone()) {
            complete = false;
            continue;
        }
        let Some(node) = nodes.get(&key) else {
            complete = false;
            continue;
        };
        complete &= node.complete;
        for reason in &node.why {
            // Runs and PRs count on descendants, not on the epic itself.
            if reason == "operator-comment"
                || reason == "focus" && key == at
                || key != at && matches!(reason.as_str(), "recent-run" | "open-pr")
            {
                why.insert(reason.clone());
            }
        }
        pending.extend(node.children.clone());
    }
    EpicActivity {
        active: !why.is_empty(),
        active_why: why.into_iter().collect(),
        complete,
    }
}

pub(super) fn decorate(list: &mut NeedsYou, nodes: &BTreeMap<String, Node>) {
    for identity in &mut list.identities {
        let resolved = chain(&identity.item.to_ascii_lowercase(), nodes);
        identity.epic = resolved.epic.clone();
        identity.top_epic = resolved.top_epic.clone();
        if let Some(ask) = list.items.iter_mut().find(|a| a.key == identity.key) {
            ask.chain = resolved;
        }
    }
    list.epics = nodes
        .iter()
        .filter(|(_, n)| n.live)
        .map(|(key, _)| (key.clone(), activity(key, nodes)))
        .collect();
}

impl<C: Rest + Transport> Scheduler<'_, C> {
    /// One recent page for the configured dispatch workflow, shared by all
    /// descendant activity checks. A run outside that page is unknown, not
    /// evidence of inactivity; never fall back to a request per record.
    fn publication_runs(&self) -> Option<BTreeMap<u64, Value>> {
        if let Some(runs) = &*self.client.bounds.publication_runs.borrow() {
            return runs.clone();
        }
        let url = format!(
            "{API_ROOT}repos/{}/actions/workflows/{}/runs?per_page={RUNS_PER_PAGE}",
            self.config.dispatch_repo, self.config.dispatch_workflow
        );
        let runs = self.client.get(&url, None).ok().and_then(|r| {
            (r.status == 200).then_some(r.body).and_then(|body| {
                body["workflow_runs"].as_array().and_then(|runs| {
                    if runs.len() > RUNS_PER_PAGE as usize {
                        return None;
                    }
                    runs.iter()
                        .map(|run| Some((run["id"].as_u64()?, run.clone())))
                        .collect()
                })
            })
        });
        *self.client.bounds.publication_runs.borrow_mut() = Some(runs.clone());
        runs
    }

    /// Breadth-first, deduplicated upward reads. Activity never takes the
    /// requests needed to establish another identity's parentage.
    pub(super) fn inbox_chains(
        &mut self,
        starts: Vec<ItemRef>,
        found: &mut BTreeMap<String, Value>,
        attempted: &mut BTreeSet<String>,
    ) {
        let mut pending: BTreeMap<_, _> = starts.into_iter().map(|i| (key(&i), i)).collect();
        pending.retain(|at, _| !attempted.contains(at));
        let mut next = BTreeMap::new();
        while !pending.is_empty() && self.room() {
            let batch: Vec<_> = pending.values().take(BATCH_SIZE).cloned().collect();
            let mut query = String::from("query { ");
            for (n, issue) in batch.iter().enumerate() {
                pending.remove(&key(issue));
                attempted.insert(key(issue));
                let Some((owner, name)) = issue.repository.split_once('/') else {
                    continue;
                };
                // ItemRef admission above restricts repository names; JSON
                // quoting also keeps all interpolated strings as data.
                query.push_str(&format!(
                    "r{n}: repository(owner: {}, name: {}) {{ issueOrPullRequest(number: {}) {{ {} }} }} ",
                    json!(owner), json!(name), issue.number, CHAIN_FIELDS
                ));
            }
            query.push('}');
            match self
                .client
                .graphql_counted(&query, json!({}), "HoldsChains", batch.len())
            {
                Ok(data) => {
                    for (n, issue) in batch.iter().enumerate() {
                        let value = &data[format!("r{n}")]["issueOrPullRequest"];
                        if !value.is_object() {
                            continue;
                        }
                        let parent = if value.get("closingIssuesReferences").is_some() {
                            let closing = &value["closingIssuesReferences"];
                            (closing["totalCount"] == 1)
                                .then(|| reference(&closing["nodes"][0]))
                                .flatten()
                        } else {
                            reference(&value["parent"])
                        };
                        if let Some(parent) = parent
                            .filter(|p| self.config.epics.is_some() && !attempted.contains(&key(p)))
                        {
                            next.insert(key(&parent), parent);
                        }
                        let mut value = value.clone();
                        value["state"] = value
                            .get("issueState")
                            .or_else(|| value.get("pullRequestState"))
                            .cloned()
                            .unwrap_or(Value::Null);
                        found.insert(key(issue), value);
                    }
                }
                Err(error) => self.line(format!("needs-you validation error: {error:#}")),
            }
            if pending.is_empty() {
                pending = std::mem::take(&mut next);
                pending.retain(|at, _| !attempted.contains(at));
            }
        }
    }

    fn chain_node(&mut self, issue: &ItemRef, node: &Value) -> Result<Node> {
        if let Some(closing) = node.get("closingIssuesReferences") {
            let count = closing["totalCount"]
                .as_u64()
                .context("missing closing issue count")?;
            ensure!(
                closing["nodes"]
                    .as_array()
                    .is_some_and(|n| n.len() as u64 == count),
                "incomplete closing issues"
            );
            ensure!(count <= 1, "PR has no unique closing issue");
            let parent = if count == 1 {
                Some(key(
                    &reference(&closing["nodes"][0]).context("missing closing issue")?
                ))
            } else {
                None
            };
            return Ok(Node {
                parent,
                ..Node::default()
            });
        }
        let labels = labels(node).context("incomplete labels")?;
        ensure!(
            matches!(node["state"].as_str(), Some("OPEN" | "CLOSED")),
            "missing state"
        );
        let parent = node.get("parent").context("missing parent")?;
        let parent = if parent.is_null() {
            None
        } else {
            Some(key(&reference(parent).context("invalid parent")?))
        };
        let live = if node["state"] != "OPEN" || !labels.iter().any(|l| l == EPIC_LABEL) {
            false
        } else {
            ensure!(
                self.epics.contains_key(&key(issue)) || self.room(),
                "no budget for epic provenance"
            );
            self.live(&Parent {
                issue: issue.clone(),
                open: node["state"] == "OPEN",
                labels_complete: true,
                labels,
            })
            .map_err(anyhow::Error::msg)?
        };
        Ok(Node {
            live,
            parent,
            ..Node::default()
        })
    }

    pub(super) fn inbox_epics(
        &mut self,
        list: &mut NeedsYou,
        raw: &BTreeMap<String, Value>,
        expand: bool,
    ) {
        if self.config.epics.is_none() {
            for identity in &mut list.identities {
                identity.epic = "none".into();
                identity.top_epic = "none".into();
            }
            for ask in &mut list.items {
                ask.chain = EpicChain {
                    epic: "none".into(),
                    top_epic: "none".into(),
                };
            }
            return;
        }
        let mut raw = raw.clone();
        if expand {
            let starts = self
                .client
                .bounds
                .publication_pending
                .borrow()
                .iter()
                .take(BATCH_SIZE)
                .filter_map(|at| pull_ref(at).map(|(r, n)| on_github(&r, n)))
                .collect();
            let mut attempted = raw.keys().cloned().collect();
            self.inbox_chains(starts, &mut raw, &mut attempted);
        }
        let mut nodes: BTreeMap<_, _> = raw
            .iter()
            .filter_map(|(at, value)| {
                let (r, n) = pull_ref(at)?;
                self.chain_node(&on_github(&r, n), value)
                    .ok()
                    .map(|node| (at.clone(), node))
            })
            .collect();
        // Resolve membership from the cheap upward reads, not optional activity.
        decorate(list, &nodes);
        let mut pending: Vec<ItemRef> = Vec::new();
        if expand {
            pending.extend(
                self.epics
                    .iter()
                    .filter(|(_, live)| **live == Ok(true))
                    .filter_map(|(k, _)| pull_ref(k).map(|(r, n)| on_github(&r, n))),
            );
            // Pop the prior pass's deferred context first; fresh roots remain
            // behind it. The state is a work queue, not trusted evidence.
            pending.extend(
                self.client
                    .bounds
                    .publication_pending
                    .take()
                    .iter()
                    .rev()
                    .filter_map(|at| pull_ref(at).map(|(r, n)| on_github(&r, n))),
            );
        }
        let mut attempted = BTreeSet::new();
        let memo = self.activity_memo();
        let mut contexts = BTreeMap::new();
        while let Some(issue) = pending.pop() {
            let at = key(&issue);
            if attempted.contains(&at) {
                continue;
            }
            if let Some(memo) = &memo
                && contexts.len() < BATCH_SIZE
                && !contexts.contains_key(&at)
                && self.room()
                && self.has_activity_memo(memo, &issue)
            {
                let mut seen = BTreeSet::from([at.clone()]);
                let batch = std::iter::once(&issue)
                    .chain(
                        pending
                            .iter()
                            .rev()
                            .take(BATCH_SIZE - contexts.len() - 1)
                            .filter(|other| {
                                let at = key(other);
                                !attempted.contains(&at)
                                    && !contexts.contains_key(&at)
                                    && seen.insert(at)
                                    && self.has_activity_memo(memo, other)
                            }),
                    )
                    .collect::<Vec<_>>();
                contexts.extend(self.activity_contexts(&batch));
            }
            let memo_key = memo
                .as_deref()
                .and_then(|memo| Self::activity_key(memo, &issue));
            let hit = contexts.remove(&at).and_then(|node| {
                let evidence = self.cached_activity(&issue, memo_key.as_deref()?, &node)?;
                Some((node, evidence))
            });
            if hit.is_none() && !self.room() {
                pending.push(issue);
                break;
            }
            attempted.insert(at.clone());
            let result = match hit {
                Some((node, evidence)) => self.inbox_activity(&issue, &node, Some(evidence)),
                None => self.inbox_node(&issue, memo_key),
            };
            match result {
                Ok((node, refs)) => {
                    // Only downward activity expansion remains. Upward
                    // membership is resolved independently above.
                    pending.extend(refs.into_iter().filter(|r| node.children.contains(&key(r))));
                    nodes.insert(at, node);
                }
                Err(error) => self.line(format!(
                    "needs-you epic context error: {}: {error:#}",
                    issue.display()
                )),
            }
        }
        if expand {
            let mut seen = BTreeSet::new();
            *self.client.bounds.publication_pending.borrow_mut() = pending
                .iter()
                .rev()
                .map(key)
                .filter(|at| !attempted.contains(at) && seen.insert(at.clone()))
                .take(HOLDS_PENDING_LIMIT)
                .collect();
        }
        // A resumed descendant may be read before its root's optional context.
        // Link its freshly validated parent chain so its positive activity can
        // still reach that epic; the incomplete ancestor stays incomplete.
        let edges: Vec<_> = nodes
            .iter()
            .filter_map(|(at, node)| node.parent.as_ref().map(|p| (p.clone(), at.clone())))
            .collect();
        for (parent, child) in edges {
            if let Some(node) = nodes.get_mut(&parent)
                && !node.children.contains(&child)
            {
                node.children.push(child);
            }
        }
        // Inventory/ancestor reads already resolved every identity, before
        // optional descendant activity could spend the remaining budget.
        list.epics = nodes
            .iter()
            .filter(|(_, n)| n.live)
            .map(|(key, _)| (key.clone(), activity(key, &nodes)))
            .collect();
        for (at, live) in &self.epics {
            if *live == Ok(true) {
                list.epics
                    .entry(at.clone())
                    .or_insert_with(|| activity(at, &nodes));
            }
        }
        if let Some(focus) = self.config.focus().as_ref().map(key)
            && let Some(activity) = list.epics.get_mut(&focus)
        {
            activity.active = true;
            if !activity.active_why.iter().any(|why| why == "focus") {
                activity.active_why.insert(0, "focus".into());
            }
        }
    }

    fn activity_memo(&self) -> Option<String> {
        let responses = self.client.bounds.shared_responses.borrow();
        if !self.config.holds.as_ref()?.memo_epic_activity
            || !responses.enabled
            || self.client.inner.cache_context().as_ref() != responses.context.as_ref()
        {
            return None;
        }
        // The author classification is part of the representation.
        Some(format!(
            "holds-activity-v1\0{}\0{}",
            self.config.operator, self.config.bot
        ))
    }

    fn activity_key(memo: &str, issue: &ItemRef) -> Option<String> {
        Some(cache::Responses::graphql_key(
            &cache::item_path(&issue.repository, issue.number)?,
            memo,
        ))
    }

    fn has_activity_memo(&self, memo: &str, issue: &ItemRef) -> bool {
        Self::activity_key(memo, issue).is_some_and(|key| {
            self.client
                .bounds
                .shared_responses
                .borrow()
                .entries
                .get(&key)
                .and_then(|entry| ActivityComments::eligible(entry, self.now))
                .is_some()
        })
    }

    /// Read relationships and open PR counts live even on memo hits. Bound
    /// each request like the upward chain reads and fall back on any miss.
    fn activity_contexts(&self, batch: &[&ItemRef]) -> BTreeMap<String, Value> {
        let fields = context_fields!();
        let mut query = String::from("query HoldsActivityVersions { ");
        for (n, issue) in batch.iter().enumerate() {
            let Some((owner, name)) = issue.repository.split_once('/') else {
                continue;
            };
            query.push_str(&format!(
                "r{n}: repository(owner: {}, name: {}) {{ issueOrPullRequest(number: {}) {{ ... on Issue {{ id updatedAt {fields} comments(first: 1) {{ totalCount }} }} }} }} ",
                json!(owner),
                json!(name),
                issue.number
            ));
        }
        query.push_str("rateLimit { cost } }");
        let data = self
            .client
            .graphql_counted(&query, json!({}), "HoldsActivityVersions", batch.len())
            .unwrap_or_default();
        batch
            .iter()
            .enumerate()
            .map(|(n, issue)| {
                (
                    key(issue),
                    data[format!("r{n}")]["issueOrPullRequest"].clone(),
                )
            })
            .collect()
    }

    fn cached_activity(
        &self,
        issue: &ItemRef,
        key: &str,
        node: &Value,
    ) -> Option<ActivityComments> {
        let version = ActivityComments::version(node, issue)?;
        let mut cache = self.client.bounds.shared_responses.borrow_mut();
        let entry = cache.entries.get(key)?;
        let evidence = ActivityComments::hit(entry, &version, self.now)?;
        let entry = entry.clone();
        cache.keep_entry(key.to_owned(), entry);
        self.client
            .bounds
            .operation("HoldsContext", |row| row.3 += 1);
        Some(evidence)
    }

    fn inbox_node(
        &mut self,
        issue: &ItemRef,
        memo_key: Option<String>,
    ) -> Result<(Node, Vec<ItemRef>)> {
        let (owner, name) = issue.repository.split_once('/').context("repository")?;
        let versioned;
        let query = if memo_key.is_some() {
            versioned = versioned_context_query();
            &versioned
        } else {
            CONTEXT_QUERY
        };
        let data = self.client.graphql_counted(
            query,
            json!({"owner":owner,"name":name,"number":issue.number}),
            "HoldsContext",
            0,
        )?;
        let node = &data["repository"]["issueOrPullRequest"];
        let evidence = if let (Some(key), Some(version)) =
            (memo_key, ActivityComments::version(node, issue))
        {
            let evidence = ActivityComments::read(node, &self.config.operator, &self.config.bot)?;
            if evidence.complete {
                self.client.bounds.shared_responses.borrow_mut().keep_entry(
                    key,
                    json!({
                        "version": version, "read_at": self.now.format(&Rfc3339)?, "body": evidence
                    }),
                );
            }
            Some(evidence)
        } else {
            None
        };
        self.inbox_activity(issue, node, evidence)
    }

    fn inbox_activity(
        &mut self,
        issue: &ItemRef,
        node: &Value,
        evidence: Option<ActivityComments>,
    ) -> Result<(Node, Vec<ItemRef>)> {
        ensure!(node.is_object(), "missing issue or pull request");
        let mut refs = Vec::new();
        if let Some(issues) = node.get("closingIssuesReferences") {
            if issues["totalCount"].as_u64() == Some(0) {
                return Ok((
                    Node {
                        complete: true,
                        ..Node::default()
                    },
                    refs,
                ));
            }
            ensure!(
                issues["totalCount"].as_u64() == Some(1),
                "PR has no unique closing issue; epic unknown"
            );
            let parent = reference(&issues["nodes"][0]).context("invalid closing issue")?;
            let result = Node {
                parent: Some(key(&parent)),
                complete: true,
                ..Node::default()
            };
            return Ok((result, vec![parent]));
        }
        let labels: Vec<String> = node["labels"]["nodes"]
            .as_array()
            .context("missing labels")?
            .iter()
            .filter_map(|l| l["name"].as_str().map(str::to_owned))
            .collect();
        ensure!(
            matches!(node["state"].as_str(), Some("OPEN" | "CLOSED")),
            "missing issue state"
        );
        ensure!(node.get("parent").is_some(), "missing parent connection");
        let parent = Parent {
            issue: issue.clone(),
            open: node["state"] == "OPEN",
            labels_complete: node["labels"]["totalCount"].as_u64() == Some(labels.len() as u64),
            labels,
        };
        let live = self.live(&parent).map_err(anyhow::Error::msg)?;
        let mut result = Node {
            live,
            complete: true,
            ..Node::default()
        };
        if !node["parent"].is_null() {
            let parent = reference(&node["parent"]).context("invalid parent")?;
            result.parent = Some(key(&parent));
            refs.push(parent);
        }
        let children = node["subIssues"]["nodes"]
            .as_array()
            .context("missing sub-issues")?;
        result.complete &= node["subIssues"]["totalCount"].as_u64() == Some(children.len() as u64);
        for child in children {
            let child = reference(child).context("invalid sub-issue")?;
            result.children.push(key(&child));
            refs.push(child);
        }
        if self.config.focus().as_ref().map(key).as_deref() == Some(key(issue).as_str()) {
            result.why.insert("focus".into());
        }
        if node["closedByPullRequestsReferences"]["totalCount"]
            .as_u64()
            .is_some_and(|n| n > 0)
        {
            result.why.insert("open-pr".into());
        }
        let evidence = match evidence {
            Some(evidence) => evidence,
            None => ActivityComments::read(node, &self.config.operator, &self.config.bot)?,
        };
        result.complete &= evidence.complete;
        for event in evidence.events {
            let run = match event {
                CommentActivity::Operator(at) => {
                    if recent(Some(&at), self.now, time::Duration::days(COMMENT_DAYS)) {
                        result.why.insert("operator-comment".into());
                    }
                    continue;
                }
                CommentActivity::Run(run) => run,
            };
            if !self.room() {
                result.complete = false;
                break;
            }
            let runs = self.publication_runs();
            let Some(run) = runs.as_ref().and_then(|runs| runs.get(&run)) else {
                result.complete = false;
                continue;
            };
            if ["run_started_at", "updated_at"].iter().any(|field| {
                (*field != "updated_at" || run["status"] == "completed")
                    && recent(
                        run[*field].as_str(),
                        self.now,
                        time::Duration::hours(RUN_HOURS),
                    )
            }) {
                result.why.insert("recent-run".into());
            }
        }
        Ok((result, refs))
    }
}

pub(super) fn labels(node: &Value) -> Option<Vec<String>> {
    let nodes = node["labels"]["nodes"].as_array()?;
    if node["labels"]["totalCount"].as_u64()? != nodes.len() as u64 {
        return None;
    }
    nodes
        .iter()
        .map(|n| n["name"].as_str().map(str::to_ascii_lowercase))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn representative_sanitized_replay_requires_complete_parent_evidence() {
        let fixture: Value = serde_json::from_str(include_str!(
            "../../../../../fixtures/needs-you-chains-sanitized.json"
        ))
        .unwrap();
        let nodes: BTreeMap<_, _> = fixture["nodes"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(at, value)| {
                assert!(value.get("parent").is_some());
                (
                    at.clone(),
                    Node {
                        parent: value["parent"].as_str().map(str::to_owned),
                        live: value["live"].as_bool().unwrap(),
                        ..Node::default()
                    },
                )
            })
            .collect();
        let identities = fixture["identities"].as_array().unwrap();
        let mut unknown = 0;
        for identity in identities {
            let at = identity.as_str().unwrap();
            let resolved = chain(at, &nodes);
            unknown += usize::from(resolved.epic == "unknown");
            assert_eq!(
                json!([resolved.epic, resolved.top_epic]),
                fixture["expected"][at]
            );
        }
        assert!(unknown * 100 < identities.len() * 5);
        assert_eq!(
            chain("cgwalters-forge/composefs-rs#33", &nodes).epic,
            "cgwalters-forge/tracker#160"
        );
        // Missing evidence cannot be filled in to satisfy a percentage.
        let mut partial = nodes;
        partial.remove("cgwalters-forge/tracker#160");
        assert_eq!(
            chain("cgwalters-forge/composefs-rs#33", &partial),
            EpicChain::default()
        );
    }

    #[test]
    fn grouped_members_keep_individual_epics_when_detail_is_evicted() {
        let at = "2026-11-04T12:00:00Z";
        let on = on_github("a/ops", 1);
        let waits = (1..=2)
            .map(|number| poll::Wait {
                review_bucket: None,
                approval: None,
                repository: "a/work".into(),
                number,
                head: "a".repeat(40),
                kind: "needs-human",
                reason: "inspect stopped PR".into(),
            })
            .collect();
        let reading = holds::Reading {
            operator: "operator",
            epics: true,
            considered: true,
            epics_whole: true,
            options: &[],
            on: &on,
            reviews: review_asks(true, Some(&(waits, BTreeSet::new())), at),
            proposals: Collected::off(),
            digest: Collected::off(),
            inbox: BTreeMap::new(),
            observed: holds::Observed::off(),
            summaries: (Read::Complete, BTreeMap::new()),
        };
        let mut snapshot = holds::snapshot(&[], at.into(), Default::default());
        let mut list = holds::needs_you(&snapshot, None, &reading);
        assert_eq!(list.items.len(), 1);
        assert_eq!(list.identities.len(), 2);
        let nodes = BTreeMap::from([
            (
                "a/work#1".into(),
                Node {
                    parent: Some("b/plans#10".into()),
                    ..Node::default()
                },
            ),
            (
                "a/work#2".into(),
                Node {
                    parent: Some("c/plans#20".into()),
                    ..Node::default()
                },
            ),
            (
                "b/plans#10".into(),
                Node {
                    live: true,
                    ..Node::default()
                },
            ),
            (
                "c/plans#20".into(),
                Node {
                    live: true,
                    ..Node::default()
                },
            ),
        ]);
        decorate(&mut list, &nodes);
        // Force the group detail over the publication bound; only expensive
        // detail goes, never a member's own identity or epic context.
        list.items[0].recommendation = Some("x".repeat(holds::MAX_COMMENT_CHARS));
        snapshot.needs_you = Some(list);
        let (_, body) = holds::fit(snapshot).unwrap();
        let published = holds::published(&body).unwrap();
        let list = &published["needs_you"];
        assert!(list["items"].as_array().unwrap().is_empty());
        assert_eq!(list["count"], 2);
        assert_eq!(list["details_omitted"], 2);
        let members = list["identities"].as_array().unwrap();
        assert_eq!(members[0]["item"], "a/work#1");
        assert_eq!(members[0]["epic"], "b/plans#10");
        assert_eq!(members[1]["item"], "a/work#2");
        assert_eq!(members[1]["epic"], "c/plans#20");
    }

    #[test]
    fn cross_repository_chain_and_activity() {
        let mut nodes = BTreeMap::from([
            (
                "a/work#1".into(),
                Node {
                    parent: Some("b/plans#2".into()),
                    complete: true,
                    ..Node::default()
                },
            ),
            (
                "b/plans#2".into(),
                Node {
                    parent: Some("c/top#3".into()),
                    live: true,
                    children: vec!["a/work#1".into()],
                    complete: true,
                    ..Node::default()
                },
            ),
            (
                "c/top#3".into(),
                Node {
                    live: true,
                    children: vec!["b/plans#2".into()],
                    complete: true,
                    ..Node::default()
                },
            ),
        ]);
        assert_eq!(
            chain("a/work#1", &nodes),
            EpicChain {
                epic: "b/plans#2".into(),
                top_epic: "c/top#3".into()
            }
        );
        assert!(!activity("c/top#3", &nodes).active);
        nodes.insert(
            "a/alone#4".into(),
            Node {
                complete: true,
                ..Node::default()
            },
        );
        assert_eq!(chain("a/alone#4", &nodes).epic, "none");
        nodes
            .get_mut("b/plans#2")
            .unwrap()
            .why
            .insert("focus".into());
        assert!(!activity("c/top#3", &nodes).active);
        nodes.get_mut("b/plans#2").unwrap().why.clear();
        nodes.get_mut("c/top#3").unwrap().why.insert("focus".into());
        assert_eq!(activity("c/top#3", &nodes).active_why, ["focus"]);
        nodes.get_mut("c/top#3").unwrap().why.clear();
        for reason in ["recent-run", "open-pr", "operator-comment"] {
            nodes.get_mut("a/work#1").unwrap().why = BTreeSet::from([reason.into()]);
            let active = activity("c/top#3", &nodes);
            assert!(active.active && active.complete, "{reason}");
            assert_eq!(active.active_why, [reason]);
        }
        nodes.remove("b/plans#2");
        assert_eq!(chain("a/work#1", &nodes), EpicChain::default());
        assert!(!activity("c/top#3", &nodes).complete);
        assert_eq!(chain("c/top#3", &nodes).epic, "c/top#3");
        nodes.get_mut("c/top#3").unwrap().parent = Some("c/top#3".into());
        assert_eq!(chain("c/top#3", &nodes), EpicChain::default());
    }

    #[test]
    fn activity_windows_exclude_future_and_old_events() {
        let now = OffsetDateTime::parse("2026-11-04T12:00:00Z", &Rfc3339).unwrap();
        for window in [
            time::Duration::hours(RUN_HOURS),
            time::Duration::days(COMMENT_DAYS),
        ] {
            assert!(recent(Some(&stamp(now - window)), now, window));
            assert!(!recent(
                Some(&stamp(now - window - time::Duration::seconds(1))),
                now,
                window
            ));
            assert!(!recent(
                Some(&stamp(now + time::Duration::seconds(1))),
                now,
                window
            ));
        }
    }
}
