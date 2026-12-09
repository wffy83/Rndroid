// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android database cursor owners in the original Framework artifact.

#[cfg(not(native_framework_libcore))]
extern crate self as native_database_cursor;
#[cfg(not(native_framework_libcore))]
extern crate native_bundle_object;
#[cfg(not(native_framework_libcore))]
extern crate native_framework_binder_dispatch_owner;
#[cfg(not(native_framework_libcore))]
extern crate native_parcel_owner;
#[cfg(not(native_framework_libcore))]
extern crate native_uri;

pub mod contract;
pub mod abstract_cursor;
mod failure;
mod fill;
pub mod protocol;
pub mod bulk;
mod sdk_owner;
mod foreign_cursor;
mod matrix_cursor;
pub use matrix_cursor::new_matrix_cursor;
pub use sdk_owner::{sdk_reference, from_sdk_reference, failed as sdk_failure};
pub use failure::{closed_window, index as cursor_index_failure, window_allocation};
