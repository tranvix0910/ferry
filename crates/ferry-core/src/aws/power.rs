//! EC2 start/stop/reboot with a two-step confirm (docs/PLAN.md §8.4), and console deep links.
//!
//! `PowerPlans::plan` returns what the shell shows in its confirmation (name, account, region) and a
//! one-time token. `PowerPlans::take` checks read-only mode, the token's age and, for production
//! hosts, the typed name. Only then does `run` call the EC2 API.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::CoreError;
use crate::aws::credentials::{map_sdk_error, sdk_config};
use crate::model::{Host, HostSource};
use crate::{tunnel, validate};

/// Settings key: `"true"` hides power actions and makes the core refuse them.
pub const READ_ONLY_SETTING: &str = "read_only";

/// A plan older than this is refused; the shell must ask again.
pub const PLAN_TTL: Duration = Duration::from_secs(120);

/// Tag keys (any case) whose value marks a production host.
const ENV_TAGS: [&str; 3] = ["environment", "env", "stage"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerAction {
    Start,
    Stop,
    Reboot,
}

/// What the confirmation shows, plus the token `take` needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PowerPlan {
    pub host_name: String,
    pub account_id: String,
    pub region: String,
    pub instance_id: String,
    pub action: PowerAction,
    /// The user must type `host_name` to confirm.
    pub requires_typed_name: bool,
    pub plan_token: String,
}

/// A confirmed plan, ready for `run`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Approved {
    pub profile: String,
    pub region: String,
    pub instance_id: String,
    pub action: PowerAction,
}

fn invalid(field: &'static str, value: &str) -> CoreError {
    CoreError::Invalid {
        field,
        value: value.to_owned(),
    }
}

/// `Environment`/`env`/`stage` tag is `prod` or `production`, any case.
pub fn is_production(host: &Host) -> bool {
    host.tags.iter().any(|(k, v)| {
        ENV_TAGS.iter().any(|t| k.eq_ignore_ascii_case(t))
            && ["prod", "production"]
                .iter()
                .any(|p| v.trim().eq_ignore_ascii_case(p))
    })
}

/// Plans waiting for confirmation, keyed by token.
#[derive(Default)]
pub struct PowerPlans {
    pending: HashMap<String, (PowerPlan, Approved, Instant)>,
}

impl PowerPlans {
    /// Step one. Refuses non-EC2 hosts and read-only mode.
    pub fn plan(
        &mut self,
        host: &Host,
        action: PowerAction,
        read_only: bool,
    ) -> Result<PowerPlan, CoreError> {
        if read_only {
            return Err(invalid("read-only mode", "on"));
        }
        let HostSource::Ec2 {
            profile,
            account_id,
            region,
            instance_id,
            ..
        } = &host.source
        else {
            return Err(invalid("power target", &host.id));
        };
        let approved = Approved {
            profile: crate::connect::profile_name(profile)?.to_owned(),
            region: validate::region(region)?.to_owned(),
            instance_id: validate::instance_id(instance_id)?.to_owned(),
            action,
        };
        let plan = PowerPlan {
            host_name: host.name.clone(),
            account_id: account_id.clone(),
            region: region.clone(),
            instance_id: instance_id.clone(),
            action,
            requires_typed_name: is_production(host),
            plan_token: tunnel::new_id(),
        };
        let now = Instant::now();
        self.pending
            .retain(|_, (_, _, at)| now.duration_since(*at) <= PLAN_TTL);
        self.pending
            .insert(plan.plan_token.clone(), (plan.clone(), approved, now));
        Ok(plan)
    }

    /// Step two. The token is single use: any refusal except read-only mode consumes it.
    pub fn take(
        &mut self,
        token: &str,
        typed_name: Option<&str>,
        read_only: bool,
        now: Instant,
    ) -> Result<Approved, CoreError> {
        if read_only {
            return Err(invalid("read-only mode", "on"));
        }
        let (plan, approved, at) = self
            .pending
            .remove(token)
            .ok_or_else(|| invalid("plan token", token))?;
        if now.saturating_duration_since(at) > PLAN_TTL {
            return Err(invalid("plan token", "stale"));
        }
        if plan.requires_typed_name && typed_name != Some(plan.host_name.as_str()) {
            return Err(invalid("typed name", typed_name.unwrap_or_default()));
        }
        Ok(approved)
    }

