//! EC2 + SSM inventory scan over (profile, region) pairs (docs/PLAN.md §4.5).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::SystemTime;

use aws_config::Region;
use aws_sdk_ec2::types::{Instance, InstanceStateName};
use aws_sdk_ssm::types::{PingStatus, PlatformType};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use crate::CoreError;
use crate::aws::credentials::{account_id, enabled_regions, map_sdk_error, sdk_config};
use crate::model::{Addresses, Host, HostOs, HostSource, HostState, SsmStatus};
use crate::validate;

/// In-flight AWS requests per refresh, shared by every profile in it.
pub const CONCURRENCY: usize = 8;

/// One profile to scan. Clients carry the profile's credentials; regions are derived from them.
#[derive(Clone, Debug)]
pub struct ProfileScan {
    pub profile: String,
    pub sts: aws_sdk_sts::Client,
    pub ec2: aws_sdk_ec2::Client,
    pub ssm: aws_sdk_ssm::Client,
    /// `None` scans every region enabled for the account (`DescribeRegions`).
    pub regions: Option<Vec<String>>,
}

impl ProfileScan {
    pub async fn load(profile: &str, regions: Option<Vec<String>>) -> Self {
        let conf = sdk_config(profile).await;
        Self {
            profile: profile.to_owned(),
            sts: aws_sdk_sts::Client::new(&conf),
            ec2: aws_sdk_ec2::Client::new(&conf),
            ssm: aws_sdk_ssm::Client::new(&conf),
            regions,
        }
    }
}

/// Outcome of one source. `region: None` means the profile itself failed (credentials, DescribeRegions).
#[derive(Debug, PartialEq, Eq)]
pub struct SourceStatus {
    pub profile: String,
    pub region: Option<String>,
    /// Known once credentials worked; `None` when the profile itself failed.
    pub account_id: Option<String>,
    pub host_count: usize,
    pub error: Option<CoreError>,
}

#[derive(Debug, Default)]
pub struct ScanSummary {
    pub hosts: Vec<Host>,
    pub sources: Vec<SourceStatus>,
}

/// Never fails as a whole: each failing profile or region is reported in `sources`.
pub async fn scan(profiles: Vec<ProfileScan>) -> ScanSummary {
    scan_with(profiles, Arc::new(Semaphore::new(CONCURRENCY))).await
}

/// `scan` limited by `sem`, so concurrent scans can share one request budget.
pub async fn scan_with(profiles: Vec<ProfileScan>, sem: Arc<Semaphore>) -> ScanSummary {
    let mut summary = ScanSummary::default();

    // Phase 1: account id + region list per profile.
    let mut set = JoinSet::new();
    for p in profiles {
        let sem = sem.clone();
        set.spawn(async move {
            let _permit = sem.acquire_owned().await;
            let res = resolve_profile(&p).await;
            (p, res)
        });
    }
    let mut pairs = Vec::new();
    while let Some(joined) = set.join_next().await {
        let Ok((p, res)) = joined else { continue }; // a panicked task only loses its own source
        match res {
            Ok((account, regions)) => {
                pairs.extend(regions.into_iter().map(|r| (p.clone(), account.clone(), r)))
            }
            Err(e) => summary.sources.push(SourceStatus {
                profile: p.profile,
                region: None,
                account_id: None,
                host_count: 0,
                error: Some(e),
            }),
        }
    }

    // Phase 2: instances + SSM status per (profile, region).
    let mut set = JoinSet::new();
    for (p, account, region) in pairs {
        let sem = sem.clone();
        set.spawn(async move {
            let _permit = sem.acquire_owned().await;
            let (hosts, error) = scan_region(&p, &account, &region).await;
            (p.profile, account, region, hosts, error)
        });
    }
    while let Some(joined) = set.join_next().await {
        let Ok((profile, account, region, hosts, error)) = joined else {
            continue;
        };
        summary.sources.push(SourceStatus {
            profile,
            region: Some(region),
            account_id: Some(account),
            host_count: hosts.len(),
            error,
        });
        summary.hosts.extend(hosts);
    }
    summary
        .sources
        .sort_by(|a, b| (&a.profile, &a.region).cmp(&(&b.profile, &b.region)));
    summary.hosts.sort_by(|a, b| a.id.cmp(&b.id));
    summary
}

async fn resolve_profile(p: &ProfileScan) -> Result<(String, Vec<String>), CoreError> {
    let account = account_id(&p.profile, &p.sts).await?;
    let regions = match &p.regions {
        Some(r) => r.clone(),
        None => enabled_regions(&p.profile, &p.ec2).await?,
    };
    // Region names reach command lines later; drop anything malformed.
    let regions = regions
        .into_iter()
        .filter(|r| validate::region(r).is_ok())
        .collect();
    Ok((account, regions))
}

