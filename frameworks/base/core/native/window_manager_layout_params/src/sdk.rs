// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SDK projections of the same LayoutParams allocation used by Window/ViewRoot.
use super::{WindowAttributes, WindowAttributesReference};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::{Arc, atomic::Ordering::Relaxed}};

pub(super) unsafe fn original(value: *const Reference) -> Result<WindowAttributesReference, CallbackFailure> {
    value.as_ref().and_then(|value| WindowAttributesReference::from_borrowed_reference(value))
        .ok_or_else(|| native_throwable_sdk::illegal_argument_message(Some(
            &"Params must be WindowManager.LayoutParams".encode_utf16().collect::<Vec<_>>())))
}
pub(super) fn complete(result: Result<(), CallbackFailure>) -> *mut c_void {
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original five-argument constructor on the actual Frame class.
/// # Safety
/// output is writable and uninitialized through RETURN.
// API: C:android.view.WindowManager.LayoutParams#<init>(int,int,int,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_window_attrs_sdk_new(width: i32, height: i32, window_type: i32,
    flags: i32, format: i32, output: *mut Reference) -> *mut c_void {
    let value = Arc::new(WindowAttributes::default());
    value.width.store(width, Relaxed); value.height.store(height, Relaxed);
    value.window_type.store(window_type, Relaxed); value.flags.store(flags, Relaxed);
    value.format.store(format, Relaxed);
    output.write(WindowAttributesReference::from_attributes(value).as_reference());
    std::ptr::null_mut()
}

/// Reads/writes original class fields, without requesting a relayout.
/// # Safety
/// value is its live API reference; input_output is writable for the call.
// API: F:android.view.ViewGroup.LayoutParams#width, F:android.view.ViewGroup.LayoutParams#height, F:android.view.WindowManager.LayoutParams#type, F:android.view.WindowManager.LayoutParams#flags, F:android.view.WindowManager.LayoutParams#privateFlags, F:android.view.WindowManager.LayoutParams#format, F:android.view.WindowManager.LayoutParams#gravity, F:android.view.WindowManager.LayoutParams#layoutInDisplayCutoutMode, M:android.view.WindowManager.LayoutParams#setFitInsetsTypes(int), M:android.view.WindowManager.LayoutParams#setFitInsetsSides(int), F:android.view.WindowManager.LayoutParams#softInputMode, F:android.view.WindowManager.LayoutParams#screenOrientation, F:android.view.WindowManager.LayoutParams#windowAnimations, F:android.view.WindowManager.LayoutParams#inputFeatures, F:android.view.InsetsFlags#behavior, F:android.view.WindowManager.LayoutParams#y
#[no_mangle]
pub unsafe extern "C" fn native_window_attrs_sdk_int(value: *const Reference, field: i32,
    write: bool, input_output: *mut i32) -> *mut c_void {
    complete((|| {
        let owner = original(value)?; let value = owner.attributes();
        let field = match field {
            0 => &value.width, 1 => &value.height, 2 => &value.window_type,
            3 => &value.flags, 4 => &value.private_flags, 5 => &value.format,
            6 => &value.gravity, 7 => &value.layout_in_display_cutout_mode,
            8 => &value.fit_insets_types, 9 => &value.fit_insets_sides,
            10 => &value.soft_input_mode, 11 => &value.screen_orientation,
            12 => &value.window_animations, 13 => &value.input_features,
            14 => &value.insets_flags.behavior,
            15 => &value.y,
            _ => return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"Unknown LayoutParams field".encode_utf16().collect::<Vec<_>>()))),
        };
        if write { field.store(input_output.read(), Relaxed); }
        else { input_output.write(field.load(Relaxed)); }
        Ok(())
    })())
}

/// Writes the original power-policy timeout field on the live LayoutParams.
/// # Safety
/// The reference is the actual Framework LayoutParams holder.
// API: F:android.view.WindowManager.LayoutParams#userActivityTimeout
#[no_mangle]
pub unsafe extern "C" fn native_window_attrs_sdk_set_user_activity_timeout(value: *const Reference,
    timeout: i64) -> *mut c_void {
    complete(original(value).map(|owner| owner.attributes().user_activity_timeout.store(timeout, Relaxed)))
}

/// Writes the original screen brightness field on the live LayoutParams.
/// # Safety
/// The reference is the actual Framework LayoutParams holder.
// API: F:android.view.WindowManager.LayoutParams#screenBrightness
#[no_mangle]
pub unsafe extern "C" fn native_window_attrs_sdk_set_screen_brightness(value: *const Reference,
    brightness: f32) -> *mut c_void {
    complete(original(value).map(|owner| {
        *owner.attributes().screen_brightness.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = brightness;
    }))
}

/// Writes both original display refresh-rate preference fields.
/// # Safety
/// LayoutParams mutation is serialized on the original window owner.
// API: F:android.view.WindowManager.LayoutParams#preferredMinDisplayRefreshRate, F:android.view.WindowManager.LayoutParams#preferredMaxDisplayRefreshRate
#[no_mangle]
pub unsafe extern "C" fn native_window_attrs_sdk_set_preferred_refresh_rates(value: *const Reference,
    min: f32, max: f32) -> *mut c_void {
    complete(original(value).map(|owner| {
        let attrs = owner.attributes();
        *attrs.preferred_max_display_refresh_rate.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = max;
        *attrs.preferred_min_display_refresh_rate.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = min;
    }))
}

