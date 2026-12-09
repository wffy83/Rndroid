// Copyright (C) 2026 Unicode, Inc. and others.
// SPDX-License-Identifier: Unicode-DFS-2016
//! Pure constructor completion for the original shared android.icu formatter.
use native_application_abi::SharedReference;
use native_throwable_print_abi::BorrowedException;
use std::ffi::c_void;
/// Transfers one original formatter or one original construction-error lease.
#[repr(C)]
pub struct Outcome {
    /// Constructor-issued formatter; null only on failure.
    pub object: *const c_void,
    /// Original allocation's final release, resident in I18n.
    pub release: unsafe extern "C" fn(*const c_void),
    /// Original error and code, retained independently until the consumer drops it.
    pub failure: SharedReference,
    /// Same owning failure's explicit readout; unavailable remains unavailable.
    pub readout: BorrowedException,
    /// Original native diagnostic, never used to guess a Throwable class.
    pub code: i32,
}