/// Instances are kept even when SSM fails; the SSM error is still reported for the source.
async fn scan_region(p: &ProfileScan, account: &str, region: &str) -> (Vec<Host>, Option<CoreError>) {
    let r = Region::new(region.to_owned());
    let ec2 = aws_sdk_ec2::Client::from_conf(p.ec2.config().to_builder().region(r.clone()).build());
    let ssm = aws_sdk_ssm::Client::from_conf(p.ssm.config().to_builder().region(r).build());

    let instances: Vec<Instance> = match ec2
        .describe_instances()
        .into_paginator()
        .send()
        .try_collect()
        .await
    {
        Ok(pages) => pages
            .into_iter()
            .flat_map(|o| o.reservations.unwrap_or_default())
            .flat_map(|r| r.instances.unwrap_or_default())
            .collect(),
        Err(e) => return (Vec::new(), Some(map_sdk_error(&p.profile, e))),
    };
    if instances.is_empty() {
        return (Vec::new(), None);
    }

    let (ssm_info, ssm_err) = match ssm
        .describe_instance_information()
        .into_paginator()
        .items()
        .send()
        .try_collect()
        .await
    {
        Ok(items) => (
            items
                .into_iter()
                .filter_map(|i| Some((i.instance_id.clone()?, (i.ping_status, i.platform_type))))
                .collect(),
            None,
        ),
        Err(e) => (HashMap::new(), Some(map_sdk_error(&p.profile, e))),
    };

    let now = SystemTime::now();
    let hosts = instances
        .iter()
        .filter_map(|i| {
            to_host(
                i,
                &p.profile,
                account,
                region,
                ssm_info.get(i.instance_id()?),
                now,
            )
        })
        .collect();
    (hosts, ssm_err)
}

