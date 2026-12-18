use super::*;
use crate::{
    Command,
    config::test_recording::{CALLER, with_caller},
};
use board_forge::{
    github::API_ROOT,
    inbox::{INBOX_PATH, Reply},
    pass::Replay,
    poll::RestResponse,
};
use clap::Parser;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::Path;

const CONFIG: &str = include_str!("../../../../fixtures/pass/config-v1.json");
const NOW: &str = "2026-12-17T16:00:00Z";
const ETAG: &str = "W/\"inbox\"";
const MODIFIED: &str = "Thu, 17 Dec 2026 16:00:00 GMT";

type Read = (
    &'static str,
    &'static [(&'static str, &'static str)],
    Result<Reply>,
);

struct Recording<'a> {
    reads: &'a RefCell<VecDeque<Read>>,
    caller: Option<Replay>,
}

impl CallerRead for Recording<'_> {
    fn get_no_redirect(&self, url: &str) -> Result<RestResponse> {
        self.caller
            .as_ref()
            .context("unexpected caller request")?
            .get_no_redirect(url)
    }
}

impl Inbox for Recording<'_> {
    fn get_once(&self, url: &str, validators: &[(&str, &str)], timeout: Duration) -> Result<Reply> {
        let (path, headers, result) = self.reads.borrow_mut().pop_front().expect("unexpected GET");
        assert_eq!(url, format!("{API_ROOT}{path}"));
        assert_eq!(validators, headers);
        assert!(!timeout.is_zero());
        result
    }
}

fn reply(status: u16, body: Value) -> Reply {
    Reply {
        status,
        etag: None,
        last_modified: None,
        poll_interval: None,
        retry_after: None,
        body,
    }
}

fn thread(id: u32, repo: &str, reason: &str) -> Value {
    json!({"id":id.to_string(), "updated_at":NOW, "reason":reason,
        "repository":{"full_name":repo,"private":repo != "example/project"},
        "subject":{"type":"Issue", "url":format!("{API_ROOT}repos/{repo}/issues/{id}"),
            "latest_comment_url":format!("{API_ROOT}repos/{repo}/issues/comments/{id}")}})
}

fn comment(id: u32, repo: &str, author: &str, body: &str) -> Reply {
    reply(
        200,
        json!({"html_url":format!("https://github.com/{repo}/issues/{id}#issuecomment-{id}"),
        "created_at":NOW, "user":{"login":author}, "body":body}),
    )
}

fn listing(threads: &[Value]) -> Reply {
    Reply {
        etag: Some(ETAG.into()),
        last_modified: Some(MODIFIED.into()),
        poll_interval: Some(120),
        ..reply(200, json!(threads))
    }
}

fn run_recorded(
    dir: &Path,
    from_caller: bool,
    options: &[&str],
    reads: Vec<Read>,
    max_waits: usize,
) -> (Result<()>, String, Vec<Duration>) {
    let config = dir.join("pass.json");
    let state = dir.join(STATE_FILE);
    let mut args = vec!["agent-board", "inbox", "--state", state.to_str().unwrap()];
    if !from_caller {
        std::fs::write(&config, CONFIG).unwrap();
        args.extend(["--config", config.to_str().unwrap()]);
    }
    args.extend_from_slice(options);
    let cli = Cli::try_parse_from(args).unwrap();
    let Command::Inbox(args) = cli.command else {
        panic!("not inbox")
    };
    let reads = RefCell::new(VecDeque::from(reads));
    let mut out = vec![];
    let mut waits = vec![];
    let result = run_with(
        &args,
        cli.json.is_some(),
        || Ok(from_caller.then(|| CALLER.into())),
        || {
            Ok(Recording {
                reads: &reads,
                caller: from_caller.then(|| Replay {
                    now: board_forge::changes::parse_time(NOW).unwrap(),
                    requests: with_caller(CALLER, CONFIG),
                }),
            })
        },
        || board_forge::changes::parse_time(NOW).unwrap(),
        |delay| {
            waits.push(delay);
            waits.len() < max_waits
        },
        &mut out,
    );
    assert!(
        reads.borrow().is_empty(),
        "unconsumed GETs: {:?}; result: {result:?}",
        reads.borrow().iter().map(|read| read.0).collect::<Vec<_>>()
    );
    (result, String::from_utf8(out).unwrap(), waits)
}

fn user(login: &str) -> Read {
    ("user", &[], Ok(reply(200, json!({"login":login}))))
}

