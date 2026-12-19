//! Manual READ-ONLY smoke test: `cargo run -p ferry-core --example scan [profile...]`.
//! Calls only GetCallerIdentity, DescribeInstances and DescribeInstanceInformation,
//! each profile in its default region. Prints counts and instance ids, never credentials.

use ferry_core::aws::profiles::load_profiles;
use ferry_core::inventory::scan::{ProfileScan, scan};

#[tokio::main]
async fn main() {
    let mut names: Vec<String> = std::env::args().skip(1).collect();
    if names.is_empty() {
        names = ["default", "vitrandai-vib", "n22dcci044-tranvix0910"]
            .map(String::from)
            .into();
    }
    let profiles = load_profiles().await.expect("read ~/.aws config");
    let mut jobs = Vec::new();
    for name in &names {
        let job = ProfileScan::load(name, None).await;
        // Profile region, else whatever the SDK chain resolved (AWS_REGION, or the us-east-1 fallback).
        let region = profiles
            .iter()
            .find(|p| &p.name == name)
            .and_then(|p| p.region.clone())
            .or_else(|| job.ec2.config().region().map(|r| r.to_string()))
            .expect("sdk_config always sets a region");
        jobs.push(ProfileScan {
            regions: Some(vec![region]),
            ..job
        });
    }
    let s = scan(jobs).await;
    for src in &s.sources {
        let region = src.region.as_deref().unwrap_or("-");
        match &src.error {
            None => println!("{} {region}: {} hosts", src.profile, src.host_count),
            Some(e) => println!("{} {region}: {} hosts, error: {e}", src.profile, src.host_count),
        }
    }
    for h in &s.hosts {
        println!("  {} {:?} {:?} {:?}", h.id, h.state, h.ssm, h.os);
    }
}
