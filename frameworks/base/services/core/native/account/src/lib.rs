// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native Android 14 Account authority.

#![allow(missing_docs)]

#[cfg(not(native_services_image))]
extern crate self as native_account_state;

pub mod authenticator;
pub mod backup;
pub mod crypto;
pub mod database;
pub mod model;
pub mod runtime;
pub mod service;
pub mod token_cache;

pub use authenticator::*;
#[cfg(not(native_services_image))]
pub use backup::*;
#[cfg(not(native_services_image))]
pub use crypto::*;
pub use database::*;
pub use model::*;
#[cfg(not(native_services_image))]
pub use runtime::*;
pub use service::*;
#[cfg(not(native_services_image))]
pub use token_cache::*;
