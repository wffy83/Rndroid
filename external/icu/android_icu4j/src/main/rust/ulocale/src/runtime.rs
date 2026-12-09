// Copyright (C) 2016 and later: Unicode, Inc. and others.
// License & terms of use: http://www.unicode.org/copyright.html
//! ULocale's own name/forLocale/default caches and libcore Locale input.
//! Linked once in the original ICU module, with no client copies of state.
#![allow(missing_docs)]
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod legacy_type;
#[cfg(native_icu_date_core)]
mod tag_round_trip;

/// Same ULocale.forLanguageTag, optional createCanonical, then toLanguageTag.
/// Intermediate private objects do not escape this original-owner composition.
#[cfg(native_icu_date_core)]
pub fn language_tag_round_trip(tag: &[u16], canonical: bool)
    -> Result<Vec<u16>, native_handler_failure_client::CallbackFailure> {
    tag_round_trip::convert(tag, canonical)
        .map_err(|status| DateLocaleError::icu(status, tag).into_callback_failure())
}

// Product selection is supplied only for Native Android by the original module's graph.
// Android reference and Host keep the full original owner; target_os alone is not a selector.
#[cfg(native_icu_ulocale_legacy_only)]
use legacy_type::selected as implementation;
#[cfg(not(native_icu_ulocale_legacy_only))]
use full as implementation;

use native_icu_ulocale_abi::View;
use std::ffi::c_void;

/// The selected original conversion/resource failure, owning its producer-issued cause.
/// Unknown native protocol/data errors keep their diagnostic without a guessed Java class.
#[cfg(native_icu_date_core)]
pub struct DateLocaleError {
    /// Original conversion or shared ICU4C condition.
    pub code: i32,
    original: Option<native_block_guard_abi::Failure>,
}
#[cfg(native_icu_date_core)]
impl DateLocaleError {
    /// Transfers this owner's original cause to the existing callback carrier.
    /// Consumers do not wrap the same raw cause in separate Send/Sync adapters.
    pub fn into_callback_failure(mut self) -> native_handler_failure_client::CallbackFailure {
        let readout = self.exception_readout()
            .unwrap_or(native_throwable_print_abi::BorrowedException::UNAVAILABLE);
        if let Some(original) = self.take_original_failure() {
            return unsafe { native_handler_failure_client::CallbackFailure::from_uncaught(
                native_thread_abi::UncaughtFailure {
                    error: native_thread_abi::Failure { payload: original.payload,
                        destroy: original.destroy, describe: original.describe },
                    thread_death: readout.operations.thread_death,
                    print_stack: readout.operations.print_stack, readout,
                }) };
        }
        native_handler_failure_client::CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other, format!("ULocale conversion failure {}", self.code)))
    }
    /// Adopts a real producer-issued cause without recapturing it or inferring its class.
    pub fn from_original(original: native_block_guard_abi::Failure) -> Self {
        Self { code: 100, original: Some(original) }
    }
    /// Borrows the original cause while this conversion failure remains owned.
    pub fn exception_readout(&self) -> Option<native_throwable_print_abi::BorrowedException> {
        self.original.as_ref().and_then(|e| unsafe {
            e.readout.cast::<native_throwable_print_abi::BorrowedException>().as_ref().copied()
        })
    }
    /// Transfers the original lease once, without reconstructing the Throwable.
    pub fn take_original_failure(&mut self) -> Option<native_block_guard_abi::Failure> {
        self.original.take()
    }
    /// Retains a producer-declared ICU allocation failure. Other status values do
    /// not identify a Java class or the operation-specific resource message.
    pub fn icu(code: i32, _name: &[u16]) -> Self {
        let original = match code {
            7 => Some(native_throwable_reference_sdk::out_of_memory()
                .map_or_else(|e| e.into_original(), |e| e.into_original())),
            _ => None,
        };
        Self { code, original }
    }
    fn missing_bundle(locale: &[u16]) -> Self {
        let mut message: Vec<_> = "Could not find the bundle android/icu/impl/data/icudt72b/".to_utf16_vec();
        message.extend_from_slice(&native_icu_locale_id::base_name(locale));
        message.extend(".res".encode_utf16());
        Self { code: 2, original: Some(native_throwable_reference_sdk::missing_resource(
            Some(&message), Some(&[]), Some(&[]))
            .map_or_else(|e| e.into_original(), |e| e.into_original())) }
    }
}
#[cfg(native_icu_date_core)]
impl Drop for DateLocaleError {
    fn drop(&mut self) {
        if let Some(error) = self.original.take() {
            if let Some(destroy) = error.destroy { unsafe { destroy(error.payload) }; }
        }
    }
}
#[cfg(native_icu_date_core)]
impl std::fmt::Debug for DateLocaleError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(output, "ULocale conversion failure {}", self.code)
    }
}

/// Original forLocale/name cache, for same-platform date consumers; no tag round trip.
#[cfg(native_icu_date_core)]
pub fn date_locale_name(locale: &native_locale_client::LocaleValue)
    -> Result<std::sync::Arc<Vec<u16>>, DateLocaleError> {
    full::date_name(Some(locale))
}

