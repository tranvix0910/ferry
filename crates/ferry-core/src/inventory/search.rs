//! In-memory fuzzy host search (docs/PLAN.md §4.5): `nucleo-matcher` over name, instance id,
//! IPs, DNS and tag values, with a boost for recently used hosts.

use std::collections::HashMap;

use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32String};

use crate::model::{Host, HostId, HostSource};

/// Score added for the most recent host; later entries get proportionally less.
const RECENT_BOOST: u32 = 64;

pub struct SearchIndex {
    /// One haystack per host, same order as the hosts passed to `new`.
    haystacks: Vec<Utf32String>,
    boost: Vec<u32>,
    matcher: Matcher,
}

/// Searchable text of a host. Space-separated so each query word can match any field.
fn haystack(h: &Host) -> String {
    let mut s = h.name.clone();
    let mut push = |v: &str| {
        s.push(' ');
        s.push_str(v);
    };
    match &h.source {
        HostSource::Ec2 { instance_id, .. } => push(instance_id),
        HostSource::SshConfig { alias } if *alias != h.name => push(alias),
        HostSource::Manual { hostname, .. } => push(hostname),
        HostSource::SshConfig { .. } => {}
    }
    let a = &h.addresses;
    for v in [&a.private_ip, &a.public_ip, &a.public_dns].into_iter().flatten() {
        push(v);
    }
    for (_, v) in &h.tags {
        if *v != h.name {
            push(v);
        }
    }
    s
}

impl SearchIndex {
    /// `recent` is newest first (`Store::recent_hosts`).
    pub fn new(hosts: &[Host], recent: &[HostId]) -> Self {
        let rank: HashMap<&str, usize> = recent
            .iter()
            .enumerate()
            .map(|(i, id)| (id.as_str(), i))
            .collect();
        let n = recent.len().max(1) as u32;
        Self {
            haystacks: hosts.iter().map(|h| haystack(h).into()).collect(),
            boost: hosts
                .iter()
                .map(|h| {
                    rank.get(h.id.as_str())
                        .map_or(0, |&i| RECENT_BOOST * (n - i as u32) / n)
                })
                .collect(),
            matcher: Matcher::new(Config::DEFAULT),
        }
    }

    /// Indices into the indexed hosts, best first, at most `limit`.
    /// Each query word must match somewhere (fzf syntax: `'exact`, `^prefix`, `!not`).
    /// An empty query lists recent hosts first, then the rest in index order.
    pub fn search(&mut self, query: &str, limit: usize) -> Vec<usize> {
        if limit == 0 {
            return Vec::new();
        }
        let pattern = Pattern::parse(query, CaseMatching::Smart, Normalization::Smart);
        let mut hits: Vec<(u32, usize)> = self
            .haystacks
            .iter()
            .enumerate()
            .filter_map(|(i, h)| {
                let s = pattern.score(h.slice(..), &mut self.matcher)?;
                Some((s + self.boost[i], i))
            })
            .collect();
        // Best score first; ties keep index order.
        let cmp = |a: &(u32, usize), b: &(u32, usize)| b.0.cmp(&a.0).then(a.1.cmp(&b.1));
        if hits.len() > limit {
            hits.select_nth_unstable_by(limit - 1, cmp);
            hits.truncate(limit);
        }
        hits.sort_unstable_by(cmp);
        hits.into_iter().map(|(_, i)| i).collect()
    }
}

/// `n` synthetic EC2 hosts for tests and benches.
#[doc(hidden)]
pub fn fake_hosts(n: usize) -> Vec<Host> {
    use crate::model::{Addresses, HostOs, HostState, SsmStatus};
    let roles = ["web", "api", "db", "cache", "worker", "bastion", "queue"];
    let envs = ["prod", "staging", "dev"];
    (0..n)
        .map(|i| {
            let name = format!("{}-{}-{i}", roles[i % roles.len()], envs[i % envs.len()]);
            Host {
                id: format!("aws:123456789012:us-east-1:i-{i:017x}"),
                name: name.clone(),
                source: HostSource::Ec2 {
                    profile: "default".into(),
                    account_id: "123456789012".into(),
                    region: "us-east-1".into(),
                    instance_id: format!("i-{i:017x}"),
                    vpc_id: None,
                    subnet_id: None,
                },
                addresses: Addresses {
                    private_ip: Some(format!("10.{}.{}.{}", i / 65536, i / 256 % 256, i % 256)),
                    public_ip: None,
                    public_dns: None,
                },
                tags: vec![
                    ("Name".into(), name),
                    ("env".into(), envs[i % envs.len()].into()),
                    ("team".into(), format!("team-{}", i % 40)),
                ],
                state: HostState::Running,
                ssm: SsmStatus::Online,
                os: HostOs::Linux,
                last_seen: std::time::UNIX_EPOCH,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_each_field() {
        let hosts = fake_hosts(100);
        let mut idx = SearchIndex::new(&hosts, &[]);
        assert_eq!(idx.search("dbprod72", 5)[0], 72);
        assert_eq!(idx.search("'web-prod-42", 5), [42]);
        assert_eq!(idx.search("i-0000000000000002a", 1), [42]);
        assert_eq!(idx.search("'10.0.0.42", 1), [42]);
        assert_eq!(idx.search("'team-39", 10), [39, 79]);
        assert!(idx.search("zzzz-nothing", 10).is_empty());
        // Words match independently, in any field.
        let hits = idx.search("'db 'prod", 100);
        assert!(!hits.is_empty());
        assert!(hits.iter().all(|&i| hosts[i].name.starts_with("db-prod")));
    }

    #[test]
    fn recent_hosts_rank_first() {
        let hosts = fake_hosts(100);
        let recent = vec![hosts[70].id.clone(), hosts[7].id.clone()];
        let mut idx = SearchIndex::new(&hosts, &recent);
        assert_eq!(idx.search("", 3), [70, 7, 0]);
        assert_eq!(&idx.search("web", 3)[..2], [70, 7]);
    }

    #[test]
    fn limit_respected() {
        let hosts = fake_hosts(500);
        let mut idx = SearchIndex::new(&hosts, &[]);
        assert_eq!(idx.search("web", 20).len(), 20);
        assert!(idx.search("web", 0).is_empty());
    }
}
