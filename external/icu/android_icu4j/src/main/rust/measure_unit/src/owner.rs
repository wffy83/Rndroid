// Copyright (C) 2016 and later: Unicode, Inc. and others.
// License & terms of use: http://www.unicode.org/copyright.html
//! The original MeasureUnit class monitor, type map and addUnit currency factory.
//! No unit constant initialization or unused populateCache/registry expansion.
#![allow(missing_docs)]
use native_icu_currency_abi as currency;
use once_cell::sync::Lazy;
use parking_lot::ReentrantMutex;
use std::{cell::RefCell, collections::HashMap, ffi::c_void, ptr};
struct Unit(*const c_void);
// Entries own a process-lifetime Currency reference, as in the original static map.
// Currency objects are immutable; all access to the map uses the class monitor.
unsafe impl Send for Unit {}
type Units = HashMap<Vec<u16>, Unit>;
static CACHE: Lazy<ReentrantMutex<RefCell<HashMap<Vec<u16>, Units>>>> =
    Lazy::new(|| ReentrantMutex::new(RefCell::new(HashMap::new())));
#[no_mangle]
pub unsafe extern "C" fn native_icu_measure_unit_currency(
    code: *const u16,
    length: usize,
    error: *mut i32,
) -> *const c_void {
    *error = 0;
    let code = std::slice::from_raw_parts(code, length);
    let kind: Vec<u16> = "currency".encode_utf16().collect();
    let monitor = CACHE.lock();
    {
        let mut cache = monitor.borrow_mut();
        if !cache.contains_key(&kind) {
            if cache.try_reserve(1).is_err() {
                *error = 1;
                return ptr::null();
            }
            cache.insert(kind.clone(), HashMap::new());
        }
        if let Some(unit) = cache[&kind].get(code) {
            currency::native_icu_currency_retain(unit.0);
            return unit.0;
        }
    }
    // Original factory runs under MeasureUnit.class, with no Rust map borrow
    // across the C call. Currency construction remains in the Currency owner.
    let unit = currency::native_icu_currency_construct(code.as_ptr(), code.len(), error);
    if unit.is_null() {
        return unit;
    }
    let mut key = Vec::new();
    if key.try_reserve(code.len()).is_err() {
        currency::native_icu_currency_release(unit);
        *error = 1;
        return ptr::null();
    }
    key.extend_from_slice(code);
    let mut cache = monitor.borrow_mut();
    let units = cache.get_mut(&kind).unwrap();
    if units.try_reserve(1).is_err() {
        currency::native_icu_currency_release(unit);
        *error = 1;
        return ptr::null();
    }
    units.insert(key, Unit(unit));
    currency::native_icu_currency_retain(unit);
    unit
}
