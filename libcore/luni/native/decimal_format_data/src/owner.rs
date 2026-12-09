// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DecimalFormatData constructor/getInstance: original order and strong tag-keyed cache.
#![allow(missing_docs)]

#[cfg(not(native_core_libart_image))]
extern crate self as native_decimal_format_data;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_decimal_format_data_abi::{Failure, Span, View};
use native_icu_decimal_format_symbols_abi as symbols;
use native_icu_number_format_abi as format;
use native_icu_numbering_system_abi as numbering;
use native_icu_ulocale_abi as ulocale;
use native_locale_client::LocaleValue;
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use std::{collections::HashMap, ffi::c_void, mem::MaybeUninit, ptr, sync::Arc};

struct Data { characters: [u16; 4], strings: [Vec<u16>; 11] }
static CACHE: Lazy<Mutex<HashMap<String, Arc<Data>>>> = Lazy::new(|| Mutex::new(HashMap::new()));
struct Error { code: i32, detail: i32, source: *const c_void }
fn error(code: i32, detail: i32, source: *const c_void) -> Error { Error { code, detail, source } }
fn allocation() -> Error { error(9, 0, ptr::null()) }
// Retain each original result until its error/cleanup references have been consumed.
enum Original { Locale(*mut c_void), Symbols(*mut c_void), Numbering(*mut c_void),
    Localized(*mut c_void), Format(*mut c_void) }
impl Original {
    unsafe fn cleanup(&self, f: *mut Failure) -> bool {
        match *self {
            Self::Locale(p) => ulocale::native_icu_ulocale_cleanup_next(p, f),
            Self::Symbols(p) => symbols::native_icu_decimal_symbols_cleanup_next(p, f),
            Self::Numbering(p) => numbering::native_icu_numbering_cleanup_next(p, f),
            Self::Localized(p) => symbols::native_icu_decimal_symbols_data_cleanup_next(p, f),
            Self::Format(p) => format::native_icu_number_format_instance_cleanup_next(p, f),
        }
    }
    unsafe fn drained(&self) -> bool {
        match *self {
            Self::Locale(p) => ulocale::native_icu_ulocale_result_drained(p),
            Self::Symbols(p) => symbols::native_icu_decimal_symbols_result_drained(p),
            Self::Numbering(p) => numbering::native_icu_numbering_result_drained(p),
            Self::Localized(p) => symbols::native_icu_decimal_symbols_data_drained(p),
            Self::Format(p) => format::native_icu_number_format_instance_drained(p),
        }
    }
    unsafe fn release(&self) -> bool {
        match *self {
            Self::Locale(p) => ulocale::native_icu_ulocale_result_release(p),
            Self::Symbols(p) => symbols::native_icu_decimal_symbols_result_release(p),
            Self::Numbering(p) => numbering::native_icu_numbering_result_release(p),
            Self::Localized(p) => symbols::native_icu_decimal_symbols_data_release(p),
            Self::Format(p) => format::native_icu_number_format_instance_release(p),
        }
    }
}
struct Outcome { data: Option<Arc<Data>>, error: Option<Error>, originals: Vec<Original>,
    #[cfg(native_icu_date_core)] original: MaybeUninit<native_block_guard_abi::Failure>,
    #[cfg(native_icu_date_core)] has_original: bool,
    #[cfg(native_icu_date_core)] transferred: bool,
}
/// A failed same-owner lookup retains the original Throwable, when supplied by
/// its real producer. Native protocol failures retain their actual diagnostics.
#[cfg(native_icu_date_core)]
pub struct LookupError { code: i32, detail: i32, original: Option<native_block_guard_abi::Failure>, cleanup: Option<Failure> }
#[cfg(native_icu_date_core)]
impl LookupError {
    /// Transfers the one original exception; no reclassification or recreation.
    pub fn take_original_failure(&mut self) -> Option<native_block_guard_abi::Failure> { self.original.take() }
    /// Transfers an original legacy cleanup completion, retaining its distinct
    /// Thread failure representation instead of inventing Throwable readout.
    pub fn take_cleanup_failure(&mut self) -> Option<Failure> { self.cleanup.take() }
}
#[cfg(native_icu_date_core)]
impl std::fmt::Debug for LookupError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "DecimalFormatData lookup {}/{}", self.code, self.detail)
    }
}
#[cfg(native_icu_date_core)]
impl std::fmt::Display for LookupError { fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { std::fmt::Debug::fmt(self, out) } }
#[cfg(native_icu_date_core)]
impl std::error::Error for LookupError {}
#[cfg(native_icu_date_core)]
unsafe impl Send for LookupError {}
#[cfg(native_icu_date_core)]
unsafe impl Sync for LookupError {}
#[cfg(native_icu_date_core)]
impl Drop for LookupError { fn drop(&mut self) {
    if let Some(failure) = self.original.take() { if let Some(destroy) = failure.destroy { unsafe { destroy(failure.payload); } } }
    if let Some(failure) = self.cleanup.take() { if let Some(destroy) = failure.destroy { unsafe { destroy(failure.payload); } } }
} }

