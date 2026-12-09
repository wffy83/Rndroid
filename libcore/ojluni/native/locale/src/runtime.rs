// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Locale's process-default construction, with one state instance inherited from Native Zygote.
//!
//! Category defaults share this owner. General Locale.setDefault/ICU mutation and LocaleList
//! are not implemented by this constructor.

#![deny(warnings)]
#![deny(missing_docs)]

#[cfg(native_framework_libcore)]
use crate::native_locale_value;
use native_locale_value::{ExtensionField, Locale};
use once_cell::sync::Lazy;
use parking_lot::ReentrantMutex;
use std::ffi::{c_char, c_void, CString};
use std::sync::{Arc, Mutex};
mod default_initialization;
mod display;

// Original NoImagePreloadHolder initialization is distinct from Locale value construction.
// The only reached initialization reads System properties, with no callbacks into this holder.
// Cache failure too; do not retry with fallback values or publish a partial default.
#[cfg(not(native_icu_date_core))]
static DEFAULT: Lazy<Result<Mutex<Arc<Locale>>, default_initialization::Error>> =
    Lazy::new(|| default_initialization::initialize().map(|locale| Mutex::new(Arc::new(locale))));
// Only a successfully assigned original default field is cached. Java class-initializer
// poisoning is not an additional Android default or native readiness state.
#[cfg(native_icu_date_core)]
static DEFAULT: Mutex<Option<Arc<Locale>>> = Mutex::new(None);

// One original Locale.class monitor for category initialization and mutation.
// Volatile field snapshots use separate short locks; getDefault's fast path
// does not acquire the class monitor (Locale.java's 4071298 lock-order fix).
static CLASS_MONITOR: ReentrantMutex<()> = ReentrantMutex::new(());
static CATEGORIES: [Mutex<Option<Arc<Locale>>>; 2] = [Mutex::new(None), Mutex::new(None)];

extern "C" {
    fn native_locale_apply_icu_default(tag: *const c_char, length: usize) -> i32;
}

fn retained_result(value: Result<Arc<Locale>, default_initialization::Error>) -> DefaultResult {
    match value {
        Ok(value) => DefaultResult {
            code: 0,
            detail: 0,
            value: Locale::into_owned_handle(value),
            #[cfg(native_icu_date_core)]
            original: native_block_guard_abi::Failure::success(),
        },
        Err(error) => DefaultResult {
            code: error.code,
            detail: error.detail,
            value: std::ptr::null_mut(),
            #[cfg(native_icu_date_core)]
            original: error.original,
        },
    }
}

/// Original default initialization result; no null-as-uninitialized fallback protocol.
#[repr(C)]
pub struct DefaultResult {
    /// 0 success, 1 original System property access failure, 2 extension substring bounds.
    pub code: i32,
    /// Original System Access code, or the substring start index.
    pub detail: i32,
    /// Owned Locale reference on success. Release using native_locale_value_destroy.
    pub value: *mut c_void,
    /// Native-only original owned failure. Its resident destroy/readout protects the cause.
    #[cfg(native_icu_date_core)]
    pub original: native_block_guard_abi::Failure,
}

/// Constructs the original three-component Locale without consulting process defaults.
///
/// # Safety
/// The three spans are readable, non-null UTF-16 slices (including empty slices).
/// The typed SDK's non-null arguments satisfy the original constructor's null check.
/// Release the returned retention with native_locale_value_destroy.
// API: C:java.util.Locale#<init>(String,String,String)
#[no_mangle]
pub unsafe extern "C" fn native_locale_from_parts(
    language: *const u16,
    language_length: usize,
    country: *const u16,
    country_length: usize,
    variant: *const u16,
    variant_length: usize,
) -> *mut c_void {
    let language = std::slice::from_raw_parts(language, language_length);
    let country = std::slice::from_raw_parts(country, country_length);
    let variant = std::slice::from_raw_parts(variant, variant_length);
    Locale::into_owned_handle(locale_from_parts(language, country, variant))
}

