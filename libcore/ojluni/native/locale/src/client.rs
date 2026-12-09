// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Owned immutable Locale values through libcore's C boundary, with no client-side default state.
#![deny(missing_docs)]
#![deny(warnings)]

use std::ffi::{c_char, c_void, CStr};
use std::ptr::NonNull;

extern "C" {
    fn native_locale_from_parts(
        language: *const u16,
        language_length: usize,
        country: *const u16,
        country_length: usize,
        variant: *const u16,
        variant_length: usize,
    ) -> *mut c_void;
    fn native_locale_for_language_tag(input: *const u16, length: usize) -> *mut c_void;
    fn native_locale_root_value() -> *mut c_void;
    fn native_locale_us_value() -> *mut c_void;
    fn native_locale_value_tag_is_und(value: *const c_void) -> bool;
    fn native_locale_value_string(value: *const c_void,
        callback: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> bool,
        context: *mut c_void) -> bool;
    fn native_locale_default_value() -> DefaultResult;
    fn native_locale_default_category(category: u8) -> DefaultResult;
    fn native_locale_set_default(value: *const c_void) -> i32;
    fn native_locale_value_clone(value: *const c_void) -> *mut c_void;
    fn native_locale_value_equal(left: *const c_void, right: *const c_void) -> bool;
    fn native_locale_value_is_root(value: *const c_void) -> bool;
    fn native_locale_value_hash(value: *const c_void) -> i32;
    fn native_locale_value_destroy(value: *mut c_void);
    fn native_locale_value_component(
        value: *const c_void,
        component: u8,
        callback: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> bool,
        context: *mut c_void,
    ) -> bool;
    fn native_locale_value_display_name(value: *const c_void, display: *const c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> bool,
        context: *mut c_void) -> DefaultResult;
    fn native_locale_value_extensions(
        value: *const c_void,
        callback: unsafe extern "C" fn(*mut c_void, u8, *const u8, usize, *const u8, usize) -> bool,
        context: *mut c_void,
    ) -> bool;
    fn native_locale_value_tag(
        value: *const c_void,
        callback: unsafe extern "C" fn(*mut c_void, *const c_char) -> bool,
        context: *mut c_void,
    ) -> bool;
}
#[repr(C)]
struct DefaultResult {
    code: i32,
    detail: i32,
    value: *mut c_void,
    #[cfg(native_icu_date_core)]
    original: native_block_guard_abi::Failure,
}

/// Original default initialization failure, preserved across the owner boundary.
#[cfg_attr(not(native_icu_date_core), derive(Clone, Copy))]
pub struct DefaultError {
    /// 1 System property access failure; 2 original extension substring bounds.
    pub code: i32,
    /// Original System Access code or substring start index.
    pub detail: i32,
    #[cfg(native_icu_date_core)]
    original: Option<native_block_guard_abi::Failure>,
}
// The original guard contract protects immutable readout and supports final destruction
// on the last holder's thread, as an original Throwable reference does.
#[cfg(native_icu_date_core)]
unsafe impl Send for DefaultError {}
#[cfg(native_icu_date_core)]
unsafe impl Sync for DefaultError {}
impl DefaultError {
    /// Preserves an old diagnostic result without inventing a Throwable class.
    pub fn from_codes(code: i32, detail: i32) -> Self {
        Self { code, detail, #[cfg(native_icu_date_core)] original: None }
    }
    /// Borrows the original producer's Throwable while this error owns its lease.
    pub fn exception_readout(&self) -> Option<native_throwable_print_abi::BorrowedException> {
        #[cfg(native_icu_date_core)]
        if let Some(error) = &self.original {
            return unsafe { error.readout.cast::<native_throwable_print_abi::BorrowedException>()
                .as_ref().copied() };
        }
        None
    }
    /// Transfers the same original cause once; dropping the error afterwards cannot release it.
    pub fn take_original_failure(&mut self) -> Option<native_block_guard_abi::Failure> {
        #[cfg(native_icu_date_core)]
        { self.original.take() }
        #[cfg(not(native_icu_date_core))]
        { None }
    }
}
impl std::fmt::Debug for DefaultError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, out)
    }
}
#[cfg(native_icu_date_core)]
impl Drop for DefaultError {
    fn drop(&mut self) {
        if let Some(error) = self.original.take() {
            if let Some(destroy) = error.destroy { unsafe { destroy(error.payload) }; }
        }
    }
}
impl std::fmt::Display for DefaultError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            out,
            "Locale default initialization failed: {} / {}",
            self.code, self.detail
        )
    }
}

