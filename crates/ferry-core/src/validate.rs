//! Validation for every value that reaches a command line (docs/PLAN.md §8.2).

use crate::CoreError;

fn invalid(field: &'static str, value: &str) -> CoreError {
    CoreError::Invalid {
        field,
        value: value.to_owned(),
    }
}

/// `^i-[0-9a-f]{8,17}$`
pub fn instance_id(s: &str) -> Result<&str, CoreError> {
    let ok = s.strip_prefix("i-").is_some_and(|hex| {
        (8..=17).contains(&hex.len()) && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    });
    if ok { Ok(s) } else { Err(invalid("instance id", s)) }
}

/// `^[a-z]{2}(-[a-z]+)+-\d$`, e.g. `us-east-1`, `us-gov-west-1`.
pub fn region(s: &str) -> Result<&str, CoreError> {
    let parts: Vec<&str> = s.split('-').collect();
    let ok = parts.len() >= 3
        && parts[0].len() == 2
        && parts[..parts.len() - 1]
            .iter()
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_lowercase()))
        && parts[parts.len() - 1].len() == 1
        && parts[parts.len() - 1].bytes().all(|b| b.is_ascii_digit());
    if ok { Ok(s) } else { Err(invalid("region", s)) }
}

/// Syntax check only. Callers must also check the alias exists in the parsed SSH config.
pub fn ssh_alias(s: &str) -> Result<&str, CoreError> {
    let ok = !s.is_empty()
        && !s.starts_with('-')
        && !s
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || matches!(c, '*' | '?' | '!'));
    if ok { Ok(s) } else { Err(invalid("ssh alias", s)) }
}

/// 1–65535.
pub fn port(p: u32) -> Result<u16, CoreError> {
    u16::try_from(p)
        .ok()
        .filter(|&p| p != 0)
        .ok_or_else(|| invalid("port", &p.to_string()))
}

/// `aws:<12 digits>:<region>:<instance-id>`, `ssh:<alias>` or `manual:<uuid>`.
pub fn host_id(s: &str) -> Result<&str, CoreError> {
    let ok = match s.split_once(':') {
        Some(("aws", rest)) => {
            let p: Vec<&str> = rest.split(':').collect();
            p.len() == 3
                && p[0].len() == 12
                && p[0].bytes().all(|b| b.is_ascii_digit())
                && region(p[1]).is_ok()
                && instance_id(p[2]).is_ok()
        }
        Some(("ssh", alias)) => ssh_alias(alias).is_ok(),
        Some(("manual", id)) => {
            let groups: Vec<&str> = id.split('-').collect();
            groups.iter().map(|g| g.len()).eq([8, 4, 4, 4, 12])
                && groups.iter().all(|g| g.bytes().all(|b| b.is_ascii_hexdigit()))
        }
        _ => false,
    };
    if ok { Ok(s) } else { Err(invalid("host id", s)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instance_ids() {
        assert!(instance_id("i-0123abcd").is_ok());
        assert!(instance_id("i-0123456789abcdef0").is_ok());
        for bad in [
            "i-0123abc",
            "i-0123456789abcdef01",
            "i-0123ABCD",
            "0123abcd",
            "i-0123abcd;ls",
            "",
        ] {
            assert!(instance_id(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn regions() {
        for ok in ["us-east-1", "ap-southeast-1", "us-gov-west-1"] {
            assert!(region(ok).is_ok(), "{ok}");
        }
        for bad in [
            "us-east",
            "useast-1",
            "us-east-12",
            "US-east-1",
            "us--east-1",
            "us-east-1\n",
        ] {
            assert!(region(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn ssh_aliases() {
        assert!(ssh_alias("prod-db").is_ok());
        for bad in ["", "-oProxyCommand=evil", "a b", "a\nb", "web-*", "!x"] {
            assert!(ssh_alias(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn ports() {
        assert_eq!(port(5433), Ok(5433));
        assert!(port(0).is_err());
        assert!(port(65536).is_err());
    }

    #[test]
    fn host_ids() {
        for ok in [
            "aws:123456789012:us-east-1:i-0123abcd",
            "ssh:prod-db",
            "manual:3f2504e0-4f89-11d3-9a0c-0305e82c3301",
        ] {
            assert!(host_id(ok).is_ok(), "{ok}");
        }
        for bad in [
            "",
            "aws:12345678901:us-east-1:i-0123abcd",
            "aws:123456789012:us-east-1:i-0123abcd:x",
            "aws:123456789012:us-east-1",
            "ssh:",
            "ssh:-oProxyCommand=x",
            "ssh:a b",
            "manual:3f2504e0-4f89-11d3-9a0c-0305e82c330",
            "manual:3f2504e0-4f89-11d3-9a0c-0305e82c330z",
            "local:x",
        ] {
            assert!(host_id(bad).is_err(), "{bad:?}");
        }
    }
}
