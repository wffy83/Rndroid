// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Immutable original SpellCheckerSubtype constructor fields; no session or dictionary.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::Arc};

/// One original subtype from the spell checker's XML metadata.
#[repr(C)]
pub struct SpellCheckerSubtype {
    declaring: &'static str,
    name_resource_id: i32,
    locale: Vec<u16>,
    language_tag: Vec<u16>,
    extra_value: Vec<u16>,
    subtype_id: i32,
    hash_code: i32,
}
impl SpellCheckerSubtype {
    /// Original five-argument constructor, with null strings normalized here only.
    pub fn new(
        name: i32,
        locale: Option<String>,
        language_tag: Option<String>,
        extra: Option<String>,
        id: i32,
    ) -> Arc<Self> {
        let locale = locale
            .unwrap_or_default()
            .to_utf16_vec();
        let language_tag = language_tag.unwrap_or_default().to_utf16_vec();
        let extra_value = extra.unwrap_or_default().to_utf16_vec();
        let string_hash = |value: &[u16]| {
            value.iter().fold(0i32, |hash, unit| {
                hash.wrapping_mul(31).wrapping_add(i32::from(*unit))
            })
        };
        // Arrays.hashCode(new Object[]{locale,extraValue}), without languageTag.
        let hash_code = if id != 0 {
            id
        } else {
            31i32
                .wrapping_add(string_hash(&locale))
                .wrapping_mul(31)
                .wrapping_add(string_hash(&extra_value))
        };
        Arc::new(Self {
            declaring: "android.view.textservice.SpellCheckerSubtype",
            name_resource_id: name,
            locale,
            language_tag,
            extra_value,
            subtype_id: id,
            hash_code,
        })
    }
    /// Original label-resource field, not resolved during metadata discovery.
    pub fn name_resource_id(&self) -> i32 {
        self.name_resource_id
    }
    /// Original normalized deprecated locale string.
    pub fn locale(&self) -> &[u16] {
        &self.locale
    }
    /// Original normalized BCP-47 field; no locale parsing is performed by this getter.
    pub fn language_tag(&self) -> &[u16] {
        &self.language_tag
    }
    /// Original normalized extra-value string.
    pub fn extra_value(&self) -> &[u16] {
        &self.extra_value
    }
    /// Original stable subtype ID, including zero.
    pub fn subtype_id(&self) -> i32 {
        self.subtype_id
    }
    /// Original precomputed hash, used by the per-user selection setting.
    pub fn hash_code(&self) -> i32 {
        self.hash_code
    }
    /// Reference to this same constructor allocation for the original Core list.
    pub fn reference(self: &Arc<Self>) -> Reference {
        unsafe { Reference::from_class_parts(
            Arc::into_raw(self.clone()).cast(),
            retain,
            release, REFERENCE_CLASS.identity()) }
    }
    /// Retains the same original subtype returned by the Core list.
    /// # Safety
    /// The input is a live reference issued for this actual immutable class.
    pub unsafe fn from_reference(reference: &Reference) -> Result<Arc<Self>, CallbackFailure> {
        if !reference.has_class(REFERENCE_CLASS.identity())
        {
            return Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "SpellCheckerSubtype issuer mismatch",
            )));
        }
        // Same canonical issuer and immutable first-field declaration, not a
        // generic retain/release function address used as a class proof.
        if *reference.as_ptr().cast::<&'static str>() != "android.view.textservice.SpellCheckerSubtype"
        {
            return Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "SpellCheckerSubtype declaration mismatch",
            )));
        }
        Arc::increment_strong_count(reference.as_ptr().cast::<Self>());
        Ok(Arc::from_raw(reference.as_ptr().cast::<Self>()))
    }
}
// API: M:android.view.textservice.SpellCheckerInfo#getSubtypeAt(int)
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::<SpellCheckerSubtype>::increment_strong_count(data.cast());
}
// API: M:android.view.textservice.SpellCheckerInfo#getSubtypeAt(int)
unsafe extern "C" fn release(data: *const c_void) {
    Arc::<SpellCheckerSubtype>::decrement_strong_count(data.cast());
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
