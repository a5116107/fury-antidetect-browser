// SPDX-License-Identifier: AGPL-3.0-or-later
//! Persistent Android devices. The host owns routes; the isolated node owns ADB.
pub mod model;
mod supervisor;
pub mod wire;
#[cfg(any(target_os = "linux", test))]
mod input;
pub use supervisor::{coded, Hub};
#[cfg(target_os = "linux")]
pub mod worker;
