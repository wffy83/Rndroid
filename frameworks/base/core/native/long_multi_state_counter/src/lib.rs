// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/os/LongMultiStateCounter.java
// Copyright (C) 2021 The Android Open Source Project

//! Complete core/java/com/android/internal/os/LongMultiStateCounter.java and paired JNI.
//! The original libbattery MultiStateCounter owns the algorithm, state and signed counts.
//! The original positive i32 constructor and uint16_t native narrowing are retained, including
//! safe zero-state Parcel values. Invalid native state assignment and zero-state timed updates
//! are rejected before they can leave metadata that makes later operations index absent storage.
//! Safe zero-state inspection, Parcel, enable toggles and disabled addCount remain available;
//! valid narrowed indices keep their original behavior.
//!
//! Zero-dimension memory-safety boundary (not a general lifetime/semantic exemption): the
//! original Parcel constructor accepts zero. Its disabled update/increment can temporarily
//! succeed and initialize private timestamps, after which enable -> disable can index State[0]
//! in an empty allocation. Native returns typed IllegalArgumentException before every zero-state
//! update/increment, including that safe prefix; enabled addCount and invalid narrowed state
//! assignment are likewise rejected before absent-storage access or latent invalid state.
//! Zero-state Parcel/from_counts, reads/total/counts, reset, text, writes, enable toggles and
//! disabled addCount remain available. EnergyConsumerStats' empty-state-name summary restore
//! therefore still round-trips. No legitimate zero-state timing consumer exists; ordinary
//! BatteryStats/EnergyConsumerStats five/eight-state counters retain their complete algorithm.
//! All calls retain the same native allocation until return; final legal holder releases once.

use binder::unstable_api::AsNative;
use native_handler_runtime::CallbackFailure;
use crate::native_parcel_owner::parcel::Parcel;
use std::{ffi::c_void, ptr::NonNull, sync::Mutex};

fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|e| e.into_inner())
}
fn argument(message: &str) -> CallbackFailure {
    native_throwable_sdk::illegal_argument_message(Some(
        &message.encode_utf16().collect::<Vec<_>>(),
    ))
}
// The enable flag mirrors the original native flag under the same mutex, solely to preserve
// addCount's disabled no-op before checking nonexistent storage on a zero-state counter.
struct Native(NonNull<c_void>, bool);
// Original native counters have no thread affinity. All access borrows this same allocation
// under its short mutex; BatteryStats/EnergyConsumerStats retain their original authority lock.
unsafe impl Send for Native {}
impl Drop for Native {
    fn drop(&mut self) {
        unsafe { native_long_counter_delete(self.0.as_ptr()) }
    }
}
/// native / member / the original C++ counter, never copied / final legal Rust holder, once.
/// NativeAllocationRegistry's delayed GC delete becomes RAII; update/reset/Parcel borrow the
/// same object until the call completes. No registry, Java class or finalizer remains.
/// Parcel is only borrowed during read/write and is never retained by the counter.
pub struct LongMultiStateCounter {
    native: Mutex<Native>,
    states: i32,
}
impl LongMultiStateCounter {
    /// Original positive i32 state count, narrowed to uint16_t only at the C++ boundary.
    pub fn new(state_count: i32) -> Result<Self, CallbackFailure> {
        if state_count <= 0 {
            return Err(argument("stateCount must be greater than 0"));
        }
        Self::owned(
            unsafe { native_long_counter_new(state_count as u16) },
            state_count,
        )
    }
    fn owned(pointer: *mut c_void, states: i32) -> Result<Self, CallbackFailure> {
        Ok(Self {
            native: Mutex::new(Native(
                NonNull::new(pointer).ok_or_else(native_throwable_sdk::out_of_memory_failure)?,
                true,
            )),
            states,
        })
    }
    /// Original final mStateCount, including after the Parcel constructor.
    pub fn get_state_count(&self) -> i32 {
        self.states
    }
    /// Toggle accumulation at the supplied clock without changing the sample rules.
    /// Zero-state counters remain safe: guarded update/setState cannot initialize their
    /// lastUpdateTimestamp, so the native setEnabled path cannot index their absent State[].
    pub fn set_enabled(&self, enabled: bool, timestamp_ms: i64) {
        let mut native = lock(&self.native);
        unsafe { native_long_counter_enabled(native.0.as_ptr(), enabled, timestamp_ms) };
        native.1 = enabled;
    }
    fn check_state(&self, state: i32, high: i32) -> Result<(), CallbackFailure> {
        if state < 0 || state >= self.states {
            return Err(argument(&format!(
                "State: {state}, outside the range: [0-{high}]"
            )));
        }
        Ok(())
    }
    fn native_state_count(&self) -> u16 {
        self.states as u16
    }
    fn check_native_state(&self, state: i32) -> Result<(), CallbackFailure> {
        if state as u16 >= self.native_state_count() {
            return Err(argument(&format!(
                "State: {state}, outside native state storage"
            )));
        }
        Ok(())
    }
    fn check_current_storage(&self) -> Result<(), CallbackFailure> {
        self.check_native_state(0)
    }
    /// Validate the Java setState range before the original timed transition.
    pub fn set_state(&self, state: i32, timestamp_ms: i64) -> Result<(), CallbackFailure> {
        self.check_state(state, self.states - 1)?;
        // JNI narrows the Java int to state_t. Reject only an invalid narrowed index: the
        // old native setter could retain it until a later update accessed outside State[].
        self.check_native_state(state)?;
        unsafe {
            native_long_counter_state(lock(&self.native).0.as_ptr(), state as u16, timestamp_ms)
        };
        Ok(())
    }
    /// Distribute the cumulative sample delta using the original native algorithm.
    /// Zero-state timed updates are rejected before they can initialize native timestamps:
    /// even a disabled update can otherwise make a later enable/disable access absent State[].
    /// This deliberately rejects that safe prefix, rather than shadowing the C++ time machine.
    pub fn update_value(&self, value: i64, timestamp_ms: i64) -> Result<i64, CallbackFailure> {
        self.check_current_storage()?;
        Ok(unsafe {
            native_long_counter_update(lock(&self.native).0.as_ptr(), value, timestamp_ms)
        })
    }
    /// Increment the tracked value before distributing its delta.
    pub fn increment_value(&self, count: i64, timestamp_ms: i64) -> Result<(), CallbackFailure> {
        self.check_current_storage()?;
        unsafe {
            native_long_counter_increment(lock(&self.native).0.as_ptr(), count, timestamp_ms)
        };
        Ok(())
    }
    /// Add directly to the enabled current state without changing the tracked value or time.
    pub fn add_count(&self, count: i64) -> Result<(), CallbackFailure> {
        let native = lock(&self.native);
        if !native.1 {
            return Ok(());
        }
        self.check_current_storage()?;
        unsafe { native_long_counter_add(native.0.as_ptr(), count) };
        Ok(())
    }
    /// Clear counts and timestamps, retaining the current state and enabled flag.
    pub fn reset(&self) {
        unsafe { native_long_counter_reset(lock(&self.native).0.as_ptr()) }
    }
    /// Validate the Java getCount range; its error intentionally prints mStateCount.
    pub fn get_count(&self, state: i32) -> Result<i64, CallbackFailure> {
        self.check_state(state, self.states)?;
        self.check_native_state(state)?;
        Ok(unsafe { native_long_counter_count(lock(&self.native).0.as_ptr(), state as u16) })
    }
    /// Sum with Java long wrapping arithmetic.
    pub fn get_total_count(&self) -> Result<i64, CallbackFailure> {
        if self.states > i32::from(self.native_state_count()) {
            // The original logical loop would eventually index beyond native storage.
            return Err(argument("Logical state count exceeds native state storage"));
        }
        let native = lock(&self.native);
        Ok((0..self.states).fold(0i64, |total, state| {
            total
                .wrapping_add(unsafe { native_long_counter_count(native.0.as_ptr(), state as u16) })
        }))
    }
    /// Concrete primitive facet for the existing EnergyConsumerStats/BatteryStats Parcel codecs.
    /// This copies only the original counts; it never copies the native counter or its timing.
    pub fn counts(&self) -> Result<Vec<i64>, CallbackFailure> {
        let mut counts = Vec::new();
        counts
            .try_reserve_exact(self.native_state_count() as usize)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        let native = lock(&self.native);
        for state in 0..self.native_state_count() {
            counts.push(unsafe { native_long_counter_count(native.0.as_ptr(), state) });
        }
        Ok(counts)
    }
    /// Restore the same original native setValue sequence for existing primitive Parcel codecs.
    /// Timing and current value remain at the original Parcel constructor's initial state.
    pub fn from_counts(counts: &[i64]) -> Result<Self, CallbackFailure> {
        if counts.len() > u16::MAX as usize {
            return Err(parcel_error(true));
        }
        let counter = Self::owned(
            unsafe { native_long_counter_new(counts.len() as u16) },
            counts.len() as i32,
        )?;
        {
            let native = lock(&counter.native);
            for (state, count) in counts.iter().enumerate() {
                unsafe { native_long_counter_restore(native.0.as_ptr(), state as u16, *count) };
            }
        }
        Ok(counter)
    }
    /// Original native diagnostic text, consisting only of ASCII state/count/time integers.
    pub fn to_string(&self) -> Result<String, CallbackFailure> {
        struct Output {
            text: String,
            failure: Option<CallbackFailure>,
        }
        // ABI-INTEROP: native_toString
        unsafe extern "C" fn receive(context: *mut c_void, bytes: *const u8, count: usize) {
            let output = &mut *context.cast::<Output>();
            if output.text.try_reserve_exact(count).is_err() {
                output.failure = Some(native_throwable_sdk::out_of_memory_failure());
                return;
            }
            output
                .text
                .push_str(std::str::from_utf8_unchecked(std::slice::from_raw_parts(
                    bytes, count,
                )));
        }
        let mut output = Output {
            text: String::new(),
            failure: None,
        };
        unsafe {
            native_long_counter_string(
                lock(&self.native).0.as_ptr(),
                (&mut output as *mut Output).cast(),
                receive,
            )
        };
        match output.failure {
            Some(error) => Err(error),
            None => Ok(output.text),
        }
    }
    /// Original NDK Parcel state-count/long-count body and first-failed-write prefix.
    pub fn write_to_parcel(
        &self,
        destination: &mut Parcel<'_>,
        _flags: i32,
    ) -> Result<(), CallbackFailure> {
        let native = lock(&self.native);
        let status = destination.with_borrowed(|p| unsafe {
            native_long_counter_write(native.0.as_ptr(), p.as_native_mut().cast())
        });
        if status == 0 {
            Ok(())
        } else {
            Err(parcel_error(false))
        }
    }
    /// No Binder objects or file descriptors.
    pub fn describe_contents(&self) -> i32 {
        0
    }
}
fn parcel_error(read: bool) -> CallbackFailure {
    native_throwable_sdk::runtime_exception_message(Some(
        &format!(
            "Could not {} LongMultiStateCounter {} Parcel",
            if read { "read" } else { "write" },
            if read { "from" } else { "to" }
        )
        .encode_utf16()
        .collect::<Vec<_>>(),
    ))
}
/// Concrete original Parcelable.Creator, without class metadata or reflection.
pub struct Creator {
    _identity: u8,
}
/// The original process-lifetime CREATOR instance.
pub static CREATOR: Creator = Creator { _identity: 0 };
impl Creator {
    /// Read the original body; C++ owns partial construction and deletes it on any failed read.
    pub fn create_from_parcel(
        &self,
        source: &mut Parcel<'_>,
    ) -> Result<LongMultiStateCounter, CallbackFailure> {
        let (mut states, mut status) = (0, 0);
        let pointer = source.with_borrowed(|p| unsafe {
            native_long_counter_read(p.as_native().cast(), &mut states, &mut status)
        });
        if status != 0 {
            return Err(parcel_error(true));
        }
        LongMultiStateCounter::owned(pointer, states)
    }
    /// Original nullable array, with no element construction.
    pub fn new_array(
        &self,
        size: i32,
    ) -> Result<Vec<Option<LongMultiStateCounter>>, CallbackFailure> {
        if size < 0 {
            return Err(native_throwable_sdk::negative_array_size_message(Some(
                &size.to_string().encode_utf16().collect::<Vec<_>>(),
            )));
        }
        let mut array = Vec::new();
        array
            .try_reserve_exact(size as usize)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        array.resize_with(size as usize, || None);
        Ok(array)
    }
}
impl<'a> crate::native_parcel_owner::parcelable::Parcelable<Parcel<'a>> for LongMultiStateCounter {
    type Error = CallbackFailure;
    fn describe_contents(&self) -> Result<i32, Self::Error> {
        Ok(self.describe_contents())
    }
    fn write_to_parcel(&self, destination: &mut Parcel<'a>, flags: i32) -> Result<(), Self::Error> {
        self.write_to_parcel(destination, flags)
    }
}
impl<'a> crate::native_parcel_owner::parcelable::Creator<Parcel<'a>> for Creator {
    type Value = LongMultiStateCounter;
    type Array = Vec<Option<LongMultiStateCounter>>;
    type Error = CallbackFailure;
    fn create_from_parcel(&self, source: &mut Parcel<'a>) -> Result<Self::Value, Self::Error> {
        self.create_from_parcel(source)
    }
    fn new_array(&self, size: i32) -> Result<Self::Array, Self::Error> {
        self.new_array(size)
    }
}
extern "C" {
    fn native_long_counter_new(states: u16) -> *mut c_void;
    fn native_long_counter_delete(pointer: *mut c_void);
    fn native_long_counter_enabled(pointer: *mut c_void, enabled: bool, time: i64);
    fn native_long_counter_state(pointer: *mut c_void, state: u16, time: i64);
    fn native_long_counter_update(pointer: *mut c_void, value: i64, time: i64) -> i64;
    fn native_long_counter_increment(pointer: *mut c_void, count: i64, time: i64);
    fn native_long_counter_add(pointer: *mut c_void, count: i64);
    fn native_long_counter_reset(pointer: *mut c_void);
    fn native_long_counter_count(pointer: *mut c_void, state: u16) -> i64;
    fn native_long_counter_restore(pointer: *mut c_void, state: u16, count: i64);
    fn native_long_counter_string(
        pointer: *mut c_void,
        context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u8, usize),
    );
    fn native_long_counter_write(pointer: *mut c_void, parcel: *mut c_void) -> i32;
    fn native_long_counter_read(
        parcel: *const c_void,
        states: *mut i32,
        status: *mut i32,
    ) -> *mut c_void;
}
