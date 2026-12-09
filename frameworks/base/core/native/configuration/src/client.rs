// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/res/Configuration.java
// Copyright (C) 2008 The Android Open Source Project

//! Stateless public-field SDK for the same original Configuration object.
#![deny(missing_docs)]
use native_application_abi::{Reference, ReferenceClass, SharedReference};
use native_locale_client::LocaleValue;
use std::ffi::c_void;

/// Field operations published by the original synchronized Configuration owner.
#[repr(C)]
pub struct ConfigurationFields {
    /// Transfers a retention of the nullable original legacy locale field.
    pub locale: unsafe extern "C" fn(*const c_void) -> *mut c_void,
    /// Assigns that original legacy field before LocaleList/layout reconciliation.
    pub set_locale: unsafe extern "C" fn(*const c_void, *const c_void),
    /// Reads the original public keyboard field.
    pub keyboard: unsafe extern "C" fn(*const c_void) -> i32,
    /// Reads the original public hardKeyboardHidden field.
    pub hard_keyboard_hidden: unsafe extern "C" fn(*const c_void) -> i32,
    /// Reads the original public orientation field.
    pub orientation: unsafe extern "C" fn(*const c_void) -> i32,
    /// Reads the original public uiMode field.
    pub ui_mode: unsafe extern "C" fn(*const c_void) -> i32,
}

/// The same mutable Configuration returned by Resources and passed to Android
/// callbacks. Each API reads its original allocating object.
#[repr(C)]
#[derive(Clone)]
pub struct Configuration {
    object: SharedReference,
    fields: &'static ConfigurationFields,
}

impl Configuration {
    /// Takes a retained Configuration and the resident owner's own field table.
    ///
    /// # Safety
    /// The operations belong to this same original synchronized Configuration.
    /// Its supplying code and table stay resident for every retained lease.
    pub unsafe fn from_owner_parts(object: SharedReference, fields: &'static ConfigurationFields) -> Self {
        assert!(object.as_reference().has_class(ReferenceClass::CONFIGURATION));
        Self { object, fields }
    }

    /// Checks the issuer at the original SDK callback entry.
    pub fn has_original_owner(&self) -> bool {
        self.object.as_reference().has_class(ReferenceClass::CONFIGURATION)
    }

    /// Borrows the same owner-issued Configuration for an original SDK argument.
    pub fn as_reference(&self) -> &Reference {
        self.object.as_reference()
    }

    /// Configuration.configurationDiffToString's ordered text diagnostic.
    pub fn diff_to_string(diff: u32) -> String {
        const CHANGES: &[(u32, &str)] = &[
            (0x0001, "CONFIG_MCC"), (0x0002, "CONFIG_MNC"), (0x0004, "CONFIG_LOCALE"),
            (0x0008, "CONFIG_TOUCHSCREEN"), (0x0010, "CONFIG_KEYBOARD"),
            (0x0020, "CONFIG_KEYBOARD_HIDDEN"), (0x0040, "CONFIG_NAVIGATION"),
            (0x0080, "CONFIG_ORIENTATION"), (0x0100, "CONFIG_SCREEN_LAYOUT"),
            (0x4000, "CONFIG_COLOR_MODE"), (0x0200, "CONFIG_UI_MODE"),
            (0x0400, "CONFIG_SCREEN_SIZE"), (0x0800, "CONFIG_SMALLEST_SCREEN_SIZE"),
            (0x1000, "CONFIG_DENSITY"), (0x2000, "CONFIG_LAYOUT_DIRECTION"),
            (0x4000_0000, "CONFIG_FONT_SCALE"), (0x8000_0000, "CONFIG_ASSETS_PATHS"),
            (0x2000_0000, "CONFIG_WINDOW_CONFIGURATION"), (0x1000_0000, "CONFIG_AUTO_BOLD_TEXT"),
            (0x8000, "CONFIG_GRAMMATICAL_GENDER"),
        ];
        let mut text = String::from("{");
        for &(mask, name) in CHANGES {
            if diff & mask != 0 {
                if text.len() > 1 {
                    text.push_str(", ");
                }
                text.push_str(name);
            }
        }
        text.push('}');
        text
    }
    /// Original setTo mutates this SAME Configuration, including the source's
    /// locale reconciliation and original partial assignment/error prefix.
    pub fn set_to(&self,source:&Self)->Result<(),native_handler_runtime::CallbackFailure>{
        extern "C"{fn native_configuration_sdk_set_to(receiver:*const Reference,
            source:*const Reference)->*mut c_void;}
        result(unsafe{native_configuration_sdk_set_to(self.object.as_reference(),source.object.as_reference())})
    }

