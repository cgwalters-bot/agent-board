//! `agent-board why`: what blocks each open pull request, from the pass's
//! state store alone ([`board_forge::why`]).
use std::path::PathBuf;

#[derive(clap::Args)]
pub struct Why {
    /// The pass's state store (its `store` setting): the steps database beside it, FILE-steps, is read, read only; a missing or unusable one is an error.
    #[arg(long, value_name = "FILE")]
    pub store: PathBuf,
}
