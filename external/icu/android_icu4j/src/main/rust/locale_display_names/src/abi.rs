// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The selected public LocaleDisplayNames APIs; all operations reside in the one I18n image.
#![allow(missing_docs)]
use std::ffi::c_void;
#[repr(C)]
#[derive(Clone, Copy)]
/// One retained reference to the original immutable I18n display-names allocation.
pub struct Reference {
    /// Same allocating owner's object, borrowed by its operations.
    pub data: *const c_void,
    /// Acquires one additional reference to that allocation.
    pub retain: unsafe extern "C" fn(*const c_void),
    /// Releases one owned reference after all borrowed calls have returned.
    pub release: unsafe extern "C" fn(*const c_void),
}
/// Original getInstance result: either one owned object or its owned constructor failure.
#[repr(C)]
pub struct InstanceResult {
    /// Object initialized only when failure is empty.
    pub value: Reference,
    /// Original failure to consume once; a nonempty failure leaves value unreadable.
    pub failure: native_thread_abi::UncaughtFailure,
}
/// Synchronous text delivery; the UTF-16 span is borrowed only for the callback.
pub type Text = unsafe extern "C" fn(*mut c_void, bool, *const u16, usize);
extern "C" {
    /// getInstance(Locale, DisplayContext...). Locale is the same borrowed libcore SDK handle;
    /// success transfers one strong reference to the actual cached I18n object.
    pub fn native_icu_locale_display_names_get_instance(locale: *const c_void,
        contexts: *const i32, length: usize, output: *mut InstanceResult);
    /// localeDisplayName(Locale). Receiver and Locale stay retained across synchronous text
    /// delivery; an original failure transfers separately and suppresses successful delivery.
    pub fn native_icu_locale_display_names_locale_display_name(receiver: *const c_void,
        locale: *const c_void, context: *mut c_void, receive: Text)
        -> native_thread_abi::UncaughtFailure;
}
