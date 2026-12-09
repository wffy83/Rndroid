// Copyright (C) 2003-2014 IBM; 2016 and later Unicode, Inc.
// License & terms of use: http://www.unicode.org/copyright.html
//! Original ICU Grego operations shared by time-zone owners.
#![allow(missing_docs)]
const LENGTH: [i32; 24] = [
    31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31, 31, 29, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31,
];
const BEFORE: [i32; 24] = [
    0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334, 0, 31, 60, 91, 121, 152, 182, 213, 244,
    274, 305, 335,
];
fn leap(year: i32) -> bool {
    year & 3 == 0 && (year % 100 != 0 || year % 400 == 0)
}
#[no_mangle]
pub extern "C" fn native_icu_grego_month_length(year: i32, month: i32) -> i32 {
    LENGTH[(month + if leap(year) { 12 } else { 0 }) as usize]
}
#[no_mangle]
pub extern "C" fn native_icu_grego_fields_day(year: i32, month: i32, dom: i32) -> i64 {
    let y = year.wrapping_sub(1);
    i64::from(365i32.wrapping_mul(y))
        + i64::from(y).div_euclid(4)
        + 1721423
        + i64::from(y).div_euclid(400)
        - i64::from(y).div_euclid(100)
        + 2
        + i64::from(BEFORE[(month + if leap(year) { 12 } else { 0 }) as usize])
        + i64::from(dom)
        - 2440588
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_grego_time_fields(time: i64, output: *mut i32) {
    let day = time.div_euclid(86400000) + 719162;
    let n400 = day.div_euclid(146097);
    let rem = day.rem_euclid(146097);
    let n100 = rem / 36524;
    let rem = rem % 36524;
    let n4 = rem / 1461;
    let rem = rem % 1461;
    let n1 = rem / 365;
    let mut doy = (rem % 365) as i32;
    let mut year = (400 * n400 + 100 * n100 + 4 * n4 + n1) as i32;
    if n100 == 4 || n1 == 4 {
        doy = 365;
    } else {
        year = year.wrapping_add(1);
    }
    let is_leap = leap(year);
    let correction = if doy >= if is_leap { 60 } else { 59 } {
        if is_leap {
            1
        } else {
            2
        }
    } else {
        0
    };
    let month = (12 * (doy + correction) + 6) / 367;
    let dom = doy - BEFORE[(month + if is_leap { 12 } else { 0 }) as usize] + 1;
    let mut dow = ((day + 2) % 7) as i32;
    if dow < 1 {
        dow += 7;
    }
    let fields = [
        year,
        month,
        dom,
        dow,
        doy + 1,
        time.rem_euclid(86400000) as i32,
    ];
    std::ptr::copy_nonoverlapping(fields.as_ptr(), output, 6);
}
