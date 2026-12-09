// Copyright (C) 2016 and later: Unicode, Inc. and others.
// License & terms of use: http://www.unicode.org/copyright.html
//! Currency owns the immutable ISO object; shared interning stays in MeasureUnit.
//! Locale selection retains its own region cache and the original metadata/provider calls.
#![allow(missing_docs)]
use native_icu_currency_abi::{Failure, Span, Text, View};
use native_icu_currency_display_info_abi as display;
use native_icu_currency_meta_info_abi as meta;
use native_icu_measure_unit_abi as measure;
use native_icu_ulocale_abi as locale;
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use std::{collections::HashMap, sync::Weak};
use std::{ffi::c_void, mem::MaybeUninit, ptr, sync::Arc};
struct Currency {
    code: Vec<u16>,
}
enum RegionEntry {
    Null,
    Soft(Weak<Currency>),
}
static REGIONS: Lazy<Mutex<HashMap<Vec<u16>, RegionEntry>>> =
    Lazy::new(|| Mutex::new(HashMap::new()));
struct Outcome {
    currency: *const c_void,
    code: i32,
    message: Vec<u16>,
    source: *const c_void,
    formatting: *const c_void,
    nested: Vec<*mut c_void>,
    meta: Vec<*mut c_void>,
}
impl Outcome {
    unsafe fn code_factory(&mut self, code: &[u16]) {
        let mut result = Box::from_raw(
            native_icu_currency_for_code(code.as_ptr(), code.len()).cast::<Outcome>(),
        );
        self.currency = std::mem::replace(&mut result.currency, ptr::null());
        self.code = result.code;
        self.message = std::mem::take(&mut result.message);
    }
    unsafe fn region_list(&mut self, region: &[u16], tender: bool) -> Result<Option<Vec<u16>>, ()> {
        let result = meta::native_icu_currency_meta_region(region.as_ptr(), region.len(), tender);
        self.meta.push(result);
        let mut view = MaybeUninit::uninit();
        meta::native_icu_currency_meta_view(result, view.as_mut_ptr());
        if view.assume_init().code != 0 {
            self.code = 5;
            self.source = result;
            return Err(());
        }
        let mut first: Result<Option<Vec<u16>>, ()> = Ok(None);
        meta::native_icu_currency_meta_list(
            result,
            (&mut first as *mut Result<Option<Vec<u16>>, ()>).cast(),
            first_code,
        );
        if first.is_err() {
            self.code = 3;
        }
        first
    }
    unsafe fn for_locale(&mut self, name: &[u16]) {
        let mut keyword: Result<Vec<u16>, ()> = Ok(Vec::new());
        let key = [99, 117, 114, 114, 101, 110, 99, 121];
        let present = locale::native_icu_ulocale_keyword_value(
            name.as_ptr(),
            name.len(),
            key.as_ptr(),
            key.len(),
            (&mut keyword as *mut Result<Vec<u16>, ()>).cast(),
            collect_text,
        );
        let keyword = match keyword {
            Ok(v) => v,
            Err(()) => {
                self.code = 3;
                return;
            }
        };
        if present {
            self.code_factory(&keyword);
            return;
        }
        let mut region: Result<Vec<u16>, ()> = Ok(Vec::new());
        locale::native_icu_ulocale_currency_region(
            name.as_ptr(),
            name.len(),
            (&mut region as *mut Result<Vec<u16>, ()>).cast(),
            collect_text,
        );
        let region = match region {
            Ok(v) => v,
            Err(()) => {
                self.code = 3;
                return;
            }
        };
        {
            let cache = REGIONS.lock();
            match cache.get(&region) {
                Some(RegionEntry::Null) => return,
                Some(RegionEntry::Soft(value)) => {
                    if let Some(value) = value.upgrade() {
                        self.currency = Arc::into_raw(value).cast();
                        return;
                    }
                }
                None => (),
            }
        }
        let code = match self.region_list(&region, true) {
            Ok(Some(code)) => Some(code),
            Ok(None) => match self.region_list(&region, false) {
                Ok(code) => code,
                Err(()) => return,
            },
            Err(()) => return,
        };
        if let Some(code) = code {
            self.code_factory(&code);
            if self.code != 0 {
                return;
            }
        }
        let weak = if self.currency.is_null() {
            Weak::new()
        } else {
            let value = Arc::from_raw(self.currency.cast::<Currency>());
            let weak = Arc::downgrade(&value);
            let _ = Arc::into_raw(value);
            weak
        };
        let mut cache = REGIONS.lock();
        match cache.get_mut(&region) {
            Some(RegionEntry::Null) => {
                if !self.currency.is_null() {
                    native_icu_currency_release(std::mem::replace(&mut self.currency, ptr::null()));
                    self.code = 6;
                    self.message = "resetting a null value to a non-null value"
                        .encode_utf16()
                        .collect();
                }
            }
            Some(RegionEntry::Soft(value)) => {
                if let Some(winner) = value.upgrade() {
                    if !self.currency.is_null() {
                        native_icu_currency_release(self.currency);
                    }
                    self.currency = Arc::into_raw(winner).cast();
                } else {
                    *value = weak;
                }
            }
            None => {
                if cache.try_reserve(1).is_err() {
                    if !self.currency.is_null() {
                        native_icu_currency_release(std::mem::replace(
                            &mut self.currency,
                            ptr::null(),
                        ));
                    }
                    self.code = 3;
                    return;
                }
                cache.insert(
                    region,
                    if self.currency.is_null() {
                        RegionEntry::Null
                    } else {
                        RegionEntry::Soft(weak)
                    },
                );
            }
        }
    }
    fn new() -> Self {
        Self {
            currency: ptr::null(),
            code: 0,
            message: Vec::new(),
            source: ptr::null(),
            formatting: ptr::null(),
            nested: Vec::new(),
            meta: Vec::new(),
        }
    }
    unsafe fn own(&mut self, result: *mut c_void) -> bool {
        self.nested.push(result);
        if display_view(result).code != 0 {
            self.code = 4;
            self.source = result;
            false
        } else {
            true
        }
    }
    unsafe fn symbol(&mut self, currency: &Currency, locale: *const u16, length: usize) {
        // CurrencyDisplayNames.getInstance(locale) selects the same original
        // CurrencyData.provider with fallback=true, even if the caller holds an Info.
        let result = display::native_icu_currency_display_get(locale, length, true);
        if !self.own(result) {
            return;
        }
        let info = display::native_icu_currency_display_take_info(result);
        let formatted = display::native_icu_currency_display_formatting(
            info,
            currency.code.as_ptr(),
            currency.code.len(),
        );
        if self.own(formatted) {
            self.formatting = formatted;
        }
        self.nested
            .push(display::native_icu_currency_display_release(info));
    }
}
unsafe fn display_view(result: *const c_void) -> display::View {
    let mut value = MaybeUninit::uninit();
    display::native_icu_currency_display_view(result, value.as_mut_ptr());
    value.assume_init()
}
unsafe extern "C" fn collect_text(c: *mut c_void, p: *const u16, length: usize) {
    let out = &mut *c.cast::<Result<Vec<u16>, ()>>();
    if let Ok(out) = out {
        if out.try_reserve(length).is_err() {
            *c.cast::<Result<Vec<u16>, ()>>() = Err(());
        } else {
            out.extend_from_slice(std::slice::from_raw_parts(p, length));
        }
    }
}
unsafe extern "C" fn first_code(
    c: *mut c_void,
    index: usize,
    _count: usize,
    p: *const u16,
    length: usize,
) {
    if index != 0 {
        return;
    }
    let mut value: Result<Vec<u16>, ()> = Ok(Vec::new());
    collect_text((&mut value as *mut Result<Vec<u16>, ()>).cast(), p, length);
    *c.cast::<Result<Option<Vec<u16>>, ()>>() = value.map(Some);
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_for_locale(
    name: *const u16,
    length: usize,
) -> *mut c_void {
    let mut out = Outcome::new();
    out.for_locale(std::slice::from_raw_parts(name, length));
    Box::into_raw(Box::new(out)).cast()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_construct(
    code: *const u16,
    length: usize,
    error: *mut i32,
) -> *const c_void {
    *error = 0;
    let mut value = Vec::new();
    if value.try_reserve(length).is_err() {
        *error = 1;
        return ptr::null();
    }
    value.extend_from_slice(std::slice::from_raw_parts(code, length));
    Arc::into_raw(Arc::new(Currency { code: value })).cast()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_for_code(
    code: *const u16,
    length: usize,
) -> *mut c_void {
    let mut result = Outcome::new();
    if code.is_null() {
        result.code = 1;
        result.message = "The input currency code is null.".encode_utf16().collect();
    } else {
        let code = std::slice::from_raw_parts(code, length);
        if code.len() != 3
            || !code
                .iter()
                .all(|c| (65..=90).contains(c) || (97..=122).contains(c))
        {
            result.code = 2;
            result.message = "The input currency code is not 3-letter alphabetic code."
                .encode_utf16()
                .collect();
        } else {
            // The prior ASCII validation makes Locale.ENGLISH uppercase exactly this map.
            let upper: [u16; 3] =
                std::array::from_fn(|i| if code[i] >= 97 { code[i] - 32 } else { code[i] });
            let mut error = 0;
            result.currency =
                measure::native_icu_measure_unit_currency(upper.as_ptr(), upper.len(), &mut error);
            if error != 0 {
                result.code = 3;
            }
        }
    }
    Box::into_raw(Box::new(result)).cast()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_symbol(
    currency: *const c_void,
    locale: *const u16,
    length: usize,
) -> *mut c_void {
    let mut result = Outcome::new();
    result.symbol(&*currency.cast::<Currency>(), locale, length);
    Box::into_raw(Box::new(result)).cast()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_view(result: *const c_void, view: *mut View) {
    let result = &*result.cast::<Outcome>();
    let span = |s: &[u16]| Span {
        data: s.as_ptr(),
        length: s.len(),
    };
    let mut value = View {
        code: result.code,
        message: span(&result.message),
        source: result.source,
        currency: result.currency,
        iso: span(&[]),
        symbol_is_null: true,
        symbol: span(&[]),
    };
    if !result.currency.is_null() {
        value.iso = span(&(*result.currency.cast::<Currency>()).code);
    }
    if !result.formatting.is_null() {
        let display = display_view(result.formatting);
        value.symbol_is_null = display.symbol_is_null;
        value.symbol = display.symbol;
    }
    *view = value;
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_take(result: *mut c_void) -> *const c_void {
    std::mem::replace(&mut (*result.cast::<Outcome>()).currency, ptr::null())
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_retain(currency: *const c_void) {
    Arc::increment_strong_count(currency.cast::<Currency>());
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_release(currency: *const c_void) {
    drop(Arc::from_raw(currency.cast::<Currency>()));
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_code(
    currency: *const c_void,
    context: *mut c_void,
    receive: Text,
) {
    let code = &(*currency.cast::<Currency>()).code;
    receive(context, code.as_ptr(), code.len());
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_take_error(result: *mut c_void) -> *mut c_void {
    let result = &*result.cast::<Outcome>();
    if result.code == 5 {
        meta::native_icu_currency_meta_take_error(result.source as *mut c_void)
    } else if result.source.is_null() {
        ptr::null_mut()
    } else {
        display::native_icu_currency_display_take_error(result.source as *mut c_void)
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_cleanup_next(
    result: *mut c_void,
    failure: *mut Failure,
) -> bool {
    (*result.cast::<Outcome>())
        .nested
        .iter()
        .any(|p| display::native_icu_currency_display_cleanup_next(*p, failure))
        || (*result.cast::<Outcome>())
            .meta
            .iter()
            .any(|p| meta::native_icu_currency_meta_cleanup_next(*p, failure))
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_drained(result: *const c_void) -> bool {
    let result = &*result.cast::<Outcome>();
    result.currency.is_null()
        && result
            .meta
            .iter()
            .all(|p| meta::native_icu_currency_meta_drained(*p))
        && result
            .nested
            .iter()
            .all(|p| display::native_icu_currency_display_drained(*p))
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_result_release(result: *mut c_void) -> bool {
    if !native_icu_currency_drained(result) {
        return false;
    }
    let result = Box::from_raw(result.cast::<Outcome>());
    for p in result.nested {
        assert!(display::native_icu_currency_display_result_release(p));
    }
    for p in result.meta {
        assert!(meta::native_icu_currency_meta_result_release(p));
    }
    true
}
