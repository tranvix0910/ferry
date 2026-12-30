//! Ferry core. All app logic lives here; UI shells call it through `ferry-ffi`.
#![forbid(unsafe_code)]

pub mod aws;
pub mod config;
pub mod connect;
pub mod error;
pub mod export;
pub mod icons;
pub mod inventory;
pub mod library;
pub mod logging;
pub mod messages;
pub mod model;
pub mod sftp;
pub mod store;
pub mod tunnel;
pub mod validate;

pub use error::CoreError;
