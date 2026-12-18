//! Per-profile SDK config and `sts:GetCallerIdentity` (docs/PLAN.md §4.4).

use std::error::Error;
use std::fmt::Debug;

use aws_config::{BehaviorVersion, Region, SdkConfig};
use aws_credential_types::provider::error::CredentialsError;
use aws_sdk_sts::error::{DisplayErrorContext, ProvideErrorMetadata, SdkError};

use crate::CoreError;

/// Used for STS and `DescribeRegions` when the profile sets no region.
pub const FALLBACK_REGION: &str = "us-east-1";

/// Loads the `aws-config` default chain for `profile` (SSO, credential_process, assume role, static keys).
pub async fn sdk_config(profile: &str) -> SdkConfig {
    let conf = aws_config::defaults(BehaviorVersion::latest())
        .profile_name(profile)
        .load()
        .await;
    if conf.region().is_some() {
        conf
    } else {
        conf.into_builder()
            .region(Region::from_static(FALLBACK_REGION))
            .build()
    }
}

/// Validates the profile's credentials and returns its 12-digit account id.
pub async fn account_id(profile: &str, sts: &aws_sdk_sts::Client) -> Result<String, CoreError> {
    Ok(caller_identity(profile, sts).await?.0)
}

/// `sts:GetCallerIdentity`: (12-digit account id, caller ARN).
pub async fn caller_identity(
    profile: &str,
    sts: &aws_sdk_sts::Client,
) -> Result<(String, String), CoreError> {
    let out = sts
        .get_caller_identity()
        .send()
        .await
        .map_err(|e| map_sdk_error(profile, e))?;
    let account = out
        .account
        .filter(|a| a.len() == 12 && a.bytes().all(|b| b.is_ascii_digit()))
        .ok_or_else(|| CoreError::Aws {
            code: "InvalidResponse".into(),
            message: "GetCallerIdentity returned no valid account id".into(),
        })?;
    Ok((account, out.arn.unwrap_or_default()))
}

/// Regions enabled for the account (`ec2:DescribeRegions`), skipping not-opted-in ones and malformed names.
pub async fn enabled_regions(profile: &str, ec2: &aws_sdk_ec2::Client) -> Result<Vec<String>, CoreError> {
    Ok(ec2
        .describe_regions()
        .send()
        .await
        .map_err(|e| map_sdk_error(profile, e))?
        .regions()
        .iter()
        .filter(|r| r.opt_in_status() != Some("not-opted-in"))
        .filter_map(|r| r.region_name())
        .filter(|r| crate::validate::region(r).is_ok())
        .map(str::to_owned)
        .collect())
}

/// `caller_identity` with the profile's own credentials.
pub async fn profile_identity(profile: &str) -> Result<(String, String), CoreError> {
    caller_identity(profile, &aws_sdk_sts::Client::new(&sdk_config(profile).await)).await
}

/// `enabled_regions` with the profile's own credentials.
pub async fn profile_regions(profile: &str) -> Result<Vec<String>, CoreError> {
    enabled_regions(profile, &aws_sdk_ec2::Client::new(&sdk_config(profile).await)).await
}

/// Service error codes that mean "sign in again".
const EXPIRED_CODES: &[&str] = &[
    "ExpiredToken",
    "ExpiredTokenException",
    "InvalidGrantException",
    "UnauthorizedException",
];

