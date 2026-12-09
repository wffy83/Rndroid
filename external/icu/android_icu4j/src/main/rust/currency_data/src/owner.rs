// Copyright (C) 2016 and later: Unicode, Inc. and others.
// License & terms of use: http://www.unicode.org/copyright.html
//! CurrencyData spacing state, including the original mutable shared DEFAULT arrays.
#![allow(missing_docs)]
use native_icu_currency_data_abi::Text;
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use std::{
    ffi::c_void,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
type Row = Mutex<[Option<Arc<Vec<u16>>>; 3]>;
struct Spacing {
    rows: [Arc<Row>; 2],
    present: [AtomicBool; 2],
}
fn new(defaults: bool) -> Arc<Spacing> {
    Arc::new(Spacing {
        rows: std::array::from_fn(|_| {
            Arc::new(Mutex::new(std::array::from_fn(|i| {
                if defaults {
                    Some(Arc::new(
                        ["[:letter:]", "[:digit:]", " "][i].encode_utf16().collect(),
                    ))
                } else {
                    None
                }
            })))
        }),
        // The Java varargs constructor does not set either presence flag.
        present: std::array::from_fn(|_| AtomicBool::new(false)),
    })
}
static DEFAULT: Lazy<Arc<Spacing>> = Lazy::new(|| new(true));
#[no_mangle]
pub extern "C" fn native_icu_currency_spacing_create() -> *const c_void {
    Arc::into_raw(new(false)).cast()
}
#[no_mangle]
pub extern "C" fn native_icu_currency_spacing_default() -> *const c_void {
    Arc::into_raw(DEFAULT.clone()).cast()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_spacing_retain(info: *const c_void) {
    Arc::increment_strong_count(info.cast::<Spacing>());
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_spacing_release(info: *const c_void) {
    drop(Arc::from_raw(info.cast::<Spacing>()));
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_spacing_mark(info: *const c_void, side: usize) {
    (*info.cast::<Spacing>()).present[side].store(true, Ordering::Relaxed);
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_spacing_present(
    info: *const c_void,
    side: usize,
) -> bool {
    (*info.cast::<Spacing>()).present[side].load(Ordering::Relaxed)
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_spacing_row(
    info: *const c_void,
    side: usize,
) -> *const c_void {
    Arc::into_raw((*info.cast::<Spacing>()).rows[side].clone()).cast()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_spacing_row_clone(
    row: *const c_void,
) -> *const c_void {
    let cells = (*row.cast::<Row>()).lock().clone();
    Arc::into_raw(Arc::new(Mutex::new(cells))).cast()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_spacing_row_retain(row: *const c_void) {
    Arc::increment_strong_count(row.cast::<Row>());
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_spacing_row_release(row: *const c_void) {
    drop(Arc::from_raw(row.cast::<Row>()));
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_spacing_get(
    row: *const c_void,
    pattern: usize,
    context: *mut c_void,
    receive: Text,
) -> bool {
    let value = (*row.cast::<Row>()).lock()[pattern].clone();
    if let Some(value) = value {
        receive(context, value.as_ptr(), value.len());
        true
    } else {
        false
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_spacing_set(
    row: *const c_void,
    pattern: usize,
    text: *const u16,
    length: usize,
    only_if_null: bool,
) -> i32 {
    let mut row = (*row.cast::<Row>()).lock();
    if only_if_null && row[pattern].is_some() {
        return 0;
    }
    let value = if text.is_null() {
        None
    } else {
        let mut value = Vec::new();
        if value.try_reserve(length).is_err() {
            return 1;
        }
        value.extend_from_slice(std::slice::from_raw_parts(text, length));
        Some(Arc::new(value))
    };
    row[pattern] = value;
    0
}
