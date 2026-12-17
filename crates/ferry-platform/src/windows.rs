use crate::{BinaryKind, Platform};
use std::path::PathBuf;

pub struct Windows;

impl Platform for Windows {
    fn data_dir(&self) -> PathBuf {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_default()
            .join("Ferry")
    }

    fn find_binary(&self, kind: BinaryKind) -> Option<PathBuf> {
        // Absolute paths only; never search the current directory (binary planting).
        let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
        let path = match kind {
            BinaryKind::Ssh => env("SystemRoot")?.join(r"System32\OpenSSH\ssh.exe"),
            BinaryKind::SessionManagerPlugin => {
                env("ProgramFiles")?.join(r"Amazon\SessionManagerPlugin\bin\session-manager-plugin.exe")
            }
            BinaryKind::AwsCli => env("ProgramFiles")?.join(r"Amazon\AWSCLIV2\aws.exe"),
        };
        path.is_file().then_some(path)
    }
}
