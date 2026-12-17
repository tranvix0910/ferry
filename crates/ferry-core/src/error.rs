/// Error kinds returned to shells. Shells own the user-facing copy (docs/PLAN.md §7).
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum CoreError {
    #[error("invalid {field}: {value:?}")]
    Invalid { field: &'static str, value: String },
}