    /// Assigns the original public orientation field without copying the object.
    pub fn set_orientation(&self,value:i32)->Result<(),native_handler_runtime::CallbackFailure>{
        extern "C"{fn native_configuration_sdk_set_orientation(input:*const Reference,value:i32)->*mut c_void;}
        result(unsafe{native_configuration_sdk_set_orientation(self.object.as_reference(),value)})
    }

    /// Assigns the original public densityDpi field without copying the object.
    pub fn set_density_dpi(&self,value:i32)->Result<(),native_handler_runtime::CallbackFailure>{
        extern "C"{fn native_configuration_sdk_set_density_dpi(input:*const Reference,value:i32)->*mut c_void;}
        result(unsafe{native_configuration_sdk_set_density_dpi(self.object.as_reference(),value)})
    }

    /// Assigns the original public smallestScreenWidthDp field without copying the object.
    pub fn set_smallest_screen_width_dp(&self,value:i32)->Result<(),native_handler_runtime::CallbackFailure>{
        extern "C"{fn native_configuration_sdk_set_smallest_screen_width_dp(input:*const Reference,value:i32)->*mut c_void;}
        result(unsafe{native_configuration_sdk_set_smallest_screen_width_dp(self.object.as_reference(),value)})
    }

    /// Assigns the same original fontScale field.
    pub fn set_font_scale(&self, value: f32) -> Result<(), native_handler_runtime::CallbackFailure> {
        extern "C" { fn native_configuration_sdk_set_font_scale(value: *const Reference, field: f32) -> *mut c_void; }
        result(unsafe { native_configuration_sdk_set_font_scale(self.object.as_reference(), value) })
    }
    /// Assigns the same original uiMode field.
    pub fn set_ui_mode(&self, value: i32) -> Result<(), native_handler_runtime::CallbackFailure> {
        extern "C" { fn native_configuration_sdk_set_ui_mode(value: *const Reference, field: i32) -> *mut c_void; }
        result(unsafe { native_configuration_sdk_set_ui_mode(self.object.as_reference(), value) })
    }
    /// Assigns the same original screenLayout field.
    pub fn set_screen_layout(&self, value: i32) -> Result<(), native_handler_runtime::CallbackFailure> {
        extern "C" { fn native_configuration_sdk_set_screen_layout(value: *const Reference, field: i32) -> *mut c_void; }
        result(unsafe { native_configuration_sdk_set_screen_layout(self.object.as_reference(), value) })
    }
    /// Assigns the same original assetsSeq field.
    pub fn set_assets_seq(&self, value: i32) -> Result<(), native_handler_runtime::CallbackFailure> {
        extern "C" { fn native_configuration_sdk_set_assets_seq(value: *const Reference, field: i32) -> *mut c_void; }
        result(unsafe { native_configuration_sdk_set_assets_seq(self.object.as_reference(), value) })
    }
    /// Assigns the original WindowConfiguration's maxBounds coordinates.
    pub fn set_window_max_bounds(&self, coordinates: [i32; 4]) -> Result<(), native_handler_runtime::CallbackFailure> {
        extern "C" { fn native_configuration_sdk_set_window_max_bounds(value: *const Reference, coordinates: *const i32) -> *mut c_void; }
        result(unsafe { native_configuration_sdk_set_window_max_bounds(self.object.as_reference(), coordinates.as_ptr()) })
    }
    /// Retains the supplied LocaleList, then derives the original layout direction.
    pub fn set_locales(&self, locales: native_locale_list_client::LocaleList) -> Result<(), native_handler_runtime::CallbackFailure> {
        extern "C" { fn native_configuration_sdk_set_locales(value: *const Reference, locales: *const c_void) -> *mut c_void; }
        result(unsafe { native_configuration_sdk_set_locales(self.object.as_reference(), locales.borrow_owner()) })
    }

