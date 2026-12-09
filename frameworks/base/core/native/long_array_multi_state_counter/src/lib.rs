// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/os/LongArrayMultiStateCounter.java
// Copyright (C) 2021 The Android Open Source Project

//! Complete com.android.internal.os.LongArrayMultiStateCounter.java and its JNI boundary.
//! Original libbattery owns every timestamp, state transition and unsigned arithmetic operation.
//! Malformed native dimensions are checked at this boundary: the old JNI could truncate a
//! state count, index outside State[], or overrun a long[] after a mismatched native vector
//! assignment. These are memory-safety checks, not a lifetime/semantic exemption. Valid Android
//! consumers keep matching dimensions; corrupt Parcel input retains the original read failure.
//! The original uint8_t narrowing in setValues/combineValues remains observable and is retained.
use binder::unstable_api::AsNative;
use native_handler_runtime::CallbackFailure;
use crate::native_parcel_owner::parcel::Parcel;
use std::{ffi::c_void, fmt::Write, ptr::NonNull, sync::Mutex};
fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|e| e.into_inner())
}
fn argument(message: &str) -> CallbackFailure {
    native_throwable_sdk::illegal_argument_message(Some(
        &message.encode_utf16().collect::<Vec<_>>(),
    ))
}
fn zeros<T: Default + Clone>(length: usize) -> Result<Vec<T>, CallbackFailure> {
    let mut values = Vec::new();
    values
        .try_reserve_exact(length)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    values.resize(length, T::default());
    Ok(values)
}
fn bits(values: &[i64]) -> &[u64] {
    // Same-width primitive bit patterns, just as ScopedLongArrayRO in the original JNI.
    unsafe { std::slice::from_raw_parts(values.as_ptr().cast(), values.len()) }
}
/// values / member / original native vector, independent of input/output long[] / container end.
/// length is the original final mLength, including after getCounts replaces vector storage.
/// NativeAllocationRegistry's GC-delayed delete becomes exactly one Vec drop at the last legal
/// container holder. Calls borrow the same container; no global allocation registry remains.
#[derive(Debug)]
pub struct LongArrayContainer {
    length: usize,
    values: Vec<u64>,
}
impl LongArrayContainer {
    /// Original constructor: allocate an independent zero-filled native array.
    pub fn new(length: i32) -> Result<Self, CallbackFailure> {
        let size =
            usize::try_from(length).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        Ok(Self {
            length: size,
            values: zeros(size)?,
        })
    }
    /// Copy the input long[] prefix using the original JNI uint8_t count.
    pub fn set_values(&mut self, values: &[i64]) -> Result<(), CallbackFailure> {
        if values.len() != self.length {
            return Err(argument(&format!(
                "Invalid array length: {}, expected: {}",
                self.length, self.length
            )));
        }
        // Preserve the original JNI's uint8_t copy-size narrowing.
        let count = values.len() as u8 as usize;
        if self.values.len() < count {
            return Err(native_throwable_sdk::array_index_out_of_bounds(
                count as i32,
            ));
        }
        self.values[..count].copy_from_slice(&bits(values)[..count]);
        Ok(())
    }
    /// Copy the native vector into the caller array after the original final-length check.
    pub fn get_values(&self, values: &mut [i64]) -> Result<(), CallbackFailure> {
        if values.len() != self.length {
            return Err(argument(&format!(
                "Invalid array length: {}, expected: {}",
                self.length, self.length
            )));
        }
        // getCounts originally replaces the vector regardless of mLength. A too-small destination
        // was native memory corruption, never a usable aliasing contract; reject it before copy.
        if self.values.len() > values.len() {
            return Err(native_throwable_sdk::array_index_out_of_bounds(
                self.values.len() as i32,
            ));
        }
        for (out, value) in values.iter_mut().zip(&self.values) {
            *out = *value as i64;
        }
        Ok(())
    }
    /// Zero and aggregate the caller output, retaining the committed prefix on a bad index.
    pub fn combine_values(
        &self,
        values: &mut [i64],
        index_map: &[i32],
    ) -> Result<bool, CallbackFailure> {
        if index_map.len() != self.length {
            return Err(argument(&format!(
                "Wrong index map size {}, expected {}",
                index_map.len(),
                self.length
            )));
        }
        let size = values.len() as u8 as usize;
        values[..size].fill(0);
        let mut nonzero = false;
        for (i, value) in self.values.iter().enumerate() {
            let index = *index_map
                .get(i)
                .ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds(i as i32))?;
            if index < 0 || index as usize >= size {
                return Err(native_throwable_sdk::index_out_of_bounds_message(Some(
                    &format!("Index {index} is out of bounds: [0, {}]", size as i32 - 1)
                        .encode_utf16()
                        .collect::<Vec<_>>(),
                )));
            }
            if *value != 0 {
                values[index as usize] = values[index as usize].wrapping_add(*value as i64);
                nonzero = true;
            }
        }
        Ok(nonzero)
    }
    /// Format the same signed long[] values as Arrays.toString.
    pub fn to_string(&self) -> Result<String, CallbackFailure> {
        let mut values = zeros(self.length)?;
        self.get_values(&mut values)?;
        let capacity = self
            .length
            .checked_mul(22)
            .and_then(|n| n.checked_add(2))
            .ok_or_else(native_throwable_sdk::out_of_memory_failure)?;
        let mut text = String::new();
        text.try_reserve_exact(capacity)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        text.push('[');
        for (index, value) in values.iter().enumerate() {
            if index != 0 {
                text.push_str(", ");
            }
            // Capacity includes all twenty signed decimal digits plus separator per value.
            let _ = write!(text, "{value}");
        }
        text.push(']');
        Ok(text)
    }
}
struct Native(NonNull<c_void>);
// The original counter has no thread affinity. Every access below borrows it under its own
// short mutex; the actual consumer's BatteryStats lock remains the authority/transaction lock.
unsafe impl Send for Native {}
impl Drop for Native {
    fn drop(&mut self) {
        unsafe { native_long_array_counter_delete(self.0.as_ptr()) }
    }
}
/// native / member / the same original libbattery counter / final Native holder, once.
/// Mutex owns only this counter's C++ memory; it never spans arbitrary callbacks or Binder.
/// Original registry/finalizer delayed release becomes RAII at the last legal Rust holder.
/// AOSP's process-static sTmpArrayContainer allocation pool retires: getCounts(long[]) uses a
/// local owned vector, preserving copied values/errors while releasing scratch at call end.
/// Parcel only borrows the real native Parcel for each call. No creator reflection/VM class.
pub struct LongArrayMultiStateCounter {
    native: Mutex<Native>,
    states: i32,
    length: usize,
}
impl LongArrayMultiStateCounter {
    /// Construct the original positive-state libbattery counter with zero counts.
    pub fn new(state_count: i32, array_length: i32) -> Result<Self, CallbackFailure> {
        if state_count <= 0 {
            return Err(argument("stateCount must be greater than 0"));
        }
        if state_count > u16::MAX as i32 {
            return Err(argument("stateCount exceeds the native state range"));
        }
        let length = usize::try_from(array_length)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        let pointer = unsafe { native_long_array_counter_new(state_count as u16, length) };
        Self::owned(pointer, state_count, length)
    }
    fn owned(pointer: *mut c_void, states: i32, length: usize) -> Result<Self, CallbackFailure> {
        Ok(Self {
            native: Mutex::new(Native(
                NonNull::new(pointer).ok_or_else(native_throwable_sdk::out_of_memory_failure)?,
            )),
            states,
            length,
        })
    }
    /// Return the constructor or CREATOR state count.
    pub fn get_state_count(&self) -> i32 {
        self.states
    }
    /// Return the original fixed vector width.
    pub fn get_array_length(&self) -> usize {
        self.length
    }
    /// Enable or disable accumulation at the caller timestamp using libbattery rules.
    pub fn set_enabled(&self, enabled: bool, timestamp_ms: i64) {
        unsafe {
            native_long_array_counter_enabled(lock(&self.native).0.as_ptr(), enabled, timestamp_ms)
        }
    }
    /// Validate the original state range, then commit the native timed state transition.
    pub fn set_state(&self, state: i32, timestamp_ms: i64) -> Result<(), CallbackFailure> {
        self.check_state(state, self.states - 1)?;
        unsafe {
            native_long_array_counter_state(
                lock(&self.native).0.as_ptr(),
                state as u16,
                timestamp_ms,
            )
        };
        Ok(())
    }
    fn check_state(&self, state: i32, high: i32) -> Result<(), CallbackFailure> {
        if state < 0 || state >= self.states {
            return Err(argument(&format!(
                "State: {state}, outside the range: [0-{high}]"
            )));
        }
        Ok(())
    }
    fn check_length(&self, length: usize) -> Result<(), CallbackFailure> {
        if length != self.length {
            return Err(argument(&format!(
                "Invalid array length: {length}, expected: {}",
                self.length
            )));
        }
        Ok(())
    }
    /// Distribute the cumulative sample delta across the original timed states.
    pub fn update_values(
        &self,
        container: &LongArrayContainer,
        timestamp_ms: i64,
    ) -> Result<(), CallbackFailure> {
        self.check_length(container.length)?;
        self.update_slice(&container.values, timestamp_ms)
    }
    /// The concrete same-owner facet for BatteryStats' native frequency arrays. These borrow
    /// primitive data only; they neither expose the counter pointer nor duplicate its algorithm.
    pub fn update_slice(&self, values: &[u64], timestamp_ms: i64) -> Result<(), CallbackFailure> {
        self.check_length(values.len())?;
        unsafe {
            native_long_array_counter_update(
                lock(&self.native).0.as_ptr(),
                values.as_ptr(),
                values.len(),
                timestamp_ms,
            )
        };
        Ok(())
    }
    /// Original Injector.addDelta's optional native vector assignment happens after the
    /// libbattery update. Allocation failure retains the committed counter and old out-vector.
    pub fn update_delta_container(
        &self,
        values: &[u64],
        timestamp_ms: i64,
        container: &mut LongArrayContainer,
    ) -> Result<(), CallbackFailure> {
        self.check_length(values.len())?;
        struct Output<'a> {
            container: &'a mut LongArrayContainer,
            failure: Option<CallbackFailure>,
        }
        // ABI-INTEROP: addCpuTimeInFreqDelta
        unsafe extern "C" fn receive(context: *mut c_void, values: *const u64, count: usize) {
            let output = &mut *context.cast::<Output<'_>>();
            let mut copy = Vec::new();
            if copy.try_reserve_exact(count).is_err() {
                output.failure = Some(native_throwable_sdk::out_of_memory_failure());
                return;
            }
            if count != 0 {
                copy.extend_from_slice(std::slice::from_raw_parts(values, count));
            }
            output.container.values = copy;
        }
        let mut output = Output {
            container,
            failure: None,
        };
        unsafe {
            native_long_array_counter_update_copy(
                lock(&self.native).0.as_ptr(),
                values.as_ptr(),
                values.len(),
                timestamp_ms,
                (&mut output as *mut Output<'_>).cast(),
                receive,
            )
        };
        match output.failure {
            Some(failure) => Err(failure),
            None => Ok(()),
        }
    }
    /// Add the supplied container counts entirely to the current enabled state.
    pub fn add_counts(&self, counts: &LongArrayContainer) -> Result<(), CallbackFailure> {
        self.check_length(counts.length)?;
        self.add_counts_slice(&counts.values)
    }
    fn add_counts_slice(&self, values: &[u64]) -> Result<(), CallbackFailure> {
        self.check_length(values.len())?;
        unsafe {
            native_long_array_counter_add(
                lock(&self.native).0.as_ptr(),
                values.as_ptr(),
                values.len(),
            )
        };
        Ok(())
    }
    /// Clear counts and sample timestamps, retaining current state and enablement.
    pub fn reset(&self) {
        unsafe { native_long_array_counter_reset(lock(&self.native).0.as_ptr()) }
    }
    /// Replace the container native vector with the selected state counts.
    pub fn get_counts(
        &self,
        container: &mut LongArrayContainer,
        state: i32,
    ) -> Result<(), CallbackFailure> {
        self.check_state(state, self.states)?;
        container
            .values
            .try_reserve_exact(self.length.saturating_sub(container.values.len()))
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        container.values.resize(self.length, 0);
        self.copy_state(state, &mut container.values)?;
        Ok(())
    }
    /// Original long[] overload, copying via call-local scratch rather than a GC pool.
    pub fn get_counts_array(&self, counts: &mut [i64], state: i32) -> Result<(), CallbackFailure> {
        let mut container = LongArrayContainer::new(
            i32::try_from(counts.len())
                .map_err(|_| native_throwable_sdk::out_of_memory_failure())?,
        )?;
        self.get_counts(&mut container, state)?;
        container.get_values(counts)
    }
    /// Concrete primitive-array facet used by the original BatteryStats Parcel writer.
    pub fn copy_state(&self, state: i32, values: &mut [u64]) -> Result<(), CallbackFailure> {
        self.check_state(state, self.states)?;
        self.check_length(values.len())?;
        unsafe {
            native_long_array_counter_counts(
                lock(&self.native).0.as_ptr(),
                state as u16,
                values.as_mut_ptr(),
            )
        };
        Ok(())
    }
    /// Restore one original state vector on the already-owned native counter.
    pub fn restore_state(&self, state: i32, values: &[u64]) -> Result<(), CallbackFailure> {
        self.check_state(state, self.states)?;
        self.check_length(values.len())?;
        unsafe {
            native_long_array_counter_restore(
                lock(&self.native).0.as_ptr(),
                state as u16,
                values.as_ptr(),
                values.len(),
            )
        };
        Ok(())
    }
    /// Return libbattery's original unsigned count/state/timestamp diagnostic text.
    pub fn to_string(&self) -> Result<String, CallbackFailure> {
        struct Output {
            text: String,
            failure: Option<CallbackFailure>,
        }
        // ABI-INTEROP: native_toString
        unsafe extern "C" fn receive(context: *mut c_void, value: *const u8, count: usize) {
            let output = &mut *context.cast::<Output>();
            if output.text.try_reserve_exact(count).is_err() {
                output.failure = Some(native_throwable_sdk::out_of_memory_failure());
                return;
            }
            // MultiStateCounter::toString emits only fixed ASCII, decimal integers and spaces.
            output
                .text
                .push_str(std::str::from_utf8_unchecked(std::slice::from_raw_parts(
                    value, count,
                )));
        }
        let mut output = Output {
            text: String::new(),
            failure: None,
        };
        unsafe {
            native_long_array_counter_string(
                lock(&self.native).0.as_ptr(),
                (&mut output as *mut Output).cast(),
                receive,
            )
        };
        match output.failure {
            Some(failure) => Err(failure),
            None => Ok(output.text),
        }
    }
    /// Write the original NDK Parcel body and preserve the first failed write prefix.
    pub fn write_to_parcel(
        &self,
        parcel: &mut Parcel<'_>,
        _flags: i32,
    ) -> Result<(), CallbackFailure> {
        let native = lock(&self.native);
        let status = parcel.with_borrowed(|p| unsafe {
            native_long_array_counter_write(native.0.as_ptr(), p.as_native_mut().cast())
        });
        if status == 0 {
            Ok(())
        } else {
            Err(parcel_error(false))
        }
    }
    /// Return zero: the counter contains neither Binder objects nor file descriptors.
    pub fn describe_contents(&self) -> i32 {
        0
    }
}
fn parcel_error(read: bool) -> CallbackFailure {
    native_throwable_sdk::runtime_exception_message(Some(
        &format!(
            "Could not {} LongArrayMultiStateCounter {} Parcel",
            if read { "read" } else { "write" },
            if read { "from" } else { "to" }
        )
        .encode_utf16()
        .collect::<Vec<_>>(),
    ))
}
/// The concrete original Parcelable.Creator, without Java class metadata.
pub struct Creator {
    _identity: u8,
}
/// The original process-lifetime CREATOR instance.
pub static CREATOR: Creator = Creator { _identity: 0 };
impl Creator {
    /// Invoke the original native Parcel constructor on the same caller-owned buffer.
    pub fn create_from_parcel(
        &self,
        source: &mut Parcel<'_>,
    ) -> Result<LongArrayMultiStateCounter, CallbackFailure> {
        let (mut states, mut length, mut status) = (0, 0, 0);
        let pointer = source.with_borrowed(|p| unsafe {
            native_long_array_counter_read(
                p.as_native().cast(),
                &mut states,
                &mut length,
                &mut status,
            )
        });
        if status != 0 {
            return Err(parcel_error(true));
        }
        LongArrayMultiStateCounter::owned(pointer, states, length as usize)
    }
    /// Allocate the original nullable object array, with no element construction.
    pub fn new_array(
        &self,
        size: i32,
    ) -> Result<Vec<Option<LongArrayMultiStateCounter>>, CallbackFailure> {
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
impl<'a> crate::native_parcel_owner::parcelable::Parcelable<Parcel<'a>> for LongArrayMultiStateCounter {
    type Error = CallbackFailure;
    fn describe_contents(&self) -> Result<i32, Self::Error> {
        Ok(self.describe_contents())
    }
    fn write_to_parcel(&self, destination: &mut Parcel<'a>, flags: i32) -> Result<(), Self::Error> {
        self.write_to_parcel(destination, flags)
    }
}
impl<'a> crate::native_parcel_owner::parcelable::Creator<Parcel<'a>> for Creator {
    type Value = LongArrayMultiStateCounter;
    type Array = Vec<Option<LongArrayMultiStateCounter>>;
    type Error = CallbackFailure;
    fn create_from_parcel(&self, source: &mut Parcel<'a>) -> Result<Self::Value, Self::Error> {
        self.create_from_parcel(source)
    }
    fn new_array(&self, size: i32) -> Result<Self::Array, Self::Error> {
        self.new_array(size)
    }
}
extern "C" {
    fn native_long_array_counter_new(states: u16, length: usize) -> *mut c_void;
    fn native_long_array_counter_delete(pointer: *mut c_void);
    fn native_long_array_counter_enabled(pointer: *mut c_void, enabled: bool, time: i64);
    fn native_long_array_counter_state(pointer: *mut c_void, state: u16, time: i64);
    fn native_long_array_counter_reset(pointer: *mut c_void);
    fn native_long_array_counter_update(
        pointer: *mut c_void,
        values: *const u64,
        count: usize,
        time: i64,
    );
    fn native_long_array_counter_update_copy(
        pointer: *mut c_void,
        values: *const u64,
        count: usize,
        time: i64,
        context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u64, usize),
    );
    fn native_long_array_counter_add(pointer: *mut c_void, values: *const u64, count: usize);
    fn native_long_array_counter_counts(pointer: *mut c_void, state: u16, values: *mut u64);
    fn native_long_array_counter_restore(
        pointer: *mut c_void,
        state: u16,
        values: *const u64,
        count: usize,
    );
    fn native_long_array_counter_string(
        pointer: *mut c_void,
        context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u8, usize),
    );
    fn native_long_array_counter_write(pointer: *mut c_void, parcel: *mut c_void) -> i32;
    fn native_long_array_counter_read(
        parcel: *const c_void,
        states: *mut i32,
        length: *mut i32,
        status: *mut i32,
    ) -> *mut c_void;
}