pub(crate) fn locale_from_parts(language: &[u16], country: &[u16], variant: &[u16]) -> Arc<Locale> {
    Arc::new(Locale::from_parts(language, country, variant))
}

/// Parses a Locale value without touching NoImagePreloadHolder/default caches.
///
/// # Safety
/// Input is a non-null readable UTF-16 span. Caller releases the returned value in this owner.
#[no_mangle]
pub unsafe extern "C" fn native_locale_for_language_tag(
    input: *const u16,
    length: usize,
) -> *mut c_void {
    let input = std::slice::from_raw_parts(input, length);
    Locale::into_owned_handle(Arc::new(parse_language_tag(input)))
}

// LanguageTag accepts ASCII subtags and Locale.forLanguageTag discards ParseStatus.
// UTF-16 replacement remains an invalid subtag and preserves the valid prefix.
pub(crate) fn parse_language_tag(input: &[u16]) -> Locale {
    Locale::for_language_tag(&String::from_utf16_lossy(input))
}

/// Reads original language/country/variant values, not a toLanguageTag round trip.
///
/// # Safety
/// Value is a live handle; component is 0 (language), 1 (country), 2 (variant),
/// or 3 (script). Existing component numbers are unchanged.
/// Callback is synchronous/non-retaining; its result is returned unchanged.
#[no_mangle]
pub unsafe extern "C" fn native_locale_value_component(
    value: *const c_void,
    component: u8,
    callback: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> bool,
    context: *mut c_void,
) -> bool {
    let value = &*value.cast::<Arc<Locale>>();
    match component {
        0 => callback(context, value.language().as_ptr(), value.language().len()),
        1 => callback(context, value.country().as_ptr(), value.country().len()),
        2 => {
            let variant = value.variant();
            callback(context, variant.as_ptr(), variant.len())
        }
        3 => callback(context, value.script().as_ptr(), value.script().len()),
        _ => unreachable!("Locale component contract"),
    }
}

/// Reads `Locale.hashCode` from the same immutable libcore value, without parsing its tag.
///
/// # Safety
/// Value is a live borrowed Locale handle from this owner.
#[no_mangle]
pub unsafe extern "C" fn native_locale_value_hash(value: *const c_void) -> i32 {
    (*value.cast::<Arc<Locale>>()).java_hash_code()
}

/// Borrows the original Locale extension fields for its ICU forLocale consumer.
/// Record kinds: 0 non-Unicode singleton/value, 1 Unicode attribute (empty key),
/// 2 Unicode key/type. Text is canonical ASCII; empty keyword types stay present.
///
/// # Safety
/// Value is a retained immutable Locale. The callback synchronously borrows both
/// spans, retains neither, and returns false to stop; no default lock is held.
#[no_mangle]
pub unsafe extern "C" fn native_locale_value_extensions(
    value: *const c_void,
    callback: unsafe extern "C" fn(*mut c_void, u8, *const u8, usize, *const u8, usize) -> bool,
    context: *mut c_void,
) -> bool {
    let value = &*value.cast::<Arc<Locale>>();
    value.visit_extensions(|field| match field {
        ExtensionField::Other { key, value } => {
            let key = [key as u8];
            callback(context, 0, key.as_ptr(), 1, value.as_ptr(), value.len())
        }
        ExtensionField::Attribute(value) => {
            callback(context, 1, "".as_ptr(), 0, value.as_ptr(), value.len())
        }
        ExtensionField::Keyword { key, value } => callback(
            context,
            2,
            key.as_ptr(),
            key.len(),
            value.as_ptr(),
            value.len(),
        ),
    })
}

/// Retains the original immutable default value, preserving more than its language tag.
#[no_mangle]
pub extern "C" fn native_locale_default_value() -> DefaultResult {
    retained_result(default_value())
}

