//! FFI surface for the native shells. See docs/PLAN.md §4.9.

use std::sync::Arc;
use std::time::Duration;

use ferry_core::CoreError;

uniffi::setup_scaffolding!();

/// Events pushed from the core to the shell. Delivered on Rust threads.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum CoreEvent {
    HostsChanged,
    Error { kind: String },
}

#[uniffi::export(with_foreign)]
pub trait EventListener: Send + Sync {
    fn on_event(&self, event: CoreEvent);
}

/// Error kinds for shells; each shell owns the user-facing copy.
#[derive(Debug, thiserror::Error, PartialEq, Eq, uniffi::Error)]
pub enum FfiError {
    #[error("invalid {field}: {value:?}")]
    Invalid { field: String, value: String },
}

impl From<CoreError> for FfiError {
    fn from(e: CoreError) -> Self {
        match e {
            CoreError::Invalid { field, value } => FfiError::Invalid {
                field: field.to_owned(),
                value,
            },
        }
    }
}

#[derive(uniffi::Object)]
pub struct FerryCore {
    listener: Arc<dyn EventListener>,
}

#[uniffi::export(async_runtime = "tokio")]
impl FerryCore {
    #[uniffi::constructor]
    pub fn new(listener: Arc<dyn EventListener>) -> Arc<Self> {
        Arc::new(Self { listener })
    }

    /// Spike: greets `name`, fires one `HostsChanged` event. Rejects empty names.
    pub fn hello(&self, name: String) -> Result<String, FfiError> {
        if name.is_empty() {
            return Err(CoreError::Invalid {
                field: "name",
                value: name,
            }
            .into());
        }
        self.listener.on_event(CoreEvent::HostsChanged);
        Ok(format!("Hello, {name}!"))
    }

    /// Spike: proves async across the FFI on the tokio runtime.
    pub async fn ping(&self, delay_ms: u64) -> String {
        tokio::time::sleep(Duration::from_millis(delay_ms)).await;
        format!("pong after {delay_ms} ms")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Recorder(Mutex<Vec<CoreEvent>>);
    impl EventListener for Recorder {
        fn on_event(&self, event: CoreEvent) {
            self.0.lock().unwrap().push(event);
        }
    }

    #[tokio::test]
    async fn hello_ping_and_callback() {
        let rec = Arc::new(Recorder::default());
        let core = FerryCore::new(rec.clone());
        assert_eq!(core.hello("Ferry".into()).unwrap(), "Hello, Ferry!");
        assert_eq!(*rec.0.lock().unwrap(), vec![CoreEvent::HostsChanged]);
        assert!(matches!(core.hello(String::new()), Err(FfiError::Invalid { .. })));
        assert_eq!(core.ping(1).await, "pong after 1 ms");
    }
}
