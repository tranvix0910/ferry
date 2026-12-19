//! Host data model (docs/PLAN.md §4.3).

use std::path::PathBuf;
use std::time::SystemTime;

/// `aws:<account>:<region>:<instance-id>` | `ssh:<alias>` | `manual:<uuid>`; see `validate::host_id`.
pub type HostId = String;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Host {
    pub id: HostId,
    pub name: String,
    pub source: HostSource,
    pub addresses: Addresses,
    pub tags: Vec<(String, String)>,
    pub state: HostState,
    pub ssm: SsmStatus,
    pub os: HostOs,
    pub last_seen: SystemTime,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostSource {
    Ec2 {
        profile: String,
        account_id: String,
        region: String,
        instance_id: String,
        vpc_id: Option<String>,
        subnet_id: Option<String>,
    },
    SshConfig {
        alias: String,
    },
    Manual {
        hostname: String,
        user: Option<String>,
        port: u16,
        identity: Option<PathBuf>,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Addresses {
    pub private_ip: Option<String>,
    pub public_ip: Option<String>,
    pub public_dns: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostState {
    Running,
    Stopped,
    Pending,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SsmStatus {
    Online,
    ConnectionLost,
    NotManaged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostOs {
    Linux,
    Windows,
    MacOs,
    Unknown,
}
