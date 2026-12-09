// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! UResource.Value's shared value conversion, called on a borrowed original ReaderValue.
#![allow(missing_docs)]
pub use native_icu_resource_reader_abi::{Query, ResourceValue, Text};
use std::ffi::c_void;
extern "C" {
    /// Original Value.toString, not getString: scalar/vector formatting and diagnostic
    /// labels for other resource kinds are preserved; does not resolve item aliases.
    pub fn native_icu_resource_value_to_string(
        value: ResourceValue,
        context: *mut c_void,
        receive: Text,
    ) -> Query;
}