/// Original forLanguageTag/addLikelySubtags/getScript used by the Typeface initializer.
#[cfg(native_icu_date_core)]
pub fn likely_script_for_language_tag(tag: &[u16]) -> Result<Vec<u16>, DateLocaleError> {
    full::likely_script_for_language_tag(tag)
}

/// Original forLocale/addLikelySubtags/getScript for a retained FontConfig Locale.
#[cfg(native_icu_date_core)]
pub fn likely_script_for_locale(
    locale: &native_locale_client::LocaleValue,
) -> Result<Vec<u16>, DateLocaleError> {
    full::likely_script_for_locale(locale)
}

/// Reads the original GENERAL ULocale default at the real resource-fallback point.
#[cfg(native_icu_date_core)]
pub fn date_default_name() -> Result<std::sync::Arc<Vec<u16>>, DateLocaleError> {
    full::date_name(None)
}

/// Original default-open fallback selection using shared ICU4C resources, with Android's
/// ULocale default supplied explicitly rather than ICU4C's independent global default.
#[cfg(native_icu_date_core)]
pub fn date_resource_locale(requested: &[u16]) -> Result<Vec<u16>, DateLocaleError> {
    use std::ffi::{c_char, CStr, CString};
    extern "C" {
        fn ures_openNoDefault_72(path: *const c_char, name: *const c_char, status: *mut i32) -> *mut c_void;
        fn ures_getLocaleByType_72(bundle: *const c_void, which: i32, status: *mut i32) -> *const c_char;
        fn ures_close_72(bundle: *mut c_void);
    }
    fn resolve(name: &[u16]) -> Result<Vec<u16>, DateLocaleError> {
        let original = name;
        let text = String::from_utf16_lossy(name);
        let name = CString::new(text).map_err(|_| DateLocaleError::icu(1, name))?;
        let mut status = 0;
        let bundle = unsafe { ures_openNoDefault_72(std::ptr::null(), name.as_ptr(), &mut status) };
        if status > 0 {
            if !bundle.is_null() { unsafe { ures_close_72(bundle) }; }
            return Err(if status == 2 { DateLocaleError::missing_bundle(original) }
                else { DateLocaleError::icu(status, original) });
        }
        let valid = unsafe { ures_getLocaleByType_72(bundle, 1, &mut status) };
        let result = if status > 0 || valid.is_null() { Err(DateLocaleError::icu(status, &[])) }
            else { Ok(unsafe { CStr::from_ptr(valid) }.to_bytes().iter().map(|b| u16::from(*b)).collect()) };
        unsafe { ures_close_72(bundle) };
        result
    }
    // ICUResourceBundle.getBundleInstance(DEFAULT_ROOT) evaluates the original
    // GENERAL ULocale default before opening the bundle, even on a direct hit.
    let default = date_default_name()?;
    let mut selected = resolve(requested)?;
    let parts = native_icu_locale_id::parts(requested);
    if (selected.is_empty() || selected == [114, 111, 111, 116]) && !parts.language.is_empty() {
        if parts.language != native_icu_locale_id::parts(&default).language {
            selected = resolve(&default)?;
        }
    }
    if let Some(at) = requested.iter().position(|c| *c == 64) {
        selected.try_reserve(requested.len() - at).map_err(|_| DateLocaleError::icu(7, requested))?;
        selected.extend_from_slice(&requested[at..]);
    }
    Ok(selected)
}

/// Original ULocale.toLegacyType result; its text borrows the returned owner lease.
/// # Safety
/// key is readable UTF-16 and value is valid UTF-8 for their lengths.
#[no_mangle]
pub unsafe extern "C" fn native_icu_ulocale_legacy_type(
    key: *const u16, key_length: usize, value: *const u8, value_length: usize,
) -> *mut c_void {
    implementation::legacy_type(key, key_length, value, value_length)
}
/// # Safety
/// result is live and output is writable; every span/source borrows result.
#[no_mangle]
pub unsafe extern "C" fn native_icu_ulocale_view(result: *const c_void, output: *mut View) {
    implementation::view(result, output)
}
/// # Safety
/// result is one owned, live outcome. True consumes it; false keeps it for cleanup.
#[no_mangle]
pub unsafe extern "C" fn native_icu_ulocale_result_release(result: *mut c_void) -> bool {
    implementation::release_result(result)
}

