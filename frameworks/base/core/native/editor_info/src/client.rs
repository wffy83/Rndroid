// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/inputmethod/EditorInfo.java
// Copyright (C) 2008 The Android Open Source Project

//! Stateless EditorInfo public-field access to its allocating Framework object.
#![deny(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_editor_info_client;

use native_application_abi::SharedReference;
use std::ffi::c_void;

/// The same mutable EditorInfo, not a copied input-type or package projection.
#[repr(C)]
#[derive(Clone)]
pub struct EditorInfo {
    /// Strong original object root.
    pub object: SharedReference,
    /// Original inputType field read.
    pub input_type: unsafe extern "C" fn(*const c_void) -> i32,
    /// Original imeOptions field read.
    pub ime_options: unsafe extern "C" fn(*const c_void) -> i32,
    /// Editor's original selection at the beginning of this input session.
    pub initial_selection: unsafe extern "C" fn(*const c_void, *mut [i32; 2]),
    /// Original initialCapsMode field read.
    pub initial_caps_mode: unsafe extern "C" fn(*const c_void) -> i32,
    /// Original nullable packageName field read.
    pub package_name: unsafe extern "C" fn(*const c_void, *mut c_void,
        unsafe extern "C" fn(*mut c_void, *const u16, usize, bool)),
    /// Original nullable privateImeOptions field read.
    pub private_ime_options: unsafe extern "C" fn(*const c_void, *mut c_void,
        unsafe extern "C" fn(*mut c_void, *const u16, usize, bool)),
    /// Original nullable actionLabel field read.
    pub action_label: unsafe extern "C" fn(*const c_void, *mut c_void,
        unsafe extern "C" fn(*mut c_void, *const u16, usize, bool)),
    /// Same nullable immutable hintLocales object, not language tags rebuilt in the APP.
    pub hint_locales: unsafe extern "C" fn(*const c_void, *mut c_void,
        unsafe extern "C" fn(*mut c_void, *const c_void)),
}
impl EditorInfo {
    /// Original nullable hintLocales public field from the same mutable EditorInfo.
    pub fn hint_locales(&self) -> Option<native_locale_list_client::LocaleList> {
        // API: F:android.view.inputmethod.EditorInfo#hintLocales
        unsafe extern "C" fn receive(output: *mut c_void, list: *const c_void) {
            *output.cast::<Option<native_locale_list_client::LocaleList>>() =
                (!list.is_null()).then(|| native_locale_list_client::LocaleList::retain_owner(list));
        }
        let mut output: Option<native_locale_list_client::LocaleList> = None;
        unsafe { (self.hint_locales)(self.object.as_ptr(),
            (&mut output as *mut Option<native_locale_list_client::LocaleList>).cast(), receive); }
        output
    }
    /// Reads this same field at the caller's original access.
    pub fn input_type(&self) -> i32 { unsafe { (self.input_type)(self.object.as_ptr()) } }
    /// Reads this same field at the caller's original access.
    pub fn ime_options(&self) -> i32 { unsafe { (self.ime_options)(self.object.as_ptr()) } }
    /// Reads the two endpoints of the original initial selection.
    pub fn initial_selection(&self) -> [i32; 2] {
        let mut value = [-1; 2];
        unsafe { (self.initial_selection)(self.object.as_ptr(), &mut value); }
        value
    }
    /// Reads the editor's initial capitalization mode.
    pub fn initial_caps_mode(&self) -> i32 {
        unsafe { (self.initial_caps_mode)(self.object.as_ptr()) }
    }
    fn text(&self, read: unsafe extern "C" fn(*const c_void, *mut c_void,
        unsafe extern "C" fn(*mut c_void, *const u16, usize, bool))) -> Option<Vec<u16>> {
        // API: F:android.view.inputmethod.EditorInfo#packageName, F:android.view.inputmethod.EditorInfo#privateImeOptions, F:android.view.inputmethod.EditorInfo#actionLabel
        unsafe extern "C" fn receive(context: *mut c_void, units: *const u16,
            length: usize, present: bool) {
            *context.cast::<Option<Vec<u16>>>() = if !present { None }
                else if length == 0 { Some(Vec::new()) }
                else { Some(std::slice::from_raw_parts(units, length).to_vec()) };
        }
        let mut output: Option<Vec<u16>> = None;
        unsafe { read(self.object.as_ptr(), (&mut output as *mut Option<Vec<u16>>).cast(), receive); }
        output
    }
    /// Reads nullable packageName without changing UTF-16 units.
    pub fn package_name(&self) -> Option<Vec<u16>> { self.text(self.package_name) }
    /// Reads nullable privateImeOptions without changing UTF-16 units.
    pub fn private_ime_options(&self) -> Option<Vec<u16>> { self.text(self.private_ime_options) }
    /// Reads nullable actionLabel in the same projection used by its parcel creator.
    pub fn action_label(&self) -> Option<Vec<u16>> { self.text(self.action_label) }
}
