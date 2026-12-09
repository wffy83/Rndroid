// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! MeasureUnit.internalGetInstance's currency branch and original shared addUnit cache.
#![allow(missing_docs)]
use std::ffi::c_void;
extern "C" {
    /// The actual CURRENCY_FACTORY path; skips non-currency UnicodeSet validation.
    /// Returns one owned Currency reference; null with code=1 means allocation failure.
    /// This is not a second currency cache owned by the caller.
    pub fn native_icu_measure_unit_currency(
        code: *const u16,
        length: usize,
        error: *mut i32,
    ) -> *const c_void;
}
