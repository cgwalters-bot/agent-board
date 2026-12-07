//! An upstream mirror is for pre-review, not a branch for the bot to repair
//! or send back upstream. Any one marker is enough to exclude it.

use serde_json::Value;

pub(crate) const CAUSE: &str = "upstream mirror";
const BRANCH_PREFIX: &str = "upstream-pr/";
const LABEL: &str = "upstream-mirror";
const BODY_PREFIX: &str = "Mirror-of:";

/// Recognize both REST pull objects and GraphQL pull nodes.
pub(crate) fn is_mirror(pull: &Value) -> bool {
    [&pull["headRefName"], &pull["head"]["ref"]]
        .into_iter()
        .any(|branch| {
            branch
                .as_str()
                .is_some_and(|s| s.starts_with(BRANCH_PREFIX))
        })
        || pull["body"]
            .as_str()
            .is_some_and(|body| body.lines().any(|line| line.starts_with(BODY_PREFIX)))
        || pull["labels"]
            .as_array()
            .or_else(|| pull["labels"]["nodes"].as_array())
            .is_some_and(|labels| {
                labels
                    .iter()
                    .any(|label| label["name"].as_str().is_some_and(is_label))
            })
}

pub(crate) fn is_label(label: &str) -> bool {
    label.eq_ignore_ascii_case(LABEL)
}

/// A negative label check only counts when the bounded projection was whole.
pub(crate) fn labels_complete(pull: &Value) -> bool {
    let labels = &pull["labels"];
    labels["pageInfo"]["hasNextPage"] == false
        && labels["nodes"]
            .as_array()
            .is_some_and(|nodes| nodes.iter().all(|label| label["name"].is_string()))
}

#[cfg(test)]
pub(crate) fn fixtures() -> [(Value, Value); 3] {
    use serde_json::json;

    let body = "For pre-review.\r\nMirror-of: https://github.com/example/project/pull/42\r\n";
    [
        (
            json!({"head":{"ref":"upstream-pr/42"}}),
            json!({"headRefName":"upstream-pr/42"}),
        ),
        (
            json!({"labels":[{"name":"upstream-mirror"}]}),
            json!({"labels":{"nodes":[{"name":"upstream-mirror"}],"pageInfo":{"hasNextPage":false}}}),
        ),
        (json!({"body":body}), json!({"body":body})),
    ]
}