    /// Original Configuration(), not a copy or a retention of Configuration.EMPTY.
    pub fn new()->Result<Self,native_handler_runtime::CallbackFailure>{
        extern "C"{fn native_configuration_sdk_new(output:*mut Configuration)->*mut c_void;}
        let mut output=std::mem::MaybeUninit::uninit();
        result(unsafe{native_configuration_sdk_new(output.as_mut_ptr())})?;
        Ok(unsafe{output.assume_init()})
    }
    /// Original getLayoutDirection, reading this object's live screenLayout.
    pub fn layout_direction(&self)->Result<i32,native_handler_runtime::CallbackFailure>{
        extern "C"{fn native_configuration_sdk_layout_direction(input:*const Reference,output:*mut i32)->*mut c_void;}
        let mut output=0;result(unsafe{native_configuration_sdk_layout_direction(self.object.as_reference(),&mut output)})?;Ok(output)
    }
    /// Reads the original public fontScale at this actual access point.
    pub fn font_scale(&self)->Result<f32,native_handler_runtime::CallbackFailure>{
        extern "C"{fn native_configuration_sdk_font_scale(input:*const Reference,output:*mut f32)->*mut c_void;}
        let mut output=0.;result(unsafe{native_configuration_sdk_font_scale(self.object.as_reference(),&mut output)})?;Ok(output)
    }
    /// Original Configuration.toString, including original formatter failures.
    pub fn diagnostic_text(&self)->Result<Vec<u16>,native_handler_runtime::CallbackFailure>{
        extern "C"{fn native_configuration_sdk_diagnostic_text(input:*const Reference,context:*mut c_void,
            receive:unsafe extern "C" fn(*mut c_void,*const u16,usize)->*mut c_void)->*mut c_void;}
        // API: M:java.lang.Object#toString()
        unsafe extern "C" fn receive(context:*mut c_void,data:*const u16,length:usize)->*mut c_void{
            let output=&mut *context.cast::<Vec<u16>>();
            if output.try_reserve_exact(length).is_err(){return native_throwable_sdk::out_of_memory_failure().into_owned_handle();}
            if length!=0{output.extend_from_slice(std::slice::from_raw_parts(data,length));}
            std::ptr::null_mut()
        }
        let mut output=Vec::new();
        result(unsafe{native_configuration_sdk_diagnostic_text(self.object.as_reference(),(&mut output as *mut Vec<u16>).cast(),receive)})?;
        Ok(output)
    }