// Rust diagnostic transport retains this original error, including any owned failure.
// Its existing Display/Drop remain the only diagnostic and destruction operations.
impl std::error::Error for DefaultError {}

/// Original display-name/default-fallback failure, retaining its same Throwable root.
pub struct DisplayError(DefaultError);
impl DisplayError {
    /// Borrows the original Throwable while this completion remains owned.
    pub fn exception_readout(&self) -> Option<native_throwable_print_abi::BorrowedException> {
        self.0.exception_readout()
    }
    /// Transfers the original producer's failure exactly once.
    pub fn take_original_failure(&mut self) -> Option<native_block_guard_abi::Failure> {
        self.0.take_original_failure()
    }
}
impl std::fmt::Debug for DisplayError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, out)
    }
}
impl std::fmt::Display for DisplayError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "Locale display name failed: {} / {}", self.0.code, self.0.detail)
    }
}
impl std::error::Error for DisplayError {}

/// Failure while copying a retained owner's immutable fields.
#[derive(Debug)]
pub enum FieldsError {
    /// Native allocation failed; no partial snapshot is published.
    Allocation,
    /// An owner violated its internal ASCII/record contract, not a missing locale.
    OwnerProtocol,
}

// These two existing Native diagnostics own no Throwable and acquire no Android class.
// Keep the original error value, rather than reconstructing one from a formatted string.
impl std::fmt::Display for FieldsError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Allocation => output.write_str("Locale immutable-field allocation failed"),
            Self::OwnerProtocol => output.write_str("Locale immutable-field owner protocol failed"),
        }
    }
}
impl std::error::Error for FieldsError {}

/// One original extension field, in owner order; it is not a synthesized locale tag.
#[derive(Debug)]
pub enum Extension {
    /// Non-Unicode singleton and its original extension value.
    Other {
        /// Original lower-case singleton.
        key: u8,
        /// Canonical extension text.
        value: String,
    },
    /// One Unicode locale attribute.
    Attribute(String),
    /// One Unicode key/type pair; empty type is still present.
    Keyword {
        /// Original Unicode locale key.
        key: String,
        /// Original Unicode type, possibly empty.
        value: String,
    },
}

/// Snapshot of the actual immutable fields used by ULocale.forLocale.
pub struct Fields {
    /// Original language, including legacy iw/ji/in values.
    pub language: Vec<u16>,
    /// Original script, without language-tag validation or filtering.
    pub script: Vec<u16>,
    /// Original country/region.
    pub country: Vec<u16>,
    /// Original variant, preserving case and UTF-16 units.
    pub variant: Vec<u16>,
    /// Original extension fields, including Unicode attributes and typeless keys.
    pub extensions: Vec<Extension>,
}

/// A libcore-owned immutable locale identity, not a canonical-tag approximation.
#[derive(Debug)]
pub struct LocaleValue(NonNull<c_void>);

/// Original Locale categories, not separate locale authorities in the client.
#[repr(u8)]
#[derive(Clone, Copy)]
pub enum Category {
    /// User interface locale.
    Display = 0,
    /// Date/number/currency formatting locale.
    Format = 1,
}
// SAFETY: The libcore value is immutable and all ownership changes use its C allocation boundary.
unsafe impl Send for LocaleValue {}
// SAFETY: Shared references only compare or read the immutable value.
unsafe impl Sync for LocaleValue {}