#[cfg(not(native_icu_ulocale_legacy_only))]
mod full {
#[allow(unused_imports)]
use native_utf16::EncodeUtf16 as _;
#[cfg(not(native_icu_date_core))]
use native_icu_key_type_data_abi as key;
use native_icu_locale_id as names;
use native_icu_ulocale_abi::{Failure, Span, Text, View};
use native_locale_client::{Category, DefaultError, FieldsError, LocaleValue};
use once_cell::sync::Lazy;
use parking_lot::{Mutex, ReentrantMutex};
use std::{
    cell::RefCell,
    collections::HashMap,
    ffi::c_void,
    mem::MaybeUninit,
    ptr,
    sync::{Arc, Weak},
};

struct ULocale {
    name: Arc<Vec<u16>>,
    // Keep the actual original Locale attachment, not only a rendered tag.
    #[allow(dead_code)]
    locale: Option<LocaleValue>,
}
static ROOT: Lazy<Arc<ULocale>> = Lazy::new(|| {
    Arc::new(ULocale {
        name: Arc::new(Vec::new()),
        locale: None,
    })
});
static NAMES: Lazy<Mutex<HashMap<Vec<u16>, Weak<Vec<u16>>>>> =
    Lazy::new(|| Mutex::new(HashMap::new()));
static FOR_LOCALE: Lazy<Mutex<Vec<(LocaleValue, Weak<ULocale>)>>> =
    Lazy::new(|| Mutex::new(Vec::new()));
struct Defaults {
    initializing: bool,
    source: Option<LocaleValue>,
    current: Option<Arc<ULocale>>,
    categories: [CategoryDefault; 2],
}
#[derive(Default)]
struct CategoryDefault {
    initializing: bool,
    source: Option<LocaleValue>,
    current: Option<Arc<ULocale>>,
}
static DEFAULT: Lazy<ReentrantMutex<RefCell<Defaults>>> = Lazy::new(|| {
    ReentrantMutex::new(RefCell::new(Defaults {
        initializing: false,
        source: None,
        current: None,
        categories: [CategoryDefault::default(), CategoryDefault::default()],
    }))
});

enum Error {
    Default(DefaultError),
    Fields(FieldsError),
    #[cfg(not(native_icu_date_core))]
    Key(*mut c_void),
    Icu(i32),
    #[cfg(native_icu_date_core)]
    Original(super::DateLocaleError),
}
#[cfg(native_icu_date_core)]
pub(super) fn date_name(source: Option<&LocaleValue>) -> Result<Arc<Vec<u16>>, super::DateLocaleError> {
    let mut context = Context::new();
    let value = match source { Some(source) => context.for_locale(source), None => context.default() };
    value.map(|value| value.name.clone()).map_err(locale_error)
}

#[cfg(native_icu_date_core)]
fn locale_error(error: Error) -> super::DateLocaleError {
    match error {
        Error::Default(mut error) => super::DateLocaleError { code: error.code,
            original: error.take_original_failure() },
        Error::Fields(FieldsError::Allocation) => super::DateLocaleError::icu(7, &[]),
        Error::Fields(FieldsError::OwnerProtocol) => super::DateLocaleError::icu(-1, &[]),
        Error::Icu(code) => super::DateLocaleError::icu(code, &[]),
        Error::Original(error) => error,
    }
}
struct Context {
    #[cfg(not(native_icu_date_core))]
    results: Vec<*mut c_void>,
    #[cfg(not(native_icu_date_core))]
    next: usize,
}
impl Context {
    fn new() -> Self {
        Self {
            #[cfg(not(native_icu_date_core))]
            results: Vec::new(),
            #[cfg(not(native_icu_date_core))]
            next: 0,
        }
    }
    #[cfg(not(native_icu_date_core))]
    unsafe fn value(&mut self, result: *mut c_void) -> Result<Option<Vec<u16>>, Error> {
        self.results.push(result);
        let mut view = MaybeUninit::uninit();
        key::native_icu_key_type_view(result, view.as_mut_ptr());
        let view = view.assume_init();
        if view.code != 0 {
            return Err(Error::Key(result));
        }
        Ok(if view.missing {
            None
        } else {
            Some(std::slice::from_raw_parts(view.value, view.value_length).to_vec())
        })
    }
    fn for_locale(&mut self, source: &LocaleValue) -> Result<Arc<ULocale>, Error> {
        {
            let cache = FOR_LOCALE.lock();
            if let Some(found) = cache
                .iter()
                .find(|(key, _)| key == source)
                .and_then(|(_, v)| v.upgrade())
            {
                return Ok(found);
            }
        }
        let name = names::for_locale_name(source, self).map_err(|e| match e {
            names::ForLocaleError::Fields(e) => Error::Fields(e),
            names::ForLocaleError::KeyType(e) => e,
        })?;
        let created = Arc::new(ULocale {
            name,
            locale: Some(source.clone()),
        });
        let mut cache = FOR_LOCALE.lock();
        if let Some((_, slot)) = cache.iter_mut().find(|(key, _)| key == source) {
            if let Some(winner) = slot.upgrade() {
                return Ok(winner);
            }
            *slot = Arc::downgrade(&created);
        } else {
            cache.push((source.clone(), Arc::downgrade(&created)));
        }
        Ok(created)
    }
    fn default(&mut self) -> Result<Arc<ULocale>, Error> {
        let lock = DEFAULT.lock();
        if lock.borrow().initializing {
            return Ok(ROOT.clone());
        }
        let source = LocaleValue::default_value().map_err(Error::Default)?;
        let first = {
            let mut state = lock.borrow_mut();
            if state.source.as_ref() == Some(&source) {
                if let Some(current) = &state.current {
                    return Ok(current.clone());
                }
            }
            let first = state.current.is_none();
            state.source = Some(source.clone()); // Source updates before forLocale.
            if first {
                state.initializing = true;
            }
            first
        };
        // Keep the original monitor, not a RefCell borrow, across resource calls.
        // Initial reentry sees ROOT; later failed conversion leaves old current.
        let value = self.for_locale(&source);
        let mut state = lock.borrow_mut();
        if first {
            state.initializing = false;
        }
        if let Ok(value) = &value {
            state.current = Some(value.clone());
        }
        drop(state);
        if first && value.is_ok() {
            // These are observable default snapshots in the same owner, not
            // permission to load unrelated formatting classes. Capture both
            // original fields when the shared defaults are first established,
            // so later property edits cannot move category initialization.
            self.default_category(Category::Display)?;
            self.default_category(Category::Format)?;
        }
        value
    }
    fn default_category(&mut self, category: Category) -> Result<Arc<ULocale>, Error> {
        let lock = DEFAULT.lock();
        if lock.borrow().initializing {
            return Ok(ROOT.clone());
        }
        // Establish the shared defaults before this query; resource callbacks
        // can reenter the same original monitor during Locale conversion.
        if lock.borrow().current.is_none() {
            self.default()?;
        }
        let index = category as usize;
        if lock.borrow().categories[index].initializing {
            return Ok(ROOT.clone());
        }
        let source = LocaleValue::default_category(category).map_err(Error::Default)?;
        let first = {
            let mut state = lock.borrow_mut();
            let state = &mut state.categories[index];
            if state.source.as_ref() == Some(&source) {
                if let Some(current) = &state.current {
                    return Ok(current.clone());
                }
            }
            let first = state.current.is_none();
            state.source = Some(source.clone());
            state.initializing = first;
            first
        };
        // As in getDefault(Category), publish the Locale source before forLocale;
        // preserve old ULocale on conversion failure. No RefCell borrow crosses C.
        let value = self.for_locale(&source);
        let mut state = lock.borrow_mut();
        let state = &mut state.categories[index];
        if first {
            state.initializing = false;
        }
        if let Ok(value) = &value {
            state.current = Some(value.clone());
        }
        value
    }
    #[cfg(not(native_icu_date_core))]
    fn mapping_default(&mut self) -> Result<(), Error> {
        // Mapping resources can alias into a default-open Bundle. Establish
        // the original Android default initialization before entering KEYMAP,
        // so that its callback observes the original ROOT reentry case rather
        // than constructing a default from a half-built mapping. This is not
        // Java class initialization for unrelated stateless parser operations.
        let lock = DEFAULT.lock();
        let needed = {
            let state = lock.borrow();
            !state.initializing && state.current.is_none()
        };
        if needed {
            self.default()?;
        }
        Ok(())
    }
    unsafe fn cleanup(&mut self, failure: *mut Failure) -> bool {
        #[cfg(native_icu_date_core)]
        { let _ = failure; false }
        #[cfg(not(native_icu_date_core))]
        {
        while let Some(result) = self.results.get(self.next) {
            if key::native_icu_key_type_cleanup_next(*result, failure) {
                return true;
            }
            self.next += 1;
        }
        false
        }
    }
    unsafe fn drained(&self) -> bool {
        #[cfg(native_icu_date_core)]
        { true }
        #[cfg(not(native_icu_date_core))]
        {
        self.results
            .iter()
            .all(|r| key::native_icu_key_type_result_drained(*r))
        }
    }
    unsafe fn release(&mut self) {
        #[cfg(not(native_icu_date_core))]
        for result in self.results.drain(..) {
            assert!(key::native_icu_key_type_result_release(result));
        }
    }
}
impl names::NameContext for Context {
    type Error = Error;
    fn to_legacy_key(&mut self, value: &str) -> Result<Option<Vec<u16>>, Self::Error> {
        #[cfg(native_icu_date_core)]
        {
            use std::ffi::{CStr, CString};
            extern "C" { fn uloc_toLegacyKey_72(key: *const std::os::raw::c_char)
                -> *const std::os::raw::c_char; }
            let key: Vec<u16> = value.to_utf16_vec();
            // Initialize the same ICU4C KeyTypeData and preserve its real status. The
            // empty value is only a table initialization probe, not a fallback result.
            unsafe { super::legacy_type::lookup(key.as_ptr(), key.len(), b"".as_ptr(), 0) }
                .map_err(Error::Icu)?;
            let input = CString::new(value).map_err(|_| Error::Icu(1))?;
            let key = unsafe { uloc_toLegacyKey_72(input.as_ptr()) };
            Ok(if key.is_null() { None } else { Some(unsafe { CStr::from_ptr(key) }
                .to_bytes().iter().map(|b| u16::from(*b)).collect()) })
        }
        #[cfg(not(native_icu_date_core))]
        {
        self.mapping_default()?;
        let value: Vec<u16> = value.to_utf16_vec();
        unsafe {
            self.value(key::native_icu_key_type_legacy_key(
                value.as_ptr(),
                value.len(),
            ))
        }
        }
    }
    fn to_legacy_type(
        &mut self,
        name: &[u16],
        value: &str,
    ) -> Result<Option<Vec<u16>>, Self::Error> {
        #[cfg(native_icu_date_core)]
        { unsafe { super::legacy_type::lookup(name.as_ptr(), name.len(), value.as_ptr(), value.len()) }
            .map_err(Error::Icu) }
        #[cfg(not(native_icu_date_core))]
        {
        self.mapping_default()?;
        let value: Vec<u16> = value.to_utf16_vec();
        unsafe {
            self.value(key::native_icu_key_type_legacy_type(
                name.as_ptr(),
                name.len(),
                value.as_ptr(),
                value.len(),
            ))
        }
        }
    }
    fn normalized_name(&mut self, input: &[u16]) -> Arc<Vec<u16>> {
        if let Some(value) = NAMES.lock().get(input).and_then(Weak::upgrade) {
            return value;
        }
        let created = Arc::new(names::normalized_name(input));
        let mut cache = NAMES.lock();
        if let Some(winner) = cache.get(input).and_then(Weak::upgrade) {
            return winner;
        }
        cache.insert(input.to_vec(), Arc::downgrade(&created));
        created
    }
}
struct Outcome {
    value: Option<Arc<ULocale>>,
    mapping: Option<Option<Vec<u16>>>,
    parts: Option<names::Parts>,
    error: Option<Error>,
    context: Context,
    #[cfg(native_icu_date_core)]
    original: MaybeUninit<native_block_guard_abi::Failure>,
    #[cfg(native_icu_date_core)]
    has_original: bool,
    #[cfg(native_icu_date_core)]
    transferred: bool,
}
#[cfg(native_icu_date_core)]
impl Drop for Outcome {
    fn drop(&mut self) { if self.has_original && !self.transferred {
        let original = unsafe { self.original.assume_init_read() };
        if let Some(destroy) = original.destroy { unsafe { destroy(original.payload); } }
    } }
}
fn owned_outcome(mut result: Outcome) -> *mut c_void {
    #[cfg(native_icu_date_core)]
    {
        let original = match result.error.as_mut() {
            Some(Error::Default(error)) => error.take_original_failure(),
            Some(Error::Original(error)) => error.take_original_failure(),
            Some(Error::Fields(FieldsError::Allocation) | Error::Icu(7)) =>
                super::DateLocaleError::icu(7, &[]).take_original_failure(),
            _ => None,
        };
        if let Some(original) = original { result.original.write(original); result.has_original = true; }
    }
    Box::into_raw(Box::new(result)).cast()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_ulocale_result_object(result: *const c_void) -> *const c_void {
    (*result.cast::<Outcome>())
        .value
        .as_ref()
        .map_or(ptr::null(), |v| Arc::into_raw(v.clone()).cast())
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_ulocale_object_release(object: *const c_void) {
    drop(Arc::from_raw(object.cast::<ULocale>()));
}
fn outcome(context: Context, value: Result<Arc<ULocale>, Error>) -> *mut c_void {
    let result = match value {
        Ok(value) => Outcome {
            mapping: None,
            parts: Some(names::parts(&value.name)),
            value: Some(value),
            error: None,
            context,
            #[cfg(native_icu_date_core)] original: MaybeUninit::uninit(),
            #[cfg(native_icu_date_core)] has_original: false,
            #[cfg(native_icu_date_core)] transferred: false,
        },
        Err(error) => Outcome {
            mapping: None,
            value: None,
            parts: None,
            error: Some(error),
            context,
            #[cfg(native_icu_date_core)] original: MaybeUninit::uninit(),
            #[cfg(native_icu_date_core)] has_original: false,
            #[cfg(native_icu_date_core)] transferred: false,
        },
    };
    owned_outcome(result)
}
#[no_mangle]
pub extern "C" fn native_icu_ulocale_default() -> *mut c_void {
    let mut context = Context::new();
    let result = context.default();
    outcome(context, result)
}
/// Original ULocale.forLocale for a retained explicit Locale value, using the same cache
/// and field-based conversion as the default getters (not a language-tag round trip).
/// # Safety
/// source must be a live non-null borrowed handle from the shared libcore Locale owner.
#[no_mangle]
pub unsafe extern "C" fn native_icu_ulocale_for_locale(source: *const c_void) -> *mut c_void {
    let source = LocaleValue::clone_borrowed(source);
    let mut context = Context::new();
    let result = context.for_locale(&source);
    outcome(context, result)
}

// ICU4J's parseTagString retains an arbitrary UTF-16 trailing variant/keyword suffix.
// Maximize only its parsed language/script/region through the paired shared ICU4C engine;
// do not feed that trailing suffix into ICU4C's unrelated length/ASCII validation.
fn likely_name(name: &[u16]) -> Result<Option<Vec<u16>>, Error> {
    use std::ffi::{c_char, CStr, CString};
    extern "C" {
        fn ures_openDirect_72(path: *const c_char, name: *const c_char, status: *mut i32) -> *mut c_void;
        fn ures_getStringByKey_72(bundle: *const c_void, key: *const c_char,
            length: *mut i32, status: *mut i32) -> *const u16;
        fn ures_close_72(bundle: *mut c_void);
        fn uloc_addLikelySubtags_72(name: *const c_char, output: *mut c_char,
            capacity: i32, status: *mut i32) -> i32;
    }
    let mut parts = names::parts(name);
    if parts.language.is_empty() { parts.language = "und".to_utf16_vec(); }
    if parts.script.iter().copied().eq("Zzzz".encode_utf16()) { parts.script.clear(); }
    if parts.region.iter().copied().eq("ZZ".encode_utf16()) { parts.region.clear(); }
    let tail = if !parts.variant.is_empty() {
        name.windows(parts.variant.len()).position(|part| part == parts.variant)
            .map(|index| index.saturating_sub(1)).unwrap_or(name.len())
    } else { name.iter().position(|unit| *unit == u16::from(b'@')).unwrap_or(name.len()) };
    let tag = |script: bool, region: bool| {
        let mut value = parts.language.clone();
        if script && !parts.script.is_empty() { value.push(u16::from(b'_')); value.extend_from_slice(&parts.script); }
        if region && !parts.region.is_empty() { value.push(u16::from(b'_')); value.extend_from_slice(&parts.region); }
        value
    };
    // The shared engine returns the original name on a data miss. Probe its same data only
    // to preserve ICU4J's *object identity* on that miss versus a new equal-valued ULocale.
    // No likely-subtag table or engine is copied/cached by Rust.
    let mut found = false;
    for (script, region) in [(true, true), (true, false), (false, true), (false, false)] {
        if (script && parts.script.is_empty()) || (region && parts.region.is_empty()) { continue; }
        let key = tag(script, region);
        if key.iter().any(|unit| *unit == 0 || *unit > 127) { continue; }
        let key = CString::new(key.into_iter().map(|unit| unit as u8).collect::<Vec<_>>())
            .expect("checked ASCII resource key has no NUL");
        let mut status = 0;
        let bundle = unsafe { ures_openDirect_72(ptr::null(), b"likelySubtags\0".as_ptr().cast(), &mut status) };
        if status > 0 || bundle.is_null() {
            if !bundle.is_null() { unsafe { ures_close_72(bundle) }; }
            #[cfg(native_icu_date_core)]
            if status == 2 { return Err(Error::Original(super::DateLocaleError::missing_bundle(
                &"likelySubtags".to_utf16_vec()))); }
            return Err(Error::Icu(status));
        }
        let mut length = 0;
        let value = unsafe { ures_getStringByKey_72(bundle, key.as_ptr(), &mut length, &mut status) };
        found = status <= 0 && !value.is_null();
        unsafe { ures_close_72(bundle) };
        if status > 0 && status != 2 { return Err(Error::Icu(status)); }
        if found { break; }
    }
    if !found { return Ok(None); }
    let input = tag(true, true);
    if input.iter().any(|unit| *unit == 0 || *unit > 127) {
        // The selected IME/configuration inputs are ASCII. An unsupported original field
        // must not be replaced by a guessed locale or lossy UTF-8 conversion.
        return Err(Error::Icu(-1));
    }
    let input = CString::new(input.into_iter().map(|unit| unit as u8).collect::<Vec<_>>())
        .expect("checked ASCII locale has no NUL");
    let mut buffer = vec![0u8; 128];
    let mut status = 0;
    let mut length = unsafe { uloc_addLikelySubtags_72(input.as_ptr(), buffer.as_mut_ptr().cast(),
        buffer.len() as i32, &mut status) };
    if status == 15 {
        let capacity = usize::try_from(length).ok().and_then(|length| length.checked_add(1))
            .ok_or(Error::Icu(7))?;
        buffer.try_reserve(capacity.saturating_sub(buffer.len())).map_err(|_| Error::Icu(7))?;
        buffer.resize(capacity, 0);
        status = 0;
        length = unsafe { uloc_addLikelySubtags_72(input.as_ptr(), buffer.as_mut_ptr().cast(),
            i32::try_from(buffer.len()).map_err(|_| Error::Icu(7))?, &mut status) };
    }
    if status > 0 || length < 0 { return Err(Error::Icu(status)); }
    let mut value: Vec<u16> = unsafe { CStr::from_ptr(buffer.as_ptr().cast()) }
        .to_bytes().iter().map(|unit| u16::from(*unit)).collect();
    let trailing = &name[tail..];
    if trailing.len() > 1 {
        let region_appended = !names::parts(&value).region.is_empty();
        let separators = if trailing[0] == u16::from(b'_') {
            if trailing[1] == u16::from(b'_') { 2 } else { 0 }
        } else { 1 };
        value.try_reserve(trailing.len() + 1).map_err(|_| Error::Icu(7))?;
        if region_appended {
            value.extend_from_slice(if separators == 2 { &trailing[1..] } else { trailing });
        } else {
            if separators == 1 { value.push(u16::from(b'_')); }
            value.extend_from_slice(trailing);
        }
    }
    Ok(Some(value))
}

#[cfg(native_icu_date_core)]
pub(super) fn likely_script_for_language_tag(tag: &[u16]) -> Result<Vec<u16>, super::DateLocaleError> {
    let name = names::for_language_tag(tag, &mut Context::new()).map_err(locale_error)?;
    likely_script(&name)
}

#[cfg(native_icu_date_core)]
pub(super) fn likely_script_for_locale(locale: &LocaleValue) -> Result<Vec<u16>, super::DateLocaleError> {
    let locale = Context::new().for_locale(locale).map_err(locale_error)?;
    likely_script(&locale.name)
}

#[cfg(native_icu_date_core)]
fn likely_script(name: &[u16]) -> Result<Vec<u16>, super::DateLocaleError> {
    let maximized = likely_name(name).map_err(locale_error)?;
    Ok(names::script(maximized.as_deref().unwrap_or(name)))
}

/// The real ULocale.addLikelySubtags public API, retaining a no-data input object unchanged.
/// # Safety
/// A non-null source is the borrowed original ULocale object from result_object, not an
/// outcome, Locale handle, or client layout. That object remains retained during the call.
// API: M:android.icu.util.ULocale#addLikelySubtags(android.icu.util.ULocale)
#[no_mangle]
pub unsafe extern "C" fn native_icu_ulocale_add_likely_subtags(source: *const c_void) -> *mut c_void {
    let mut context = Context::new();
    if source.is_null() {
        #[cfg(native_icu_date_core)]
        let error = Error::Original(super::DateLocaleError::from_original(
            native_throwable_reference_sdk::null_pointer().map_or_else(|error| error.into_original(),
                |error| error.into_original())));
        #[cfg(not(native_icu_date_core))]
        let error = Error::Icu(-1);
        return outcome(context, Err(error));
    }
    Arc::increment_strong_count(source.cast::<ULocale>());
    let source = Arc::from_raw(source.cast::<ULocale>());
    let result = match likely_name(&source.name) {
        Ok(None) => Ok(source),
        Ok(Some(name)) => names::get_name(&name, &mut context)
            .map(|name| Arc::new(ULocale { name, locale: None })),
        Err(error) => Err(error),
    };
    outcome(context, result)
}
// Caller passes the original category ordinal (DISPLAY=0, FORMAT=1).
#[no_mangle]
pub unsafe extern "C" fn native_icu_ulocale_default_category(category: u8) -> *mut c_void {
    let category = match category {
        0 => Category::Display,
        1 => Category::Format,
        _ => unreachable!("ULocale category contract"),
    };
    let mut context = Context::new();
    let result = context.default_category(category);
    outcome(context, result)
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_ulocale_create(
    input: *const u16,
    length: usize,
) -> *mut c_void {
    let mut context = Context::new();
    let result = names::get_name(std::slice::from_raw_parts(input, length), &mut context)
        .map(|name| Arc::new(ULocale { name, locale: None }));
    outcome(context, result)
}
/// Original ULocale.toLegacyType, including post-lookup fallback. No ULocale object is created.
/// # Safety
/// key is readable UTF-16 and value is valid UTF-8 for their lengths. Release the owned result.
pub(super) unsafe fn legacy_type(
    key: *const u16,
    key_length: usize,
    value: *const u8,
    value_length: usize,
) -> *mut c_void {
    let context = Context::new();
    let (mapping, error) = match super::legacy_type::lookup(key, key_length, value, value_length) {
        Ok(text) => (Some(text), None),
        Err(status) => (None, Some(Error::Icu(status))),
    };
    owned_outcome(Outcome {
        value: None,
        mapping,
        parts: None,
        error,
        context,
        #[cfg(native_icu_date_core)] original: MaybeUninit::uninit(),
        #[cfg(native_icu_date_core)] has_original: false,
        #[cfg(native_icu_date_core)] transferred: false,
    })
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_ulocale_base_name(
    input: *const u16,
    length: usize,
    context: *mut c_void,
    receive: Text,
) {
    let value = names::base_name(std::slice::from_raw_parts(input, length));
    receive(context, value.as_ptr(), value.len());
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_ulocale_keyword_value(
    input: *const u16,
    length: usize,
    key: *const u16,
    key_length: usize,
    context: *mut c_void,
    receive: Text,
) -> bool {
    let value = names::keyword_value(
        std::slice::from_raw_parts(input, length),
        std::slice::from_raw_parts(key, key_length),
    );
    if let Some(value) = value {
        receive(context, value.as_ptr(), value.len());
        true
    } else {
        false
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_ulocale_currency_region(
    input: *const u16,
    length: usize,
    context: *mut c_void,
    receive: Text,
) {
    let input = std::slice::from_raw_parts(input, length);
    let region = region_without_inference(input);
    receive(context, region.as_ptr(), region.len());
}
fn region_without_inference(input: &[u16]) -> Vec<u16> {
    if let Some(mut region) = names::keyword_value(input, &[114, 103]) {
        if region.len() == 6 {
            for c in &mut region {
                if (97..=122).contains(c) {
                    *c -= 32;
                }
            }
            if region.ends_with(&[90, 90, 90, 90]) {
                region.truncate(2);
                return region;
            }
        }
    }
    names::parts(input).region
}
/// Original supplemental region selection; only the inference algorithm uses shared ICU4C.
/// # Safety
/// Input is a readable canonical ULocale name. Result owns View.name and follows ULocale cleanup.
#[no_mangle]
pub unsafe extern "C" fn native_icu_ulocale_supplemental_region(
    input: *const u16, length: usize, infer: bool,
) -> *mut c_void {
    let input = std::slice::from_raw_parts(input, length);
    let mut region = region_without_inference(input);
    let mut error = None;
    if region.is_empty() && infer {
        extern "C" {
            fn native_icu_ulocale_likely_region_bridge(name: *const std::os::raw::c_char,
                context: *mut c_void,
                receive: unsafe extern "C" fn(*mut c_void, *const u8, usize)) -> i32;
        }
        unsafe extern "C" fn receive(c: *mut c_void, p: *const u8, n: usize) {
            *c.cast::<Vec<u16>>() = std::slice::from_raw_parts(p, n).iter().map(|b| u16::from(*b)).collect();
        }
        match std::ffi::CString::new(String::from_utf16_lossy(input)) {
            Ok(name) => {
                let status = native_icu_ulocale_likely_region_bridge(name.as_ptr(),
                    (&mut region as *mut Vec<u16>).cast(), receive);
                if status > 0 { error = Some(Error::Icu(status)); }
            },
            Err(_) => error = Some(Error::Icu(1)),
        }
    }
    owned_outcome(Outcome { value: None, mapping: Some(Some(region)), parts: None,
        error, context: Context::new(),
        #[cfg(native_icu_date_core)] original: MaybeUninit::uninit(),
        #[cfg(native_icu_date_core)] has_original: false,
        #[cfg(native_icu_date_core)] transferred: false,
    })
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_ulocale_raw_script(
    input: *const u16,
    length: usize,
    context: *mut c_void,
    receive: Text,
) {
    let value = names::script(std::slice::from_raw_parts(input, length));
    receive(context, value.as_ptr(), value.len());
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_ulocale_raw_variant(
    input: *const u16,
    length: usize,
    context: *mut c_void,
    receive: Text,
) {
    let value = names::variant(std::slice::from_raw_parts(input, length));
    receive(context, value.as_ptr(), value.len());
}
pub(super) unsafe fn view(result: *const c_void, output: *mut View) {
    let result = &*result.cast::<Outcome>();
    let span = |value: &[u16]| Span {
        data: value.as_ptr(),
        length: value.len(),
    };
    let mut view = View {
        code: 0,
        detail: 0,
        owner_code: 0,
        source: ptr::null(),
        name: span(&[]),
        language: span(&[]),
        script: span(&[]),
        region: span(&[]),
    };
    if let Some(value) = &result.value {
        view.name = span(&value.name);
    }
    if let Some(mapping) = &result.mapping {
        view.name = mapping.as_ref().map_or(
            Span {
                data: ptr::null(),
                length: 0,
            },
            |v| span(v),
        );
    }
    if let Some(parts) = &result.parts {
        view.language = span(&parts.language);
        view.script = span(&parts.script);
        view.region = span(&parts.region);
    }
    match &result.error {
        None => {}
        Some(Error::Default(error)) => {
            view.code = 1;
            view.detail = error.detail;
            view.owner_code = error.code;
        }
        Some(Error::Fields(FieldsError::Allocation)) => view.code = 2,
        Some(Error::Fields(FieldsError::OwnerProtocol)) => view.code = 3,
        #[cfg(not(native_icu_date_core))]
        Some(Error::Key(result)) => {
            view.code = 4;
            view.source = *result;
        }
        Some(Error::Icu(status)) => {
            view.code = 5;
            view.detail = *status;
        }
        #[cfg(native_icu_date_core)]
        Some(Error::Original(error)) => { view.code = 5; view.detail = error.code; }
    }
    #[cfg(native_icu_date_core)]
    if result.has_original {
        view.code = 100;
        view.source = if result.transferred { ptr::null() } else { result.original.as_ptr().cast() };
    }
    *output = view;
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_ulocale_take_data_error(result: *mut c_void) -> *mut c_void {
    #[cfg(native_icu_date_core)]
    {
        let result = &mut *result.cast::<Outcome>();
        if !result.has_original || result.transferred { return ptr::null_mut(); }
        result.transferred = true;
        result.original.as_mut_ptr().cast()
    }
    #[cfg(not(native_icu_date_core))]
    {
    match &(*result.cast::<Outcome>()).error {
        Some(Error::Key(result)) => key::native_icu_key_type_take_data_error(*result),
        _ => ptr::null_mut(),
    }
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_ulocale_cleanup_next(
    result: *mut c_void,
    failure: *mut Failure,
) -> bool {
    (*result.cast::<Outcome>()).context.cleanup(failure)
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_ulocale_result_drained(result: *const c_void) -> bool {
    (*result.cast::<Outcome>()).context.drained()
}
pub(super) unsafe fn release_result(result: *mut c_void) -> bool {
    let result = result.cast::<Outcome>();
    if !(*result).context.drained() {
        return false;
    }
    (*result).context.release();
    drop(Box::from_raw(result));
    true
}
}
