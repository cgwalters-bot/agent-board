//! The bot's stopped pull requests, counted for every poll and pass summary
//! (agent-board#1105): a stopped pull request is skipped from then on, so a
//! quiet pass with parked work would otherwise look like one with none.
//!
//! A stop is read from each followed repository's open list, which the walk
//! (or `actionFirst`'s screen) reads anyway: the bot's pull requests labelled
//! [`LABEL`] or [`crate::stop::SUPERVISOR_LABEL`], or, with `assignHolds`,
//! with the operator's review requested, which the poll skips whether or not
//! a stop requested it; and those this pass stopped after reading the list.
//! A stop marker alone is not counted: without its hold, `decide` reads it as
//! a reset and starts again. The age is from the list's `updated_at`, which
//! only a later comment or event moves, so it is the time parked at least. A
//! followed repository whose list this pass did not read makes the count
//! `incomplete`.
use super::*;

/// The summary's part where nothing was read.
pub const UNREAD: &str = "stopped bot PRs incomplete (0 read)";

/// What one pass read of the bot's stopped pull requests.
#[derive(Clone, Debug, Default)]
pub struct Stopped {
    /// The followed repositories, lower case, whose open list was read, and
    /// their stopped pull requests with when each stopped or last moved.
    listed: BTreeMap<String, BTreeMap<u64, Option<OffsetDateTime>>>,
    /// The bot's pull requests this pass stopped, and when.
    marked: BTreeMap<(String, u64), Option<OffsetDateTime>>,
    /// The screen saw a bot PR whose review requests were not fully read.
    partial_review_requests: bool,
    /// Set by [`Stopped::finish`], once every followed repository's list was
    /// read; until then the count is partial.
    complete: bool,
}

impl Stopped {
    /// Reads `repo`'s stops from its whole open list, `open`.
    pub(super) fn list(&mut self, config: &Config, repo: &str, open: &[Value]) {
        let stops = open
            .iter()
            .filter(|p| text(p, "/user/login").eq_ignore_ascii_case(&config.bot))
            .filter(|p| {
                nodes(p, "/labels").iter().any(|l| {
                    let name = text(l, "/name");
                    name.eq_ignore_ascii_case(LABEL)
                        || name.eq_ignore_ascii_case(crate::stop::SUPERVISOR_LABEL)
                }) || config.policy.assign_holds
                    && nodes(p, "/requested_reviewers")
                        .iter()
                        .any(|r| text(r, "/login").eq_ignore_ascii_case(&config.operator))
            })
            .filter_map(|p| Some((p["number"].as_u64()?, timestamp(p["updated_at"].as_str()))))
            .collect();
        self.listed.insert(repo.to_ascii_lowercase(), stops);
    }

    /// Records the bot's `repo#number`, stopped `at`.
    pub(super) fn mark(&mut self, repo: &str, number: u64, at: Option<OffsetDateTime>) {
        self.marked.insert((repo.to_ascii_lowercase(), number), at);
    }

    pub(super) fn note_partial_review_requests(&mut self) {
        self.partial_review_requests = true;
    }

