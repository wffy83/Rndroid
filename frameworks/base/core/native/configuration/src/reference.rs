// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/res/Configuration.java
// Copyright (C) 2008 The Android Open Source Project

//! Configuration's actual mutable object and its SDK lease, not a Parcel projection.
#[cfg(native_framework_libcore)]
use crate::native_floating_decimal as native_float_client;

use super::Configuration;
use native_application_abi::{Reference, ReferenceClass};
use std::ffi::c_void;
use std::sync::{Arc, Mutex};
use once_cell::sync::OnceCell;

// Configuration.EMPTY is the original single constructor-created public static object.
// It is not reconstructed per Activity or replaced with a callback value snapshot.
static EMPTY: OnceCell<ConfigurationReference> = OnceCell::new();

static SDK_FIELDS: native_configuration_client::ConfigurationFields =
    native_configuration_client::ConfigurationFields {
        locale: sdk_locale,
        set_locale: sdk_set_locale,
        keyboard: sdk_keyboard,
        hard_keyboard_hidden: sdk_hard_keyboard_hidden,
        orientation: sdk_orientation,
        ui_mode: sdk_ui_mode,
    };

/// One original Configuration object. Cloning this reference retains its identity;
/// the original copy constructor is the separate `copy_of` operation below.
#[derive(Clone)]
pub struct ConfigurationReference(Arc<Mutex<Configuration>>);

/// Same final WindowConfiguration.mBounds member of this Configuration object.
/// Native stores that final member inline: setTo/updateFrom/readFromParcel
/// overwrite its values, not its identity. Retain its allocating Configuration,
/// not an early Rect copy or a later Resources.getConfiguration result.
#[derive(Clone)]
pub struct ConfigurationBoundsReference(ConfigurationReference, bool);
impl ConfigurationBoundsReference {
    /// Original Rect copy at the caller's actual new Rect(bounds) evaluation.
    /// The owner guard protects only this field read, not an Android monitor.
    pub fn copy_value(&self) -> crate::native_rect::Rect {
        self.0.with_fields_mut(|fields| if self.1 { fields.window.max_bounds } else { fields.window.bounds })
    }
}

impl ConfigurationReference {
    /// Original Configuration.setTo on the same receiver/source allocations.
    /// Self-aliasing never holds both field guards; failure keeps every earlier
    /// assignment and source locale fix-up instead of publishing an all-or-none copy.
    pub fn set_to_original(&self,source:&Self)->Result<(),native_handler_runtime::CallbackFailure>{
        set_to_fields_original(self,source)
    }
    /// Original toString on this SAME mutable Configuration. Format the float/
    /// MCC/MNC prefix before fixUpLocaleList, commit that actual field only
    /// after successful construction, then read the remaining live fields.
    /// Storage guards never span the Float/Locale/WindowConfiguration calls.
    pub fn diagnostic_text(&self)->Result<Vec<u16>,native_handler_runtime::CallbackFailure>{
        diagnostic_text_from_fields(self)
    }
    /// Retain the same final nested bounds member without reading its values.
    /// Call at the original getBounds point under ResourcesManager's monitor.
    pub fn window_bounds_reference(&self) -> ConfigurationBoundsReference {
        ConfigurationBoundsReference(self.clone(), false)
    }

    /// Retain the same final WindowConfiguration.mMaxBounds member at the
    /// original getMaxBounds evaluation, without snapshotting its fields.
    pub fn window_max_bounds_reference(&self) -> ConfigurationBoundsReference {
        ConfigurationBoundsReference(self.clone(), true)
    }

    /// Public Configuration field readers over this exact object. No field
    /// snapshot or LocaleList/private Arc is transported to the APP.
    pub fn sdk_reference(&self) -> super::ConfigurationSdkReference {
        unsafe {
            super::ConfigurationSdkReference::from_owner_parts(
                native_application_abi::SharedReference::from_owned(self.as_reference()),
                &SDK_FIELDS)
        }
    }
    /// Adopt the Configuration value just created by its original Parcel reader. This
    /// wraps that value once; it is not the separately observable copy constructor.
    pub fn from_value(value: Configuration) -> Self {
        Self(Arc::new(Mutex::new(value)))
    }

    /// The same original Configuration.EMPTY object in this Framework process.
    pub fn empty() -> Self { EMPTY.get_or_init(Self::new).clone() }

    /// Original public Configuration(), used only at an actual construction point.
    pub fn new() -> Self { Self(Arc::new(Mutex::new(Configuration::default()))) }

    /// Original public Configuration(Configuration), creating one new object now.
    /// This is not called by `Clone`, `as_reference`, or an APP callback transport.
    pub fn copy_of(value: &Configuration) -> Self {
        Self(Arc::new(Mutex::new(value.clone())))
    }

    /// Internal field read. The returned value is not an APP callback argument or
    /// a replacement for the object; no mutex guard survives a foreign callback.
    pub fn snapshot(&self) -> Configuration {
        self.0.lock().unwrap_or_else(|error| error.into_inner()).clone()
    }

