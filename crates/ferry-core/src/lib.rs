//! Ferry core. All app logic lives here; UI shells call it through `ferry-ffi`.
#![forbid(unsafe_code)]

pub mod error;
pub mod icons;
pub mod logging;
pub mod validate;

pub use error::CoreError;