    /// Ends the count: complete where every repository of `followed` had its
    /// list read.
    pub(crate) fn finish<'a>(&mut self, mut followed: impl Iterator<Item = &'a String>) {
        self.complete = !self.partial_review_requests
            && followed.all(|r| self.listed.contains_key(&r.to_ascii_lowercase()));
    }

    /// The summary's part, as `stopped bot PRs 2 (oldest o/r#7, 26h)` or
    /// `stopped bot PRs 0`, or `incomplete (2 read; …)` where some list was
    /// not read.
    pub fn summary(&self, now: OffsetDateTime) -> String {
        let mut stops: BTreeMap<(&str, u64), Option<OffsetDateTime>> = self
            .listed
            .iter()
            .flat_map(|(repo, pulls)| pulls.iter().map(|(n, at)| ((repo.as_str(), *n), *at)))
            .collect();
        for ((repo, number), at) in &self.marked {
            let entry = stops.entry((repo.as_str(), *number)).or_default();
            *entry = match (*entry, *at) {
                (Some(listed), Some(at)) => Some(listed.min(at)),
                (listed, at) => listed.or(at),
            };
        }
        let oldest = stops
            .iter()
            .filter_map(|(key, at)| Some((at.as_ref()?, key)))
            .min()
            .map(|(at, (repo, number))| {
                format!("oldest {repo}#{number}, {}h", (now - *at).whole_hours())
            });
        let count = stops.len();
        match (self.complete, oldest) {
            (true, None) => format!("stopped bot PRs {count}"),
            (true, Some(oldest)) => format!("stopped bot PRs {count} ({oldest})"),
            (false, None) => format!("stopped bot PRs incomplete ({count} read)"),
            (false, Some(oldest)) => {
                format!("stopped bot PRs incomplete ({count} read; {oldest})")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_table() {
        let now = timestamp(Some("2026-11-20T00:00:00Z")).unwrap();
        let mut config = Config {
            operator: "op".into(),
            bot: "bot".into(),
            dispatch_repo: "o/tracker".into(),
            tracking_repo: "o/tracker".into(),
            review_workflow: None,
            policy: PollPolicy::default(),
        };
        let pull = |number: u64, user: &str, labels: &[&str], reviewers: &[&str], at: &str| {
            json!({"number": number, "user": {"login": user}, "updated_at": at,
                "labels": labels.iter().map(|l| json!({"name": l})).collect::<Vec<_>>(),
                "requested_reviewers": reviewers.iter().map(|r| json!({"login": r})).collect::<Vec<_>>()})
        };
        let open = [
            pull(1, "bot", &[LABEL], &[], "2026-11-19T00:00:00Z"),
            pull(2, "bot", &[], &["op"], "2026-11-17T00:00:00Z"),
            pull(3, "someone", &[LABEL], &[], "2026-11-01T00:00:00Z"),
            pull(
                4,
                "bot",
                &[crate::stop::SUPERVISOR_LABEL],
                &[],
                "2026-11-19T12:00:00Z",
            ),
            pull(5, "bot", &[HOLD_LABEL], &[], "2026-11-01T00:00:00Z"),
        ];
        let followed = ["o/a".to_owned(), "o/b".to_owned()];
        let (stops, others) = (&open[..], &open[2..3]);
        // (name, assignHolds, open lists read, stops this pass, summary)
        let marked_at = timestamp(Some("2026-11-10T00:00:00Z"));
        for (name, assign_holds, lists, marked, expected) in [
            (
                "none",
                false,
                vec![("o/a", others), ("o/b", &[][..])],
                vec![],
                "stopped bot PRs 0",
            ),
            (
                "labelled, one list unread",
                false,
                vec![("o/a", stops)],
                vec![],
                "stopped bot PRs incomplete (2 read; oldest o/a#1, 24h)",
            ),
            (
                "labelled and held",
                true,
                vec![("o/a", stops), ("o/b", &[][..])],
                vec![],
                "stopped bot PRs 3 (oldest o/a#2, 72h)",
            ),
            (
                "stops this pass, each counted once",
                false,
                vec![("o/a", stops), ("o/b", &[][..])],
                vec![("o/a", 1, marked_at), ("O/b", 9, None)],
                "stopped bot PRs 3 (oldest o/a#1, 240h)",
            ),
            (
                "nothing read",
                false,
                vec![],
                vec![("o/a", 1, marked_at)],
                "stopped bot PRs incomplete (1 read; oldest o/a#1, 240h)",
            ),
        ] {
            config.policy.assign_holds = assign_holds;
            let mut stopped = Stopped::default();
            for (repo, pulls) in lists {
                stopped.list(&config, repo, pulls);
            }
            for (repo, number, at) in marked {
                stopped.mark(repo, number, at);
            }
            stopped.finish(followed.iter());
            assert_eq!(stopped.summary(now), expected, "{name}");
        }
        assert_eq!(Stopped::default().summary(now), UNREAD);
    }
}
