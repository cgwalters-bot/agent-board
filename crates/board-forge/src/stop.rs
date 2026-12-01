//! Infrastructure routing is not permission to change posture. Only typed
//! controller outcomes authorize it; diagnostic text is never classification.

pub const SUPERVISOR_LABEL: &str = "needs-infra-fix";
pub const SUPERVISOR_PREFIX: &str = "Held for the supervisor: ";
pub(crate) const SUPERVISOR_REASON_BYTES: usize = 2000;
/// Separates the typed reason from a run's excerpt, which the supervisor's
/// infrastructure bug leaves out.
pub(crate) const RUN_REPORTED: &str = "; run reported (unverified): ";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    StaleBase,
    EmptyFix,
    StaleReview,
}

impl Cause {
    pub fn name(self) -> &'static str {
        match self {
            Self::StaleBase => "stale-base",
            Self::EmptyFix => "empty-fix",
            Self::StaleReview => "stale-review",
        }
    }

    /// Read only the fixed cause tag written by the controller, not check
    /// names, checkpoint prose, logs or other repository-controlled text.
    pub fn from_tag(reason: &str) -> Option<Self> {
        [Self::StaleBase, Self::EmptyFix, Self::StaleReview]
            .into_iter()
            .find(|cause| reason.starts_with(&format!("[{}] ", cause.name())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real_stop_classification() {
        for (reason, expected) in [
            (
                "[stale-base] rebase rounds exhausted",
                Some(Cause::StaleBase),
            ),
            (
                "[empty-fix] fix round pushed nothing",
                Some(Cause::EmptyFix),
            ),
            (
                "[stale-review] approved before its base became main",
                Some(Cause::StaleReview),
            ),
            ("operator review requested", None),
            ("upstream posting", None),
            ("failed check [stale-base] missing runner", None),
            ("checkpoint says stale base", None),
            ("unknown refusal", None),
        ] {
            assert_eq!(Cause::from_tag(reason), expected, "{reason}");
        }
    }
}
