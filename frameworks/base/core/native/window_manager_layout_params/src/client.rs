// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless SDK access to the original mutable WindowManager.LayoutParams.
//! WindowManager, View and ViewRoot retain the same Frame allocation.
#![deny(missing_docs)]
#[path = "sdk_abi.rs"] mod abi;
pub use abi::IntField;
mod insets_client;
pub use insets_client::{InsetsFrameProvider, InsetsFrameProviders, InsetsSizeOverride, InsetsSizeOverrides};
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use binder::{SpIBinder, unstable_api::new_spibinder};
use std::{ffi::c_void, mem::MaybeUninit};

/// Clone retains the same original LayoutParams, including its mutable fields.
#[repr(transparent)]
#[derive(Clone)]
pub struct LayoutParams(SharedReference);
impl LayoutParams {
    /// Original nullable providedInsets array, shared with copyFrom and rotation variants.
    pub fn set_provided_insets(&self, value: Option<&InsetsFrameProviders>) -> Result<(), CallbackFailure> {
        extern "C" { fn native_window_attrs_sdk_provided_insets(value: *const Reference, write: bool,
            input: *const Reference, output: *mut Reference, present: *mut bool) -> *mut c_void; }
        check(unsafe { native_window_attrs_sdk_provided_insets(self.0.as_reference(), true,
            value.map_or(std::ptr::null(), |value| value.as_reference() as *const Reference),
            std::ptr::null_mut(), std::ptr::null_mut()) })
    }
    /// Retains the same original providedInsets array, including element mutations.
    pub fn provided_insets(&self) -> Result<Option<InsetsFrameProviders>, CallbackFailure> {
        extern "C" { fn native_window_attrs_sdk_provided_insets(value: *const Reference, write: bool,
            input: *const Reference, output: *mut Reference, present: *mut bool) -> *mut c_void; }
        let mut output = MaybeUninit::uninit(); let mut present = false;
        check(unsafe { native_window_attrs_sdk_provided_insets(self.0.as_reference(), false, std::ptr::null(),
            output.as_mut_ptr(), &mut present) })?;
        Ok(if present { Some(InsetsFrameProviders(unsafe { output.assume_init() })) } else { None })
    }
    /// Original five-argument constructor and class field initializers.
    pub fn new(width: i32, height: i32, window_type: i32, flags: i32, format: i32)
        -> Result<Self, CallbackFailure> {
        extern "C" { fn native_window_attrs_sdk_new(width: i32, height: i32, window_type: i32,
            flags: i32, format: i32, output: *mut Reference) -> *mut c_void; }
        let mut output = MaybeUninit::uninit();
        check(unsafe { native_window_attrs_sdk_new(width, height, window_type, flags, format, output.as_mut_ptr()) })?;
        Ok(Self(unsafe { SharedReference::from_owned(output.assume_init()) }))
    }
    /// Original field read on this same object.
    pub fn integer(&self, field: IntField) -> Result<i32, CallbackFailure> {
        let mut value = 0;
        check(unsafe { native_window_attrs_sdk_int(self.0.as_reference(), field as i32, false, &mut value) })?;
        Ok(value)
    }
    /// Original field assignment; does not itself request a window relayout.
    pub fn set_integer(&self, field: IntField, mut value: i32) -> Result<(), CallbackFailure> {
        check(unsafe { native_window_attrs_sdk_int(self.0.as_reference(), field as i32, true, &mut value) })
    }
    /// LayoutParams.userActivityTimeout, consumed by WMS under the original window policy.
    pub fn set_user_activity_timeout(&self, timeout: i64) -> Result<(), CallbackFailure> {
        check(unsafe { native_window_attrs_sdk_set_user_activity_timeout(self.0.as_reference(), timeout) })
    }
    /// LayoutParams.screenBrightness for this window, including BRIGHTNESS_OVERRIDE_NONE.
    pub fn set_screen_brightness(&self, brightness: f32) -> Result<(), CallbackFailure> {
        check(unsafe { native_window_attrs_sdk_set_screen_brightness(self.0.as_reference(), brightness) })
    }
    /// LayoutParams display refresh-rate preferences, including zero for no preference.
    pub fn set_preferred_refresh_rates(&self, min: f32, max: f32) -> Result<(), CallbackFailure> {
        check(unsafe { native_window_attrs_sdk_set_preferred_refresh_rates(self.0.as_reference(), min, max) })
    }
    /// Original LayoutParams.copyFrom on MAIN, returning its actual change bits.
    pub fn copy_from_on_main(&self, other: &Self) -> Result<i32, CallbackFailure> {
        extern "C" { fn native_window_attrs_sdk_copy(value: *const Reference, other: *const Reference, output: *mut i32) -> *mut c_void; }
        Self::require_main()?;
        let mut output = 0;
        check(unsafe { native_window_attrs_sdk_copy(self.0.as_reference(), other.0.as_reference(), &mut output) })?; Ok(output)
    }
    /// Original token field assignment, retaining the same Binder.
    pub fn set_token(&self, value: Option<&SpIBinder>) -> Result<(), CallbackFailure> {
        check(unsafe { native_window_attrs_sdk_token(self.0.as_reference(), true,
            value.map_or(std::ptr::null_mut(), |value| value.as_raw().cast()), std::ptr::null_mut()) })
    }
    /// Original nullable token, without synthesizing a replacement Binder.
    pub fn token(&self) -> Result<Option<SpIBinder>, CallbackFailure> {
        let mut output = std::ptr::null_mut();
        check(unsafe { native_window_attrs_sdk_token(self.0.as_reference(), false, std::ptr::null_mut(), &mut output) })?;
        Ok(unsafe { new_spibinder(output.cast()) })
    }
    /// Original setTitle, including null-to-empty behavior.
    pub fn set_title(&self, value: Option<&[u16]>) -> Result<(), CallbackFailure> { self.set_text(false, value) }
    /// Original nullable packageName field assignment.
    pub fn set_package(&self, value: Option<&[u16]>) -> Result<(), CallbackFailure> { self.set_text(true, value) }
    /// Assigns the original plain String returned by Context.getString to accessibilityTitle.
    pub fn set_accessibility_title(&self, text: Option<&[u16]>) -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_window_attrs_sdk_accessibility_title(value: *const Reference, text: *const u16,
                length: usize) -> *mut c_void;
        }
        let (data, length) = text.map_or((std::ptr::null(), 0), |text| (text.as_ptr(), text.len()));
        check(unsafe { native_window_attrs_sdk_accessibility_title(self.0.as_reference(), data, length) })
    }
    fn set_text(&self, package: bool, value: Option<&[u16]>) -> Result<(), CallbackFailure> {
        extern "C" { fn native_window_attrs_sdk_text(value: *const Reference, package: bool,
            input: *const u16, length: usize, present: bool) -> *mut c_void; }
        check(unsafe { native_window_attrs_sdk_text(self.0.as_reference(), package,
            value.map_or(std::ptr::null(), <[u16]>::as_ptr), value.map_or(0, <[u16]>::len), value.is_some()) })
    }
    /// Stores the original rotation variants on MAIN, retaining each actual object.
    /// Variants must be leaves, as required by LayoutParams.copyFrom. The SDK
    /// validates before storing so invalid recursive ownership cannot leak.
    pub fn set_rotation_params_on_main(&self, value: Option<&[Option<&Self>]>) -> Result<(), CallbackFailure> {
        extern "C" { fn native_window_attrs_sdk_rotations(value: *const Reference,
            input: *const *const Reference, length: usize, present: bool) -> *mut c_void; }
        Self::require_main()?;
        let mut values = Vec::new();
        if let Some(value) = value {
            values.try_reserve_exact(value.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            values.extend(value.iter().map(|value| value.map_or(std::ptr::null(), |value| value.0.as_reference() as *const Reference)));
        }
        check(unsafe { native_window_attrs_sdk_rotations(self.0.as_reference(), values.as_ptr(), values.len(), value.is_some()) })
    }
    fn require_main() -> Result<(), CallbackFailure> {
        if native_handler_runtime::Looper::is_current_main_thread() { Ok(()) }
        else { Err(CallbackFailure::new(native_handler_runtime::LooperError::WrongThread)) }
    }
    /// Original forRotation selection, preserving the returned object's identity.
    pub fn for_rotation(&self, rotation: i32) -> Result<Self, CallbackFailure> {
        extern "C" { fn native_window_attrs_sdk_for_rotation(value: *const Reference, rotation: i32, output: *mut Reference) -> *mut c_void; }
        let mut output = MaybeUninit::uninit();
        check(unsafe { native_window_attrs_sdk_for_rotation(self.0.as_reference(), rotation, output.as_mut_ptr()) })?;
        Ok(Self(unsafe { SharedReference::from_owned(output.assume_init()) }))
    }
    /// Same owner-issued object for another Android API argument.
    pub fn as_reference(&self) -> &Reference { self.0.as_reference() }
    /// Adopts an original Frame LayoutParams result.
    /// # Safety
    /// value is an owned result of this actual LayoutParams issuer.
    pub unsafe fn from_owned_reference(value: Reference) -> Self { Self(SharedReference::from_owned(value)) }
}
extern "C" {
    fn native_window_attrs_sdk_set_user_activity_timeout(value: *const Reference, timeout: i64) -> *mut c_void;
    fn native_window_attrs_sdk_set_screen_brightness(value: *const Reference, brightness: f32) -> *mut c_void;
    fn native_window_attrs_sdk_set_preferred_refresh_rates(value: *const Reference, min: f32, max: f32) -> *mut c_void;
    fn native_window_attrs_sdk_int(value: *const Reference, field: i32, write: bool, input_output: *mut i32) -> *mut c_void;
    fn native_window_attrs_sdk_token(value: *const Reference, write: bool, input: *mut c_void, output: *mut *mut c_void) -> *mut c_void;
}
fn check(error: *mut c_void) -> Result<(), CallbackFailure> {
    if error.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(error) }) }
}