    #[cfg(test)]
    fn backdate(&mut self, token: &str, by: Duration) {
        if let Some(e) = self.pending.get_mut(token) {
            e.2 -= by;
        }
    }
}

/// Calls `ec2:Start/Stop/RebootInstances` for one instance.
pub async fn run(ec2: &aws_sdk_ec2::Client, a: &Approved) -> Result<(), CoreError> {
    let id = validate::instance_id(&a.instance_id)?;
    let p = &a.profile;
    match a.action {
        PowerAction::Start => ec2
            .start_instances()
            .instance_ids(id)
            .send()
            .await
            .map(drop)
            .map_err(|e| map_sdk_error(p, e)),
        PowerAction::Stop => ec2
            .stop_instances()
            .instance_ids(id)
            .send()
            .await
            .map(drop)
            .map_err(|e| map_sdk_error(p, e)),
        PowerAction::Reboot => ec2
            .reboot_instances()
            .instance_ids(id)
            .send()
            .await
            .map(drop)
            .map_err(|e| map_sdk_error(p, e)),
    }
}

/// `run` with the profile's own credentials in the plan's region.
pub async fn run_with_profile(a: &Approved) -> Result<(), CoreError> {
    let conf = sdk_config(&a.profile).await;
    let ec2 = aws_sdk_ec2::Client::from_conf(
        aws_sdk_ec2::config::Builder::from(&conf)
            .region(aws_config::Region::new(a.region.clone()))
            .build(),
    );
    run(&ec2, a).await
}