fn default_value() -> Result<Arc<Locale>, default_initialization::Error> {
    #[cfg(native_icu_date_core)]
    {
        if let Some(value) = DEFAULT.lock().unwrap().as_ref() { return Ok(value.clone()); }
        // The Java getter only reads NoImagePreloadHolder.defaultLocale. Its VM class-init
        // monitor is not Locale.class's Android monitor and is not reproduced as a new
        // cross-class lock. Read System properties outside the field's snapshot lock too.
        let value = Arc::new(default_initialization::initialize()?);
        let mut field = DEFAULT.lock().unwrap();
        Ok(field.get_or_insert(value).clone())
    }
    #[cfg(not(native_icu_date_core))]
    {
    match &*DEFAULT {
        Ok(default) => Ok(default.lock().unwrap().clone()),
        Err(error) => Err(*error),
    }
    }
}

/// Retains Locale.getDefault(Category), including its original double-checked initialization.
///
/// # Safety
/// Category is 0 (DISPLAY) or 1 (FORMAT). Release the result in this owner.
#[no_mangle]
pub unsafe extern "C" fn native_locale_default_category(category: u8) -> DefaultResult {
    retained_result(category_value(category))
}

fn category_value(category: u8) -> Result<Arc<Locale>, default_initialization::Error> {
    let field = &CATEGORIES[category as usize];
    let snapshot = field.lock().unwrap().clone();
    if let Some(value) = snapshot {
        return Ok(value);
    }
    let _monitor = CLASS_MONITOR.lock();
    let snapshot = field.lock().unwrap().clone();
    if let Some(value) = snapshot {
        return Ok(value);
    }
    (|| {
        let default = default_value()?;
        let value = Arc::new(default_initialization::category(category, &default)?);
        *field.lock().unwrap() = Some(value.clone());
        Ok(value)
    })()
}

/// Original category-only setter; neither the general default nor ICU4C is changed.
/// Returns 1 for the original null newLocale error, otherwise 0.
///
/// # Safety
/// Category is 0 (DISPLAY) or 1 (FORMAT); non-null value is a live borrowed Locale handle.
#[no_mangle]
pub unsafe extern "C" fn native_locale_set_default_category(
    category: u8,
    value: *const c_void,
) -> i32 {
    let _monitor = CLASS_MONITOR.lock();
    if value.is_null() {
        return 1;
    }
    // Android System.getSecurityManager is always null; no Java security machinery.
    let value = (*value.cast::<Arc<Locale>>()).clone();
    let old = CATEGORIES[category as usize].lock().unwrap().replace(value);
    drop(old);
    0
}

/// Original synchronized Locale.setDefault(Locale): DISPLAY, FORMAT, general libcore default,
/// then LocaleNative.setDefault to the same ICU4C default used by the JNI bridge. A later ICU
/// failure leaves the earlier Java-class fields committed, as in the original call sequence.
/// # Safety
/// Value is a non-null live borrowed Locale handle from this owner.
#[no_mangle]
pub unsafe extern "C" fn native_locale_set_default(value: *const c_void) -> i32 {
    if value.is_null() { return 1; }
    set_process_default(&*value.cast::<Arc<Locale>>())
}

pub(crate) fn set_process_default(locale: &Arc<Locale>) -> i32 {
    let _monitor = CLASS_MONITOR.lock();
    *CATEGORIES[0].lock().unwrap() = Some(locale.clone());
    *CATEGORIES[1].lock().unwrap() = Some(locale.clone());
    #[cfg(not(native_icu_date_core))]
    {
        let Ok(default) = &*DEFAULT else { return 2; };
        *default.lock().unwrap() = locale.clone();
    }
    #[cfg(native_icu_date_core)]
    { *DEFAULT.lock().unwrap() = Some(locale.clone()); }
    let tag = CString::new(locale.to_language_tag()).expect("ASCII Locale tag");
    unsafe { native_locale_apply_icu_default(tag.as_ptr(), tag.as_bytes().len()) }
}

/// Clones an immutable Locale value across the internal C boundary.
///
/// # Safety
/// A non-null pointer must refer to a live Locale allocation from this owner.
#[no_mangle]
pub unsafe extern "C" fn native_locale_value_clone(value: *const c_void) -> *mut c_void {
    if value.is_null() {
        return std::ptr::null_mut();
    }
    Locale::into_owned_handle(Arc::clone(&*value.cast::<Arc<Locale>>()))
}

