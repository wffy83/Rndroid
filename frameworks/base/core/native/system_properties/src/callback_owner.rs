// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/SystemProperties.java
// Copyright (C) 2006 The Android Open Source Project

//! SystemProperties.java callback members and android_os_SystemProperties.cpp reporting glue.
//! One process-shared registration list. Rust owners call it directly; the only C callback
//! is the original libutils reporting boundary. No polling or extra thread.
#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;

use crate::native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use native_throwable_print_abi::CallResult;
use native_utf16::EncodeUtf16;
use std::{
    any::Any,
    sync::{Arc, Mutex, Once},
};
/// Original Runnable, with its inherited Object.equals dispatch.
/// # Safety
/// run/equals allow concurrent and reentrant calls and never unwind across native boundaries.
pub unsafe trait ChangeRunnable: Send + Sync + Any {
    /// Original Runnable.run.
    fn run(&self) -> Result<(), CallbackFailure>;
    /// Original Object.equals default; concrete Runnable classes may override it.
    fn equals(&self, other: Option<&dyn ChangeRunnable>) -> Result<bool, CallbackFailure> {
        Ok(other.is_some_and(|other| {
            std::ptr::eq(
                (self as *const Self).cast::<()>(),
                (other as *const dyn ChangeRunnable).cast::<()>(),
            )
        }))
    }
}
/// Independent hold on the original Runnable object.
pub type Runnable = Arc<dyn ChangeRunnable>;
#[cfg(target_os = "android")]
pub use crate::native_system_properties_values_owner::{Handle, SystemProperties};
#[cfg(target_os = "android")]
mod read_sdk_owner;
// Physical elementData is retained across an effectful equals, just as ArrayList.indexOfRange
// captures its original Object[]. A grow publishes a new array; remove/clear change the
// current array. This preserves reentry without holding a Rust data borrow during equals.
/// values / member / original nullable Runnable slots / old-array scan or last reference.
struct Slots {
    values: Mutex<Vec<Option<Runnable>>>,
}
/// data / member / original ArrayList.elementData / growth or process exit.
struct Fields {
    data: Arc<Slots>,
    size: i32,
}
/// monitor / member / sChangeCallbacks monitor / process exit.
/// fields / member / original list and callback ownership / remove or process exit.
struct Callbacks {
    monitor: Monitor,
    fields: Mutex<Fields>,
    native_registration: Once,
}
static CALLBACKS: Mutex<Option<Arc<Callbacks>>> = Mutex::new(None);
fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
fn callbacks() -> Arc<Callbacks> {
    let mut slot = lock(&CALLBACKS);
    slot.get_or_insert_with(|| {
        Arc::new(Callbacks {
            monitor: Monitor::new(),
            fields: Mutex::new(Fields {
                data: Arc::new(Slots {
                    values: Mutex::new(Vec::new()),
                }),
                size: 0,
            }),
            native_registration: Once::new(),
        })
    })
    .clone()
}
extern "C" {
    fn native_system_properties_install_callback();
    fn native_system_properties_report_native();
}
/// Original addChangeCallback, including an unchecked null Runnable and first registration.
pub fn add_change_runnable(callback: Runnable) -> Result<(), CallbackFailure> {
    add_change_callback(Some(callback))
}
/// Original nullable Runnable entry, not a Native success placeholder.
pub fn add_change_callback(callback: Option<Runnable>) -> Result<(), CallbackFailure> {
    let state = callbacks();
    let _monitor = state.monitor.enter();
    let (data, size) = {
        let fields = lock(&state.fields);
        (fields.data.clone(), fields.size)
    };
    if size == 0 {
        state
            .native_registration
            .call_once(|| unsafe { native_system_properties_install_callback() });
    }
    let capacity = lock(&data.values).len();
    if size < 0 {
        return Err(bounds(capacity, size));
    }
    let data = if size as usize == capacity {
        let length = if capacity == 0 {
            10
        } else {
            capacity
                .checked_add((capacity >> 1).max(1))
                .ok_or_else(native_throwable_sdk::out_of_memory_failure)?
        };
        let mut values = Vec::new();
        values
            .try_reserve_exact(length)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        {
            let old = lock(&data.values);
            values.extend(old.iter().cloned());
        }
        values.resize_with(length, || None);
        let next = Arc::new(Slots {
            values: Mutex::new(values),
        });
        let old = {
            let mut fields = lock(&state.fields);
            std::mem::replace(&mut fields.data, next.clone())
        };
        drop(old);
        next
    } else {
        data
    };
    let old = {
        let mut values = lock(&data.values);
        std::mem::replace(&mut values[size as usize], callback)
    };
    lock(&state.fields).size = size.wrapping_add(1);
    drop(old);
    Ok(())
}
fn index_of(
    state: &Callbacks,
    query: Option<&Runnable>,
) -> Result<Option<(usize, Arc<Slots>)>, CallbackFailure> {
    let (data, size) = {
        let fields = lock(&state.fields);
        (fields.data.clone(), fields.size)
    };
    for index in 0..size {
        let selected = {
            let values = lock(&data.values);
            values.get(index as usize).cloned()
        };
        let selected = selected.ok_or_else(|| {
            let length = lock(&data.values).len();
            bounds(length, index)
        })?;
        let equal = match query {
            None => selected.is_none(),
            Some(query) => query.equals(selected.as_deref())?,
        };
        if equal {
            return Ok(Some((index as usize, data)));
        }
    }
    Ok(None)
}
/// Original contains(query) followed by remove(query): two independently reentrant scans.
pub fn remove_change_callback(query: Option<&Runnable>) -> Result<(), CallbackFailure> {
    let state = callbacks();
    let _monitor = state.monitor.enter();
    if index_of(&state, query)?.is_none() {
        return Ok(());
    }
    let Some((index, data)) = index_of(&state, query)? else {
        return Ok(());
    };
    // ArrayList.remove captures es before equals, and passes that same physical array
    // to fastRemove, even if equals has grown/replaced the list's elementData.
    let new_size = lock(&state.fields).size.wrapping_sub(1);
    let length = lock(&data.values).len();
    if new_size > index as i32 && (new_size < 0 || new_size as usize >= length) {
        return Err(bounds(length, new_size));
    }
    let removed = if new_size > index as i32 {
        let mut values = lock(&data.values);
        let old = values[index].take();
        for position in index..new_size as usize {
            values[position] = values[position + 1].take();
        }
        old
    } else {
        None
    };
    // In es[size = newSize] = null the assignment to size precedes the bounds check.
    lock(&state.fields).size = new_size;
    if new_size < 0 || new_size as usize >= length {
        drop(removed);
        return Err(bounds(length, new_size));
    }
    let tail = lock(&data.values)[new_size as usize].take();
    drop((removed, tail));
    Ok(())
}
fn bounds(length: usize, index: i32) -> CallbackFailure {
    native_throwable_sdk::array_index_out_of_bounds_message(Some(
        &format!("length={length}; index={index}").to_utf16_vec(),
    ))
}
/// Original reportSyspropChanged -> existing libutils callback dispatcher.
pub fn report_sysprop_changed() {
    unsafe { native_system_properties_report_native() }
}

