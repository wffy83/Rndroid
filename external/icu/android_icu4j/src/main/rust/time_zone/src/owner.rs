// Copyright (C) 2016 and later Unicode, Inc.
// License & terms of use: http://www.unicode.org/copyright.html
//! TimeZone.getOffset(long, boolean, int[]) remains in its original base owner.
#![allow(missing_docs)]
mod factory;
#[cfg(native_icu_date_core)]
pub use factory::{QueryTimeZone, LookupError};
use native_icu_time_zone_abi::FieldsOffset;
pub use native_icu_time_zone_default_owner::{native_icu_timezone_set_default,
    native_icu_timezone_default_cached};
use std::ffi::c_void;
#[no_mangle]
pub unsafe extern "C" fn native_icu_timezone_base_offsets(
    zone: *const c_void,
    raw: i32,
    mut date: i64,
    local: bool,
    fields_offset: FieldsOffset,
    offsets: *mut i32,
) -> i32 {
    *offsets = raw;
    if !local {
        date = date.wrapping_add(i64::from(raw));
    }
    for pass in 0..2 {
        let mut fields = [0i32; 6];
        native_icu_grego_abi::native_icu_grego_time_fields(date, fields.as_mut_ptr());
        let mut total = 0;
        let error = fields_offset(zone, fields.as_ptr(), &mut total);
        if error != 0 {
            return error;
        }
        let dst = total.wrapping_sub(raw);
        *offsets.add(1) = dst;
        if pass != 0 || !local || dst == 0 {
            break;
        }
        date = date.wrapping_sub(i64::from(dst));
    }
    0
}