impl LocaleValue {
    /// Original explicit Locale.clone: a distinct Locale object with all the
    /// same immutable base/extension fields, not the SDK Clone retention.
    pub fn clone_object(&self)->Self{
        extern "C"{fn native_locale_value_clone_object(value:*const c_void)->*mut c_void;}
        Self(NonNull::new(unsafe{native_locale_value_clone_object(self.0.as_ptr())})
            .expect("original clone of a live Locale"))
    }
    /// Original Locale.getLanguage alone, without reading extensions or defaults.
    pub fn language(&self) -> Result<Vec<u16>, FieldsError> { self.component(0) }
    /// Original Locale.getCountry alone, for the actual dictionary country gate.
    pub fn country(&self) -> Result<Vec<u16>, FieldsError> { self.component(1) }
    /// Original Locale.getVariant from this same immutable libcore value.
    pub fn variant(&self) -> Result<Vec<u16>, FieldsError> { self.component(2) }
    /// Original Locale.getScript from this same immutable Locale.
    pub fn script(&self) -> Result<String, FieldsError> {
        let units = self.component(3)?;
        let mut output = String::new();
        output.try_reserve_exact(units.len()).map_err(|_| FieldsError::Allocation)?;
        for unit in units {
            if unit > 127 { return Err(FieldsError::OwnerProtocol); }
            output.push(unit as u8 as char);
        }
        Ok(output)
    }
    fn component(&self, component: u8) -> Result<Vec<u16>, FieldsError> {
        // API: M:java.util.Locale#getLanguage(), M:java.util.Locale#getCountry()
        unsafe extern "C" fn receive(context: *mut c_void, text: *const u16, length: usize) -> bool {
            let output = &mut *context.cast::<Vec<u16>>();
            if output.try_reserve(length).is_err() { return false; }
            if length != 0 { output.extend_from_slice(std::slice::from_raw_parts(text, length)); }
            true
        }
        let mut output = Vec::<u16>::new();
        if unsafe { native_locale_value_component(self.as_raw(), component, receive,
            (&mut output as *mut Vec<u16>).cast()) } { Ok(output) }
        else { Err(FieldsError::Allocation) }
    }

    /// Sets the general libcore Locale default, its two categories and original ICU4C state.
    /// A failing ICU effect retains preceding class-field writes, as in Locale.setDefault.
    pub fn set_default(&self) -> Result<(), i32> {
        let code = unsafe { native_locale_set_default(self.as_raw()) };
        if code == 0 { Ok(()) } else { Err(code) }
    }
    /// Original Java `Locale.hashCode` for the retained libcore value.
    pub fn hash_code(&self) -> i32 {
        // SAFETY: This wrapper retains the immutable Locale through the synchronous read.
        unsafe { native_locale_value_hash(self.as_raw()) }
    }

    /// Original non-null three-argument constructor, preserving UTF-16 components.
    /// This does not validate syntax, round-trip through a tag, or read default state.
    pub fn from_parts(language: &[u16], country: &[u16], variant: &[u16]) -> Self {
        // SAFETY: Slices provide live non-null spans; from_owned adopts this owner's retention.
        unsafe {
            Self::from_owned(native_locale_from_parts(
                language.as_ptr(),
                language.len(),
                country.as_ptr(),
                country.len(),
                variant.as_ptr(),
                variant.len(),
            ))
        }
    }

    /// Original forLanguageTag value construction; does not initialize default state.
    pub fn for_language_tag(tag: &[u16]) -> Self {
        unsafe { Self::from_owned(native_locale_for_language_tag(tag.as_ptr(), tag.len())) }
    }

    /// Retains the shared Locale.ROOT constant, without reading defaults.
    pub fn root() -> Self {
        unsafe { Self::from_owned(native_locale_root_value()) }
    }

    /// Retains the shared Locale.US constant, without reading defaults.
    pub fn us() -> Self {
        unsafe { Self::from_owned(native_locale_us_value()) }
    }

    /// Exact tag equality required by LocaleData, distinct from Locale.ROOT equality.
    pub fn language_tag_is_und(&self) -> bool {
        unsafe { native_locale_value_tag_is_und(self.as_raw()) }
    }

    /// Transfers this retention to an internal C ABI consumer.
    pub fn into_raw(self) -> *mut c_void {
        std::mem::ManuallyDrop::new(self).0.as_ptr()
    }

    /// Takes ownership of a retention produced by the shared Locale owner.
    /// # Safety
    /// Pointer must be non-null, uniquely owned, and not previously released/transferred.
    pub unsafe fn from_owned(value: *mut c_void) -> Self {
        Self(NonNull::new(value).expect("owned Locale retention"))
    }
    /// Borrowed immutable Locale for synchronous calls to another shared libcore owner.
    pub fn as_raw(&self) -> *const c_void { self.0.as_ptr() }

    /// # Safety
    /// `value` must be a live Locale from this owner for the duration of this call.
    pub unsafe fn clone_borrowed(value: *const c_void) -> Self {
        Self(NonNull::new(native_locale_value_clone(value)).expect("live Locale clone"))
    }

    /// Tests the original Locale.ROOT value, not its language-tag rendering.
    pub fn is_root(&self) -> bool {
        // SAFETY: The immutable value is retained throughout this comparison.
        unsafe { native_locale_value_is_root(self.0.as_ptr()) }
    }

