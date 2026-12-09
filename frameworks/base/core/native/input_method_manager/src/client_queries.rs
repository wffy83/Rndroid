// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/inputmethod/InputMethodManager.java
// Copyright (C) 2007-2008 The Android Open Source Project

//! Stateless InputMethodManager SDK for the original Context-cached display instance.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_input_method_info_client::{InputMethodInfo, InfoList};
use native_input_method_subtype_client::{InputMethodSubtype, SubtypeList, Text};
use std::{ffi::c_void, mem::MaybeUninit};
extern "C" {
    fn native_input_method_manager_sdk_remove_ime_surface(has_consumer: bool, remote_exception: *mut bool) -> *mut c_void;
}
/// Original global removal, with only the true RemoteException passed to the
/// original Consumer on the same invoking thread. Other failures bypass it.
pub fn remove_ime_surface(consumer: Option<&mut dyn FnMut(CallbackFailure) -> Result<(), CallbackFailure>>)
    -> Result<(), CallbackFailure> {
    let mut remote_exception = false;
    let original = unsafe { native_input_method_manager_sdk_remove_ime_surface(consumer.is_some(), &mut remote_exception) };
    if original.is_null() { return Ok(()); }
    let original = unsafe { CallbackFailure::from_owned_handle(original) };
    if remote_exception { consumer.expect("original optional removal Consumer")(original) } else { Err(original) }
}
/// Same cached IMM reference. The APP cannot read its private Instance/fields or create a clone owner.
#[repr(C)]
#[derive(Clone)]
pub struct InputMethodManager {
    /// Owned lease retaining this Context's original cached display instance.
    pub object: Reference,
    /// Original nullable input-method or enabled-input-method list query.
    pub list: unsafe extern "C" fn(*const c_void, bool, *mut InfoList) -> *mut c_void,
    /// Original nullable current subtype, with its same-object lease.
    pub current: unsafe extern "C" fn(*const c_void, *mut InputMethodSubtype, *mut bool) -> *mut c_void,
    /// Original additional-subtype setter and its nullable String/array parameters.
    pub additional: unsafe extern "C" fn(*const c_void, Text, *const *const InputMethodSubtype, usize, bool) -> *mut c_void,
    /// Original nullable enabled-subtype list for this Info and implicit-selection flag.
    pub enabled_subtypes: unsafe extern "C" fn(*const c_void, *const InputMethodInfo, bool, *mut SubtypeList) -> *mut c_void,
    /// Original local shortcut algorithm's empty or singleton result.
    pub shortcut: unsafe extern "C" fn(*const c_void, *mut InputMethodInfo, *mut InputMethodSubtype, *mut bool) -> *mut c_void,
    /// Original two-argument hide, with a borrowed nullable AIBinder window token.
    pub hide: unsafe extern "C" fn(*const c_void, *mut c_void, i32, *mut bool) -> *mut c_void,
}
unsafe impl Send for InputMethodManager {}
unsafe impl Sync for InputMethodManager {}
fn completed(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
impl InputMethodManager {
    /// Same cached IMM, preserving tracker/latency/trace and live served-window
    /// checks before its original synchronous result. No APP-side IME state.
    pub fn hide_soft_input_from_window(&self, window: Option<&binder::SpIBinder>, flags: i32)
        -> Result<bool, CallbackFailure> {
        use binder::unstable_api::AsNative;
        let window = window.map_or(std::ptr::null_mut(), |value| value.as_native().cast_mut().cast());
        let mut hidden = false;
        completed(unsafe { (self.hide)(self.object.as_ptr(), window, flags, &mut hidden) })?;
        Ok(hidden)
    }
    /// # Safety
    /// This is the original SDK reference returned by the same Context's cached IMM factory.
    pub unsafe fn from_sdk_reference(reference: Self) -> Self { reference }
    /// Queries through the same cached IMM, retaining each returned original Info.
    pub fn input_method_list(&self) -> Result<Option<Vec<Option<InputMethodInfo>>>, CallbackFailure> {
        self.info_list(false)
    }
    /// Queries the original enabled list without making an APP-side owner or cache.
    pub fn enabled_input_method_list(&self) -> Result<Option<Vec<Option<InputMethodInfo>>>, CallbackFailure> {
        self.info_list(true)
    }
    fn info_list(&self, enabled: bool) -> Result<Option<Vec<Option<InputMethodInfo>>>, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let failure = unsafe { (self.list)(self.object.as_ptr(), enabled, output.as_mut_ptr()) };
        completed(failure)?; Ok(unsafe { output.assume_init() }.retained_items())
    }
    /// Returns the nullable original current subtype rather than selecting a fallback.
    pub fn current_input_method_subtype(&self) -> Result<Option<InputMethodSubtype>, CallbackFailure> {
        let mut output = MaybeUninit::uninit(); let mut present = false;
        let failure = unsafe { (self.current)(self.object.as_ptr(), output.as_mut_ptr(), &mut present) };
        completed(failure)?; Ok(present.then(|| unsafe { output.assume_init() }))
    }
    /// Forwards the original nullable ID/array and each nullable subtype element.
    pub fn set_additional_input_method_subtypes(&self, id: Option<&[u16]>,
        subtypes: Option<&[Option<InputMethodSubtype>]>) -> Result<(), CallbackFailure> {
        let pointers = subtypes.map(|v| v.iter().map(|v| v.as_ref().map_or(std::ptr::null(), |v| v as *const InputMethodSubtype)).collect::<Vec<_>>());
        completed(unsafe { (self.additional)(self.object.as_ptr(), Text::new(id),
            pointers.as_ref().map_or(std::ptr::null(), Vec::as_ptr),
            pointers.as_ref().map_or(0, Vec::len), pointers.is_some()) })
    }
    /// Queries the same Info's enabled subtypes with original implicit-selection behavior.
    pub fn enabled_input_method_subtype_list(&self, info: Option<&InputMethodInfo>, implicit: bool)
        -> Result<Option<Vec<Option<InputMethodSubtype>>>, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let failure = unsafe { (self.enabled_subtypes)(self.object.as_ptr(),
            info.map_or(std::ptr::null(), |v| v as *const InputMethodInfo), implicit, output.as_mut_ptr()) };
        completed(failure)?; Ok(unsafe { output.assume_init() }.retained_items())
    }
    /// Retains the original local algorithm's empty or singleton voice entry/list.
    pub fn shortcut_input_methods_and_subtypes(&self)
        -> Result<Vec<(InputMethodInfo, Vec<Option<InputMethodSubtype>>)>, CallbackFailure> {
        let mut info = MaybeUninit::uninit(); let mut subtype = MaybeUninit::uninit(); let mut present = false;
        let failure = unsafe { (self.shortcut)(self.object.as_ptr(), info.as_mut_ptr(), subtype.as_mut_ptr(), &mut present) };
        completed(failure)?;
        Ok(if present { vec![(unsafe { info.assume_init() }, vec![Some(unsafe { subtype.assume_init() })])] } else { Vec::new() })
    }
}