#[test]
fn inbox_once_prints_account_wide_events_and_restart_is_quiet() {
    let dir = tempfile::tempdir().unwrap();
    let threads = [
        thread(2, "example/project", "manual"),
        thread(1, "upstream/private", "mention"),
    ];
    let (result, out, waits) = run_recorded(
        dir.path(),
        false,
        &["--once", "--json"],
        vec![
            user("worker"),
            (INBOX_PATH, &[], Ok(listing(&threads))),
            (
                "repos/upstream/private/issues/comments/1",
                &[],
                Ok(comment(1, "upstream/private", "peer", "Hi @Worker")),
            ),
            (
                "repos/example/project/issues/comments/2",
                &[],
                Ok(comment(2, "example/project", "owner", "Please look")),
            ),
        ],
        1,
    );
    result.unwrap();
    assert!(waits.is_empty());
    assert_eq!(
        out.lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .collect::<Vec<_>>(),
        [
            json!({"schema":"agent-board/watch-event/v1", "item":"upstream/private#1", "change":"mention", "by":"peer", "detail":"by peer", "url":"https://github.com/upstream/private/issues/1#issuecomment-1"}),
            json!({"schema":"agent-board/watch-event/v1", "item":"example/project#2", "change":"operator_comment", "by":"owner", "detail":"by owner", "url":"https://github.com/example/project/issues/2#issuecomment-2"}),
        ]
    );
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);

    // Even if the listing changes, don't re-read the already reported threads.
    const HEADERS: &[(&str, &str)] = &[("If-None-Match", ETAG), ("If-Modified-Since", MODIFIED)];
    let (result, out, waits) = run_recorded(
        dir.path(),
        true,
        &["--once"],
        vec![
            user("worker"),
            (INBOX_PATH, HEADERS, Ok(listing(&threads))),
            (INBOX_PATH, HEADERS, Ok(reply(304, Value::Null))),
        ],
        2,
    );
    result.unwrap();
    assert!(out.is_empty());
    assert_eq!(waits, [Duration::from_secs(120); 2]);
}

#[test]
fn inbox_tries_fresh_threads_before_retries_and_skips_refusals() {
    let dir = tempfile::tempdir().unwrap();
    let threads = [
        thread(3, "upstream/private", "subscribed"),
        thread(2, "example/project", "mention"),
        thread(1, "example/project", "mention"),
    ];
    let (result, out, waits) = run_recorded(
        dir.path(),
        false,
        &["--once"],
        vec![
            user("worker"),
            (INBOX_PATH, &[], Ok(listing(&threads))),
            (
                "repos/example/project/issues/comments/1",
                &[],
                Err(anyhow::anyhow!("recorded timeout")),
            ),
            (
                "repos/example/project/issues/comments/2",
                &[],
                Ok(reply(403, Value::Null)),
            ),
            (INBOX_PATH, &[], Ok(listing(&threads))),
            (
                "repos/upstream/private/issues/comments/3",
                &[],
                Ok(comment(3, "upstream/private", "owner", "Read this")),
            ),
            (
                "repos/example/project/issues/comments/1",
                &[],
                Ok(reply(503, Value::Null)),
            ),
        ],
        2,
    );
    result.unwrap();
    assert_eq!(waits, [Duration::from_secs(120)]);
    assert_eq!(
        out,
        "upstream/private#3\toperator_comment by owner\thttps://github.com/upstream/private/issues/3#issuecomment-3\n"
    );
}

#[test]
fn inbox_errors_name_missing_access_or_bad_state() {
    let dir = tempfile::tempdir().unwrap();
    let (result, out, _) = run_recorded(
        dir.path(),
        false,
        &["--once"],
        vec![
            user("worker"),
            (INBOX_PATH, &[], Ok(reply(403, Value::Null))),
        ],
        0,
    );
    assert!(result.unwrap_err().to_string().contains("HTTP 403"));
    assert!(out.is_empty());

    let (result, out, _) = run_recorded(
        dir.path(),
        false,
        &["--once"],
        vec![user("someone-else")],
        0,
    );
    assert!(result.is_err());
    assert!(out.is_empty());

    let state = dir.path().join(STATE_FILE);
    std::fs::write(&state, r#"{"since":12}"#).unwrap();
    let (result, out, _) = run_recorded(dir.path(), false, &["--once"], vec![], 0);
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains(state.to_str().unwrap())
    );
    assert!(out.is_empty());
}

#[test]
fn inbox_restart_retries_a_comment_in_its_original_window() {
    for unavailable in [503, 404] {
        check_inbox_restart_retry(unavailable);
    }
}

fn check_inbox_restart_retry(unavailable: u16) {
    let dir = tempfile::tempdir().unwrap();
    let repo = "upstream/private";
    let threads = [thread(2, repo, "mention"), thread(1, repo, "mention")];
    let mut older = comment(1, repo, "peer", "Hi @worker");
    older.body["created_at"] = json!("2026-12-17T15:40:00Z");
    let (result, output, _) = run_recorded(
        dir.path(),
        false,
        &["--once"],
        vec![
            user("worker"),
            (INBOX_PATH, &[], Ok(listing(&threads))),
            (
                "repos/upstream/private/issues/comments/1",
                &[],
                Ok(reply(unavailable, Value::Null)),
            ),
            (
                "repos/upstream/private/issues/comments/2",
                &[],
                Ok(comment(2, repo, "peer", "Hi @worker")),
            ),
        ],
        1,
    );
    result.unwrap();
    assert_eq!(output.lines().count(), 1);
    assert!(output.starts_with("upstream/private#2\t"));

    // A third, fresh thread is tried before the retry saved by --once.
    let threads = [vec![thread(3, repo, "mention")], threads.to_vec()].concat();
    let (result, output, waits) = run_recorded(
        dir.path(),
        false,
        &["--once"],
        vec![
            user("worker"),
            (INBOX_PATH, &[], Ok(listing(&threads))),
            (
                "repos/upstream/private/issues/comments/3",
                &[],
                Ok(reply(404, Value::Null)),
            ),
            ("repos/upstream/private/issues/comments/1", &[], Ok(older)),
        ],
        1,
    );
    result.unwrap();
    assert!(waits.is_empty());
    assert_eq!(output.lines().count(), 1);
    assert!(output.starts_with("upstream/private#1\t"));
}
