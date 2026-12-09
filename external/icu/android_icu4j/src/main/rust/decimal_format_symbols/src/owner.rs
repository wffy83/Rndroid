// Copyright (C) 2016 and later: Unicode, Inc. and others.
// License & terms of use: http://www.unicode.org/copyright.html
//! DecimalFormatSymbols.loadData, DecFmtDataSink and its original locale-data cache.
#![allow(missing_docs)]
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(not(native_icu_date_core))]
#[path = "."]
mod full {
#[allow(unused_imports)]
use native_utf16::EncodeUtf16 as _;
mod symbols;
use native_icu_decimal_format_symbols_abi::{Failure, Span, View};
use native_icu_numbering_system_abi as numbering;
use native_icu_ulocale_abi as locale;
use native_icu_resource_bundle_client::{Access, Error as ResourceError};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use std::{
    collections::HashMap,
    ffi::{c_void, c_char, CString},
    mem::MaybeUninit,
    ptr,
    sync::{Arc, Weak},
};
fn text(s: &str) -> Vec<u16> {
    s.to_utf16_vec()
}
// Android adds the list key but not a default slot. Preserve its original bounds failure.
const DEFAULTS: [Option<&str>; 13] = [
    Some("."),
    Some(","),
    Some("%"),
    Some("-"),
    Some("+"),
    Some("E"),
    Some("‰"),
    Some("∞"),
    Some("NaN"),
    None,
    None,
    Some("×"),
    Some("~"),
];
type TextValue = Arc<Vec<u16>>;
type Digits = Arc<Vec<TextValue>>;
static DEFAULT_DIGITS: Lazy<Digits> =
    Lazy::new(|| Arc::new((0..10).map(|i| Arc::new(text(&i.to_string()))).collect()));
struct Data {
    valid_locale: Vec<u16>,
    digits: Digits,
    symbols: Vec<TextValue>,
}
type CacheKey = (Vec<u16>, Option<Vec<u16>>);
static CACHE: Lazy<Mutex<HashMap<CacheKey, Weak<Data>>>> = Lazy::new(|| Mutex::new(HashMap::new()));
enum Error {
    Numbering,
    Allocation,
    Locale,
    DefaultBounds(usize),
    Icu(i32),
    InvalidLocale,
    Resource(ResourceError),
}
extern "C" {
    fn native_icu_decimal_symbols_engine_data(
        locale: *const c_char, numbers: *const c_char, context: *mut c_void,
        emit: unsafe extern "C" fn(*mut c_void, i32, *const u16, i32) -> bool,
        construct_instance: bool,
        requested_locale: *const c_char,
    ) -> i32;
}
struct Sink {
    elements: [Option<TextValue>; 14],
}
impl Sink {
    fn new() -> Self {
        Self { elements: std::array::from_fn(|_| None) }
    }
}
unsafe extern "C" fn collect(
    context: *mut c_void, index: i32, data: *const u16, length: i32,
) -> bool {
    let sink = &mut *context.cast::<Sink>();
    if index == -1 { return true; } // Valid locale already came from the original Bundle owner.
    let mut value = Vec::new();
    if value.try_reserve(length as usize).is_err() { return false; }
    if length != 0 {
        value.extend_from_slice(std::slice::from_raw_parts(data, length as usize));
    }
    sink.elements[index as usize] = Some(Arc::new(value));
    true
}
fn engine_name(name: &[u16]) -> Result<CString, Error> {
    let value = String::from_utf16(name).map_err(|_| Error::InvalidLocale)?;
    CString::new(value).map_err(|_| Error::InvalidLocale)
}
struct Outcome {
    value: Option<Arc<Data>>,
    error: Option<Error>,
    numbering: *mut c_void,
    locale: *mut c_void,
    resources: Access,
}
impl Outcome {
    fn new() -> Self {
        Self {
            value: None,
            error: None,
            numbering: ptr::null_mut(),
            locale: ptr::null_mut(),
            resources: Access::default(),
        }
    }
    unsafe fn load(&mut self, name: &[u16], explicit_numbers: Option<&[u16]>) -> Result<Arc<Data>, Error> {
        self.numbering = match explicit_numbers {
            None => numbering::native_icu_numbering_get(name.as_ptr(), name.len()),
            Some(ns) => numbering::native_icu_numbering_by_name(ns.as_ptr(), ns.len()),
        };
        let mut view = MaybeUninit::uninit();
        numbering::native_icu_numbering_view(self.numbering, view.as_mut_ptr());
        let view = view.assume_init();
        if view.code != 0 {
            return Err(Error::Numbering);
        }
        let description =
            std::slice::from_raw_parts(view.description.data, view.description.length);
        let (ns, digits) = if !view.object.is_null()
            && view.radix == 10
            && !view.algorithmic
            && char::decode_utf16(description.iter().copied()).count() == 10
        {
            let mut digits = Vec::with_capacity(10);
            let mut offset = 0;
            while offset < description.len() {
                let width = if (0xD800..=0xDBFF).contains(&description[offset])
                    && description
                        .get(offset + 1)
                        .map_or(false, |c| (0xDC00..=0xDFFF).contains(c))
                {
                    2
                } else {
                    1
                };
                digits.push(Arc::new(description[offset..offset + width].to_vec()));
                offset += width;
            }
            (
                std::slice::from_raw_parts(view.name.data, view.name.length).to_vec(),
                Arc::new(digits),
            )
        } else {
            (text("latn"), DEFAULT_DIGITS.clone())
        };
        let root = self.resources.open(name, 0).map_err(Error::Resource)?;
        let actual = self.resources.locale_id(root).map_err(Error::Resource)?;
        self.locale = locale::native_icu_ulocale_create(actual.as_ptr(), actual.len());
        let mut view = MaybeUninit::uninit();
        locale::native_icu_ulocale_view(self.locale, view.as_mut_ptr());
        let view = view.assume_init();
        if view.code != 0 { return Err(Error::Locale); }
        let valid_locale = std::slice::from_raw_parts(view.name.data, view.name.length).to_vec();
        let mut sink = Sink::new();
        // The requested locale's NumberingSystem stays above, but resource fallback follows
        // the original Bundle/default owner, never ICU4C's unrelated process default.
        let engine_locale = engine_name(&actual)?;
        let engine_numbers = engine_name(&ns)?;
        let status = native_icu_decimal_symbols_engine_data(
            engine_locale.as_ptr(), engine_numbers.as_ptr(),
            (&mut sink as *mut Sink).cast(), collect, false, ptr::null());
        if status > 0 {
            return Err(if status == 7 { Error::Allocation } else { Error::Icu(status) });
        }
        for (index, element) in sink.elements.iter_mut().enumerate() {
            if element.is_none() {
                *element = DEFAULTS
                    .get(index)
                    .ok_or(Error::DefaultBounds(index))?
                    .map(|s| Arc::new(text(s)));
            }
        }
        if sink.elements[9].is_none() {
            sink.elements[9] = sink.elements[0].clone();
        }
        if sink.elements[10].is_none() {
            sink.elements[10] = sink.elements[1].clone();
        }
        Ok(Arc::new(Data {
            valid_locale,
            digits,
            symbols: sink.elements.into_iter().map(Option::unwrap).collect(),
        }))
    }
    unsafe fn get(&mut self, name: &[u16]) -> Result<Arc<Data>, Error> {
        self.get_numbering(name, None)
    }
    unsafe fn get_numbering(&mut self, name: &[u16], numbers: Option<&[u16]>) -> Result<Arc<Data>, Error> {
        // Internal ICU cache key: explicit NumberingSystem replaces only the numbers keyword.
        // No new locale/default authority; resource selection still uses the original locale.
        let key = (name.to_vec(), numbers.map(<[u16]>::to_vec));
        if let Some(value) = CACHE.lock().get(&key).and_then(Weak::upgrade) {
            return Ok(value);
        }
        let candidate = self.load(name, numbers)?;
        let mut cache = CACHE.lock();
        if let Some(value) = cache.get(&key).and_then(Weak::upgrade) {
            return Ok(value);
        }
        cache.try_reserve(1).map_err(|_| Error::Allocation)?;
        cache.insert(key, Arc::downgrade(&candidate));
        Ok(candidate)
    }
    unsafe fn drained(&self) -> bool {
        self.resources.drained() && (self.numbering.is_null()
                || numbering::native_icu_numbering_result_drained(self.numbering))
            && (self.locale.is_null() || locale::native_icu_ulocale_result_drained(self.locale))
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_decimal_symbols_data(
    name: *const u16,
    length: usize,
) -> *mut c_void {
    let mut outcome = Outcome::new();
    match outcome.get(std::slice::from_raw_parts(name, length)) {
        Ok(value) => outcome.value = Some(value),
        Err(error) => outcome.error = Some(error),
    }
    outcome.resources.finish();
    Box::into_raw(Box::new(outcome)).cast()
}
/// ExtendedDecimalFormatSymbols' explicit built-in NumberingSystem path. Same data owner,
/// defaults and owned outcome as the null-numbering constructor; no public Symbols mutation.
#[no_mangle]
pub unsafe extern "C" fn native_icu_decimal_symbols_data_for_numbering(
    name: *const u16, length: usize, numbers: *const u16, numbers_length: usize,
) -> *mut c_void {
    let mut outcome = Outcome::new();
    match outcome.get_numbering(std::slice::from_raw_parts(name, length),
            Some(std::slice::from_raw_parts(numbers, numbers_length))) {
        Ok(value) => outcome.value = Some(value),
        Err(error) => outcome.error = Some(error),
    }
    outcome.resources.finish();
    Box::into_raw(Box::new(outcome)).cast()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_decimal_symbols_data_view(
    result: *const c_void,
    output: *mut View,
) {
    let result = &*result.cast::<Outcome>();
    let span = |s: &[u16]| Span {
        data: s.as_ptr(),
        length: s.len(),
    };
    let mut view = View {
        code: 0,
        detail: 0,
        query_code: 0,
        source: ptr::null(),
        data: ptr::null(),
        valid_locale: span(&[]),
        digits: [span(&[]); 10],
        symbols: [span(&[]); 14],
    };
    if let Some(value) = &result.value {
        view.data = Arc::as_ptr(value).cast();
        view.valid_locale = span(&value.valid_locale);
        for (out, value) in view.digits.iter_mut().zip(value.digits.iter()) {
            *out = span(value);
        }
        for (out, value) in view.symbols.iter_mut().zip(value.symbols.iter()) {
            *out = span(value);
        }
    }
    match &result.error {
        None => (),
        Some(Error::Numbering) => {
            view.code = 1;
            view.source = result.numbering;
        }
        Some(Error::Allocation) => view.code = 4,
        Some(Error::Icu(status)) => { view.code = 7; view.detail = *status; }
        Some(Error::InvalidLocale) => view.code = 8,
        Some(Error::Resource(ResourceError::Bundle(p))) => { view.code = 2; view.source = *p; }
        Some(Error::Resource(ResourceError::Query { code, detail })) => {
            view.code = 3; view.query_code = *code; view.detail = *detail;
        }
        Some(Error::Resource(ResourceError::Allocation)) => view.code = 4,
        Some(Error::Locale) => {
            view.code = 5;
            view.source = result.locale;
        }
        Some(Error::DefaultBounds(index)) => {
            view.code = 6;
            view.detail = *index as i32;
        }
    }
    *output = view;
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_decimal_symbols_data_take_error(
    result: *mut c_void,
) -> *mut c_void {
    let result = &*result.cast::<Outcome>();
    match &result.error {
        Some(Error::Numbering) => numbering::native_icu_numbering_take_data_error(result.numbering),
        Some(Error::Locale) => locale::native_icu_ulocale_take_data_error(result.locale),
        Some(Error::Resource(e)) => e.take_data_error(),
        _ => ptr::null_mut(),
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_decimal_symbols_data_cleanup_next(
    result: *mut c_void,
    failure: *mut Failure,
) -> bool {
    let result = &mut *result.cast::<Outcome>();
    (!result.numbering.is_null()
        && numbering::native_icu_numbering_cleanup_next(result.numbering, failure))
        || result.resources.cleanup(failure)
        || (!result.locale.is_null()
            && locale::native_icu_ulocale_cleanup_next(result.locale, failure))
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_decimal_symbols_data_drained(result: *const c_void) -> bool {
    (*result.cast::<Outcome>()).drained()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_decimal_symbols_data_release(result: *mut c_void) -> bool {
    let p = result.cast::<Outcome>();
    if !(*p).drained() {
        return false;
    }
    if !(*p).numbering.is_null() {
        assert!(numbering::native_icu_numbering_result_release(
            (*p).numbering
        ));
    }
    if !(*p).locale.is_null() {
        assert!(locale::native_icu_ulocale_result_release((*p).locale));
    }
    (*p).resources.release();
    drop(Box::from_raw(p));
    true
}
}

#[cfg(native_icu_date_core)]
mod selected {
    #[allow(unused_imports)]
use native_utf16::EncodeUtf16 as _;
use native_icu_decimal_format_symbols_abi::{Failure, InstanceResult, Span, View};
    use native_icu_ulocale_owner::{date_resource_locale, DateLocaleError};
    use once_cell::sync::Lazy;
    use parking_lot::Mutex;
    use std::{collections::HashMap, ffi::{c_char, c_void, CString}, mem::MaybeUninit,
        ptr, sync::{Arc, Weak}};
    #[derive(Clone)]
    pub struct Data { pub valid_locale: Vec<u16>, pub digits: [Arc<Vec<u16>>; 10],
        pub symbols: [Arc<Vec<u16>>; 14], numbers: Vec<u16>, resource_locale: Vec<u16> }
    // The original DecimalFormatSymbols SoftCache; no formatter-private data cache.
    static CACHE: Lazy<Mutex<HashMap<Vec<u16>, Weak<Data>>>> = Lazy::new(|| Mutex::new(HashMap::new()));
    const DEFAULTS: [Option<&str>; 13] = [Some("."), Some(","), Some("%"), Some("-"), Some("+"),
        Some("E"), Some("‰"), Some("∞"), Some("NaN"), None, None, Some("×"), Some("~")];
    extern "C" {
        fn native_icu_decimal_symbols_engine_data(locale: *const c_char, numbers: *const c_char,
            context: *mut c_void, emit: unsafe extern "C" fn(*mut c_void, i32, *const u16, i32) -> bool,
            construct_instance: bool, requested_locale: *const c_char) -> i32;
        fn uloc_setKeywordValue_72(key: *const c_char, value: *const c_char,
            locale: *mut c_char, capacity: i32, status: *mut i32) -> i32;
    }
    struct Sink { valid: Vec<u16>, elements: [Option<Arc<Vec<u16>>>; 14] }
    unsafe extern "C" fn collect(context: *mut c_void, index: i32, units: *const u16, length: i32) -> bool {
        let sink = &mut *context.cast::<Sink>();
        let mut value = Vec::new(); if value.try_reserve(length as usize).is_err() { return false; }
        if length != 0 { value.extend_from_slice(std::slice::from_raw_parts(units, length as usize)); }
        if index == -1 { sink.valid = value; } else { sink.elements[index as usize] = Some(Arc::new(value)); }
        true
    }
    fn string(value: &[u16]) -> Result<CString, DateLocaleError> {
        CString::new(String::from_utf16_lossy(value)).map_err(|_| DateLocaleError::icu(1, value))
    }
    fn latin() -> Vec<u16> { "latn".to_utf16_vec() }
    fn load(name: &[u16], explicit: Option<&[u16]>) -> Result<Arc<Data>, DateLocaleError> {
        let numbering = match explicit {
            Some(name) => native_icu_numbering_system_owner::date_numbering_by_name(name)?,
            None => Some(native_icu_numbering_system_owner::date_numbering(name)?),
        };
        let (numbers, digits) = if let Some(numbering) = numbering.as_ref().filter(|ns|
            ns.radix == 10 && !ns.algorithmic && char::decode_utf16(ns.description.iter().copied()).count() == 10) {
            let description = &numbering.description; let mut offset = 0;
            let mut digits: [Arc<Vec<u16>>; 10] = std::array::from_fn(|_| Arc::new(Vec::new()));
            for digit in &mut digits {
                let width = if (0xD800..=0xDBFF).contains(&description[offset]) && description.get(offset + 1)
                    .map_or(false, |unit| (0xDC00..=0xDFFF).contains(unit)) { 2 } else { 1 };
                let mut units = Vec::new(); units.try_reserve(width).map_err(|_| DateLocaleError::icu(7, name))?;
                units.extend_from_slice(&description[offset..offset + width]); *digit = Arc::new(units); offset += width;
            }
            (numbering.name.clone(), digits)
        } else {
            (latin(), std::array::from_fn(|index| Arc::new(vec![48 + index as u16])))
        };
        let actual = date_resource_locale(name)?;
        let mut sink = Sink { valid: Vec::new(), elements: std::array::from_fn(|_| None) };
        let locale8 = string(&actual)?; let numbers8 = string(&numbers)?;
        let status = unsafe { native_icu_decimal_symbols_engine_data(locale8.as_ptr(), numbers8.as_ptr(),
            (&mut sink as *mut Sink).cast(), collect, false, ptr::null()) };
        if status > 0 { return Err(DateLocaleError::icu(status, name)); }
        for (index, item) in sink.elements.iter_mut().enumerate() {
            if item.is_none() {
                let default = DEFAULTS.get(index).ok_or_else(|| DateLocaleError::from_original(
                    native_throwable_reference_sdk::array_index_out_of_bounds(index as i32)
                        .map_or_else(|e| e.into_original(), |e| e.into_original())))?;
                *item = default.map(|value| Arc::new(value.to_utf16_vec()));
            }
        }
        if sink.elements[9].is_none() { sink.elements[9] = sink.elements[0].clone(); }
        if sink.elements[10].is_none() { sink.elements[10] = sink.elements[1].clone(); }
        Ok(Arc::new(Data { valid_locale: sink.valid, digits,
            symbols: sink.elements.map(|value| value.expect("original symbols defaults completed")),
            numbers, resource_locale: actual }))
    }
    pub fn data(name: &[u16], explicit: Option<&[u16]>) -> Result<Arc<Data>, DateLocaleError> {
        let mut key = name.to_vec();
        if let Some(numbers) = explicit {
            // The original cache serializes its explicit numbering into the ULocale key.
            let name8 = string(name)?; let numbers8 = string(numbers)?;
            let mut buffer = name8.as_bytes_with_nul().to_vec();
            let capacity = buffer.len() + numbers8.as_bytes().len() + 16;
            buffer.try_reserve(capacity - buffer.len()).map_err(|_| DateLocaleError::icu(7, name))?;
            buffer.resize(capacity, 0);
            let mut status = 0;
            let length = unsafe { uloc_setKeywordValue_72(b"numbers\0".as_ptr().cast(),
                numbers8.as_ptr(), buffer.as_mut_ptr().cast(), capacity as i32, &mut status) };
            if status > 0 { return Err(DateLocaleError::icu(status, name)); }
            key = buffer[..length as usize].iter().map(|unit| u16::from(*unit)).collect();
        }
        if let Some(value) = CACHE.lock().get(&key).and_then(Weak::upgrade) { return Ok(value); }
        let value = load(name, explicit)?;
        let mut cache = CACHE.lock();
        if let Some(previous) = cache.get(&key).and_then(Weak::upgrade) { return Ok(previous); }
        cache.try_reserve(1).map_err(|_| DateLocaleError::icu(7, name))?;
        cache.insert(key, Arc::downgrade(&value)); Ok(value)
    }
    pub fn construct(name: &[u16]) -> Result<Arc<Data>, DateLocaleError> {
        let data = data(name, None)?;
        // Complete the original instance's spacing/currency initialization, not merely
        // the zero-digit query. The shared ICU4C constructor owns those resources.
        let invalid_currency = native_icu_locale_id::keyword_value(name, &[99,117,114,114,101,110,99,121])
            .map_or(false, |currency| currency.len() != 3
                || currency.iter().any(|c| !matches!(*c, 65..=90 | 97..=122)));
        let mut sink = Sink { valid: data.valid_locale.clone(),
            elements: std::array::from_fn(|index| Some(data.symbols[index].clone())) };
        let locale8 = string(&data.resource_locale)?; let numbers8 = string(&data.numbers)?;
        let requested8 = if invalid_currency { None } else { Some(string(name)?) };
        let status = unsafe { native_icu_decimal_symbols_engine_data(locale8.as_ptr(), numbers8.as_ptr(),
            (&mut sink as *mut Sink).cast(), collect, true,
            requested8.as_ref().map_or(ptr::null(), |requested| requested.as_ptr())) };
        if status > 0 { return Err(DateLocaleError::icu(status, name)); }
        // Original displayInfo/spacing construction precedes Currency.getInstance.
        // Do not make a malformed currency bypass a real spacing failure.
        if invalid_currency {
            return Err(DateLocaleError::from_original(native_throwable_reference_sdk::illegal_argument_message(
                Some(&"The input currency code is not 3-letter alphabetic code.".to_utf16_vec()))
                .map_or_else(|e| e.into_original(), |e| e.into_original())));
        }
        Ok(Arc::new(Data { valid_locale: data.valid_locale.clone(), digits: data.digits.clone(),
            symbols: sink.elements.map(|value| value.expect("constructor retains all data fields")),
            numbers: data.numbers.clone(), resource_locale: data.resource_locale.clone() }))
    }
    struct Outcome { value: Option<Arc<Data>>, error: Option<DateLocaleError>,
        original: MaybeUninit<native_block_guard_abi::Failure>, has_original: bool, transferred: bool }
    impl Drop for Outcome { fn drop(&mut self) { if self.has_original && !self.transferred {
        let original = unsafe { self.original.assume_init_read() };
        if let Some(destroy) = original.destroy { unsafe { destroy(original.payload); } }
    } } }
    fn outcome(value: Result<Arc<Data>, DateLocaleError>) -> *mut c_void {
        let mut result = Box::new(Outcome { value: None, error: None, original: MaybeUninit::uninit(),
            has_original: false, transferred: false });
        match value { Ok(value) => result.value = Some(value), Err(mut error) => {
            if let Some(original) = error.take_original_failure() { result.original.write(original); result.has_original = true; }
            result.error = Some(error);
        } }
        Box::into_raw(result).cast()
    }
    unsafe fn input<'a>(data: *const u16, length: usize) -> &'a [u16] {
        if length == 0 { &[] } else { std::slice::from_raw_parts(data, length) }
    }
    /// # Safety
    /// Canonical ULocale name is borrowed; release the resulting data outcome once.
    #[no_mangle]
    pub unsafe extern "C" fn native_icu_decimal_symbols_data(name: *const u16, length: usize) -> *mut c_void {
        outcome(data(input(name, length), None))
    }
    /// # Safety
    /// Both text arguments are borrowed; the explicit built-in system is not nullable.
    #[no_mangle]
    pub unsafe extern "C" fn native_icu_decimal_symbols_data_for_numbering(name: *const u16, length: usize,
        numbers: *const u16, numbers_length: usize) -> *mut c_void {
        outcome(data(input(name, length), Some(input(numbers, numbers_length))))
    }
    /// # Safety
    /// View spans/source borrow this outcome; guard100 must be taken before release.
    #[no_mangle]
    pub unsafe extern "C" fn native_icu_decimal_symbols_data_view(result: *const c_void, output: *mut View) {
        let result = &*result.cast::<Outcome>(); let span = |value: &[u16]| Span { data: value.as_ptr(), length: value.len() };
        let mut view = View { code: 0, detail: 0, query_code: 0, source: ptr::null(), data: ptr::null(),
            valid_locale: span(&[]), digits: [span(&[]); 10], symbols: [span(&[]); 14] };
        if let Some(data) = &result.value { view.data = Arc::as_ptr(data).cast(); view.valid_locale = span(&data.valid_locale);
            for (out, value) in view.digits.iter_mut().zip(&data.digits) { *out = span(value); }
            for (out, value) in view.symbols.iter_mut().zip(&data.symbols) { *out = span(value); } }
        if let Some(error) = &result.error { view.code = if result.has_original { 100 } else { 7 }; view.detail = error.code;
            if result.has_original && !result.transferred { view.source = result.original.as_ptr().cast(); } }
        *output = view;
    }
    /// # Safety
    /// Exclusively borrow; this marks the original guard slot for a single caller move.
    #[no_mangle]
    pub unsafe extern "C" fn native_icu_decimal_symbols_data_take_error(result: *mut c_void) -> *mut c_void {
        let result = &mut *result.cast::<Outcome>(); if !result.has_original || result.transferred { return ptr::null_mut(); }
        result.transferred = true; result.original.as_mut_ptr().cast()
    }
    /// # Safety
    /// Native resources use infallible ures_close and C++ destructors, not Java Cleaner.
    #[no_mangle]
    pub unsafe extern "C" fn native_icu_decimal_symbols_data_cleanup_next(_: *mut c_void, _: *mut Failure) -> bool { false }
    /// # Safety
    /// Borrow one live result; all resource calls have completed synchronously.
    #[no_mangle]
    pub unsafe extern "C" fn native_icu_decimal_symbols_data_drained(_: *const c_void) -> bool { true }
    /// # Safety
    /// Consume this owned result once; do not use any remaining borrowed spans.
    #[no_mangle]
    pub unsafe extern "C" fn native_icu_decimal_symbols_data_release(result: *mut c_void) -> bool {
        drop(Box::from_raw(result.cast::<Outcome>())); true
    }
    /// # Safety
    /// Original complete constructor; its data projection shares this owner, not another cache.
    // API: C:android.icu.text.DecimalFormatSymbols#<init>(android.icu.util.ULocale)
    #[no_mangle]
    pub unsafe extern "C" fn native_icu_decimal_symbols_create(name: *const u16, length: usize) -> *mut c_void {
        outcome(construct(input(name, length)))
    }
    /// # Safety
    /// Native success source borrows this same constructed data outcome; all readers are
    /// selected with this representation in the same cohort. No Currency pointer is forged.
    // Constructor completion borrow, protected by this constructor's returned result lease.
    // API: C:android.icu.text.DecimalFormatSymbols#<init>(android.icu.util.ULocale)
    #[no_mangle]
    pub unsafe extern "C" fn native_icu_decimal_symbols_result_view(result: *const c_void, output: *mut InstanceResult) {
        let result_value = &*result.cast::<Outcome>();
        *output = InstanceResult { code: if result_value.error.is_none() { 0 } else if result_value.has_original { 100 } else { 7 },
            detail: result_value.error.as_ref().map_or(0, |e| e.code),
            source: if result_value.has_original && !result_value.transferred {
                result_value.original.as_ptr().cast() } else { ptr::null() },
            message: Span { data: ptr::null(), length: 0 }, object: result_value.value.as_ref()
                .map_or(ptr::null(), |data| Arc::as_ptr(data).cast()) };
    }
    /// # Safety
    /// Original constructor error slot; same once-transfer protocol as the data outcome.
    // Constructor failure transfer; not another Throwable or a private decoder factory.
    // API: C:android.icu.text.DecimalFormatSymbols#<init>(android.icu.util.ULocale)
    #[no_mangle]
    pub unsafe extern "C" fn native_icu_decimal_symbols_take_error(result: *mut c_void) -> *mut c_void {
        native_icu_decimal_symbols_data_take_error(result)
    }
    /// # Safety
    /// Complete native construction has no deferred Cleaner errors.
    // Release obligations of the same returned constructor result, including failed prefixes.
    // API: C:android.icu.text.DecimalFormatSymbols#<init>(android.icu.util.ULocale)
    #[no_mangle]
    pub unsafe extern "C" fn native_icu_decimal_symbols_cleanup_next(_: *mut c_void, _: *mut Failure) -> bool { false }
    /// # Safety
    /// Borrow the original constructor result, without consuming its data.
    // Constructor-result lifetime check; no independently observable private state getter.
    // API: C:android.icu.text.DecimalFormatSymbols#<init>(android.icu.util.ULocale)
    #[no_mangle]
    pub unsafe extern "C" fn native_icu_decimal_symbols_result_drained(_: *const c_void) -> bool { true }
    /// # Safety
    /// Consume the original constructor result once, releasing its fields and original cause.
    // Single release of the result and Throwable references returned by this constructor.
    // API: C:android.icu.text.DecimalFormatSymbols#<init>(android.icu.util.ULocale)
    #[no_mangle]
    pub unsafe extern "C" fn native_icu_decimal_symbols_result_release(result: *mut c_void) -> bool {
        native_icu_decimal_symbols_data_release(result)
    }
}
#[cfg(native_icu_date_core)]
pub use selected::{construct as date_construct_symbols, data as date_symbols_data, Data as DateSymbolsData};