/// Formatter.getZero's direct platform loan of this original cached data. No
/// cache or ICU engine is copied into Formatter, and all lookup temporaries are
/// retired before the zero digit or original failure is returned.
#[cfg(native_icu_date_core)]
pub fn zero_digit(locale: &LocaleValue) -> Result<u16, LookupError> {
    with_data(locale, |characters, _| characters[0])
}
/// Synchronous java.text/Formatter loan of the SAME immutable cached data.
/// The data Arc survives the call, with no cache lock or result borrow across
/// the consumer; the original lookup/cleanup failure is returned unchanged.
#[cfg(native_icu_date_core)]
pub fn with_data<R>(locale: &LocaleValue,
    use_data: impl FnOnce([u16; 4], &[Vec<u16>; 11]) -> R) -> Result<R, LookupError> {
    let mut result = unsafe { lookup(locale.as_raw()) };
    let mut cleanup = None;
    for original in &result.originals {
        let mut failure = MaybeUninit::uninit();
        while unsafe { original.cleanup(failure.as_mut_ptr()) } {
            let failure = unsafe { failure.assume_init_read() };
            if cleanup.is_none() { cleanup = Some(failure); }
            else if let Some(destroy) = failure.destroy { unsafe { destroy(failure.payload); } }
        }
    }
    // The original cleanup_next loop drains ALL results before release walks
    // them in acquisition order; do not interleave release with later cleanup.
    for original in &result.originals { assert!(unsafe { original.drained() }); }
    for original in &result.originals { assert!(unsafe { original.release() }); }
    // A finally/cleanup failure replaces an earlier operation failure. Outcome
    // still owns that earlier Throwable and retires it on this return path.
    if let Some(cleanup) = cleanup { return Err(LookupError { code: 100, detail: 0, original: None, cleanup: Some(cleanup) }); }
    if result.has_original {
        result.transferred = true;
        return Err(LookupError { code: 100, detail: 0,
            original: Some(unsafe { result.original.assume_init_read() }), cleanup: None });
    }
    if let Some(error) = &result.error {
        return Err(LookupError { code: error.code, detail: error.detail, original: None, cleanup: None });
    }
    let data = result.data.as_ref().expect("successful original lookup owns its data");
    Ok(use_data(data.characters, &data.strings))
}
#[cfg(not(native_icu_date_core))]
struct Symbols(*const c_void);
#[cfg(not(native_icu_date_core))]
impl Drop for Symbols { fn drop(&mut self) { unsafe { symbols::native_icu_decimal_symbols_release(self.0) } } }
#[cfg(not(native_icu_date_core))]
struct Snapshot(*mut c_void);
#[cfg(not(native_icu_date_core))]
impl Drop for Snapshot { fn drop(&mut self) { unsafe { symbols::native_icu_decimal_symbols_snapshot_release(self.0) } } }
#[cfg(native_icu_date_core)]
impl Drop for Outcome { fn drop(&mut self) { if self.has_original && !self.transferred {
    let original = unsafe { self.original.assume_init_read() };
    if let Some(destroy) = original.destroy { unsafe { destroy(original.payload); } }
} } }
unsafe fn copy(span: Span) -> Result<Vec<u16>, Error> {
    let mut result = Vec::new();
    result.try_reserve(span.length).map_err(|_| allocation())?;
    if span.length != 0 { result.extend_from_slice(std::slice::from_raw_parts(span.data, span.length)); }
    Ok(result)
}
unsafe extern "C" fn pattern(context: *mut c_void, value: *const u16, length: i32) -> bool {
    let out = &mut *context.cast::<Vec<u16>>();
    if out.try_reserve(length as usize).is_err() { return false; }
    if length != 0 { out.extend_from_slice(std::slice::from_raw_parts(value, length as usize)); }
    true
}
impl Outcome {
    unsafe fn locale_name(&mut self, locale: &LocaleValue) -> Result<Vec<u16>, Error> {
        let r = ulocale::native_icu_ulocale_for_locale(locale.as_raw());
        self.originals.push(Original::Locale(r));
        let mut v = MaybeUninit::uninit(); ulocale::native_icu_ulocale_view(r, v.as_mut_ptr());
        let v = v.assume_init();
        if v.code != 0 { return Err(error(3, v.code, r)); }
        copy(Span { data: v.name.data, length: v.name.length })
    }
    unsafe fn construct(&mut self, locale: &LocaleValue) -> Result<Arc<Data>, Error> {
        let name = self.locale_name(locale)?;
        let r = symbols::native_icu_decimal_symbols_create(name.as_ptr(), name.len());
        self.originals.push(Original::Symbols(r));
        let mut v = MaybeUninit::uninit(); symbols::native_icu_decimal_symbols_result_view(r, v.as_mut_ptr());
        let v = v.assume_init();
        if v.code != 0 { return Err(error(4, v.code, r)); }
        #[cfg(not(native_icu_date_core))]
        let object = Symbols(symbols::native_icu_decimal_symbols_take(r));
        #[cfg(not(native_icu_date_core))]
        let snapshot = Snapshot(symbols::native_icu_decimal_symbols_snapshot(object.0));
        #[cfg(not(native_icu_date_core))]
        let mut v = MaybeUninit::uninit();
        #[cfg(not(native_icu_date_core))]
        symbols::native_icu_decimal_symbols_snapshot_view(snapshot.0, v.as_mut_ptr());
        #[cfg(native_icu_date_core)]
        let mut v = MaybeUninit::uninit();
        #[cfg(native_icu_date_core)]
        symbols::native_icu_decimal_symbols_data_view(r, v.as_mut_ptr());
        let v = v.assume_init();
        #[cfg(not(native_icu_date_core))]
        let mut data = Data { characters: [v.digits[0], v.characters[0], v.characters[1], 0],
            strings: std::array::from_fn(|_| Vec::new()) };
        #[cfg(native_icu_date_core)]
        let mut data = Data { characters: [
            if v.digits.iter().all(|value| value.length == 1) { *v.digits[0].data } else { 48 },
            if v.symbols[0].length == 1 { *v.symbols[0].data } else { 46 },
            if v.symbols[1].length == 1 { *v.symbols[1].data } else { 44 }, 0],
            strings: std::array::from_fn(|_| Vec::new()) };
        // Original monetarySeparator intentionally reads regular decimalSeparatorString.
        for (output, input) in [2, 6, 0, 10, 3, 5, 7, 8].into_iter().enumerate() {
            #[cfg(not(native_icu_date_core))]
            let value = v.strings[input];
            #[cfg(native_icu_date_core)]
            let value = v.symbols[input];
            data.strings[output] = copy(value)?;
        }
        #[cfg(not(native_icu_date_core))]
        drop(snapshot);
        // loadPatternSeparator has its own original forLocale/NumberingSystem lookup.
        let pattern_locale = self.locale_name(locale)?;
        let nr = numbering::native_icu_numbering_get(pattern_locale.as_ptr(), pattern_locale.len());
        self.originals.push(Original::Numbering(nr));
        let mut nv = MaybeUninit::uninit(); numbering::native_icu_numbering_view(nr, nv.as_mut_ptr());
        let nv = nv.assume_init();
        if nv.code != 0 { return Err(error(5, nv.code, nr)); }
        let ns = if nv.object.is_null() || nv.radix != 10 || nv.algorithmic {
            vec![108, 97, 116, 110]
        } else { copy(nv.name)? };
        let pr = native_extended_decimal_format_symbols::localized_pattern_data(&pattern_locale, &ns);
        self.originals.push(Original::Localized(pr));
        let mut pv = MaybeUninit::uninit(); symbols::native_icu_decimal_symbols_data_view(pr, pv.as_mut_ptr());
        let pv = pv.assume_init();
        if pv.code != 0 { return Err(error(6, pv.code, pr)); }
        data.characters[3] = if pv.symbols[13].length == 0 { 59 } else { *pv.symbols[13].data };
        // The original factory ordering and cast failures are observable. Do not infer all
        // three patterns from one ICU4C decimal formatter or bypass algorithmic RBNF failure.
        for (index, factory) in [format::native_icu_number_format_get,
                format::native_icu_number_format_get_currency,
                format::native_icu_number_format_get_percent].into_iter().enumerate() {
            let locale_name = self.locale_name(locale)?;
            let fr = factory(locale_name.as_ptr(), locale_name.len());
            self.originals.push(Original::Format(fr));
            let mut fv = MaybeUninit::uninit(); format::native_icu_number_format_instance_view(fr, fv.as_mut_ptr());
            let fv = fv.assume_init();
            if fv.code != 0 { return Err(error(7, fv.code, fr)); }
            let code = format::native_icu_number_format_decimal_pattern(fv.object,
                (&mut data.strings[8 + index] as *mut Vec<u16>).cast(), pattern);
            if code != 0 { return Err(error(8, code, ptr::null())); }
        }
        Ok(Arc::new(data))
    }
    #[cfg(native_icu_date_core)]
    unsafe fn capture_original(&mut self) {
        let Some(error) = self.error.as_ref() else { return; };
        let own = match (error.code, error.detail) {
            (1, _) => Some(native_throwable_reference_sdk::null_pointer_message(
                Some(&"locale can't be null".to_utf16_vec()))
                .map_or_else(|e| e.into_original(), |e| e.into_original())),
            (9, _) | (8, 2 | 3) => Some(native_throwable_reference_sdk::out_of_memory()
                .map_or_else(|e| e.into_original(), |e| e.into_original())),
            (8, 1) => Some(native_throwable_reference_sdk::class_cast_message(
                Some(&"android.icu.text.RuleBasedNumberFormat cannot be cast to android.icu.text.DecimalFormat"
                    .to_utf16_vec()))
                .map_or_else(|e| e.into_original(), |e| e.into_original())),
            _ => None,
        };
        if let Some(original) = own { self.original.write(original); self.has_original = true; return; }
        // Only the selected producer's code100 declares a guard. An opaque source
        // pointer or an unrelated status number is not a Throwable class proof.
        if error.detail != 100 { return; }
        let pointer = match error.code {
            3 => ulocale::native_icu_ulocale_take_data_error(error.source.cast_mut()),
            4 => symbols::native_icu_decimal_symbols_take_error(error.source.cast_mut()),
            5 => numbering::native_icu_numbering_take_data_error(error.source.cast_mut()),
            6 => symbols::native_icu_decimal_symbols_data_take_error(error.source.cast_mut()),
            7 => format::native_icu_number_format_instance_take_data_error(error.source.cast_mut()),
            _ => ptr::null_mut(),
        }.cast::<native_block_guard_abi::Failure>();
        if !pointer.is_null() { self.original.write(ptr::read(pointer)); self.has_original = true; }
    }
    unsafe fn get(&mut self, locale: *const c_void) -> Result<Arc<Data>, Error> {
        if locale.is_null() { return Err(error(1, 0, ptr::null())); }
        let original = LocaleValue::clone_borrowed(locale);
        let compatible = crate::native_locale_data_client::compatible_locale(Some(&original)).unwrap();
        let key = compatible.language_tag().map_err(|_| error(2, 0, ptr::null()))?;
        if let Some(data) = CACHE.lock().get(&key) { return Ok(data.clone()); }
        let data = self.construct(&compatible)?; // No cache lock across other owners or callbacks.
        let mut cache = CACHE.lock();
        if let Some(previous) = cache.get(&key) { return Ok(previous.clone()); }
        cache.try_reserve(1).map_err(|_| allocation())?;
        cache.insert(key, data.clone());
        Ok(data)
    }
}
/// # Safety
/// Non-null locale is a live shared Locale handle borrowed for this call.
#[no_mangle]
pub unsafe extern "C" fn native_decimal_format_data_get(locale: *const c_void) -> *mut c_void {
    Box::into_raw(Box::new(lookup(locale))).cast()
}
unsafe fn lookup(locale: *const c_void) -> Outcome {
    let mut result = Outcome { data: None, error: None, originals: Vec::new(),
        #[cfg(native_icu_date_core)] original: MaybeUninit::uninit(),
        #[cfg(native_icu_date_core)] has_original: false,
        #[cfg(native_icu_date_core)] transferred: false,
    };
    match result.get(locale) { Ok(data) => result.data = Some(data), Err(e) => result.error = Some(e) }
    #[cfg(native_icu_date_core)]
    result.capture_original();
    result
}
/// # Safety
/// Result remains live, view is writable, and borrowed fields expire at result release.
#[no_mangle]
pub unsafe extern "C" fn native_decimal_format_data_view(result: *const c_void, view: *mut View) {
    let result = &*result.cast::<Outcome>();
    let mut out = View { code: 0, detail: 0, source: ptr::null(), object: ptr::null(),
        characters: [0; 4], strings: [Span { data: ptr::null(), length: 0 }; 11] };
    if let Some(e) = &result.error { out.code = e.code; out.detail = e.detail; out.source = e.source; }
    #[cfg(native_icu_date_core)]
    if result.has_original { out.code = 100;
        out.source = if result.transferred { ptr::null() } else { result.original.as_ptr().cast() }; }
    if let Some(data) = &result.data {
        out.object = Arc::as_ptr(data).cast(); out.characters = data.characters;
        for (out, value) in out.strings.iter_mut().zip(&data.strings) {
            *out = Span { data: value.as_ptr(), length: value.len() };
        }
    }
    *view = out;
}
/// # Safety
/// Result is exclusively borrowed; the transferred original error must be consumed by its owner.
#[no_mangle]
pub unsafe extern "C" fn native_decimal_format_data_take_error(result: *mut c_void) -> *mut c_void {
    #[cfg(native_icu_date_core)]
    {
        let result = &mut *result.cast::<Outcome>();
        if result.has_original {
            if result.transferred { return ptr::null_mut(); }
            result.transferred = true; return result.original.as_mut_ptr().cast();
        }
        ptr::null_mut()
    }
    #[cfg(not(native_icu_date_core))]
    {
    let r = &*result.cast::<Outcome>();
    let Some(e) = &r.error else { return ptr::null_mut(); };
    let p = e.source.cast_mut();
    match e.code {
        3 => ulocale::native_icu_ulocale_take_data_error(p),
        4 => symbols::native_icu_decimal_symbols_take_error(p),
        5 => numbering::native_icu_numbering_take_data_error(p),
        6 => symbols::native_icu_decimal_symbols_data_take_error(p),
        7 => format::native_icu_number_format_instance_take_data_error(p),
        _ => ptr::null_mut(),
    }
    }
}
/// # Safety
/// Result is exclusively borrowed; f is writable and any returned failure is owned by the caller.
#[no_mangle]
pub unsafe extern "C" fn native_decimal_format_data_cleanup_next(result: *mut c_void, f: *mut Failure) -> bool {
    (*result.cast::<Outcome>()).originals.iter().any(|r| r.cleanup(f))
}
/// # Safety
/// Result is exclusively owned. Drain errors/cleanup first; true consumes the result and its views.
#[no_mangle]
pub unsafe extern "C" fn native_decimal_format_data_release(result: *mut c_void) -> bool {
    let p = result.cast::<Outcome>();
    if !(*p).originals.iter().all(|r| r.drained()) { return false; }
    for r in &(*p).originals { assert!(r.release()); }
    drop(Box::from_raw(p)); true
}