fn to_host(
    i: &Instance,
    profile: &str,
    account: &str,
    region: &str,
    ssm: Option<&(Option<PingStatus>, Option<PlatformType>)>,
    now: SystemTime,
) -> Option<Host> {
    let id = validate::instance_id(i.instance_id()?).ok()?;
    let state = match i.state().and_then(|s| s.name()) {
        Some(InstanceStateName::Terminated) => return None,
        Some(InstanceStateName::Running) => HostState::Running,
        Some(InstanceStateName::Stopped | InstanceStateName::Stopping) => HostState::Stopped,
        Some(InstanceStateName::Pending) => HostState::Pending,
        _ => HostState::Unknown,
    };
    let tags: Vec<(String, String)> = i
        .tags()
        .iter()
        .filter_map(|t| Some((t.key()?.to_owned(), t.value().unwrap_or_default().to_owned())))
        .collect();
    let name = tags
        .iter()
        .find(|(k, v)| k == "Name" && !v.is_empty())
        .map_or_else(|| id.to_owned(), |(_, v)| v.clone());
    let (ping, platform) = ssm.map_or((None, None), |(p, t)| (p.as_ref(), t.as_ref()));
    let ssm = match ping {
        Some(PingStatus::Online) => SsmStatus::Online,
        Some(_) => SsmStatus::ConnectionLost,
        None => SsmStatus::NotManaged,
    };
    let details = i.platform_details().unwrap_or_default();
    let os = match platform {
        Some(PlatformType::Linux) => HostOs::Linux,
        Some(PlatformType::Windows) => HostOs::Windows,
        Some(PlatformType::Macos) => HostOs::MacOs,
        _ if details.contains("Windows") => HostOs::Windows,
        _ if i.instance_type().is_some_and(|t| t.as_str().starts_with("mac")) => HostOs::MacOs,
        _ if !details.is_empty() => HostOs::Linux,
        _ => HostOs::Unknown,
    };
    Some(Host {
        id: format!("aws:{account}:{region}:{id}"),
        name,
        source: HostSource::Ec2 {
            profile: profile.to_owned(),
            account_id: account.to_owned(),
            region: region.to_owned(),
            instance_id: id.to_owned(),
            vpc_id: i.vpc_id().map(str::to_owned),
            subnet_id: i.subnet_id().map(str::to_owned),
        },
        addresses: Addresses {
            private_ip: i.private_ip_address().map(str::to_owned),
            public_ip: i.public_ip_address().map(str::to_owned),
            public_dns: i.public_dns_name().filter(|s| !s.is_empty()).map(str::to_owned),
        },
        tags,
        state,
        ssm,
        os,
        last_seen: now,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use aws_sdk_ec2::operation::describe_instances::{DescribeInstancesError, DescribeInstancesOutput};
    use aws_sdk_ec2::operation::describe_regions::DescribeRegionsOutput;
    use aws_sdk_ec2::types::{InstanceState, Reservation, Tag};
    use aws_sdk_ssm::operation::describe_instance_information::DescribeInstanceInformationOutput;
    use aws_sdk_ssm::types::InstanceInformation;
    use aws_sdk_sts::operation::get_caller_identity::{GetCallerIdentityError, GetCallerIdentityOutput};
    use aws_smithy_mocks::{Rule, RuleMode, mock, mock_client};
    use aws_smithy_types::error::ErrorMetadata;
    use aws_smithy_types::retry::RetryConfig;
    use std::time::Duration;

    fn inst(id: &str, name: &str, state: InstanceStateName) -> Instance {
        Instance::builder()
            .instance_id(id)
            .state(InstanceState::builder().name(state).build())
            .tags(Tag::builder().key("Name").value(name).build())
            .private_ip_address("10.0.0.1")
            .platform_details("Linux/UNIX")
            .build()
    }

    fn page(instances: Vec<Instance>, next: Option<&str>) -> DescribeInstancesOutput {
        DescribeInstancesOutput::builder()
            .reservations(Reservation::builder().set_instances(Some(instances)).build())
            .set_next_token(next.map(str::to_owned))
            .build()
    }

    fn sts_ok() -> Rule {
        mock!(aws_sdk_sts::Client::get_caller_identity)
            .then_output(|| GetCallerIdentityOutput::builder().account("123456789012").build())
    }

    fn ssm_one_online() -> Rule {
        mock!(aws_sdk_ssm::Client::describe_instance_information).then_output(|| {
            DescribeInstanceInformationOutput::builder()
                .instance_information_list(
                    InstanceInformation::builder()
                        .instance_id("i-0000000000000001")
                        .ping_status(PingStatus::Online)
                        .platform_type(PlatformType::Linux)
                        .build(),
                )
                .build()
        })
    }

    fn profile(
        name: &str,
        sts: &[&Rule],
        ec2: &[&Rule],
        ssm: &[&Rule],
        regions: Option<Vec<String>>,
    ) -> ProfileScan {
        ProfileScan {
            profile: name.into(),
            sts: mock_client!(aws_sdk_sts, RuleMode::MatchAny, sts),
            ec2: mock_client!(aws_sdk_ec2, RuleMode::MatchAny, ec2, |c| c.retry_config(
                RetryConfig::standard().with_initial_backoff(Duration::from_millis(1))
            )),
            ssm: mock_client!(aws_sdk_ssm, RuleMode::MatchAny, ssm),
            regions,
        }
    }

    #[tokio::test]
    async fn paginates_skips_disabled_regions_and_builds_hosts() {
        let regions = mock!(aws_sdk_ec2::Client::describe_regions).then_output(|| {
            DescribeRegionsOutput::builder()
                .regions(
                    aws_sdk_ec2::types::Region::builder()
                        .region_name("us-east-1")
                        .opt_in_status("opt-in-not-required")
                        .build(),
                )
                .regions(
                    aws_sdk_ec2::types::Region::builder()
                        .region_name("af-south-1")
                        .opt_in_status("not-opted-in")
                        .build(),
                )
                .build()
        });
        let p1 = mock!(aws_sdk_ec2::Client::describe_instances)
            .match_requests(|r| r.next_token().is_none())
            .then_output(|| {
                page(
                    vec![inst("i-0000000000000001", "web", InstanceStateName::Running)],
                    Some("t2"),
                )
            });
        let p2 = mock!(aws_sdk_ec2::Client::describe_instances)
            .match_requests(|r| r.next_token() == Some("t2"))
            .then_output(|| {
                page(
                    vec![
                        inst("i-0000000000000002", "db", InstanceStateName::Stopped),
                        inst("i-0000000000000003", "gone", InstanceStateName::Terminated),
                    ],
                    None,
                )
            });
        let (sts, ssm) = (sts_ok(), ssm_one_online());
        let s = scan(vec![profile(
            "dev",
            &[&sts],
            &[&regions, &p1, &p2],
            &[&ssm],
            None,
        )])
        .await;

        assert_eq!(p1.num_calls() + p2.num_calls(), 2);
        assert_eq!(
            s.sources.len(),
            1,
            "only the enabled region is scanned: {:?}",
            s.sources
        );
        assert_eq!(s.sources[0].region.as_deref(), Some("us-east-1"));
        assert_eq!(s.sources[0].error, None);
        let got: Vec<_> = s
            .hosts
            .iter()
            .map(|h| (h.id.as_str(), h.name.as_str(), h.state, h.ssm, h.os))
            .collect();
        assert_eq!(
            got,
            [
                (
                    "aws:123456789012:us-east-1:i-0000000000000001",
                    "web",
                    HostState::Running,
                    SsmStatus::Online,
                    HostOs::Linux
                ),
                (
                    "aws:123456789012:us-east-1:i-0000000000000002",
                    "db",
                    HostState::Stopped,
                    SsmStatus::NotManaged,
                    HostOs::Linux
                ),
            ]
        );
    }

    fn throttled() -> DescribeInstancesError {
        DescribeInstancesError::generic(
            ErrorMetadata::builder()
                .code("RequestLimitExceeded")
                .message("slow down")
                .build(),
        )
    }

    #[tokio::test]
    async fn throttling_is_retried() {
        let ec2 = mock!(aws_sdk_ec2::Client::describe_instances)
            .sequence()
            .error(throttled)
            .output(|| {
                page(
                    vec![inst("i-0000000000000001", "web", InstanceStateName::Running)],
                    None,
                )
            })
            .build();
        let (sts, ssm) = (sts_ok(), ssm_one_online());
        let s = scan(vec![profile(
            "dev",
            &[&sts],
            &[&ec2],
            &[&ssm],
            Some(vec!["us-east-1".into()]),
        )])
        .await;
        assert_eq!(ec2.num_calls(), 2);
        assert_eq!(s.hosts.len(), 1);
        assert_eq!(s.sources[0].error, None);
    }

    #[tokio::test]
    async fn persistent_throttling_fails_only_that_source() {
        let ec2 = mock!(aws_sdk_ec2::Client::describe_instances)
            .sequence()
            .error(throttled)
            .repeatedly()
            .build();
        let (sts, ssm) = (sts_ok(), ssm_one_online());
        let s = scan(vec![profile(
            "dev",
            &[&sts],
            &[&ec2],
            &[&ssm],
            Some(vec!["us-east-1".into()]),
        )])
        .await;
        assert!(s.hosts.is_empty());
        assert!(
            matches!(&s.sources[0].error, Some(CoreError::Aws { code, .. }) if code == "RequestLimitExceeded")
        );
    }

    #[tokio::test]
    async fn scan_with_waits_for_the_shared_semaphore() {
        let ec2 = mock!(aws_sdk_ec2::Client::describe_instances).then_output(|| page(Vec::new(), None));
        let (sts, ssm) = (sts_ok(), ssm_one_online());
        let r = Some(vec!["us-east-1".into()]);
        let sem = Arc::new(Semaphore::new(0));
        let task = tokio::spawn(scan_with(
            vec![profile("p", &[&sts], &[&ec2], &[&ssm], r)],
            sem.clone(),
        ));
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!task.is_finished(), "no permits, no requests");
        sem.add_permits(1);
        let s = task.await.unwrap();
        assert_eq!((s.sources.len(), &s.sources[0].error), (1, &None));
    }

    #[tokio::test]
    async fn one_failing_profile_does_not_fail_the_scan() {
        let denied = mock!(aws_sdk_sts::Client::get_caller_identity).then_error(|| {
            GetCallerIdentityError::generic(
                ErrorMetadata::builder()
                    .code("AccessDenied")
                    .message("no")
                    .build(),
            )
        });
        let ec2 = mock!(aws_sdk_ec2::Client::describe_instances).then_output(|| {
            page(
                vec![inst("i-0000000000000001", "web", InstanceStateName::Running)],
                None,
            )
        });
        let (sts, ssm) = (sts_ok(), ssm_one_online());
        let r = Some(vec!["us-east-1".into()]);
        let s = scan(vec![
            profile("bad", &[&denied], &[&ec2], &[&ssm], r.clone()),
            profile("good", &[&sts], &[&ec2], &[&ssm], r),
        ])
        .await;
        assert_eq!(s.hosts.len(), 1);
        assert_eq!(s.sources.len(), 2);
        assert_eq!(s.sources[0].profile, "bad");
        assert_eq!(s.sources[0].region, None);
        assert!(matches!(&s.sources[0].error, Some(CoreError::Aws { code, .. }) if code == "AccessDenied"));
        assert_eq!((s.sources[1].host_count, &s.sources[1].error), (1, &None));
    }
}