    /// Copies the current default using the original Locale value identity.
    pub fn default_value() -> Result<Self, DefaultError> {
        // SAFETY: The owner performs the original lazy initialization and retains the result.
        let result = unsafe { native_locale_default_value() };
        Self::from_default_result(result)
    }

    /// Retains the original category default; caching and property reads stay in Locale.
    pub fn default_category(category: Category) -> Result<Self, DefaultError> {
        // SAFETY: The typed category meets the owner's two-value contract.
        Self::from_default_result(unsafe { native_locale_default_category(category as u8) })
    }

    fn from_default_result(result: DefaultResult) -> Result<Self, DefaultError> {
        if result.code != 0 {
            return Err(DefaultError {
                code: result.code,
                detail: result.detail,
                #[cfg(native_icu_date_core)]
                original: if result.original.payload.is_null() { None } else { Some(result.original) },
            });
        }
        Ok(Self(
            NonNull::new(result.value).expect("successful Locale retention"),
        ))
    }

    /// Copies the original getter results, not toLanguageTag's filtered rendering.
    pub fn fields(&self) -> Result<Fields, FieldsError> {
        unsafe extern "C" fn component(
            context: *mut c_void,
            text: *const u16,
            length: usize,
        ) -> bool {
            let result = &mut *context.cast::<Vec<u16>>();
            if result.try_reserve(length).is_err() {
                return false;
            }
            result.extend_from_slice(std::slice::from_raw_parts(text, length));
            true
        }
        fn copy_text(text: &[u8]) -> Result<String, FieldsError> {
            if !text.is_ascii() {
                return Err(FieldsError::OwnerProtocol);
            }
            let mut value = String::new();
            value
                .try_reserve(text.len())
                .map_err(|_| FieldsError::Allocation)?;
            // SAFETY: ASCII was checked above; owner fields are canonical ASCII.
            value.push_str(unsafe { std::str::from_utf8_unchecked(text) });
            Ok(value)
        }
        unsafe extern "C" fn extension(
            context: *mut c_void,
            kind: u8,
            key: *const u8,
            key_len: usize,
            text: *const u8,
            text_len: usize,
        ) -> bool {
            let result = &mut *context.cast::<Result<Vec<Extension>, FieldsError>>();
            if result.is_err() {
                return false;
            }
            let copied = (|| {
                let key = std::slice::from_raw_parts(key, key_len);
                let value = copy_text(std::slice::from_raw_parts(text, text_len))?;
                Ok(match kind {
                    0 if key.len() == 1 && key.is_ascii() => {
                        Extension::Other { key: key[0], value }
                    }
                    1 if key.is_empty() => Extension::Attribute(value),
                    2 if key.len() == 2 => Extension::Keyword {
                        key: copy_text(key)?,
                        value,
                    },
                    _ => return Err(FieldsError::OwnerProtocol),
                })
            })();
            let copied = copied.and_then(|field| {
                if let Ok(fields) = result {
                    fields.try_reserve(1).map_err(|_| FieldsError::Allocation)?;
                    fields.push(field);
                }
                Ok(())
            });
            if let Err(error) = copied {
                *result = Err(error);
                false
            } else {
                true
            }
        }
        let mut base: [Vec<u16>; 4] = std::array::from_fn(|_| Vec::new());
        // Source getter order: language, country, variant, then script.
        for (field, output) in base.iter_mut().enumerate() {
            // SAFETY: this value and each exclusive output span remain live for the callback.
            if !unsafe {
                native_locale_value_component(
                    self.0.as_ptr(),
                    field as u8,
                    component,
                    (output as *mut Vec<u16>).cast(),
                )
            } {
                return Err(FieldsError::Allocation);
            }
        }
        let mut extensions = Ok(Vec::new());
        // SAFETY: owner and callback output remain retained throughout this synchronous visit.
        let complete = unsafe {
            native_locale_value_extensions(
                self.0.as_ptr(),
                extension,
                (&mut extensions as *mut Result<Vec<Extension>, FieldsError>).cast(),
            )
        };
        let extensions = extensions?;
        if !complete {
            return Err(FieldsError::OwnerProtocol);
        }
        let [language, country, variant, script] = base;
        Ok(Fields {
            language,
            country,
            variant,
            script,
            extensions,
        })
    }