    /// Original getLocales: reconcile this same Configuration's legacy locale
    /// at its original read point, then retain the actual mLocaleList instance.
    pub fn locales(&self) -> Result<native_locale_list_client::LocaleList,
        native_handler_runtime::CallbackFailure> {
        extern "C" { fn native_configuration_sdk_locales(value: *const Reference,
            output: *mut *mut c_void) -> *mut c_void; }
        let mut output = std::ptr::null_mut();
        result(unsafe { native_configuration_sdk_locales(self.object.as_reference(), &mut output) })?;
        // SAFETY: Success transfers exactly one retained, nonnull list handle.
        Ok(unsafe { native_locale_list_client::LocaleList::from_owned_handle(
            std::ptr::NonNull::new(output).expect("original nonnull Configuration.getLocales")) })
    }
    /// Original smallestScreenWidthDp field on this same live Configuration.
    pub fn smallest_screen_width_dp(&self) -> Result<i32, native_handler_runtime::CallbackFailure> {
        let mut output = 0;
        result(unsafe { native_configuration_sdk_smallest_screen_width_dp(self.object.as_reference(), &mut output) })?;
        Ok(output)
    }
    /// Original screenWidthDp, not a display/density-derived substitute.
    pub fn screen_width_dp(&self) -> Result<i32, native_handler_runtime::CallbackFailure> {
        let mut output = 0;
        result(unsafe { native_configuration_sdk_screen_width_dp(self.object.as_reference(), &mut output) })?;
        Ok(output)
    }
    /// Original screenHeightDp, preserving zero/undefined and every signed field value.
    pub fn screen_height_dp(&self) -> Result<i32, native_handler_runtime::CallbackFailure> {
        let mut output = 0;
        result(unsafe { native_configuration_sdk_screen_height_dp(self.object.as_reference(), &mut output) })?;
        Ok(output)
    }
    /// Original densityDpi field read on this same mutable Configuration.
    pub fn density_dpi(&self) -> Result<i32, native_handler_runtime::CallbackFailure> {
        let mut output = 0;
        result(unsafe { native_configuration_sdk_density_dpi(self.object.as_reference(), &mut output) })?;
        Ok(output)
    }
    /// Original nested WindowConfiguration rotation read, without a DTO snapshot.
    pub fn window_rotation(&self) -> Result<i32, native_handler_runtime::CallbackFailure> {
        let mut output = 0;
        result(unsafe { native_configuration_sdk_window_rotation(self.object.as_reference(), &mut output) })?;
        Ok(output)
    }
    /// Display rotation of the same WindowConfiguration.
    pub fn window_display_rotation(&self) -> Result<i32, native_handler_runtime::CallbackFailure> {
        let mut output = 0;
        result(unsafe { native_configuration_sdk_window_display_rotation(self.object.as_reference(), &mut output) })?;
        Ok(output)
    }
    /// Original caller's immediate Rect copy/set of the nested getBounds result.
    /// Values are read now; retaining this Configuration alone does not freeze them.
    pub fn window_bounds(&self) -> Result<[i32; 4], native_handler_runtime::CallbackFailure> {
        let mut output = [0; 4];
        result(unsafe { native_configuration_sdk_window_bounds(self.object.as_reference(), output.as_mut_ptr()) })?;
        Ok(output)
    }
    /// Immediate Rect copy of this same object's WindowConfiguration.maxBounds.
    pub fn window_max_bounds(&self) -> Result<[i32; 4], native_handler_runtime::CallbackFailure> {
        extern "C" { fn native_configuration_sdk_window_max_bounds(
            value: *const Reference, output: *mut i32) -> *mut c_void; }
        let mut output = [0; 4];
        result(unsafe { native_configuration_sdk_window_max_bounds(self.object.as_reference(), output.as_mut_ptr()) })?;
        Ok(output)
    }
    /// Applies the original delta to this same mutable Configuration and returns
    /// the Android CONFIG_* mask. Source fix-ups and partial writes stay visible.
    pub fn update_from(&self, delta: &Self) -> Result<u32, native_handler_runtime::CallbackFailure> {
        extern "C" { fn native_configuration_sdk_update_from(receiver: *const Reference,
            delta: *const Reference, output: *mut u32) -> *mut c_void; }
        let mut output = 0;
        result(unsafe { native_configuration_sdk_update_from(self.object.as_reference(), delta.object.as_reference(), &mut output) })?;
        Ok(output)
    }
    /// Original Configuration copy constructor, not a retention of this object's fields.
    pub fn copy_of(&self) -> Result<Self, native_handler_runtime::CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        result(unsafe { native_configuration_sdk_copy(self.object.as_reference(), output.as_mut_ptr()) })?;
        Ok(unsafe { output.assume_init() })
    }
    /// Original diff against the same retained Configuration, including locale fix-up.
    pub fn diff(&self, delta: &Self) -> Result<u32, native_handler_runtime::CallbackFailure> {
        self.diff_reference(delta.object.as_reference())
    }
    /// Original diffPublicOnly against the same retained Configuration.
    pub fn diff_public_only(&self, delta: &Self) -> Result<u32, native_handler_runtime::CallbackFailure> {
        extern "C" { fn native_configuration_sdk_diff_public_only(current: *const Reference,
            delta: *const Reference, output: *mut u32) -> *mut c_void; }
        let mut out = 0;
        result(unsafe { native_configuration_sdk_diff_public_only(self.object.as_reference(), delta.object.as_reference(), &mut out) })?;
        Ok(out)
    }
    /// Original Configuration.hashCode().
    pub fn hash_code(&self) -> Result<i32, native_handler_runtime::CallbackFailure> {
        extern "C" { fn native_configuration_sdk_hash_code(value: *const Reference,
            output: *mut i32) -> *mut c_void; }
        let mut out = 0;
        result(unsafe { native_configuration_sdk_hash_code(self.object.as_reference(), &mut out) })?;
        Ok(out)
    }

    /// Original Configuration.diff against the same object in a lifecycle callback.
    pub fn diff_argument(&self, delta: &Configuration)
        -> Result<u32, native_handler_runtime::CallbackFailure> {
        self.diff_reference(delta.as_reference())
    }

    fn diff_reference(&self, delta: &Reference)
        -> Result<u32, native_handler_runtime::CallbackFailure> {
        extern "C" { fn native_configuration_sdk_diff(current: *const Reference,
            delta: *const Reference, output: *mut u32) -> *mut c_void; }
        let mut result = 0;
        let failure = unsafe { native_configuration_sdk_diff(self.object.as_reference(), delta, &mut result) };
        if failure.is_null() { Ok(result) } else {
            Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) })
        }
    }
    /// Configuration.locale, retaining this same immutable Locale if non-null.
    pub fn locale(&self) -> Option<LocaleValue> {
        let locale = unsafe { (self.fields.locale)(self.object.as_ptr()) };
        if locale.is_null() { None } else { Some(unsafe { LocaleValue::from_owned(locale) }) }
    }
    /// Direct public Configuration.locale assignment, not Configuration.setLocale.
    pub fn set_locale(&self, locale: Option<&LocaleValue>) {
        unsafe { (self.fields.set_locale)(self.object.as_ptr(),
            locale.map_or(std::ptr::null(), LocaleValue::as_raw)) }
    }
    /// Configuration.keyboard at this original field-read point.
    pub fn keyboard(&self) -> i32 { unsafe { (self.fields.keyboard)(self.object.as_ptr()) } }
    /// Configuration.hardKeyboardHidden at this original field-read point.
    pub fn hard_keyboard_hidden(&self) -> i32 { unsafe { (self.fields.hard_keyboard_hidden)(self.object.as_ptr()) } }
    /// Configuration.orientation at this original field-read point.
    pub fn orientation(&self) -> i32 { unsafe { (self.fields.orientation)(self.object.as_ptr()) } }
    /// Configuration.uiMode on this same retained object.
    pub fn ui_mode(&self) -> i32 { unsafe { (self.fields.ui_mode)(self.object.as_ptr()) } }
}

extern "C" {
    fn native_configuration_sdk_smallest_screen_width_dp(value: *const Reference, output: *mut i32) -> *mut c_void;
    fn native_configuration_sdk_screen_width_dp(value: *const Reference, output: *mut i32) -> *mut c_void;
    fn native_configuration_sdk_screen_height_dp(value: *const Reference, output: *mut i32) -> *mut c_void;
    fn native_configuration_sdk_density_dpi(value: *const Reference, output: *mut i32) -> *mut c_void;
    fn native_configuration_sdk_window_rotation(value: *const Reference, output: *mut i32) -> *mut c_void;
    fn native_configuration_sdk_window_display_rotation(value: *const Reference, output: *mut i32) -> *mut c_void;
    fn native_configuration_sdk_window_bounds(value: *const Reference, output: *mut i32) -> *mut c_void;
    fn native_configuration_sdk_copy(value: *const Reference, output: *mut Configuration) -> *mut c_void;
}
fn result(error: *mut c_void) -> Result<(), native_handler_runtime::CallbackFailure> {
    if error.is_null() { Ok(()) }
    else { Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(error) }) }
}

