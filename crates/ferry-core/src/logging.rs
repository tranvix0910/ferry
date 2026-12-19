//! `tracing` setup with secret redaction (docs/PLAN.md §8.5).
//!
//! Fields named in [`SECRET_FIELDS`] are masked by the field formatter, so they never reach
//! any sink. Never pass secrets in the message text itself: only named fields are redacted.

use std::fmt;
use std::path::Path;

use tracing::field::Field;
use tracing_subscriber::field::MakeExt;
use tracing_subscriber::fmt::format::{Writer, debug_fn};

/// Field names whose values are masked.
pub const SECRET_FIELDS: &[&str] = &[
    "token",
    "token_value",
    "session_token",
    "secret_access_key",
    "access_key_id",
];

/// Masks a secret, keeping the last 4 chars only when the value is long enough
/// that they do not give most of it away.
pub fn mask(value: &str) -> String {
    let chars: Vec<char> = value.chars().collect();
    if chars.len() < 12 {
        return "****".into();
    }
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("****{tail}")
}

fn write_field(w: &mut Writer<'_>, field: &Field, value: &dyn fmt::Debug) -> fmt::Result {
    let name = field.name();
    if SECRET_FIELDS.contains(&name) {
        let raw = format!("{value:?}");
        write!(w, "{name}={}", mask(raw.trim_matches('"')))
    } else if name == "message" {
        write!(w, "{value:?}")
    } else {
        write!(w, "{name}={value:?}")
    }
}

/// Field formatter that redacts [`SECRET_FIELDS`].
pub fn redacting_fields() -> impl for<'w> tracing_subscriber::fmt::FormatFields<'w> + Send + Sync + 'static {
    debug_fn(write_field).delimited(" ")
}

/// Installs the global subscriber. With `log_dir`, writes daily files kept for 7 days
/// (Windows: `%LOCALAPPDATA%\Ferry\logs`); without it, writes to stderr.
/// shortcut: no os_log sink on macOS yet, add tracing-oslog once it can share this redaction.
pub fn init(log_dir: Option<&Path>) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let builder = tracing_subscriber::fmt()
        .fmt_fields(redacting_fields())
        .with_max_level(tracing::Level::INFO);
    match log_dir {
        Some(dir) => {
            let files = tracing_appender::rolling::Builder::new()
                .rotation(tracing_appender::rolling::Rotation::DAILY)
                .filename_prefix("ferry")
                .filename_suffix("log")
                .max_log_files(7)
                .build(dir)?;
            builder.with_ansi(false).with_writer(files).try_init()
        }
        None => builder.with_writer(std::io::stderr).try_init(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[test]
    fn mask_keeps_tail_only_for_long_values() {
        assert_eq!(mask("AKIAABCDEFGH1234"), "****1234");
        assert_eq!(mask("short"), "****");
    }

    #[test]
    fn secret_fields_never_reach_output() {
        let buf = Arc::new(Mutex::new(Vec::<u8>::new()));
        let sink = buf.clone();
        let subscriber = tracing_subscriber::fmt()
            .fmt_fields(redacting_fields())
            .with_ansi(false)
            .with_writer(move || Sink(sink.clone()))
            .finish();
        tracing::subscriber::with_default(subscriber, || {
            tracing::info!(
                token = "tok-SECRET-abcd",
                token_value = "tv-SECRET-efgh",
                session_token = "st-SECRET-ijkl",
                secret_access_key = "sk-SECRET-mnop",
                access_key_id = "AKIASECRET1234",
                profile = "default",
                "connecting"
            );
            let span = tracing::info_span!("start", session_token = "span-SECRET-qrst");
            span.in_scope(|| tracing::info!("inside"));
        });
        let out = String::from_utf8(buf.lock().unwrap().clone()).unwrap();
        assert!(!out.contains("SECRET"), "secret leaked: {out}");
        assert!(out.contains("access_key_id=****1234"), "{out}");
        assert!(out.contains("profile=\"default\""), "{out}");
        assert!(out.contains("connecting"), "{out}");
    }

    struct Sink(Arc<Mutex<Vec<u8>>>);
    impl std::io::Write for Sink {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
}