/// AWS Console page of an EC2 instance, in the right partition (aws, aws-cn, aws-us-gov).
pub fn console_url(region: &str, instance_id: &str) -> Result<String, CoreError> {
    let (region, id) = (validate::region(region)?, validate::instance_id(instance_id)?);
    let host = if region.starts_with("cn-") {
        "console.amazonaws.cn".to_owned()
    } else if region.starts_with("us-gov-") {
        "console.amazonaws-us-gov.com".to_owned()
    } else {
        format!("{region}.console.aws.amazon.com")
    };
    Ok(format!(
        "https://{host}/ec2/home?region={region}#InstanceDetails:instanceId={id}"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inventory::search::fake_hosts;
    use aws_sdk_ec2::operation::reboot_instances::RebootInstancesOutput;
    use aws_sdk_ec2::operation::start_instances::StartInstancesOutput;
    use aws_sdk_ec2::operation::stop_instances::{StopInstancesError, StopInstancesOutput};
    use aws_smithy_mocks::{RuleMode, mock, mock_client};
    use aws_smithy_types::error::ErrorMetadata;

    fn host(env: Option<(&str, &str)>) -> Host {
        let mut h = fake_hosts(1).remove(0);
        h.tags = env.map(|(k, v)| vec![(k.into(), v.into())]).unwrap_or_default();
        h
    }

    #[test]
    fn production_detection() {
        for (k, v) in [
            ("Environment", "prod"),
            ("env", "Production"),
            ("STAGE", " PROD "),
            ("Env", "prod"),
        ] {
            assert!(is_production(&host(Some((k, v)))), "{k}={v}");
        }
        for (k, v) in [("Environment", "staging"), ("team", "prod"), ("env", "preprod")] {
            assert!(!is_production(&host(Some((k, v)))), "{k}={v}");
        }
        assert!(!is_production(&host(None)));
    }

    #[test]
    fn plan_fields_and_refusals() {
        let mut p = PowerPlans::default();
        let h = host(Some(("env", "prod")));
        let plan = p.plan(&h, PowerAction::Stop, false).unwrap();
        assert_eq!(plan.host_name, h.name);
        assert_eq!(plan.account_id, "123456789012");
        assert_eq!(plan.region, "us-east-1");
        assert!(plan.requires_typed_name);
        assert!(
            !p.plan(&host(None), PowerAction::Start, false)
                .unwrap()
                .requires_typed_name
        );

        assert!(p.plan(&h, PowerAction::Stop, true).is_err(), "read-only");
        let mut ssh = h.clone();
        ssh.source = HostSource::SshConfig { alias: "x".into() };
        assert!(p.plan(&ssh, PowerAction::Reboot, false).is_err(), "not EC2");
    }

    #[test]
    fn take_checks_read_only_age_name_and_single_use() {
        let mut p = PowerPlans::default();
        let now = Instant::now;
        let prod = host(Some(("Environment", "production")));

        let t = p.plan(&prod, PowerAction::Stop, false).unwrap().plan_token;
        assert!(p.take(&t, Some(&prod.name), true, now()).is_err(), "read-only");
        assert!(p.take(&t, None, false, now()).is_err(), "name required");
        assert!(
            p.take(&t, Some(&prod.name), false, now()).is_err(),
            "token used up"
        );

        let t = p.plan(&prod, PowerAction::Stop, false).unwrap().plan_token;
        let upper = prod.name.to_uppercase();
        assert!(p.take(&t, Some(&upper), false, now()).is_err(), "exact name");

        let t = p.plan(&prod, PowerAction::Stop, false).unwrap().plan_token;
        let a = p.take(&t, Some(&prod.name), false, now()).unwrap();
        assert_eq!(a.action, PowerAction::Stop);
        assert_eq!(a.instance_id, "i-00000000000000000");

        let t = p.plan(&host(None), PowerAction::Start, false).unwrap().plan_token;
        p.backdate(&t, PLAN_TTL + Duration::from_secs(1));
        assert!(p.take(&t, None, false, now()).is_err(), "stale");

        let t = p.plan(&host(None), PowerAction::Start, false).unwrap().plan_token;
        assert!(
            p.take(&t, Some("whatever"), false, now()).is_ok(),
            "name ignored off prod"
        );
        assert!(p.take("nope", None, false, now()).is_err());
    }

    fn approved(action: PowerAction) -> Approved {
        Approved {
            profile: "default".into(),
            region: "us-east-1".into(),
            instance_id: "i-0123abcd".into(),
            action,
        }
    }

    #[tokio::test]
    async fn run_calls_the_matching_operation() {
        let start = mock!(aws_sdk_ec2::Client::start_instances)
            .match_requests(|r| r.instance_ids() == ["i-0123abcd"])
            .then_output(|| StartInstancesOutput::builder().build());
        let stop = mock!(aws_sdk_ec2::Client::stop_instances)
            .match_requests(|r| r.instance_ids() == ["i-0123abcd"])
            .then_output(|| StopInstancesOutput::builder().build());
        let reboot = mock!(aws_sdk_ec2::Client::reboot_instances)
            .then_output(|| RebootInstancesOutput::builder().build());
        let ec2 = mock_client!(aws_sdk_ec2, RuleMode::MatchAny, [&start, &stop, &reboot]);
        run(&ec2, &approved(PowerAction::Start)).await.unwrap();
        run(&ec2, &approved(PowerAction::Stop)).await.unwrap();
        run(&ec2, &approved(PowerAction::Reboot)).await.unwrap();
        assert_eq!(
            (start.num_calls(), stop.num_calls(), reboot.num_calls()),
            (1, 1, 1)
        );
    }

    #[tokio::test]
    async fn run_maps_errors() {
        let denied = mock!(aws_sdk_ec2::Client::stop_instances).then_error(|| {
            StopInstancesError::generic(
                ErrorMetadata::builder()
                    .code("UnauthorizedOperation")
                    .message("no")
                    .build(),
            )
        });
        let ec2 = mock_client!(aws_sdk_ec2, RuleMode::MatchAny, [&denied]);
        let e = run(&ec2, &approved(PowerAction::Stop)).await.unwrap_err();
        assert!(matches!(e, CoreError::Aws { code, .. } if code == "UnauthorizedOperation"));
        let mut bad = approved(PowerAction::Stop);
        bad.instance_id = "i-x;rm".into();
        assert!(run(&ec2, &bad).await.is_err());
    }

    #[test]
    fn console_urls_per_partition() {
        assert_eq!(
            console_url("eu-west-1", "i-0123abcd").unwrap(),
            "https://eu-west-1.console.aws.amazon.com/ec2/home?region=eu-west-1#InstanceDetails:instanceId=i-0123abcd"
        );
        assert_eq!(
            console_url("cn-north-1", "i-0123abcd").unwrap(),
            "https://console.amazonaws.cn/ec2/home?region=cn-north-1#InstanceDetails:instanceId=i-0123abcd"
        );
        assert_eq!(
            console_url("us-gov-west-1", "i-0123abcd").unwrap(),
            "https://console.amazonaws-us-gov.com/ec2/home?region=us-gov-west-1#InstanceDetails:instanceId=i-0123abcd"
        );
        assert!(console_url("eu-west-1#x", "i-0123abcd").is_err());
        assert!(console_url("eu-west-1", "i-0123&x").is_err());
    }
}
