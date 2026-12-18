//! EC2 power actions with two-step confirmation, and AWS Console links (issues #35, #36; PLAN §8.4).

use std::sync::{LazyLock, Mutex};
use std::time::Instant;

use ferry_core::aws::power::{self, Approved, PowerAction, PowerPlan, PowerPlans, READ_ONLY_SETTING};
use ferry_core::model::HostSource;
use ferry_core::validate;

use crate::{FerryCore, FfiError, lock};

#[uniffi::remote(Enum)]
pub enum PowerAction {
    Start,
    Stop,
    Reboot,
}

#[uniffi::remote(Record)]
pub struct PowerPlan {
    pub host_name: String,
    pub account_id: String,
    pub region: String,
    pub instance_id: String,
    pub action: PowerAction,
    pub requires_typed_name: bool,
    pub plan_token: String,
}

/// Plans waiting for confirmation. Tokens are random UUIDs, so one map serves every core.
static PLANS: LazyLock<Mutex<PowerPlans>> = LazyLock::new(Default::default);

#[cfg(not(test))]
async fn execute(a: &Approved) -> Result<(), ferry_core::CoreError> {
    power::run_with_profile(a).await
}

/// Tests never reach AWS: approved plans are recorded instead.
#[cfg(test)]
static EXECUTED: Mutex<Vec<Approved>> = Mutex::new(Vec::new());

#[cfg(test)]
async fn execute(a: &Approved) -> Result<(), ferry_core::CoreError> {
    lock(&EXECUTED).push(a.clone());
    Ok(())
}

impl FerryCore {
    fn read_only(&self) -> Result<bool, FfiError> {
        Ok(lock(&self.store).setting(READ_ONLY_SETTING)?.as_deref() == Some("true"))
    }
}

#[uniffi::export(async_runtime = "tokio")]
impl FerryCore {
    /// Step one: what the confirmation shows. Fails for non-EC2 hosts and in read-only mode.
    pub fn power_plan(&self, id: String, action: PowerAction) -> Result<PowerPlan, FfiError> {
        validate::host_id(&id)?;
        let read_only = self.read_only()?;
        let inv = lock(&self.inventory);
        let host = inv.host(&id)?;
        Ok(lock(&PLANS).plan(host, action, read_only)?)
    }

    /// Step two: runs a confirmed plan. Refuses in read-only mode, when the plan is older than
    /// 2 minutes or already used, and when a production host's typed name does not match.
    pub async fn power_execute(
        &self,
        plan_token: String,
        typed_name: Option<String>,
    ) -> Result<(), FfiError> {
        let read_only = self.read_only()?;
        let approved = lock(&PLANS).take(&plan_token, typed_name.as_deref(), read_only, Instant::now())?;
        Ok(execute(&approved).await?)
    }

    /// AWS Console page of an EC2 host; `None` for SSH and manual hosts.
    pub fn console_url(&self, id: String) -> Result<Option<String>, FfiError> {
        let inv = lock(&self.inventory);
        let host = inv.host(&id)?;
        Ok(match &host.source {
            HostSource::Ec2 {
                region, instance_id, ..
            } => Some(power::console_url(region, instance_id)?),
            _ => None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CoreEvent, EventListener};
    use ferry_core::inventory::search::fake_hosts;
    use ferry_core::store::Store;
    use std::sync::Arc;

    struct Quiet;
    impl EventListener for Quiet {
        fn on_event(&self, _: CoreEvent) {}
    }

    /// Host 0 is tagged `env=prod` by `fake_hosts`; host 1 is `staging`.
    fn core() -> (tempfile::TempDir, Arc<FerryCore>, Vec<ferry_core::model::Host>) {
        let dir = tempfile::tempdir().unwrap();
        let hosts = fake_hosts(2);
        Store::open(dir.path())
            .unwrap()
            .replace_hosts("aws:", &hosts)
            .unwrap();
        let core = FerryCore::open(Arc::new(Quiet), dir.path()).unwrap();
        (dir, core, hosts)
    }

    fn executed(instance_id: &str) -> usize {
        lock(&EXECUTED)
            .iter()
            .filter(|a| a.instance_id == instance_id)
            .count()
    }

    #[tokio::test]
    async fn production_needs_the_typed_name() {
        let (_d, core, hosts) = core();
        let prod = &hosts[0];
        let plan = core.power_plan(prod.id.clone(), PowerAction::Stop).unwrap();
        assert!(plan.requires_typed_name);
        assert_eq!(
            (plan.host_name.as_str(), plan.account_id.as_str()),
            (prod.name.as_str(), "123456789012")
        );
        let wrong = core
            .power_execute(plan.plan_token.clone(), Some("web".into()))
            .await;
        assert!(matches!(wrong, Err(FfiError::Invalid { .. })));
        assert!(
            core.power_execute(plan.plan_token, Some(prod.name.clone()))
                .await
                .is_err(),
            "single use"
        );

        let plan = core.power_plan(prod.id.clone(), PowerAction::Reboot).unwrap();
        core.power_execute(plan.plan_token, Some(prod.name.clone()))
            .await
            .unwrap();
        assert_eq!(executed("i-00000000000000000"), 1);
    }

    #[tokio::test]
    async fn read_only_mode_blocks_plan_and_execute() {
        let (_d, core, hosts) = core();
        let staging = &hosts[1];
        let plan = core.power_plan(staging.id.clone(), PowerAction::Start).unwrap();
        assert!(!plan.requires_typed_name);
        core.set_setting(READ_ONLY_SETTING.into(), "true".into()).unwrap();
        assert!(core.power_execute(plan.plan_token.clone(), None).await.is_err());
        assert!(core.power_plan(staging.id.clone(), PowerAction::Start).is_err());
        assert_eq!(executed("i-00000000000000001"), 0);

        core.set_setting(READ_ONLY_SETTING.into(), "false".into())
            .unwrap();
        core.power_execute(plan.plan_token, None).await.unwrap();
        assert_eq!(executed("i-00000000000000001"), 1);
    }

    #[test]
    fn plan_rejects_unknown_and_non_ec2_hosts() {
        let (_d, core, _) = core();
        assert!(matches!(
            core.power_plan("ssh:nope".into(), PowerAction::Stop),
            Err(FfiError::UnknownHost { .. })
        ));
        assert!(core.power_plan("bad".into(), PowerAction::Stop).is_err());
    }

    #[test]
    fn console_url_for_ec2_only() {
        let (_d, core, hosts) = core();
        assert_eq!(
            core.console_url(hosts[0].id.clone()).unwrap().as_deref(),
            Some(
                "https://us-east-1.console.aws.amazon.com/ec2/home?region=us-east-1#InstanceDetails:instanceId=i-00000000000000000"
            )
        );
        assert!(core.console_url("ssh:nope".into()).is_err());
    }
}
