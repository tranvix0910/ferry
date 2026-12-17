//! OS-specific code behind one trait (docs/PLAN.md §4.2).
//! `unsafe` is allowed here only, and every block must carry a `// SAFETY:` comment.
#![deny(unsafe_op_in_unsafe_fn)]

use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryKind {
    Ssh,
    SessionManagerPlugin,
    AwsCli,
}

pub trait Platform: Send + Sync {
    fn data_dir(&self) -> PathBuf;
    fn find_binary(&self, kind: BinaryKind) -> Option<PathBuf>;
    // spawn_supervised, kill_tree, port_owner, open_terminal, installed_terminals: M0/M1 issues.
}

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::MacOs as Current;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::Windows as Current;