/// Original explicit Locale.clone issues a new Locale object, preserving all
/// existing base/extension contents without constructors or language-tag parsing.
/// # Safety
/// Nonnull input is a live handle from this exact Locale owner; caller retains
/// it through this synchronous clone. Output owns its independent new object.
// API: M:java.util.Locale#clone()
#[no_mangle]
pub unsafe extern "C" fn native_locale_value_clone_object(value:*const c_void)->*mut c_void{
    if value.is_null(){return std::ptr::null_mut();}
    let original=&*value.cast::<Arc<Locale>>();
    Locale::into_owned_handle(Arc::new(original.as_ref().clone()))
}

/// Compares immutable values without lossy language-tag round trips.
///
/// # Safety
/// Non-null arguments must refer to live Locale allocations from this owner.
#[no_mangle]
pub unsafe extern "C" fn native_locale_value_equal(
    left: *const c_void,
    right: *const c_void,
) -> bool {
    !left.is_null()
        && !right.is_null()
        && *left.cast::<Arc<Locale>>() == *right.cast::<Arc<Locale>>()
}

/// Compares to Locale.ROOT without conflating it with a locale rendering the same tag.
///
/// # Safety
/// A non-null argument must be a live retention handle from this owner.
#[no_mangle]
pub unsafe extern "C" fn native_locale_value_is_root(value: *const c_void) -> bool {
    !value.is_null() && (*value.cast::<Arc<Locale>>()).as_ref() == &Locale::default()
}

static ROOT_VALUE: Lazy<Arc<Locale>> = Lazy::new(|| Arc::new(Locale::default()));
static US_VALUE: Lazy<Arc<Locale>> = Lazy::new(|| Arc::new(Locale::for_language_tag("en-US")));

/// Retains the original Locale.US constant without default-locale initialization.
#[no_mangle]
pub extern "C" fn native_locale_us_value() -> *mut c_void {
    Locale::into_owned_handle(Arc::clone(&US_VALUE))
}

/// Retains the original Locale.ROOT constant without default-locale initialization.
#[no_mangle]
pub extern "C" fn native_locale_root_value() -> *mut c_void {
    Locale::into_owned_handle(Arc::clone(&ROOT_VALUE))
}

/// Tests the exact toLanguageTag result used by LocaleData.mapInvalidAndNullLocales.
/// # Safety
/// Value must be a live Locale retention handle.
#[no_mangle]
pub unsafe extern "C" fn native_locale_value_tag_is_und(value: *const c_void) -> bool {
    (*value.cast::<Arc<Locale>>()).to_language_tag() == "und"
}

/// Releases one owned immutable Locale value.
///
/// # Safety
/// A non-null pointer must be a unique owned handle not previously released.
#[no_mangle]
pub unsafe extern "C" fn native_locale_value_destroy(value: *mut c_void) {
    if !value.is_null() {
        drop(Box::from_raw(value.cast::<Arc<Locale>>()));
    }
}

/// Borrows the tag of one immutable Locale value for a synchronous callback.
///
/// # Safety
/// The value and callback/context pair must remain valid throughout the call. No pointer escapes.
#[no_mangle]
pub unsafe extern "C" fn native_locale_value_tag(
    value: *const c_void,
    callback: Option<unsafe extern "C" fn(*mut c_void, *const c_char) -> bool>,
    context: *mut c_void,
) -> bool {
    if value.is_null() {
        return false;
    }
    let Some(callback) = callback else { return false };
    let tag =
        CString::new((*value.cast::<Arc<Locale>>()).to_language_tag()).expect("ASCII Locale tag");
    callback(context, tag.as_ptr())
}

/// # Safety
/// The live immutable Locale handle and synchronous receiver remain valid throughout the call.
#[no_mangle]
pub unsafe extern "C" fn native_locale_value_string(value: *const c_void,
    callback: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> bool,
    context: *mut c_void) -> bool {
    if value.is_null() { return false; }
    let text = (*value.cast::<Arc<Locale>>()).locale_string();
    callback(context, text.as_ptr(), text.len())
}