fn with_failure_readout<T>(
    failure: &CallbackFailure,
    operation: impl FnOnce(native_throwable_print_abi::BorrowedException) -> T,
) -> T {
    #[cfg(target_os = "android")]
    {
        let readout = unsafe {
            crate::native_handler_runtime_owner::borrowed_failure_exception_readout(
                failure.borrowed_native_handle(),
            )
        };
        operation(readout)
    }
    #[cfg(not(target_os = "android"))]
    {
        // Host's existing SDK reaches the separately-loaded canonical queue owner. Keep its
        // existing failure lease; do not statically link a second host queue/TypeId universe.
        struct HostLease(native_thread_abi::UncaughtFailure);
        impl Drop for HostLease {
            fn drop(&mut self) {
                unsafe {
                    (self.0.error.destroy.expect("existing host failure owner"))(
                        self.0.error.payload,
                    );
                }
            }
        }
        let lease = failure.uncaught().map(HostLease);
        operation(lease.as_ref().map_or(
            native_throwable_print_abi::BorrowedException::UNAVAILABLE,
            |lease| lease.0.readout,
        ))
    }
}
unsafe fn discard_print_failure(result: CallResult) {
    match result {
        CallResult::Format(error) => {
            if !error.payload.is_null() {
                error.destroy.expect("format failure owner")(error.payload);
            }
        }
        CallResult::Print(result) => {
            for error in [
                result.primary.output.failure,
                result.suppressed.output.failure,
            ] {
                if !error.payload.is_null() {
                    error.destroy.expect("print failure owner")(error.payload);
                }
            }
        }
        _ => {}
    }
}

enum DispatchFailure {
    Original(CallbackFailure),
    Log(CallResult),
}
fn call_change_callbacks() -> Result<(), DispatchFailure> {
    let state = callbacks();
    let snapshot = {
        let _monitor = state.monitor.enter();
        let (data, size) = {
            let fields = lock(&state.fields);
            (fields.data.clone(), fields.size)
        };
        if size == 0 {
            return Ok(());
        }
        if size < 0 {
            return Err(DispatchFailure::Original(
                native_throwable_sdk::negative_array_size_message(Some(
                    &size.to_string().to_utf16_vec(),
                )),
            ));
        }
        let mut snapshot = Vec::new();
        if snapshot.try_reserve_exact(size as usize).is_err() {
            // Original ArrayList copy constructor throws before clearCallingIdentity.
            return Err(DispatchFailure::Original(
                native_throwable_sdk::out_of_memory_failure(),
            ));
        }
        snapshot.extend(lock(&data.values)[..size as usize].iter().cloned());
        snapshot
    };
    let _identity = native_binder_process::BinderCallingIdentity::clear();
    // ArrayList callbacks keeps every selected Runnable through the whole dispatch,
    // even if a callback unregisters itself. Borrowing also leaves snapshot's drop
    // after the identity guard on success and on an early logging failure.
    for callback in &snapshot {
        let failure = match callback {
            Some(callback) => callback.run().err(),
            None => Some(native_throwable_sdk::null_pointer_failure()),
        };
        let Some(failure) = failure else { continue };
        with_failure_readout(&failure, |readout| unsafe {
            // The failure and its original readout remain live for the entire
            // synchronous logging call; no borrowed exception escapes.
            crate::native_log_output::write_exception_utf16(
                crate::native_log_output::MAIN,
                6,
                &"SystemProperties".to_utf16_vec(),
                &"Exception in SystemProperties change callback".to_utf16_vec(),
                readout,
            )
        })
        .map_err(DispatchFailure::Log)?;
    }
    Ok(())
}
/// Report on the actual native caller, preserving the original secondary error/log
/// boundary. Binder identity is restored before this catch; no Java attachment gate exists.
/// # Safety
/// Called synchronously by libutils on the reporting thread.
// ABI-INTEROP: do_report_sysprop_change
#[no_mangle]
pub unsafe extern "C" fn native_system_properties_call_callbacks() {
    if let Err(error) = call_change_callbacks() {
        match error {
            DispatchFailure::Original(failure) => drop(failure),
            DispatchFailure::Log(error) => discard_print_failure(error),
        };
        crate::native_log_output::error_record(
            crate::native_log_output::MAIN,
            "SysPropJNI",
            "Exception pending after sysprop_change!",
        );
    }
}
