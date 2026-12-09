// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/inputmethod/ImeTracker.java
// Copyright (C) 2022 The Android Open Source Project

//! Original ImeTracker.Token fields and Parcelable body. This leaf contains no
//! logger, service cache, or tracking state and is folded into framework.jar.

#[cfg(not(native_framework_libcore))]
extern crate self as native_ime_tracker_token;

use binder::binder_impl::BorrowedParcel;
use binder::SpIBinder;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

/// Original annotations do not validate either constructor or Parcel nulls.
pub struct Token {
    binder: Option<SpIBinder>,
    tag: Option<Vec<u16>>,
}
impl Token {
    /// Same original nullable-token object at a local IDisplayWindowInsets call.
    pub fn as_reference(self: &Arc<Self>) -> native_application_abi::Reference {
        unsafe { native_application_abi::Reference::from_class_parts( Arc::into_raw(self.clone()).cast(),
            retain_token, release_token, TOKEN_REFERENCE_CLASS.identity()) }
    }
    /// Retain this same allocating Token instead of reconstructing Binder/tag.
    /// # Safety
    /// value is a live synchronous reference from this same constructor issuer.
    pub unsafe fn from_borrowed_reference(value: &native_application_abi::Reference)
        -> Result<Arc<Self>, CallbackFailure> {
        if !value.has_class(TOKEN_REFERENCE_CLASS.identity()) {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
                "ImeTracker.Token reference has another allocating issuer")));
        }
        retain_token(value.as_ptr());
        Ok(Arc::from_raw(value.as_ptr().cast()))
    }
    /// Constructs the original token without adding checks for nullable fields.
    pub fn new(binder: Option<SpIBinder>, tag: Option<Vec<u16>>) -> Arc<Self> {
        Arc::new(Self { binder, tag })
    }
    /// Retains the same nullable Binder identity stored in this token.
    pub fn binder(&self) -> Option<SpIBinder> { self.binder.clone() }
    /// Borrows the original nullable raw UTF-16 tag.
    pub fn tag(&self) -> Option<&[u16]> { self.tag.as_deref() }
    /// Reads the Binder and then the original String8 tag in Parcelable order.
    pub fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Arc<Self>, CallbackFailure> {
        let binder = native_binder_death::proxy::read_strong_binder(parcel);
        let tag = native_binder_death::proxy::read_string8_utf16(parcel);
        Ok(Self::new(binder, tag))
    }
    /// Writes the same nullable Binder and String8 tag in their original order.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> binder::Result<()> {
        native_binder_death::proxy::write_strong_binder(parcel, self.binder.as_ref())?;
        native_binder_death::proxy::write_string8_utf16(parcel, self.tag.as_deref())
    }
}

// API: M:android.view.inputmethod.ImeTracker.Token#writeToParcel(android.os.Parcel,int)
unsafe extern "C" fn retain_token(data: *const std::ffi::c_void) {
    Arc::increment_strong_count(data.cast::<Token>());
}
// API: M:android.view.inputmethod.ImeTracker.Token#writeToParcel(android.os.Parcel,int)
unsafe extern "C" fn release_token(data: *const std::ffi::c_void) {
    drop(Arc::from_raw(data.cast::<Token>()));
}

/// Reads the original typed-object presence marker before the nullable token body.
pub fn read_typed(parcel: &BorrowedParcel<'_>) -> Result<Option<Arc<Token>>, CallbackFailure> {
    if native_binder_death::proxy::read_int(parcel) == 0 { Ok(None) }
    else { Token::read_from_parcel(parcel).map(Some) }
}
/// Writes the original typed-object presence marker and, if present, the token body.
pub fn write_typed(parcel: &mut BorrowedParcel<'_>, token: Option<&Token>) -> binder::Result<()> {
    native_binder_death::proxy::write_int(parcel, i32::from(token.is_some()))?;
    if let Some(token) = token { token.write_to_parcel(parcel)?; }
    Ok(())
}

static TOKEN_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