    /// Reads only the required fields without allocating a Configuration snapshot.
    /// The reader must finish before calling another owner or invoking callbacks.
    pub(crate) fn with_fields<T>(&self, read: impl FnOnce(&Configuration) -> T) -> T {
        read(&self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    /// Adopts the same constructor-issued Configuration without reading its fields.
    /// ResourcesImpl subsequently reconciles it at copy_for_set_to's original
    /// source fixUpLocaleList point, under that reader's original access monitor.
    pub fn adopt_sdk_reference(value: &super::ConfigurationSdkReference)
        -> Result<Self, native_handler_runtime::CallbackFailure> {
        Self::retain_issued(value.as_reference()).ok_or_else(|| {
            native_handler_runtime::CallbackFailure::new(std::io::Error::other(
                "Native Resources received an unpaired Configuration SDK object"))
        })
    }

    /// Original source fixUpLocaleList at Configuration.setTo's actual read point.
    pub fn copy_for_set_to(&self) -> Result<Configuration, native_handler_runtime::CallbackFailure> {
        let mut fields = self.0.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.fix_up_locale_list()?;
        Ok(fields.clone())
    }

    /// Original diffPublicOnly on these same Configuration objects, including
    /// the two fixUpLocaleList writes at the locale comparison point. The value
    /// field algorithm below is only used after both original objects reconcile.
    pub fn diff_public_only(&self, delta: &Self)
        -> Result<u32, native_handler_runtime::CallbackFailure> {
        self.diff_impl(delta, true)
    }

    /// Original Configuration.diff, with the same locale fix-up and field reads.
    pub fn diff(&self, delta: &Self) -> Result<u32, native_handler_runtime::CallbackFailure> {
        self.diff_impl(delta, false)
    }

    fn diff_impl(&self, delta: &Self, public_only: bool)
        -> Result<u32, native_handler_runtime::CallbackFailure> {
        diff_field_sources_original(self,delta,false,public_only)
    }

    /// Narrow same-object field mutation for original Configuration calculations.
    /// The callback must not perform virtual calls or call another owner while this
    /// private field guard is held; no reference/guard may escape its return value.
    pub fn with_fields_mut<T>(&self, operation: impl FnOnce(&mut Configuration) -> T) -> T {
        operation(&mut self.0.lock().unwrap_or_else(|error| error.into_inner()))
    }

    /// Configuration.setTo keeps this same object and copies the source fields.
    pub fn set_to(&self, value: &Configuration) {
        *self.0.lock().unwrap_or_else(|error| error.into_inner()) = value.clone();
    }

    /// Internal use of the existing field algorithm, retaining its original error.
    /// The actual AT process fact supplies `is_system`; it is not inferred from a
    /// callback, class name or use of an SDK reference.
    pub fn update_from(&self, value: &Configuration, is_system: bool) -> Result<u32, String> {
        self.0.lock().unwrap_or_else(|error| error.into_inner()).update_from(value, is_system)
    }

    /// Original setLocales mutates this same Configuration before deriving layout
    /// direction; any later original failure leaves that assigned list intact.
    pub fn set_locales(&self, locales: native_locale_list_client::LocaleList) -> Result<(), String> {
        self.0.lock().unwrap_or_else(|error| error.into_inner()).set_locales(locales)
    }

    /// Original getLocales performs fixUpLocaleList before returning this SAME
    /// retained list; it does not query process defaults or update layout flags.
    pub fn locales(&self) -> Result<native_locale_list_client::LocaleList,
        native_handler_runtime::CallbackFailure> {
        let mut fields = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.fix_up_locale_list()?;
        Ok(fields.locales.clone())
    }

    /// Same original object and partial field order, retaining the actual owned failure.
    pub fn update_from_owned(&self, value: &Configuration, is_system: bool)
        -> Result<u32, native_handler_runtime::CallbackFailure> {
        self.0.lock().unwrap_or_else(|error| error.into_inner()).update_from_owned(value, is_system)
    }

    /// Original readFromParcel on this same object, retaining its nullable tag
    /// and each field already assigned before a later read/creator failure.
    pub fn read_from_parcel(&self, parcel: &binder::binder_impl::BorrowedParcel<'_>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.0.lock().unwrap_or_else(|error| error.into_inner()).read_from_parcel_original(parcel)
    }

    /// Original Parcelable writer on the same retained object.
    pub fn write_to_parcel(&self, parcel: &mut binder::binder_impl::BorrowedParcel<'_>, flags: i32)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.0.lock().unwrap_or_else(|error| error.into_inner()).write_to_parcel_original(parcel, flags)
    }

    /// One SDK strong lease to this exact object. APP callbacks synchronously borrow
    /// the returned handle; any APP retention uses its original resident operations.
    pub fn as_reference(&self) -> Reference {
        unsafe { Reference::from_class_parts( Arc::into_raw(Arc::clone(&self.0)).cast(),
            retain_configuration, release_configuration, ReferenceClass::CONFIGURATION) }
    }

    /// Retains this constructor-issued object without copying its public fields.
    pub fn from_borrowed_reference(value: &Reference)
        -> Result<Self, native_handler_runtime::CallbackFailure> {
        Self::retain_issued(value).ok_or_else(|| {
            native_handler_runtime::CallbackFailure::new(std::io::Error::other(
                "Configuration Reference has another allocating owner"))
        })
    }

    fn retain_issued(value: &Reference) -> Option<Self> {
        if !value.has_class(ReferenceClass::CONFIGURATION) {
            return None;
        }
        // SAFETY: This class issues Arc leases of its synchronized Configuration.
        let data = value.as_ptr().cast::<Mutex<Configuration>>();
        Some(Self(unsafe {
            Arc::increment_strong_count(data);
            Arc::from_raw(data)
        }))
    }

    /// Platform-internal identity comparison; it never compares field snapshots.
    pub fn same_instance(&self, other: &Self) -> bool { Arc::ptr_eq(&self.0, &other.0) }
}

impl Default for ConfigurationReference {
    fn default() -> Self { Self::new() }
}

/// Direct densityDpi public field read at the original caller's evaluation point.
/// # Safety
/// value is the allocating Configuration reference and output is writable.
// API: F:android.content.res.Configuration#densityDpi
#[no_mangle]
pub unsafe extern "C" fn native_configuration_sdk_density_dpi(value: *const Reference,
    output: *mut i32) -> *mut c_void {
    configuration_result((|| {
        let value = ConfigurationReference::from_borrowed_reference(
            value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        output.write(value.with_fields_mut(|value| value.density_dpi)); Ok(())
    })())
}
/// Original smallestScreenWidthDp public field, read from the same live object.
/// # Safety
/// value is its allocating Configuration reference and output is writable.
// API: F:android.content.res.Configuration#smallestScreenWidthDp
#[no_mangle]
pub unsafe extern "C" fn native_configuration_sdk_smallest_screen_width_dp(value: *const Reference,
    output: *mut i32) -> *mut c_void {
    configuration_result((|| {
        let value = ConfigurationReference::from_borrowed_reference(
            value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        output.write(value.with_fields_mut(|value| value.smallest_screen_width_dp)); Ok(())
    })())
}
/// Original screenWidthDp field; do not derive this dp value from display pixels/density.
/// # Safety
/// Same original issuer reference and writable scalar output.
// API: F:android.content.res.Configuration#screenWidthDp
#[no_mangle]
pub unsafe extern "C" fn native_configuration_sdk_screen_width_dp(value: *const Reference,
    output: *mut i32) -> *mut c_void {
    configuration_result((|| {
        let value = ConfigurationReference::from_borrowed_reference(
            value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        output.write(value.with_fields_mut(|value| value.screen_width_dp)); Ok(())
    })())
}
/// Original screenHeightDp field, evaluated at each actual caller read.
/// # Safety
/// Same original issuer reference and writable scalar output.
// API: F:android.content.res.Configuration#screenHeightDp
#[no_mangle]
pub unsafe extern "C" fn native_configuration_sdk_screen_height_dp(value: *const Reference,
    output: *mut i32) -> *mut c_void {
    configuration_result((|| {
        let value = ConfigurationReference::from_borrowed_reference(
            value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        output.write(value.with_fields_mut(|value| value.screen_height_dp)); Ok(())
    })())
}
/// The original nested windowConfiguration.getRotation at its actual field read.
/// # Safety
/// value and output remain live through this synchronous read.
// API: F:android.content.res.Configuration#windowConfiguration, M:android.app.WindowConfiguration#getRotation()
#[no_mangle]
pub unsafe extern "C" fn native_configuration_sdk_window_rotation(value: *const Reference,
    output: *mut i32) -> *mut c_void {
    configuration_result((|| {
        let value = ConfigurationReference::from_borrowed_reference(
            value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        output.write(value.with_fields_mut(|value| value.window.rotation)); Ok(())
    })())
}
/// Reads the display rotation independently of the container's own rotation.
/// # Safety
/// value and output remain live through this synchronous read.
// API: F:android.content.res.Configuration#windowConfiguration, M:android.app.WindowConfiguration#getDisplayRotation()
#[no_mangle]
pub unsafe extern "C" fn native_configuration_sdk_window_display_rotation(
    value: *const Reference, output: *mut i32,
) -> *mut c_void {
    configuration_result((|| {
        let value = ConfigurationReference::from_borrowed_reference(
            value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        output.write(value.with_fields_mut(|value| value.window.display_rotation));
        Ok(())
    })())
}
/// Same final nested bounds member copied immediately at the caller's Rect.set/new Rect.
/// # Safety
/// output has writable storage for four i32 coordinates, not a foreign Rust Rect.
// API: F:android.content.res.Configuration#windowConfiguration, M:android.app.WindowConfiguration#getBounds()
#[no_mangle]
pub unsafe extern "C" fn native_configuration_sdk_window_bounds(value: *const Reference,
    output: *mut i32) -> *mut c_void {
    configuration_result((|| {
        let value = ConfigurationReference::from_borrowed_reference(
            value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let rect = value.with_fields_mut(|value| value.window.bounds);
        std::ptr::copy_nonoverlapping([rect.left, rect.top, rect.right, rect.bottom].as_ptr(), output, 4);
        Ok(())
    })())
}
/// Original copy constructor allocates before setTo's source fixUpLocaleList.
/// # Safety
/// source reference remains live; output accepts one owned same-version SDK object.
// API: C:android.content.res.Configuration#<init>(android.content.res.Configuration)
#[no_mangle]
pub unsafe extern "C" fn native_configuration_sdk_copy(value: *const Reference,
    output: *mut super::ConfigurationSdkReference) -> *mut c_void {
    configuration_result((|| {
        let created = ConfigurationReference::new();
        let value = ConfigurationReference::from_borrowed_reference(
            value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        created.set_to(&value.copy_for_set_to()?);
        output.write(created.sdk_reference()); Ok(())
    })())
}
/// Original setTo entry: resolve the two canonical objects, then preserve the
/// actual receiver/source assignments, aliasing and owned failure prefix.
/// # Safety
/// Both References are same-owner live Configuration inputs retained throughout
/// this synchronous mutation, callbacks, CF and final foreign release RETURN.
// API: M:android.content.res.Configuration#setTo(android.content.res.Configuration)
#[no_mangle]
pub unsafe extern "C" fn native_configuration_sdk_set_to(receiver:*const Reference,
    source:*const Reference)->*mut c_void{
    let result=(||{
        let receiver=ConfigurationReference::from_borrowed_reference(
            receiver.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let source=ConfigurationReference::from_borrowed_reference(
            source.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        receiver.set_to_original(&source)
    })();configuration_result(result)
}
fn configuration_result(value: Result<(), native_handler_runtime::CallbackFailure>) -> *mut c_void {
    value.err().map_or(std::ptr::null_mut(), native_handler_runtime::CallbackFailure::into_owned_handle)
}

/// Copies maxBounds at the consumer's actual Rect.set point; retaining a
/// Configuration never substitutes for the independent cached Rect values.
/// # Safety
/// value is a live issuer reference; output contains four writable i32 slots.
// API: F:android.content.res.Configuration#windowConfiguration, M:android.app.WindowConfiguration#getMaxBounds()
#[no_mangle]
pub unsafe extern "C" fn native_configuration_sdk_window_max_bounds(value: *const Reference,
    output: *mut i32) -> *mut c_void {
    configuration_result((|| {
        let value = ConfigurationReference::from_borrowed_reference(
            value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let rect = value.window_max_bounds_reference().copy_value();
        std::ptr::copy_nonoverlapping([rect.left, rect.top, rect.right, rect.bottom].as_ptr(), output, 4);
        Ok(())
    })())
}

/// Original public updateFrom on the two live field owners. The real
/// ActivityThread process fact controls WindowConfiguration's system checks.
/// # Safety
/// Both references and output remain live through this synchronous mutation.
// API: M:android.content.res.Configuration#updateFrom(android.content.res.Configuration)
#[no_mangle]
pub unsafe extern "C" fn native_configuration_sdk_update_from(receiver: *const Reference,
    delta: *const Reference, output: *mut u32) -> *mut c_void {
    configuration_result((|| {
        let receiver = ConfigurationReference::from_borrowed_reference(
            receiver.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let delta = ConfigurationReference::from_borrowed_reference(
            delta.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        output.write(update_from_field_sources_original(&receiver, &delta,
            crate::native_activity_thread_package_manager::is_system())?);
        Ok(())
    })())
}

/// Original Configuration.diff on issuer-checked same mutable objects.
/// # Safety
/// Both references and output remain live through this synchronous call.
// API: M:android.content.res.Configuration#diff(android.content.res.Configuration)
#[no_mangle]
pub unsafe extern "C" fn native_configuration_sdk_diff(current: *const Reference,
    delta: *const Reference, output: *mut u32) -> *mut c_void {
    let result = (|| {
        let current = ConfigurationReference::from_borrowed_reference(
            current.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let delta = ConfigurationReference::from_borrowed_reference(
            delta.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        output.write(current.diff(&delta)?);
        Ok::<_, native_handler_runtime::CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), native_handler_runtime::CallbackFailure::into_owned_handle)
}

/// Original Configuration.diffPublicOnly on issuer-checked same mutable objects.
/// # Safety
/// Both references and output remain live through this synchronous call.
// API: M:android.content.res.Configuration#diffPublicOnly(android.content.res.Configuration)
#[no_mangle]
pub unsafe extern "C" fn native_configuration_sdk_diff_public_only(current: *const Reference,
    delta: *const Reference, output: *mut u32) -> *mut c_void {
    let result = (|| {
        let current = ConfigurationReference::from_borrowed_reference(
            current.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let delta = ConfigurationReference::from_borrowed_reference(
            delta.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        output.write(current.diff_public_only(&delta)?);
        Ok::<_, native_handler_runtime::CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), native_handler_runtime::CallbackFailure::into_owned_handle)
}

/// Original Configuration.hashCode on the same retained Configuration.
/// # Safety
/// value is a live same-version Configuration Reference; output is writable.
// API: M:java.lang.Object#hashCode()
#[no_mangle]
pub unsafe extern "C" fn native_configuration_sdk_hash_code(value: *const Reference,
    output: *mut i32) -> *mut c_void {
    let result = (|| {
        let value = ConfigurationReference::from_borrowed_reference(
            value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        output.write(value.snapshot().java_hash_code());
        Ok::<_, native_handler_runtime::CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), native_handler_runtime::CallbackFailure::into_owned_handle)
}

/// Original Configuration.getLocales on a retained constructor-issued receiver.
/// # Safety
/// value is a live same-version Configuration Reference; output is writable and
/// is read only after null failure. A successful owned LocaleList must be released.
// API: M:android.content.res.Configuration#getLocales()
#[no_mangle]
pub unsafe extern "C" fn native_configuration_sdk_locales(value: *const Reference,
    output: *mut *mut c_void) -> *mut c_void {
    let result = (|| {
        let value = ConfigurationReference::from_borrowed_reference(
            value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let list = value.locales()?;
        let owned = list.borrow_owner().cast_mut();
        std::mem::forget(list);
        output.write(owned);
        Ok::<_, native_handler_runtime::CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), native_handler_runtime::CallbackFailure::into_owned_handle)
}

// The constructor/getter pairs these callbacks only with this owner's same
// Mutex<Configuration>. No foreign reader may dereference that private layout.
// API: F:android.content.res.Configuration#locale
unsafe extern "C" fn sdk_locale(data: *const c_void) -> *mut c_void {
    let fields = &*data.cast::<Mutex<Configuration>>();
    fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
        .locale.clone().map_or(std::ptr::null_mut(), |locale| locale.into_raw())
}
// API: F:android.content.res.Configuration#locale
unsafe extern "C" fn sdk_set_locale(data: *const c_void, locale: *const c_void) {
    let locale = if locale.is_null() { None } else {
        // The original Locale SDK clone, while the borrowed immutable argument lives.
        Some(native_locale_client::LocaleValue::clone_borrowed(locale))
    };
    let previous = {
        let mut fields = (*data.cast::<Mutex<Configuration>>()).lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        std::mem::replace(&mut fields.locale, locale)
    };
    drop(previous);
}
// API: F:android.content.res.Configuration#keyboard
unsafe extern "C" fn sdk_keyboard(data: *const c_void) -> i32 {
    (*data.cast::<Mutex<Configuration>>()).lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner).keyboard
}
// API: F:android.content.res.Configuration#hardKeyboardHidden
unsafe extern "C" fn sdk_hard_keyboard_hidden(data: *const c_void) -> i32 {
    (*data.cast::<Mutex<Configuration>>()).lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner).hard_keyboard_hidden
}
// API: F:android.content.res.Configuration#orientation
unsafe extern "C" fn sdk_orientation(data: *const c_void) -> i32 {
    (*data.cast::<Mutex<Configuration>>()).lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner).orientation
}

// API: F:android.content.res.Configuration#uiMode
unsafe extern "C" fn sdk_ui_mode(data: *const c_void) -> i32 {
    (*data.cast::<Mutex<Configuration>>()).lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner).ui_mode
}

// The SDK handle is the object lease of the original public constructor, not an
// independently exported getter/factory. No APP receives Rust or Mutex layout.
// API: C:android.content.res.Configuration#<init>()
unsafe extern "C" fn retain_configuration(value: *const c_void) {
    Arc::increment_strong_count(value.cast::<Mutex<Configuration>>());
}

// API: C:android.content.res.Configuration#<init>()
unsafe extern "C" fn release_configuration(value: *const c_void) {
    drop(Arc::from_raw(value.cast::<Mutex<Configuration>>()));
}

/// Assigns the original public orientation field on this same Configuration.
/// # Safety
/// Receiver is the retained original issuer for this synchronous field assignment.
// API: F:android.content.res.Configuration#orientation
#[no_mangle]
pub unsafe extern "C" fn native_configuration_sdk_set_orientation(value:*const Reference,new_value:i32)->*mut c_void{
    configuration_result((||{
        let value=ConfigurationReference::from_borrowed_reference(
            value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        value.with_fields_mut(|fields|fields.orientation=new_value);Ok(())
    })())
}

/// Assigns the original public densityDpi field on this same Configuration.
/// # Safety
/// Receiver is the retained original issuer for this synchronous field assignment.
// API: F:android.content.res.Configuration#densityDpi
#[no_mangle]
pub unsafe extern "C" fn native_configuration_sdk_set_density_dpi(value:*const Reference,new_value:i32)->*mut c_void{
    configuration_result((||{
        let value=ConfigurationReference::from_borrowed_reference(
            value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        value.with_fields_mut(|fields|fields.density_dpi=new_value);Ok(())
    })())
}

/// Assigns the original public smallestScreenWidthDp field on this same Configuration.
/// # Safety
/// Receiver is the retained original issuer for this synchronous field assignment.
// API: F:android.content.res.Configuration#smallestScreenWidthDp
#[no_mangle]
pub unsafe extern "C" fn native_configuration_sdk_set_smallest_screen_width_dp(value:*const Reference,new_value:i32)->*mut c_void{
    configuration_result((||{
        let value=ConfigurationReference::from_borrowed_reference(
            value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        value.with_fields_mut(|fields|fields.smallest_screen_width_dp=new_value);Ok(())
    })())
}

/// Original Configuration.getLayoutDirection mask over the same screenLayout.
/// # Safety
/// Receiver is retained and the output is writable for this synchronous read.
// API: M:android.content.res.Configuration#getLayoutDirection()
#[no_mangle]
pub unsafe extern "C" fn native_configuration_sdk_layout_direction(value:*const Reference,output:*mut i32)->*mut c_void{
    configuration_result((||{
        let value=ConfigurationReference::from_borrowed_reference(
            value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        output.write(value.with_fields_mut(|fields|i32::from(fields.screen_layout&0xc0==0x80)));Ok(())
    })())
}
/// Reads the same public fontScale field.
/// # Safety
/// Receiver is retained and output is aligned writable storage.
// API: F:android.content.res.Configuration#fontScale
#[no_mangle]
pub unsafe extern "C" fn native_configuration_sdk_font_scale(value:*const Reference,output:*mut f32)->*mut c_void{
    configuration_result((||{
        let value=ConfigurationReference::from_borrowed_reference(
            value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        output.write(value.with_fields_mut(|fields|fields.font_scale));Ok(())
    })())
}
/// Original public Configuration(), issuing this same new object's API reference.
/// # Safety
/// Output is one uninitialized writable same-version result, read only on success.
// API: C:android.content.res.Configuration#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_configuration_sdk_new(output:*mut super::ConfigurationSdkReference)->*mut c_void{
    output.write(ConfigurationReference::new().sdk_reference());std::ptr::null_mut()
}
/// Original Configuration.toString algorithm and lossless UTF16 result.
/// # Safety
/// Receiver and callback/context remain live synchronously; callback copies the
/// borrowed result and transfers null or one owned failure, without unwinding.
// API: M:java.lang.Object#toString()
#[no_mangle]
pub unsafe extern "C" fn native_configuration_sdk_diagnostic_text(value:*const Reference,context:*mut c_void,
    receive:unsafe extern "C" fn(*mut c_void,*const u16,usize)->*mut c_void)->*mut c_void{
    configuration_result((||{
        let value=ConfigurationReference::from_borrowed_reference(
            value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let text=value.diagnostic_text()?;
        let failure=receive(context,text.as_ptr(),text.len());
        if failure.is_null(){Ok(())}else{Err(native_handler_runtime::CallbackFailure::from_owned_handle(failure))}
    })())
}


/// Synchronous access to the actual fields of ONE original Configuration.
/// Implementations visit exactly once under a short storage loan, never retain
/// the visitor/borrow, and never substitute a copied/default Configuration.
/// Visitors only read/assign primitives or retained references; virtual Locale/
/// Float/format/error operations and final retired-reference release are outside.
pub trait ConfigurationFieldAccess {
    /// Visits this same original field storage during this synchronous call.
    fn with_configuration_fields(&self,visit:&mut dyn FnMut(&mut Configuration))
        ->Result<(),native_handler_runtime::CallbackFailure>;
}
impl ConfigurationFieldAccess for ConfigurationReference {
    fn with_configuration_fields(&self,visit:&mut dyn FnMut(&mut Configuration))
        ->Result<(),native_handler_runtime::CallbackFailure>{
        self.with_fields_mut(|fields|visit(fields));Ok(())
    }
}
fn read_fields<T>(access:&dyn ConfigurationFieldAccess,mut read:impl FnMut(&mut Configuration)->T)
    ->Result<T,native_handler_runtime::CallbackFailure>{
    let mut value=None;access.with_configuration_fields(&mut|fields|value=Some(read(fields)))?;
    value.ok_or_else(missing_field_storage)
}
#[cold]
#[inline(never)]
fn missing_field_storage()->native_handler_runtime::CallbackFailure{
    native_handler_runtime::CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
        "Configuration field accessor omitted its original storage visit"))
}
/// Original Configuration.fixUpLocaleList at a consumer's same-object read point.
/// Source mutation/error/retirement uses the same short-field algorithm as setTo,
/// updateFrom and comparison; this never constructs a replacement Configuration.
pub fn fix_up_locale_list_from_fields(access:&dyn ConfigurationFieldAccess)
    ->Result<(),native_handler_runtime::CallbackFailure>{
    let (is_null,locale,locales)=read_fields(access,|fields|
        (fields.locale_list_is_null,fields.locale.clone(),fields.locales.clone()))?;
    if is_null{return Err(native_throwable_sdk::null_pointer_failure());}
    let needs_fix=match locale.as_ref(){None=>!locales.is_empty(),Some(locale)=>locales.get(0).as_ref()!=Some(locale)};
    if needs_fix{
        let mut replacement=Some(match locale.as_ref(){Some(locale)=>crate::native_locale_list::singleton(locale)?,None=>native_locale_list_client::LocaleList::empty()});
        let retired=read_fields(access,|fields|std::mem::replace(&mut fields.locales,replacement.take().expect("one synchronous Configuration field visit")))?;
        drop(retired);
    }
    Ok(())
}
/// Original Configuration.toString over the same original Reference OR inline
/// owner fields. The algorithm exists once in this Framework owner.
#[inline(never)]
pub fn diagnostic_text_from_fields(access:&dyn ConfigurationFieldAccess)
    ->Result<Vec<u16>,native_handler_runtime::CallbackFailure>{
    let scale=read_fields(access,|fields|fields.font_scale)?;
    let scale=native_float_client::to_string(scale);
    let (mcc,mnc)=read_fields(access,|fields|(fields.mcc,fields.mnc))?;
    let mut text=super::diagnostic_prefix(&scale,mcc,mnc);
    fix_up_locale_list_from_fields(access)?;
    let (is_null,locales)=read_fields(access,|fields|(fields.locale_list_is_null,fields.locales.clone()))?;
    super::diagnostic_locales(&mut text,is_null,&locales)?;
    let scalars=read_fields(access,|fields|super::DiagnosticScalars::read(fields))?;
    text.extend(scalars.text().encode_utf16());
    let window=read_fields(access,|fields|fields.window.clone())?;
    text.extend(window.diagnostic_string().encode_utf16());
    let (assets,seq,weight)=read_fields(access,|fields|(fields.assets_seq,fields.seq,fields.font_weight_adjustment))?;
    text.extend(super::diagnostic_end(assets,seq,weight).encode_utf16());Ok(text)
}
/// Original equals(Configuration), including same-object, compareTo's primitive
/// prefix, both source fix-ups, Locale getter order, and the remaining fields.
/// Storage identity is borrowed only for this equality call, never used as hash,
/// exposed as an object token, or retained past the synchronous access.
#[inline(never)]
pub fn equals_fields_original(left:&dyn ConfigurationFieldAccess,right:&dyn ConfigurationFieldAccess)
    ->Result<bool,native_handler_runtime::CallbackFailure>{
    let a=read_fields(left,|fields|fields as *const Configuration)?;
    let b=read_fields(right,|fields|fields as *const Configuration)?;
    if a==b{return Ok(true);}
    let a=read_fields(left,|fields|fields.font_scale)?;let b=read_fields(right,|fields|fields.font_scale)?;
    if a<b{return Ok(false);}
    if a>b{return Ok(false);}
    macro_rules! same {($field:ident)=>{{let a=read_fields(left,|fields|fields.$field)?;
        let b=read_fields(right,|fields|fields.$field)?;if a!=b{return Ok(false);}}};}
    same!(mcc);same!(mnc);
    fix_up_locale_list_from_fields(left)?;fix_up_locale_list_from_fields(right)?;
    let a=read_fields(left,|fields|fields.locales.clone())?;let b=read_fields(right,|fields|fields.locales.clone())?;
    if a.is_empty()!=b.is_empty(){return Ok(false);}
    let count=a.len().min(b.len());
    let fields_error=|error|match error{native_locale_client::FieldsError::Allocation=>native_throwable_sdk::out_of_memory_failure(),
        error=>native_handler_runtime::CallbackFailure::new(error)};
    for index in 0..count{
        let a=a.get(index as i32).ok_or_else(||native_handler_runtime::CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,"Configuration left LocaleList lost an in-range Locale")))?;
        let b=b.get(index as i32).ok_or_else(||native_handler_runtime::CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,"Configuration right LocaleList lost an in-range Locale")))?;
        if a.language().map_err(fields_error)?!=b.language().map_err(fields_error)?{return Ok(false);}
        if a.country().map_err(fields_error)?!=b.country().map_err(fields_error)?{return Ok(false);}
        if a.variant().map_err(fields_error)?!=b.variant().map_err(fields_error)?{return Ok(false);}
        if a.language_tag_units_classified().map_err(fields_error)?!=b.language_tag_units_classified().map_err(fields_error)?{return Ok(false);}
    }
    if a.len()!=b.len(){return Ok(false);}
    same!(grammatical_gender);same!(touchscreen);same!(keyboard);same!(keyboard_hidden);same!(hard_keyboard_hidden);
    same!(navigation);same!(navigation_hidden);same!(orientation);same!(color_mode);same!(screen_layout);same!(ui_mode);
    same!(screen_width_dp);same!(screen_height_dp);same!(smallest_screen_width_dp);same!(density_dpi);same!(assets_seq);
    let a=read_fields(left,|fields|fields.window.clone())?;let b=read_fields(right,|fields|fields.window.clone())?;
    if a!=b{return Ok(false);}same!(font_weight_adjustment);Ok(true)
}
impl ConfigurationReference {
    /// Original equals over the same object; no immutable copy hides source fix-ups.
    pub fn equals_original(&self,other:&Self)->Result<bool,native_handler_runtime::CallbackFailure>{
        equals_fields_original(self,other)
    }
}


/// Original Configuration.setTo over the actual receiver/source field storage.
/// Reference and inline-member shapes share this one Framework algorithm.
#[inline(never)]
pub fn set_to_fields_original(receiver:&dyn ConfigurationFieldAccess,source:&dyn ConfigurationFieldAccess)
    ->Result<(),native_handler_runtime::CallbackFailure>{
    macro_rules! assign{($field:ident)=>{{
        let value=read_fields(source,|fields|fields.$field)?;
        read_fields(receiver,|fields|fields.$field=value)?;
    }}}
    assign!(font_scale);assign!(mcc);assign!(mnc);
    let locale=read_fields(source,|fields|fields.locale.clone())?;
    match locale.as_ref(){
        None=>{let retired=read_fields(receiver,|fields|fields.locale.take())?;drop(retired);},
        Some(locale)=>{
            let current=read_fields(receiver,|fields|fields.locale.clone())?;
            if current.as_ref()!=Some(locale){
                let cloned=locale.clone_object();let mut cloned=Some(cloned);
                let retired=read_fields(receiver,|fields|fields.locale.replace(cloned.take().expect("one synchronous Configuration field visit")))?;
                drop(retired);
            }
        }
    }
    fix_up_locale_list_from_fields(source)?;
    let (is_null,list)=read_fields(source,|fields|(fields.locale_list_is_null,fields.locales.clone()))?;
    let mut list=Some(list);
    let retired=read_fields(receiver,|fields|{
        fields.locale_list_is_null=is_null;
        std::mem::replace(&mut fields.locales,list.take().expect("one synchronous Configuration field visit"))
    })?;drop(retired);
    assign!(grammatical_gender);assign!(user_set_locale);assign!(touchscreen);
    assign!(keyboard);assign!(keyboard_hidden);assign!(hard_keyboard_hidden);
    assign!(navigation);assign!(navigation_hidden);assign!(orientation);
    assign!(screen_layout);assign!(color_mode);assign!(ui_mode);
    assign!(screen_width_dp);assign!(screen_height_dp);assign!(smallest_screen_width_dp);
    assign!(density_dpi);assign!(compat_screen_width_dp);assign!(compat_screen_height_dp);
    assign!(compat_smallest_screen_width_dp);assign!(assets_seq);assign!(seq);
    let window=read_fields(source,|fields|fields.window.clone())?;
    let is_system=crate::native_activity_thread_package_manager::is_system();
    read_fields(receiver,|fields|fields.window.set_to_owned(&window,is_system))?
        .map_err(crate::native_window_configuration::SetToError::into_callback_failure)?;
    assign!(font_weight_adjustment);Ok(())
}


/// Synchronous fields of one actual standalone mutable Configuration value.
/// This does not copy or issue a Reference. Guard-backed member callers must
/// use their short owner field access instead of retaining a storage guard here.
pub struct ConfigurationValueFields<'a>(std::cell::RefCell<&'a mut Configuration>);
impl<'a> ConfigurationValueFields<'a>{
    /// Borrows the same original local value until this access leaves scope.
    pub fn new(value:&'a mut Configuration)->Self{Self(std::cell::RefCell::new(value))}
}
impl ConfigurationFieldAccess for ConfigurationValueFields<'_>{
    fn with_configuration_fields(&self,visit:&mut dyn FnMut(&mut Configuration))
        ->Result<(),native_handler_runtime::CallbackFailure>{
        visit(&mut self.0.borrow_mut());Ok(())
    }
}
/// Original explicit new Configuration(source) as an independent Native value.
/// Source fix-up and failure prefixes are shared with the original setTo body;
/// no object reference is synthesized for an already-existing member.
pub fn copy_value_from_fields_original(source:&dyn ConfigurationFieldAccess)
    ->Result<Configuration,native_handler_runtime::CallbackFailure>{
    let mut value=Configuration::default();
    {let fields=ConfigurationValueFields::new(&mut value);set_to_fields_original(&fields,source)?;}
    Ok(value)
}

// One original updateFrom algorithm, shared by value receivers and actual
// resident/inline fields. Only primitive/reference visits are under storage.
fn update_from_fields_with<E>(receiver:&dyn ConfigurationFieldAccess,delta:&dyn ConfigurationFieldAccess,is_system:bool,
    field_failure:impl Fn(native_handler_runtime::CallbackFailure)->E,
    set_layout_direction:impl FnOnce(&dyn ConfigurationFieldAccess)->Result<(),E>,
    update_window:impl FnOnce(&dyn ConfigurationFieldAccess,&crate::native_window_configuration::WindowConfiguration,bool)->Result<u32,E>,
    fix_up_locale_lists:impl FnOnce(&dyn ConfigurationFieldAccess,&dyn ConfigurationFieldAccess)->Result<(),E>)
    ->Result<u32,E>{
    macro_rules! read{($reader:expr)=>{read_fields(receiver,$reader).map_err(&field_failure)?};}
    macro_rules! source{($reader:expr)=>{read_fields(delta,$reader).map_err(&field_failure)?};}
        let mut changes = 0;
        if source!(|fields|fields.font_scale) > 0.0 && read!(|fields|fields.font_scale) != source!(|fields|fields.font_scale) {
            let value=source!(|fields|fields.font_scale); read!(|fields|fields.font_scale=value); changes |= 0x4000_0000;
        }
        macro_rules! scalar {
            ($field:ident, $mask:expr) => {
                if source!(|fields|fields.$field) != 0 && read!(|fields|fields.$field) != source!(|fields|fields.$field) {
                    let value=source!(|fields|fields.$field);read!(|fields|fields.$field=value); changes |= $mask;
                }
            };
        }
        scalar!(mcc, 1); scalar!(mnc, 2);
        fix_up_locale_lists(receiver,delta)?;
        if !source!(|fields|fields.locales.clone()).is_empty() && read!(|fields|fields.locales.clone()) != source!(|fields|fields.locales.clone()) {
            changes |= 4;
            let mut replacement=Some(source!(|fields|fields.locales.clone()));
            let retired=read!(|fields|std::mem::replace(&mut fields.locales,replacement.take().expect("one Configuration field visit")));drop(retired);
            let locale=source!(|fields|fields.locale.clone()).ok_or_else(native_throwable_sdk::null_pointer_failure).map_err(&field_failure)?;
            let current=read!(|fields|fields.locale.clone());
            if current.as_ref()!=Some(&locale){
                let locale=source!(|fields|fields.locale.clone()).ok_or_else(native_throwable_sdk::null_pointer_failure).map_err(&field_failure)?;
                let mut replacement=Some(Some(locale.clone_object()));
                let retired=read!(|fields|std::mem::replace(&mut fields.locale,replacement.take().expect("one Configuration field visit")));drop(retired);
                changes|=0x2000;set_layout_direction(receiver)?;
            }
        }
        let direction = source!(|fields|fields.screen_layout) & 0xc0;
        if direction != 0 && direction != read!(|fields|fields.screen_layout) & 0xc0 {
            read!(|fields|fields.screen_layout = (fields.screen_layout & !0xc0) | direction); changes |= 0x2000;
        }
        if source!(|fields|fields.user_set_locale) && (!read!(|fields|fields.user_set_locale) || changes & 4 != 0) {
            read!(|fields|fields.user_set_locale = true); changes |= 4;
        }
        scalar!(touchscreen, 8); scalar!(keyboard, 16); scalar!(keyboard_hidden, 32);
        scalar!(hard_keyboard_hidden, 32); scalar!(navigation, 64); scalar!(navigation_hidden, 32);
        scalar!(orientation, 128);
        for mask in [0xf, 0x30, 0x300] {
            if source!(|fields|fields.screen_layout) & mask != 0 && source!(|fields|fields.screen_layout) & mask != read!(|fields|fields.screen_layout) & mask {
                let incoming=source!(|fields|fields.screen_layout); read!(|fields|fields.screen_layout = (fields.screen_layout & !mask) | (incoming & mask));
                changes |= 0x100;
            }
        }
        if source!(|fields|fields.screen_layout) != 0 && source!(|fields|fields.screen_layout) & 0x1000_0000 != read!(|fields|fields.screen_layout) & 0x1000_0000 {
            let incoming=source!(|fields|fields.screen_layout); read!(|fields|fields.screen_layout = (fields.screen_layout & !0x1000_0000) | (incoming & 0x1000_0000));
            changes |= 0x100;
        }
        for mask in [3, 12] {
            if source!(|fields|fields.color_mode) & mask != 0 && source!(|fields|fields.color_mode) & mask != read!(|fields|fields.color_mode) & mask {
                let incoming=source!(|fields|fields.color_mode); read!(|fields|fields.color_mode = (fields.color_mode & !mask) | (incoming & mask)); changes |= 0x4000;
            }
        }
        // AOSP reports UI_MODE even when a partial nonzero delta leaves the merged value equal.
        if source!(|fields|fields.ui_mode) != 0 && read!(|fields|fields.ui_mode) != source!(|fields|fields.ui_mode) {
            changes |= 0x200;
            for mask in [0xf, 0x30] {
                if source!(|fields|fields.ui_mode) & mask != 0 { let incoming=source!(|fields|fields.ui_mode); read!(|fields|fields.ui_mode = (fields.ui_mode & !mask) | (incoming & mask)); }
            }
        }
        scalar!(screen_width_dp, 0x400); scalar!(screen_height_dp, 0x400);
        scalar!(smallest_screen_width_dp, 0x800); scalar!(density_dpi, 0x1000);
        if source!(|fields|fields.compat_screen_width_dp) != 0 { let value=source!(|fields|fields.compat_screen_width_dp); read!(|fields|fields.compat_screen_width_dp=value); }
        if source!(|fields|fields.compat_screen_height_dp) != 0 { let value=source!(|fields|fields.compat_screen_height_dp); read!(|fields|fields.compat_screen_height_dp=value); }
        if source!(|fields|fields.compat_smallest_screen_width_dp) != 0 { let value=source!(|fields|fields.compat_smallest_screen_width_dp); read!(|fields|fields.compat_smallest_screen_width_dp=value); }
        scalar!(assets_seq, 0x8000_0000);
        if source!(|fields|fields.seq) != 0 { let value=source!(|fields|fields.seq); read!(|fields|fields.seq=value); }
        if update_window(receiver, &source!(|fields|fields.window.clone()), is_system)? != 0 { changes |= 0x2000_0000; }
        if source!(|fields|fields.font_weight_adjustment) != i32::MAX && read!(|fields|fields.font_weight_adjustment) != source!(|fields|fields.font_weight_adjustment) {
            let value=source!(|fields|fields.font_weight_adjustment); read!(|fields|fields.font_weight_adjustment=value); changes |= 0x1000_0000;
        }
        if read!(|fields|fields.grammatical_gender) != source!(|fields|fields.grammatical_gender) {
            let value=source!(|fields|fields.grammatical_gender); read!(|fields|fields.grammatical_gender=value); changes |= 0x8000;
        }
        Ok(changes)
}
enum LayoutDirectionFailure { Fields(native_handler_runtime::CallbackFailure), Locale(String) }
fn set_layout_direction_from_fields(receiver:&dyn ConfigurationFieldAccess)->Result<(),LayoutDirectionFailure>{
    let locale=read_fields(receiver,|fields|fields.locale.clone()).map_err(LayoutDirectionFailure::Fields)?;
    let direction=match locale.as_ref(){
        None=>crate::native_text_utils_layout_direction::layout_direction("",true).map_err(LayoutDirectionFailure::Locale)?,
        Some(locale)=>crate::native_text_utils_layout_direction::layout_direction(&locale.language_tag().map_err(LayoutDirectionFailure::Locale)?,locale.is_root()).map_err(LayoutDirectionFailure::Locale)?,
    };
    read_fields(receiver,|fields|fields.screen_layout=(fields.screen_layout & !0xc0)|((direction+1)<<6))
        .map_err(LayoutDirectionFailure::Fields)
}
pub(in crate::native_configuration) fn update_from_fields_legacy(receiver:&dyn ConfigurationFieldAccess,delta:&Configuration,is_system:bool)->Result<u32,String>{
    // Existing internal value argument; actual members use the field-source API.
    let mut value=delta.clone();let source=ConfigurationValueFields::new(&mut value);
    update_from_fields_with(receiver,&source,is_system,|error|error.to_string(),
        |receiver|set_layout_direction_from_fields(receiver).map_err(|error|match error{LayoutDirectionFailure::Fields(error)=>error.to_string(),LayoutDirectionFailure::Locale(detail)=>detail}),
        |receiver,delta,is_system|read_fields(receiver,|fields|fields.window.update_from(delta,is_system)).map_err(|error|error.to_string())?,
        |receiver,delta|{fix_up_locale_list_from_fields(receiver).map_err(|error|error.to_string())?;
            fix_up_locale_list_from_fields(delta).map_err(|error|error.to_string())})
}
/// Existing internal value-delta convenience. Actual member/parent sources do
/// not use this projection to hide source fix-up or mutable aliasing.
#[inline(never)]
pub fn update_from_fields_original(receiver:&dyn ConfigurationFieldAccess,delta:&Configuration,is_system:bool)
    ->Result<u32,native_handler_runtime::CallbackFailure>{
    let mut value=delta.clone();let source=ConfigurationValueFields::new(&mut value);
    update_from_field_sources_original(receiver,&source,is_system)
}
/// Original updateFrom over both actual receiver and actual source fields.
/// Source reads/fix-ups and destination commits keep their original ordering;
/// self-aliasing never nests one field visit around another.
#[inline(never)]
pub fn update_from_field_sources_original(receiver:&dyn ConfigurationFieldAccess,delta:&dyn ConfigurationFieldAccess,is_system:bool)
    ->Result<u32,native_handler_runtime::CallbackFailure>{
    update_from_fields_with(receiver,delta,is_system,|error|error,
        |receiver|set_layout_direction_from_fields(receiver).map_err(|error|match error{
            LayoutDirectionFailure::Fields(error)=>error,
            LayoutDirectionFailure::Locale(detail)=>native_handler_runtime::CallbackFailure::new(super::LocaleOperationFailure::LayoutDirection(detail)),
        }),
        |receiver,delta,is_system|read_fields(receiver,|fields|fields.window.update_from_deferred(delta,is_system))?
            .map_err(crate::native_window_configuration::SetToError::into_callback_failure),
        |receiver,delta|{fix_up_locale_list_from_fields(receiver)?;fix_up_locale_list_from_fields(delta)})
}

// The immutable DTO entry has no field mutation/failure. Actual-object entries
// perform both original fix-ups at their exact point, then share the same pure
// comparisons without retaining any storage guard around LocaleList equality.
enum DiffAccess<'a>{Value(&'a Configuration),Fields(&'a dyn ConfigurationFieldAccess)}
impl DiffAccess<'_>{
    fn read<T>(&self,read:impl FnOnce(&Configuration)->T)->Result<T,native_handler_runtime::CallbackFailure>{
        match self{Self::Value(value)=>Ok(read(value)),Self::Fields(fields)=>{
            let mut read=Some(read);read_fields(*fields,|value|read.take().expect("one actual field visit")(value))}}
    }
}
fn diff_with_access(left:DiffAccess<'_>,right:DiffAccess<'_>,compare_undefined:bool,public_only:bool,
    fix_up:impl FnOnce()->Result<(),native_handler_runtime::CallbackFailure>)->Result<u32,native_handler_runtime::CallbackFailure>{
    macro_rules! current{(locales)=>{left.read(|fields|fields.locales.clone())?};(window)=>{left.read(|fields|fields.window.clone())?};($field:ident)=>{left.read(|fields|fields.$field)?};}
    macro_rules! source{(locales)=>{right.read(|fields|fields.locales.clone())?};(window)=>{right.read(|fields|fields.window.clone())?};($field:ident)=>{right.read(|fields|fields.$field)?};}
    let mut changes=0;
    if (compare_undefined||source!(font_scale)>0.0)&&current!(font_scale)!=source!(font_scale){changes|=0x4000_0000;}
    macro_rules! scalar{($field:ident,$mask:expr)=>{if (compare_undefined||source!($field)!=0)&&current!($field)!=source!($field){changes|=$mask;}};}
    scalar!(mcc,1);scalar!(mnc,2);
    fix_up()?;
    if (compare_undefined||!source!(locales).is_empty())&&current!(locales)!=source!(locales){changes|=4|0x2000;}
    let direction=source!(screen_layout)&0xc0;
    if (compare_undefined||direction!=0)&&direction!=current!(screen_layout)&0xc0{changes|=0x2000;}
    scalar!(touchscreen,8);scalar!(keyboard,16);scalar!(keyboard_hidden,32);scalar!(hard_keyboard_hidden,32);
    scalar!(navigation,64);scalar!(navigation_hidden,32);scalar!(orientation,128);
    if (compare_undefined||source!(screen_layout)&!0xc0!=0)&&current!(screen_layout)&!0xc0!=source!(screen_layout)&!0xc0{changes|=0x100;}
    for mask in [0xc,0x3]{if (compare_undefined||source!(color_mode)&mask!=0)&&current!(color_mode)&mask!=source!(color_mode)&mask{changes|=0x4000;}}
    scalar!(ui_mode,0x200);scalar!(screen_width_dp,0x400);scalar!(screen_height_dp,0x400);
    scalar!(smallest_screen_width_dp,0x800);scalar!(density_dpi,0x1000);scalar!(assets_seq,0x8000_0000);
    if !public_only&&current!(window).diff(&source!(window),compare_undefined)!=0{changes|=0x2000_0000;}
    if (compare_undefined||source!(font_weight_adjustment)!=i32::MAX)&&current!(font_weight_adjustment)!=source!(font_weight_adjustment){changes|=0x1000_0000;}
    if current!(grammatical_gender)!=source!(grammatical_gender){changes|=0x8000;}
    Ok(changes)
}
pub(in crate::native_configuration) fn diff_values_original(left:&Configuration,right:&Configuration,public_only:bool)->u32{
    match diff_with_access(DiffAccess::Value(left),DiffAccess::Value(right),false,public_only,||Ok(())){
        Ok(changes)=>changes,Err(_)=>unreachable!("immutable Configuration field comparisons cannot fail")}
}
/// Original diff over same mutable receiver/source fields, including both
/// fixUpLocaleList writes after the font/mcc/mnc prefix. No loan spans Core calls.
#[inline(never)]
pub fn diff_field_sources_original(left:&dyn ConfigurationFieldAccess,right:&dyn ConfigurationFieldAccess,
    compare_undefined:bool,public_only:bool)->Result<u32,native_handler_runtime::CallbackFailure>{
    diff_with_access(DiffAccess::Fields(left),DiffAccess::Fields(right),compare_undefined,public_only,
        ||{fix_up_locale_list_from_fields(left)?;fix_up_locale_list_from_fields(right)})
}

/// Assigns the original fontScale field on this same Configuration.
/// # Safety
/// Receiver is the live constructor-issued reference for this field access.
// API: F:android.content.res.Configuration#fontScale
#[no_mangle]
pub unsafe extern "C" fn native_configuration_sdk_set_font_scale(value: *const Reference, field: f32) -> *mut c_void {
    configuration_result((|| {
        let value = ConfigurationReference::from_borrowed_reference(
            value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        value.with_fields_mut(|value| value.font_scale = field);
        Ok(())
    })())
}

/// Assigns the original uiMode field on this same Configuration.
/// # Safety
/// Receiver is the live constructor-issued reference for this field access.
// API: F:android.content.res.Configuration#uiMode
#[no_mangle]
pub unsafe extern "C" fn native_configuration_sdk_set_ui_mode(value: *const Reference, field: i32) -> *mut c_void {
    configuration_result((|| {
        let value = ConfigurationReference::from_borrowed_reference(
            value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        value.with_fields_mut(|value| value.ui_mode = field);
        Ok(())
    })())
}

/// Assigns the original screenLayout field on this same Configuration.
/// # Safety
/// Receiver is the live constructor-issued reference for this field access.
// API: F:android.content.res.Configuration#screenLayout
#[no_mangle]
pub unsafe extern "C" fn native_configuration_sdk_set_screen_layout(value: *const Reference, field: i32) -> *mut c_void {
    configuration_result((|| {
        let value = ConfigurationReference::from_borrowed_reference(
            value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        value.with_fields_mut(|value| value.screen_layout = field);
        Ok(())
    })())
}

/// Assigns the original assetsSeq field on this same Configuration.
/// # Safety
/// Receiver is the live constructor-issued reference for this field access.
// API: F:android.content.res.Configuration#assetsSeq
#[no_mangle]
pub unsafe extern "C" fn native_configuration_sdk_set_assets_seq(value: *const Reference, field: i32) -> *mut c_void {
    configuration_result((|| {
        let value = ConfigurationReference::from_borrowed_reference(
            value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        value.with_fields_mut(|value| value.assets_seq = field);
        Ok(())
    })())
}

/// Original setMaxBounds coordinates on the Configuration's own WindowConfiguration.
/// # Safety
/// Receiver is live and coordinates points to four readable integers.
// API: F:android.content.res.Configuration#windowConfiguration, M:android.app.WindowConfiguration#setMaxBounds(int,int,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_configuration_sdk_set_window_max_bounds(value: *const Reference,
    coordinates: *const i32) -> *mut c_void {
    configuration_result((|| {
        let value = ConfigurationReference::from_borrowed_reference(
            value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let coordinates = std::slice::from_raw_parts(coordinates, 4);
        value.with_fields_mut(|value| {
            let bounds = &mut value.window.max_bounds;
            bounds.left = coordinates[0]; bounds.top = coordinates[1];
            bounds.right = coordinates[2]; bounds.bottom = coordinates[3];
        });
        Ok(())
    })())
}

/// Original list assignment followed by layout-direction derivation on this receiver.
/// # Safety
/// Receiver and any nonnull LocaleList remain live through this call; null means empty.
// API: M:android.content.res.Configuration#setLocales(android.os.LocaleList)
#[no_mangle]
pub unsafe extern "C" fn native_configuration_sdk_set_locales(value: *const Reference,
    locales: *const c_void) -> *mut c_void {
    configuration_result((|| {
        let value = ConfigurationReference::from_borrowed_reference(
            value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let locales = if locales.is_null() { native_locale_list_client::LocaleList::empty() }
            else { native_locale_list_client::LocaleList::retain_owner(locales) };
        let retired = value.with_fields_mut(|fields| {
            let retired = std::mem::replace(&mut fields.locales, locales.clone());
            fields.locale_list_is_null = false;
            retired
        });
        drop(retired);
        let first = locales.get(0);
        let retired = value.with_fields_mut(|fields| std::mem::replace(&mut fields.locale, first));
        drop(retired);
        set_layout_direction_from_fields(&value).map_err(|error| match error {
            LayoutDirectionFailure::Fields(error) => error,
            LayoutDirectionFailure::Locale(detail) => native_handler_runtime::CallbackFailure::new(
                super::LocaleOperationFailure::LayoutDirection(detail)),
        })
    })())
}