    /// Original getDisplayName(Locale), over this retained value and the explicit display locale.
    pub fn display_name(&self, display: &Self) -> Result<Vec<u16>, DisplayError> {
        // API: M:java.util.Locale#getDisplayName(java.util.Locale)
        unsafe extern "C" fn receive(context: *mut c_void, text: *const u16, length: usize) -> bool {
            let output = &mut *context.cast::<Vec<u16>>();
            if output.try_reserve_exact(length).is_err() { return false; }
            if length != 0 { output.extend_from_slice(std::slice::from_raw_parts(text, length)); }
            true
        }
        let mut output = Vec::new();
        // SAFETY: both original values and the synchronous output live through this call.
        let result = unsafe { native_locale_value_display_name(self.as_raw(), display.as_raw(),
            receive, (&mut output as *mut Vec<u16>).cast()) };
        if result.code == 0 { Ok(output) } else { Err(DisplayError(DefaultError {
            code: result.code, detail: result.detail,
            #[cfg(native_icu_date_core)]
            original: if result.original.payload.is_null() { None } else { Some(result.original) },
        })) }
    }

    /// Original constructor's toLanguageTag characters from the SAME Locale
    /// owner. Allocation is a factual FieldsError rather than a formatted
    /// String error guessed to be OOM; the immutable canonical tag is ASCII.
    pub fn language_tag_units_classified(&self) -> Result<Vec<u16>, FieldsError> {
        unsafe extern "C" fn collect(context: *mut c_void, value: *const c_char) -> bool {
            let output = &mut *context.cast::<Result<Vec<u16>, FieldsError>>();
            let value = CStr::from_ptr(value).to_bytes();
            if !value.is_ascii() { *output = Err(FieldsError::OwnerProtocol); return false; }
            let mut units = Vec::new();
            if units.try_reserve_exact(value.len()).is_err() {
                *output = Err(FieldsError::Allocation);
                return false;
            }
            units.extend(value.iter().copied().map(u16::from));
            *output = Ok(units);
            true
        }
        let mut output = Ok(Vec::new());
        let success = unsafe { native_locale_value_tag(self.0.as_ptr(), collect,
            (&mut output as *mut Result<Vec<u16>, FieldsError>).cast()) };
        if !success && output.is_ok() { return Err(FieldsError::OwnerProtocol); }
        output
    }

    /// Returns the original toLanguageTag representation.
    pub fn language_tag(&self) -> Result<String, String> {
        unsafe extern "C" fn collect(context: *mut c_void, value: *const c_char) -> bool {
            let Ok(value) = CStr::from_ptr(value).to_str() else { return false };
            *context.cast::<String>() = value.to_owned();
            true
        }
        let mut result = String::new();
        // SAFETY: Value and output remain live for the synchronous, non-retaining callback.
        if unsafe {
            native_locale_value_tag(
                self.0.as_ptr(),
                collect,
                (&mut result as *mut String).cast(),
            )
        } {
            Ok(result)
        } else {
            Err("Locale tag callback failed".to_owned())
        }
    }

    /// Original Locale.toString, retaining UTF-16 and extension ordering without tag filtering.
    pub fn locale_string(&self) -> Result<Vec<u16>, String> {
        unsafe extern "C" fn receive(context: *mut c_void, text: *const u16, size: usize) -> bool {
            let value = &mut *context.cast::<Vec<u16>>();
            if value.try_reserve(size).is_err() { return false; }
            value.extend_from_slice(std::slice::from_raw_parts(text, size));
            true
        }
        let mut value = Vec::<u16>::new();
        if unsafe { native_locale_value_string(self.0.as_ptr(), receive,
            (&mut value as *mut Vec<u16>).cast()) } { Ok(value) }
        else { Err("Locale.toString output allocation failed".to_owned()) }
    }
}

impl Clone for LocaleValue {
    fn clone(&self) -> Self {
        // SAFETY: A live immutable value always yields a separately owned clone.
        Self(
            NonNull::new(unsafe { native_locale_value_clone(self.0.as_ptr()) })
                .expect("live Locale clone"),
        )
    }
}
impl PartialEq for LocaleValue {
    fn eq(&self, other: &Self) -> bool {
        // SAFETY: Both immutable values outlive the comparison.
        unsafe { native_locale_value_equal(self.0.as_ptr(), other.0.as_ptr()) }
    }
}
impl Eq for LocaleValue {}
impl Drop for LocaleValue {
    fn drop(&mut self) {
        // SAFETY: Exactly one owner releases each independently owned allocation.
        unsafe { native_locale_value_destroy(self.0.as_ptr()) };
    }
}
