// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless public-API SDK; cache, ICU objects and release operations remain in I18n.
use native_icu_locale_display_names_abi::{self as abi, Reference};
use native_handler_failure_client::CallbackFailure;
use native_locale_client::LocaleValue;
use std::{ffi::c_void, mem::MaybeUninit};

/// The three capitalization values selected by InputMethodSubtype.getDisplayName.
#[repr(i32)]
#[derive(Clone, Copy)]
pub enum Capitalization {
    /// Original CAPITALIZATION_FOR_MIDDLE_OF_SENTENCE context.
    MiddleOfSentence = 257,
    /// Original CAPITALIZATION_FOR_BEGINNING_OF_SENTENCE context.
    BeginningOfSentence = 258,
    /// Original CAPITALIZATION_FOR_UI_LIST_OR_MENU context.
    UiListOrMenu = 259,
}

/// One owned reference to the actual I18n cached LocaleDisplayNames object.
pub struct LocaleDisplayNames(Reference);
unsafe impl Send for LocaleDisplayNames {}
unsafe impl Sync for LocaleDisplayNames {}
impl Clone for LocaleDisplayNames {
    fn clone(&self) -> Self { unsafe { (self.0.retain)(self.0.data); } Self(self.0) }
}
impl Drop for LocaleDisplayNames { fn drop(&mut self) { unsafe { (self.0.release)(self.0.data); } } }
impl LocaleDisplayNames {
    /// Original Locale overload, with one capitalization enum and the original other defaults.
    pub fn get_instance(locale: &LocaleValue, capitalization: Capitalization) -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let context = capitalization as i32;
        unsafe {
            abi::native_icu_locale_display_names_get_instance(locale.as_raw(), &context, 1, output.as_mut_ptr());
            let result = output.assume_init();
            if result.failure.error.payload.is_null() { Ok(Self(result.value)) }
            else { Err(CallbackFailure::from_uncaught(result.failure)) }
        }
    }

    /// Call-time original Locale conversion and same receiver; output is copied only on success.
    pub fn locale_display_name(&self, locale: &LocaleValue) -> Result<Vec<u16>, CallbackFailure> {
        // API: M:android.icu.text.LocaleDisplayNames#localeDisplayName(java.util.Locale)
        unsafe extern "C" fn receive(context: *mut c_void, present: bool, units: *const u16, length: usize) {
            let output = &mut *context.cast::<Option<Vec<u16>>>();
            if present { *output = Some(std::slice::from_raw_parts(units, length).to_vec()); }
        }
        let mut output = None::<Vec<u16>>;
        let failure = unsafe { abi::native_icu_locale_display_names_locale_display_name(self.0.data,
            locale.as_raw(), (&mut output as *mut Option<Vec<u16>>).cast(), receive) };
        if failure.error.payload.is_null() { Ok(output.expect("successful LocaleDisplayNames text delivery")) }
        else { Err(unsafe { CallbackFailure::from_uncaught(failure) }) }
    }
}
