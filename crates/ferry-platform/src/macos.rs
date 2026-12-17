use crate::{BinaryKind, Platform};
use std::path::{Path, PathBuf};

pub struct MacOs;

impl Platform for MacOs {
    fn data_dir(&self) -> PathBuf {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        home.join("Library/Application Support/Ferry")
    }

    fn find_binary(&self, kind: BinaryKind) -> Option<PathBuf> {
        // GUI apps don't inherit the shell PATH, so check known absolute locations.
        let candidates: &[&str] = match kind {
            BinaryKind::Ssh => &["/usr/bin/ssh"],
            BinaryKind::SessionManagerPlugin => &[
                "/opt/homebrew/bin/session-manager-plugin",
                "/usr/local/bin/session-manager-plugin",
                "/usr/local/sessionmanagerplugin/bin/session-manager-plugin",
            ],
            BinaryKind::AwsCli => &["/opt/homebrew/bin/aws", "/usr/local/bin/aws"],
        };
        candidates
            .iter()
            .map(Path::new)
            .find(|p| p.is_file())
            .map(Path::to_path_buf)
    }
}