/// Maps any SDK error to a `CoreError`. Messages come from the SDK and never contain secrets.
pub(crate) fn map_sdk_error<E, R>(profile: &str, err: SdkError<E, R>) -> CoreError
where
    E: ProvideErrorMetadata + Error + 'static,
    R: Debug + 'static,
{
    if let Some(code) = err.code() {
        return if EXPIRED_CODES.contains(&code) {
            CoreError::SsoExpired {
                profile: profile.to_owned(),
            }
        } else {
            CoreError::Aws {
                code: code.to_owned(),
                message: err.message().unwrap_or_default().to_owned(),
            }
        };
    }
    // Credential failures surface as dispatch/construction errors; find the provider error in the chain.
    let mut src: Option<&(dyn Error + 'static)> = Some(&err);
    while let Some(e) = src {
        if let Some(c) = e.downcast_ref::<CredentialsError>() {
            return match c {
                CredentialsError::SourceExpired(_) => CoreError::SsoExpired {
                    profile: profile.to_owned(),
                },
                _ => CoreError::Aws {
                    code: "CredentialsError".into(),
                    message: DisplayErrorContext(c).to_string(),
                },
            };
        }
        src = e.source();
    }
    CoreError::Aws {
        code: "Unknown".into(),
        message: DisplayErrorContext(&err).to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aws_credential_types::credential_fn::provide_credentials_fn;
    use aws_sdk_sts::Client;
    use aws_sdk_sts::operation::get_caller_identity::{GetCallerIdentityError, GetCallerIdentityOutput};
    use aws_smithy_mocks::{RuleMode, mock, mock_client};
    use aws_smithy_types::error::ErrorMetadata;

    #[tokio::test]
    async fn valid_profile_returns_account() {
        let ok = mock!(Client::get_caller_identity).then_output(|| {
            GetCallerIdentityOutput::builder()
                .account("123456789012")
                .arn("arn:aws:iam::123456789012:user/me")
                .build()
        });
        let sts = mock_client!(aws_sdk_sts, RuleMode::MatchAny, [&ok]);
        assert_eq!(account_id("p", &sts).await.unwrap(), "123456789012");
        assert_eq!(
            caller_identity("p", &sts).await.unwrap(),
            ("123456789012".into(), "arn:aws:iam::123456789012:user/me".into())
        );
    }

    #[tokio::test]
    async fn enabled_regions_skips_opted_out_and_malformed() {
        use aws_sdk_ec2::operation::describe_regions::DescribeRegionsOutput;
        use aws_sdk_ec2::types::Region as Ec2Region;
        let r = |name: &str, opt: &str| Ec2Region::builder().region_name(name).opt_in_status(opt).build();
        let rule = mock!(aws_sdk_ec2::Client::describe_regions).then_output(move || {
            DescribeRegionsOutput::builder()
                .regions(r("us-east-1", "opt-in-not-required"))
                .regions(r("ap-east-1", "not-opted-in"))
                .regions(r("eu-south-2", "opted-in"))
                .regions(r("x;rm", "opted-in"))
                .build()
        });
        let ec2 = mock_client!(aws_sdk_ec2, [&rule]);
        assert_eq!(
            enabled_regions("p", &ec2).await.unwrap(),
            ["us-east-1", "eu-south-2"]
        );
    }

    #[tokio::test]
    async fn access_denied_maps_to_aws_error() {
        let denied = mock!(Client::get_caller_identity).then_error(|| {
            GetCallerIdentityError::generic(
                ErrorMetadata::builder()
                    .code("AccessDenied")
                    .message("not allowed")
                    .build(),
            )
        });
        let sts = mock_client!(aws_sdk_sts, [&denied]);
        assert_eq!(
            account_id("p", &sts).await.unwrap_err(),
            CoreError::Aws {
                code: "AccessDenied".into(),
                message: "not allowed".into()
            }
        );
    }

    #[tokio::test]
    async fn expired_token_service_error_maps_to_sso_expired() {
        let expired = mock!(Client::get_caller_identity).then_error(|| {
            GetCallerIdentityError::generic(
                ErrorMetadata::builder()
                    .code("ExpiredToken")
                    .message("expired")
                    .build(),
            )
        });
        let sts = mock_client!(aws_sdk_sts, [&expired]);
        assert_eq!(
            account_id("dev", &sts).await.unwrap_err(),
            CoreError::SsoExpired {
                profile: "dev".into()
            }
        );
    }

    #[tokio::test]
    async fn expired_sso_credentials_map_to_sso_expired() {
        // No mock interceptor: it would overwrite the auth failure with a canned response.
        let conf = aws_sdk_sts::Config::builder()
            .with_test_defaults_v2()
            .http_client(aws_smithy_mocks::create_mock_http_client())
            .credentials_provider(provide_credentials_fn(|| async {
                Err(CredentialsError::source_expired("the SSO token has expired"))
            }))
            .build();
        let sts = Client::from_conf(conf);
        assert_eq!(
            account_id("sso", &sts).await.unwrap_err(),
            CoreError::SsoExpired {
                profile: "sso".into()
            }
        );
    }
}