/// Original complete copyFrom; all non-UI-field behavior stays with this owner.
/// # Safety
/// Both references are live and their original owner serializes mutation.
// API: M:android.view.WindowManager.LayoutParams#copyFrom(android.view.WindowManager.LayoutParams)
#[no_mangle]
pub unsafe extern "C" fn native_window_attrs_sdk_copy(value: *const Reference, other: *const Reference,
    output: *mut i32) -> *mut c_void {
    complete((|| { let value = original(value)?; let other = original(other)?;
        output.write(value.attributes().copy_from(other.attributes())?); Ok(()) })())
}

/// Original nullable token, retaining only the same mature Binder.
/// # Safety
/// input is a borrowed AIBinder; a returned nonnull Binder transfers one strong ref.
// API: F:android.view.WindowManager.LayoutParams#token
#[no_mangle]
pub unsafe extern "C" fn native_window_attrs_sdk_token(value: *const Reference, write: bool,
    input: *mut c_void, output: *mut *mut c_void) -> *mut c_void {
    extern "C" { fn AIBinder_incStrong(value: *mut binder::unstable_api::AIBinder); }
    complete((|| {
        let value = original(value)?;
        if write {
            if !input.is_null() { AIBinder_incStrong(input.cast()); }
            let token = binder::unstable_api::new_spibinder(input.cast());
            let retired = std::mem::replace(&mut *value.attributes().token.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner), token);
            drop(retired);
        } else {
            let token = value.attributes().token.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            let raw: *mut c_void = token.as_ref().map_or(std::ptr::null_mut(), |value| value.as_raw().cast());
            if !raw.is_null() { AIBinder_incStrong(raw.cast()); }
            output.write(raw);
        }
        Ok(())
    })())
}

/// Plain-string title/package used by actual system-bar window producers.
/// # Safety
/// input is readable for length units when present; mutation stays on its owner.
// API: M:android.view.WindowManager.LayoutParams#setTitle(CharSequence), F:android.view.WindowManager.LayoutParams#packageName
#[no_mangle]
pub unsafe extern "C" fn native_window_attrs_sdk_text(value: *const Reference, package: bool,
    input: *const u16, length: usize, present: bool) -> *mut c_void {
    complete((|| {
        let value = original(value)?;
        let incoming = if present || !package {
            let mut text = Vec::new();
            if present && length != 0 {
                text.try_reserve_exact(length).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                text.extend_from_slice(std::slice::from_raw_parts(input, length));
            }
            Some(Arc::from(text))
        } else { None };
        let field = if package { &value.attributes().package_name } else { &value.attributes().title };
        let retired = std::mem::replace(&mut *field.lock().unwrap_or_else(std::sync::PoisonError::into_inner), incoming);
        drop(retired); Ok(())
    })())
}

// API: F:android.view.WindowManager.LayoutParams#accessibilityTitle
#[no_mangle]
pub unsafe extern "C" fn native_window_attrs_sdk_accessibility_title(value: *const Reference,
    text: *const u16, length: usize) -> *mut c_void {
    complete((|| {
        let value = original(value)?;
        let text = if text.is_null() { None } else {
            let mut units = Vec::new();
            units.try_reserve_exact(length).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            units.extend_from_slice(std::slice::from_raw_parts(text, length));
            Some(units)
        };
        let mut field = value.attributes().accessibility_title.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *field = text;
        Ok(())
    })())
}

/// Transfers the actual rotation variants, validating original leaf constraints
/// before ownership changes so a rejected recursive array cannot retain a cycle.
/// # Safety
/// The original main owner serializes graph changes. All input slots and their
/// issuer references stay borrowed through RETURN; arrays are nullable.
// API: F:android.view.WindowManager.LayoutParams#paramsForRotation
#[no_mangle]
pub unsafe extern "C" fn native_window_attrs_sdk_rotations(value: *const Reference,
    input: *const *const Reference, length: usize, present: bool) -> *mut c_void {
    complete((|| {
        let value = original(value)?;
        let incoming = if present {
            let mut variants = Vec::new();
            variants.try_reserve_exact(length).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            for index in 0..length {
                let pointer = input.add(index).read();
                if pointer.is_null() { variants.push(None); continue; }
                let variant = original(pointer)?;
                if value.same_instance(&variant) || variant.attributes().params_for_rotation.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).is_some() {
                    return Err(native_throwable_sdk::illegal_argument_message(Some(
                        &"Params cannot contain params recursively.".encode_utf16().collect::<Vec<_>>())));
                }
                variants.push(Some(variant));
            }
            Some(Arc::new(variants))
        } else { None };
        let retired = std::mem::replace(&mut *value.attributes().params_for_rotation.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), incoming);
        drop(retired); Ok(())
    })())
}

/// Original rotation selection, retaining the selected original object.
/// # Safety
/// value is live and output is uninitialized writable storage.
// API: M:android.view.WindowManager.LayoutParams#forRotation(int)
#[no_mangle]
pub unsafe extern "C" fn native_window_attrs_sdk_for_rotation(value: *const Reference, rotation: i32,
    output: *mut Reference) -> *mut c_void {
    complete((|| { output.write(original(value)?.for_rotation(rotation)?.as_reference()); Ok(()) })())
}
