// Copyright (C) 2016 and later: Unicode, Inc. and others.
// License & terms of use: http://www.unicode.org/copyright.html
//! NumberingSystem factories and their two original caches, never formatter-local copies.
#![allow(missing_docs)]
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(not(native_icu_date_core))]
mod full {
#[allow(unused_imports)]
use native_utf16::EncodeUtf16 as _;
use native_icu_numbering_system_abi::{Failure, Span, View};
use native_icu_resource_bundle_client::{Access, Error as ResourceError};
use native_icu_ulocale_abi as locale;
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use std::{
    collections::HashMap,
    ffi::c_void,
    ptr,
    sync::{Arc, Weak},
};
fn text(s: &str) -> Vec<u16> {
    s.to_utf16_vec()
}
struct NumberingSystem {
    name: Vec<u16>,
    description: Vec<u16>,
    radix: i32,
    algorithmic: bool,
}
impl Default for NumberingSystem {
    fn default() -> Self {
        Self {
            name: text("latn"),
            description: text("0123456789"),
            radix: 10,
            algorithmic: false,
        }
    }
}
enum Entry {
    Null,
    Soft(Weak<NumberingSystem>),
}
type Cache = Mutex<HashMap<Vec<u16>, Entry>>;
static NAMES: Lazy<Cache> = Lazy::new(|| Mutex::new(HashMap::new()));
static LOCALES: Lazy<Cache> = Lazy::new(|| Mutex::new(HashMap::new()));
enum Error {
    Resource(ResourceError),
    Allocation,
    Radix,
    Digits,
    NullCacheReset,
}
impl From<ResourceError> for Error {
    fn from(e: ResourceError) -> Self {
        Self::Resource(e)
    }
}

// These are the two existing NumberingSystem SoftCache instances. Construction
// and all resource callbacks run outside map locks; preserve a racing live winner
// and the distinction between cached null and a cleared reference.
fn cached(
    cache: &Cache,
    key: &[u16],
    create: impl FnOnce() -> Result<Option<Arc<NumberingSystem>>, Error>,
) -> Result<Option<Arc<NumberingSystem>>, Error> {
    {
        let cache = cache.lock();
        match cache.get(key) {
            Some(Entry::Null) => return Ok(None),
            Some(Entry::Soft(weak)) => {
                if let Some(value) = weak.upgrade() {
                    return Ok(Some(value));
                }
            }
            None => (),
        }
    }
    let candidate = create()?;
    let mut cache = cache.lock();
    match cache.get_mut(key) {
        Some(Entry::Null) => {
            if candidate.is_none() {
                Ok(None)
            } else {
                Err(Error::NullCacheReset)
            }
        }
        Some(Entry::Soft(weak)) => {
            if let Some(value) = weak.upgrade() {
                return Ok(Some(value));
            }
            *weak = candidate.as_ref().map_or_else(Weak::new, Arc::downgrade);
            Ok(candidate)
        }
        None => {
            cache.try_reserve(1).map_err(|_| Error::Allocation)?;
            cache.insert(
                key.to_vec(),
                candidate
                    .as_ref()
                    .map_or(Entry::Null, |v| Entry::Soft(Arc::downgrade(v))),
            );
            Ok(candidate)
        }
    }
}
unsafe extern "C" fn collect(context: *mut c_void, input: *const u16, length: usize) {
    let out = &mut *context.cast::<Result<Vec<u16>, Error>>();
    if let Ok(out) = out {
        if out.try_reserve(length).is_err() {
            *context.cast::<Result<Vec<u16>, Error>>() = Err(Error::Allocation);
        } else {
            out.extend_from_slice(std::slice::from_raw_parts(input, length));
        }
    }
}
struct Outcome {
    value: Option<Arc<NumberingSystem>>,
    error: Option<Error>,
    resources: Access,
}
impl Outcome {
    fn new() -> Self {
        Self {
            value: None,
            error: None,
            resources: Access::default(),
        }
    }
    unsafe fn by_name(&mut self, name: &[u16]) -> Result<Option<Arc<NumberingSystem>>, Error> {
        cached(&NAMES, name, || {
            let resource = (|| -> Result<_, ResourceError> {
                let top = self.resources.open(&text("numberingSystems"), 0)?;
                let all = self.resources.get(top, &text("numberingSystems"))?;
                let data = self.resources.get(all, name)?;
                let desc = self.resources.get(data, &text("desc"))?;
                let description = self.resources.string(desc)?;
                let radix = self.resources.get(data, &text("radix"))?;
                let algorithmic = self.resources.get(data, &text("algorithmic"))?;
                let radix = self.resources.int(radix)?;
                let algorithmic = self.resources.int(algorithmic)? == 1;
                Ok((description, radix, algorithmic))
            })();
            let (description, radix, algorithmic) = match resource {
                Ok(value) => value,
                Err(e) if e.is_missing() => return Ok(None),
                Err(e) => return Err(e.into()),
            };
            if radix < 2 {
                return Err(Error::Radix);
            }
            if !algorithmic {
                // Java codePointCount includes each unpaired surrogate as one code point.
                let count = char::decode_utf16(description.iter().copied()).count();
                if count != radix as usize || count != 10 {
                    return Err(Error::Digits);
                }
            }
            Ok(Some(Arc::new(NumberingSystem {
                name: name.to_vec(),
                description,
                radix,
                algorithmic,
            })))
        })
    }
    unsafe fn get(&mut self, name: &[u16]) -> Result<Option<Arc<NumberingSystem>>, Error> {
        let mut keyword: Result<Vec<u16>, Error> = Ok(Vec::new());
        let key = text("numbers");
        let present = locale::native_icu_ulocale_keyword_value(
            name.as_ptr(),
            name.len(),
            key.as_ptr(),
            key.len(),
            (&mut keyword as *mut Result<Vec<u16>, Error>).cast(),
            collect,
        );
        let mut keyword = keyword?;
        if present
            && !["native", "traditional", "finance"]
                .iter()
                .any(|v| keyword == text(v))
        {
            if let Some(value) = self.by_name(&keyword)? {
                return Ok(Some(value));
            }
            keyword = text("default");
        } else if !present {
            keyword = text("default");
        }
        let mut key: Result<Vec<u16>, Error> = Ok(Vec::new());
        locale::native_icu_ulocale_base_name(
            name.as_ptr(),
            name.len(),
            (&mut key as *mut Result<Vec<u16>, Error>).cast(),
            collect,
        );
        let mut key = key?;
        key.extend(text("@numbers="));
        key.extend_from_slice(&keyword);
        cached(&LOCALES, &key, || self.by_locale(name, keyword))
    }
    unsafe fn by_locale(
        &mut self,
        name: &[u16],
        mut keyword: Vec<u16>,
    ) -> Result<Option<Arc<NumberingSystem>>, Error> {
        let root = (|| -> Result<_, ResourceError> {
            let root = self.resources.open(name, 0)?;
            self.resources
                .get_with_fallback(root, &text("NumberElements"))
        })();
        let root = match root {
            Ok(root) => root,
            Err(e) if e.is_missing() => return Ok(Some(Arc::new(NumberingSystem::default()))),
            Err(e) => return Err(e.into()),
        };
        let resolved = loop {
            match self.resources.string_with_fallback(root, &keyword, true) {
                Ok(value) => break value,
                Err(e) if e.is_missing() => {
                    if keyword == text("native") || keyword == text("finance") {
                        keyword = text("default");
                    } else if keyword == text("traditional") {
                        keyword = text("native");
                    } else {
                        break None;
                    }
                }
                Err(e) => return Err(e.into()),
            }
        };
        if let Some(resolved) = resolved {
            if let Some(value) = self.by_name(&resolved)? {
                return Ok(Some(value));
            }
        }
        Ok(Some(Arc::new(NumberingSystem::default())))
    }
    unsafe fn finish(mut self, value: Result<Option<Arc<NumberingSystem>>, Error>) -> *mut c_void {
        match value {
            Ok(value) => self.value = value,
            Err(error) => self.error = Some(error),
        }
        self.resources.finish();
        Box::into_raw(Box::new(self)).cast()
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_numbering_get(name: *const u16, length: usize) -> *mut c_void {
    let mut outcome = Outcome::new();
    let value = outcome.get(std::slice::from_raw_parts(name, length));
    outcome.finish(value)
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_numbering_by_name(
    name: *const u16,
    length: usize,
) -> *mut c_void {
    let mut outcome = Outcome::new();
    let value = outcome.by_name(std::slice::from_raw_parts(name, length));
    outcome.finish(value)
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_numbering_view(result: *const c_void, output: *mut View) {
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
        object: ptr::null(),
        name: span(&[]),
        description: span(&[]),
        radix: 0,
        algorithmic: false,
    };
    if let Some(value) = &result.value {
        view.object = Arc::as_ptr(value).cast();
        view.name = span(&value.name);
        view.description = span(&value.description);
        view.radix = value.radix;
        view.algorithmic = value.algorithmic;
    }
    match &result.error {
        None => (),
        Some(Error::Resource(ResourceError::Bundle(p))) => {
            view.code = 1;
            view.source = *p;
        }
        Some(Error::Resource(ResourceError::Query { code, detail })) => {
            view.code = 2;
            view.query_code = *code;
            view.detail = *detail;
        }
        Some(Error::Resource(ResourceError::Allocation) | Error::Allocation) => view.code = 3,
        Some(Error::Radix) => view.code = 4,
        Some(Error::Digits) => view.code = 5,
        Some(Error::NullCacheReset) => view.code = 6,
    }
    *output = view;
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_numbering_take_data_error(result: *mut c_void) -> *mut c_void {
    match &(*result.cast::<Outcome>()).error {
        Some(Error::Resource(e)) => e.take_data_error(),
        _ => ptr::null_mut(),
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_numbering_cleanup_next(
    result: *mut c_void,
    failure: *mut Failure,
) -> bool {
    (*result.cast::<Outcome>()).resources.cleanup(failure)
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_numbering_result_drained(result: *const c_void) -> bool {
    (*result.cast::<Outcome>()).resources.drained()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_numbering_result_release(result: *mut c_void) -> bool {
    let p = result.cast::<Outcome>();
    if !(*p).resources.drained() {
        return false;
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
use native_icu_numbering_system_abi::{Failure, Span, View};
    use native_icu_ulocale_owner::{date_resource_locale, DateLocaleError};
    use once_cell::sync::Lazy;
    use parking_lot::Mutex;
    use std::{collections::HashMap, ffi::{c_char, c_void, CStr, CString}, mem::MaybeUninit,
        ptr, sync::{Arc, Weak}};
    pub struct Numbering { pub name: Vec<u16>, pub description: Vec<u16>,
        pub radix: i32, pub algorithmic: bool }
    enum Entry { Null, Soft(Weak<Numbering>) }
    type Cache = Mutex<HashMap<Vec<u16>, Entry>>;
    static NAMES: Lazy<Cache> = Lazy::new(|| Mutex::new(HashMap::new()));
    static LOCALES: Lazy<Cache> = Lazy::new(|| Mutex::new(HashMap::new()));
    extern "C" {
        fn unumsys_open_72(locale: *const c_char, status: *mut i32) -> *mut c_void;
        fn unumsys_openByName_72(name: *const c_char, status: *mut i32) -> *mut c_void;
        fn unumsys_getName_72(value: *const c_void) -> *const c_char;
        fn unumsys_getRadix_72(value: *const c_void) -> i32;
        fn unumsys_isAlgorithmic_72(value: *const c_void) -> i8;
        fn unumsys_getDescription_72(value: *const c_void, buffer: *mut u16,
            capacity: i32, status: *mut i32) -> i32;
        fn unumsys_close_72(value: *mut c_void);
        fn uloc_setKeywordValue_72(key: *const c_char, value: *const c_char,
            locale: *mut c_char, capacity: i32, status: *mut i32) -> i32;
    }
    struct Engine(*mut c_void);
    impl Drop for Engine { fn drop(&mut self) { unsafe { unumsys_close_72(self.0); } } }
    fn cached(cache: &Cache, key: Vec<u16>, create: impl FnOnce()
        -> Result<Option<Arc<Numbering>>, DateLocaleError>) -> Result<Option<Arc<Numbering>>, DateLocaleError> {
        { let cache = cache.lock(); match cache.get(&key) {
            Some(Entry::Null) => return Ok(None),
            Some(Entry::Soft(value)) => if let Some(value) = value.upgrade() { return Ok(Some(value)); },
            None => (),
        } }
        let value = create()?;
        let mut cache = cache.lock();
        match cache.get_mut(&key) {
            Some(Entry::Null) => if value.is_none() { Ok(None) }
                else { Err(DateLocaleError::icu(-1, &key)) },
            Some(Entry::Soft(previous)) => {
                if let Some(previous) = previous.upgrade() { return Ok(Some(previous)); }
                *previous = value.as_ref().map_or_else(Weak::new, Arc::downgrade); Ok(value)
            },
            None => {
                cache.try_reserve(1).map_err(|_| DateLocaleError::icu(7, &key))?;
                cache.insert(key, value.as_ref().map_or(Entry::Null, |v| Entry::Soft(Arc::downgrade(v))));
                Ok(value)
            }
        }
    }
    unsafe fn copy_engine(value: Engine) -> Result<Arc<Numbering>, DateLocaleError> {
        let name: Vec<u16> = CStr::from_ptr(unumsys_getName_72(value.0)).to_bytes()
            .iter().map(|b| u16::from(*b)).collect();
        let mut status = 0;
        let length = unumsys_getDescription_72(value.0, ptr::null_mut(), 0, &mut status);
        if status > 0 && status != 15 { return Err(DateLocaleError::icu(status, &name)); }
        let mut description = Vec::new();
        description.try_reserve(length as usize + 1).map_err(|_| DateLocaleError::icu(7, &name))?;
        description.resize(length as usize + 1, 0); status = 0;
        let length = unumsys_getDescription_72(value.0, description.as_mut_ptr(),
            description.len() as i32, &mut status);
        if status > 0 { return Err(DateLocaleError::icu(status, &name)); }
        description.truncate(length as usize);
        Ok(Arc::new(Numbering { name, description, radix: unumsys_getRadix_72(value.0),
            algorithmic: unumsys_isAlgorithmic_72(value.0) != 0 }))
    }
    pub fn by_name(name: &[u16]) -> Result<Option<Arc<Numbering>>, DateLocaleError> {
        cached(&NAMES, name.to_vec(), || {
            let name8 = CString::new(String::from_utf16_lossy(name)).map_err(|_| DateLocaleError::icu(1, name))?;
            let mut status = 0;
            let value = unsafe { unumsys_openByName_72(name8.as_ptr(), &mut status) };
            if status > 0 {
                if !value.is_null() { unsafe { unumsys_close_72(value); } }
                // ICU4J getInstanceByName catches a genuinely missing entry, not every failure.
                return if status == 2 || status == 16 { Ok(None) } else { Err(DateLocaleError::icu(status, name)) };
            }
            unsafe { copy_engine(Engine(value)).map(Some) }
        })
    }
    pub fn for_locale(name: &[u16]) -> Result<Arc<Numbering>, DateLocaleError> {
        let keyword = native_icu_locale_id::keyword_value(name, &[110,117,109,98,101,114,115]);
        if let Some(keyword) = keyword.as_ref() {
            if !["native", "traditional", "finance"].iter().any(|word|
                keyword.iter().copied().eq(word.encode_utf16())) {
                if let Some(value) = by_name(keyword)? { return Ok(value); }
            }
        }
        let keyword = keyword.filter(|value| ["native", "traditional", "finance"].iter()
            .any(|word| value.iter().copied().eq(word.encode_utf16())))
            .unwrap_or_else(|| "default".to_utf16_vec());
        let mut key = native_icu_locale_id::base_name(name);
        key.extend("@numbers=".encode_utf16()); key.extend_from_slice(&keyword);
        cached(&LOCALES, key, || {
            let resolved = date_resource_locale(name)?;
            let resolved8 = CString::new(String::from_utf16_lossy(&resolved))
                .map_err(|_| DateLocaleError::icu(1, &resolved))?;
            let keyword8 = CString::new(String::from_utf16_lossy(&keyword))
                .map_err(|_| DateLocaleError::icu(1, &keyword))?;
            let mut buffer = resolved8.as_bytes_with_nul().to_vec();
            let capacity = buffer.len() + keyword8.as_bytes().len() + 16;
            buffer.try_reserve(capacity - buffer.len()).map_err(|_| DateLocaleError::icu(7, name))?;
            buffer.resize(capacity, 0);
            let mut status = 0;
            unsafe { uloc_setKeywordValue_72(b"numbers\0".as_ptr().cast(), keyword8.as_ptr(),
                buffer.as_mut_ptr().cast(), buffer.len() as i32, &mut status); }
            if status > 0 { return Err(DateLocaleError::icu(status, name)); }
            let value = unsafe { unumsys_open_72(buffer.as_ptr().cast(), &mut status) };
            if status > 0 {
                if !value.is_null() { unsafe { unumsys_close_72(value); } }
                return Err(DateLocaleError::icu(status, &resolved));
            }
            unsafe { copy_engine(Engine(value)).map(Some) }
        })?.ok_or_else(|| DateLocaleError::icu(-1, name))
    }
    struct Outcome { value: Option<Arc<Numbering>>, error: Option<DateLocaleError>,
        original: MaybeUninit<native_block_guard_abi::Failure>, has_original: bool, transferred: bool }
    impl Drop for Outcome { fn drop(&mut self) { if self.has_original && !self.transferred {
        let original = unsafe { self.original.assume_init_read() };
        if let Some(destroy) = original.destroy { unsafe { destroy(original.payload); } }
    } } }
    fn result(value: Result<Option<Arc<Numbering>>, DateLocaleError>) -> *mut c_void {
        let mut out = Box::new(Outcome { value: None, error: None, original: MaybeUninit::uninit(),
            has_original: false, transferred: false });
        match value { Ok(value) => out.value = value, Err(mut error) => {
            if let Some(original) = error.take_original_failure() {
                out.original.write(original); out.has_original = true;
            } out.error = Some(error);
        } }
        Box::into_raw(out).cast()
    }
    unsafe fn input<'a>(data: *const u16, length: usize) -> &'a [u16] {
        if length == 0 { &[] } else { std::slice::from_raw_parts(data, length) }
    }
    /// # Safety
    /// Canonical locale is borrowed UTF-16; release the returned owned outcome.
    #[no_mangle]
    pub unsafe extern "C" fn native_icu_numbering_get(name: *const u16, length: usize) -> *mut c_void {
        result(for_locale(input(name, length)).map(Some))
    }
    /// # Safety
    /// Name is borrowed UTF-16; null object denotes a real missing system.
    #[no_mangle]
    pub unsafe extern "C" fn native_icu_numbering_by_name(name: *const u16, length: usize) -> *mut c_void {
        result(by_name(input(name, length)))
    }
    /// # Safety
    /// View borrows one live outcome; code100 source is its untransferred Guard Failure.
    #[no_mangle]
    pub unsafe extern "C" fn native_icu_numbering_view(result: *const c_void, output: *mut View) {
        let result = &*result.cast::<Outcome>(); let span = |value: &[u16]| Span { data: value.as_ptr(), length: value.len() };
        let mut view = View { code: 0, detail: 0, query_code: 0, source: ptr::null(), object: ptr::null(),
            name: span(&[]), description: span(&[]), radix: 0, algorithmic: false };
        if let Some(value) = &result.value { view.object = Arc::as_ptr(value).cast();
            view.name = span(&value.name); view.description = span(&value.description);
            view.radix = value.radix; view.algorithmic = value.algorithmic; }
        if let Some(error) = &result.error { view.code = if result.has_original { 100 } else { 7 };
            view.detail = error.code;
            if result.has_original && !result.transferred { view.source = result.original.as_ptr().cast(); } }
        *output = view;
    }
    /// # Safety
    /// Exclusively borrow; read the marked guard slot once before outcome release.
    #[no_mangle]
    pub unsafe extern "C" fn native_icu_numbering_take_data_error(result: *mut c_void) -> *mut c_void {
        let result = &mut *result.cast::<Outcome>();
        if !result.has_original || result.transferred { return ptr::null_mut(); }
        result.transferred = true; result.original.as_mut_ptr().cast()
    }
    /// # Safety
    /// This shared ICU4C value has only infallible unumsys_close, no Java Cleaner step.
    #[no_mangle]
    pub unsafe extern "C" fn native_icu_numbering_cleanup_next(_: *mut c_void, _: *mut Failure) -> bool { false }
    /// # Safety
    /// Borrow one live result; no deferred resource closes remain.
    #[no_mangle]
    pub unsafe extern "C" fn native_icu_numbering_result_drained(_: *const c_void) -> bool { true }
    /// # Safety
    /// Consume one owned result once, including its untransferred original error.
    #[no_mangle]
    pub unsafe extern "C" fn native_icu_numbering_result_release(result: *mut c_void) -> bool {
        drop(Box::from_raw(result.cast::<Outcome>())); true
    }
}
#[cfg(native_icu_date_core)]
pub use selected::{by_name as date_numbering_by_name, for_locale as date_numbering, Numbering};
