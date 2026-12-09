// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/StateSet.java
//   Copyright (C) 2007 The Android Open Source Project

//! StateSet's seven original public API entries. All arrays and class cache
//! stay in this Framework owner; the SDK carries only primitive-array loans.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
use crate::native_state_set::state_set::{self, DrawableState, DrawableStateArray, GetError};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use crate::native_state_set_sdk::StateArray;
use std::{ffi::c_void, sync::Arc};
fn units(value: &str) -> Vec<u16> {
    value.encode_utf16().collect()
}
fn failure(error: GetError) -> CallbackFailure {
    match error {
        GetError::StyleableLength => {
            native_throwable_sdk::illegal_state_message(Some(&units(&error.to_string())))
        }
        GetError::InvalidMask => {
            native_throwable_sdk::illegal_argument_message(Some(&units(&error.to_string())))
        }
        GetError::NegativeMask(_) => native_throwable_sdk::array_index_out_of_bounds_message(Some(
            &units(&error.to_string()),
        )),
        GetError::Allocation => native_throwable_sdk::out_of_memory_failure(),
    }
}
fn result(value: Result<(), CallbackFailure>) -> *mut c_void {
    value
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
fn initialize() -> Result<(), CallbackFailure> {
    state_set::initialize().map_err(failure)
}
fn bounds(index: i32, length: usize) -> CallbackFailure {
    native_throwable_sdk::array_index_out_of_bounds_message(Some(&units(&format!(
        "length={length}; index={index}"
    ))))
}
// API: F:android.util.StateSet#WILD_CARD
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<DrawableStateArray>());
}
// API: F:android.util.StateSet#WILD_CARD
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<DrawableStateArray>()));
}
// API: M:android.util.StateSet#trimStateSet(int[],int)
unsafe extern "C" fn read(data: *const c_void, at: i32, output: *mut i32) -> *mut c_void {
    let array = &*data.cast::<DrawableStateArray>();
    let value = {
        let values = array
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if at >= 0 && (at as usize) < values.len() {
            Ok(values[at as usize] as i32)
        } else {
            Err(values.len())
        }
    };
    match value {
        Ok(value) => {
            output.write(value);
            std::ptr::null_mut()
        }
        Err(length) => bounds(at, length).into_owned_handle(),
    }
}
// API: M:android.util.StateSet#trimStateSet(int[],int)
unsafe extern "C" fn write(data: *const c_void, at: i32, value: i32) -> *mut c_void {
    let array = &*data.cast::<DrawableStateArray>();
    let outcome = {
        let mut values = array
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if at >= 0 && (at as usize) < values.len() {
            values[at as usize] = value as u32;
            Ok(())
        } else {
            Err(values.len())
        }
    };
    match outcome {
        Ok(()) => std::ptr::null_mut(),
        Err(length) => bounds(at, length).into_owned_handle(),
    }
}
// API: M:java.lang.Object#hashCode()
unsafe extern "C" fn hash(data: *const c_void) -> i32 {
    native_core_oj::native_java_lang_object::identity_hash_code(
        (*data.cast::<DrawableStateArray>()).hash_slot(),
    )
}
/// Same actual View/StateSet array and hash slot, with an independent external hold.
pub fn array_reference(array: DrawableState) -> StateArray {
    let length = array
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .len();
    // All callbacks address the exact Arc allocation transferred here; its
    // private fixed cells and lazy Core hash slot survive every descriptor alias.
    unsafe {
        StateArray::from_parts(
            Reference::from_raw_parts(
                Arc::into_raw(array).cast(),
                retain,
                release,
            ),
            length,
            read,
            write,
            hash,
        )
    }
}
unsafe fn nonnull<'a>(array: *const StateArray) -> Result<&'a StateArray, CallbackFailure> {
    array
        .as_ref()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)
}
fn wildcard(array: &StateArray) -> Result<bool, CallbackFailure> {
    Ok(array.len() == 0 || array.get(0)? == 0)
}
// API: F:android.util.StateSet#WILD_CARD
/// Original StateSet API entry; pointers are synchronous same-version SDK loans.
/// # Safety
/// Inputs and successful output storage remain valid through this call.
#[no_mangle]
pub unsafe extern "C" fn native_state_set_sdk_wild_card(output: *mut StateArray) -> *mut c_void {
    result((|| {
        output.write(array_reference(
            state_set::class_wildcard().map_err(failure)?,
        ));
        Ok(())
    })())
}
// API: F:android.util.StateSet#NOTHING
/// Original StateSet API entry; pointers are synchronous same-version SDK loans.
/// # Safety
/// Inputs and successful output storage remain valid through this call.
#[no_mangle]
pub unsafe extern "C" fn native_state_set_sdk_nothing(output: *mut StateArray) -> *mut c_void {
    result((|| {
        output.write(array_reference(
            state_set::class_nothing().map_err(failure)?,
        ));
        Ok(())
    })())
}
// API: M:android.util.StateSet#isWildCard(int[])
/// Original StateSet API entry; pointers are synchronous same-version SDK loans.
/// # Safety
/// Inputs and successful output storage remain valid through this call.
#[no_mangle]
pub unsafe extern "C" fn native_state_set_sdk_is_wild_card(
    array: *const StateArray,
    output: *mut bool,
) -> *mut c_void {
    result((|| {
        initialize()?;
        output.write(wildcard(nonnull(array)?)?);
        Ok(())
    })())
}
// API: M:android.util.StateSet#stateSetMatches(int[],int[])
/// Original StateSet API entry; pointers are synchronous same-version SDK loans.
/// # Safety
/// Inputs and successful output storage remain valid through this call.
#[no_mangle]
pub unsafe extern "C" fn native_state_set_sdk_matches_array(
    spec: *const StateArray,
    state: *const StateArray,
    output: *mut bool,
) -> *mut c_void {
    result((|| {
        initialize()?;
        let yes = if let Some(state) = state.as_ref() {
            let spec = nonnull(spec)?;
            state_set::matches_read(
                spec.len(),
                |i| spec.get(i as i32),
                state.len(),
                |i| state.get(i as i32),
            )?
        } else {
            match spec.as_ref() {
                None => true,
                Some(spec) => wildcard(spec)?,
            }
        };
        output.write(yes);
        Ok(())
    })())
}
// API: M:android.util.StateSet#stateSetMatches(int[],int)
/// Original StateSet API entry; pointers are synchronous same-version SDK loans.
/// # Safety
/// Inputs and successful output storage remain valid through this call.
#[no_mangle]
pub unsafe extern "C" fn native_state_set_sdk_matches_state(
    spec: *const StateArray,
    state: i32,
    output: *mut bool,
) -> *mut c_void {
    result((|| {
        initialize()?;
        let spec = nonnull(spec)?;
        output.write(state_set::matches_one_read(
            spec.len(),
            |i| spec.get(i as i32),
            state,
        )?);
        Ok(())
    })())
}
// API: M:android.util.StateSet#trimStateSet(int[],int)
/// Original StateSet API entry; pointers are synchronous same-version SDK loans.
/// # Safety
/// Inputs and successful output storage remain valid through this call.
#[no_mangle]
pub unsafe extern "C" fn native_state_set_sdk_trim(
    array: *const StateArray,
    size: i32,
    output: *mut StateArray,
) -> *mut c_void {
    result((|| {
        initialize()?;
        let source = nonnull(array)?;
        if source.len() as i32 == size {
            output.write(source.clone());
            return Ok(());
        }
        if size < 0 {
            return Err(native_throwable_sdk::negative_array_size_message(Some(
                &units(&size.to_string()),
            )));
        }
        // Original destination allocation precedes arraycopy's source range check.
        let mut values = Vec::new();
        values
            .try_reserve_exact(size as usize)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        values.resize(size as usize, 0);
        let destination = state_set::new_drawable_state(values);
        if size as usize > source.len() {
            return Err(native_throwable_sdk::array_index_out_of_bounds_message(
                Some(&units(&format!(
                    "src.length={} srcPos=0 dst.length={size} dstPos=0 length={size}",
                    source.len()
                ))),
            ));
        }
        for i in 0..size {
            let value = source.get(i)?;
            destination
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)[i as usize] = value as u32;
        }
        output.write(array_reference(destination));
        Ok(())
    })())
}
fn builder_failure(error: native_core_oj::native_string_builder::Error) -> CallbackFailure {
    use native_core_oj::native_string_builder::Error;
    match error {
        Error::Allocation(message) => {
            native_throwable_sdk::out_of_memory_message(message.as_deref().map(units).as_deref())
        }
        Error::StringBounds(message) => {
            native_throwable_sdk::string_index_out_of_bounds_message(Some(&units(&message)))
        }
        Error::Bounds(message) => {
            native_throwable_sdk::index_out_of_bounds_message(Some(&units(&message)))
        }
        Error::NegativeSize(size) => {
            native_throwable_sdk::negative_array_size_message(Some(&units(&size.to_string())))
        }
        Error::ArrayBounds { length, index } => {
            native_throwable_sdk::array_index_out_of_bounds_message(Some(&units(&format!(
                "length={length}; index={index}"
            ))))
        }
    }
}
// API: M:android.util.StateSet#dump(int[])
/// Original StateSet API entry; pointers are synchronous same-version SDK loans.
/// # Safety
/// Inputs and successful output storage remain valid through this call.
#[no_mangle]
pub unsafe extern "C" fn native_state_set_sdk_dump(
    array: *const StateArray,
    context: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> *mut c_void,
) -> *mut c_void {
    result((|| {
        initialize()?;
        let builder =
            native_core_oj::native_string_builder::StringBuilder::new().map_err(builder_failure)?;
        let array = nonnull(array)?;
        let count = array.len();
        for i in 0..count {
            if let Some(letter) = state_set::dump_letter(array.get(i as i32)?) {
                builder
                    .append_utf16(Some(&[letter, 32]))
                    .map_err(builder_failure)?;
            }
        }
        let text = builder.string_value().map_err(builder_failure)?;
        let failure = receive(context, text.as_ptr(), text.len());
        if failure.is_null() {
            Ok(())
        } else {
            Err(CallbackFailure::from_owned_handle(failure))
        }
    })())
}
