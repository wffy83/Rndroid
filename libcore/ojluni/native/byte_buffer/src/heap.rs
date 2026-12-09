// Copyright (C) 2014 The Android Open Source Project
// SPDX-License-Identifier: GPL-2.0-only WITH Classpath-exception-2.0
//! Original selected ByteBuffer.wrap/HeapByteBuffer fields. This allocation is
//! distinct from the mapped readonly DirectByteBuffer/MemoryRef above it.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_direct_buffer_abi::HeapReference;
use native_throwable_reference_sdk::ConstructorResult;
// Device classes remain direct calls inside the same original CoreOj artifact.
#[cfg(target_os = "android")]
use crate::native_throwable_sdk_owner::{native_null_pointer_exception_sdk_new,
    native_index_out_of_bounds_exception_sdk_new,
    native_index_out_of_bounds_exception_sdk_new_message,
    native_illegal_argument_exception_sdk_new_message};
// The existing Host DirectBuffer DSO borrows the original CoreOj SDK APIs;
// it never folds another Throwable constructor owner into its own image.
#[cfg(not(target_os = "android"))]
extern "C" {
    fn native_null_pointer_exception_sdk_new() -> ConstructorResult;
    fn native_index_out_of_bounds_exception_sdk_new() -> ConstructorResult;
    fn native_index_out_of_bounds_exception_sdk_new_message(message: *const u16,
        length: usize) -> ConstructorResult;
    fn native_illegal_argument_exception_sdk_new_message(message: *const u16,
        length: usize) -> ConstructorResult;
}

use std::{ffi::c_void, sync::{Arc, Mutex}};

struct State { mark: i32, position: i32, limit: i32, big_endian: bool }
/// Same byte[] backing storage and original per-buffer mark/position/limit.
/// Backing storage is borrowed, never copied; the pure SDK ties every public
/// clone to that borrow. Internal acquisition is synchronous and cannot escape.
pub struct HeapByteBuffer {
    bytes: *const u8,
    capacity: i32,
    state: Mutex<State>,
}
// Array access is a synchronous SDK loan: read arguments carry the shared
// array borrow; output arguments carry an exclusive writable array borrow.
// Neither acquisition nor either pixel API may retain the pointer/Arc.
unsafe impl Send for HeapByteBuffer {}
unsafe impl Sync for HeapByteBuffer {}

impl HeapByteBuffer {
    fn wrap(bytes: *const u8, capacity: i32, present: bool, offset: i32, length: i32)
        -> Result<Arc<Self>, ConstructorResult> {
        if !present { return Err(unsafe {
            native_null_pointer_exception_sdk_new()
        }); }
        // Buffer(-1,off,off+len,array.length): limit first, then position.
        // ByteBuffer.wrap catches that IAE and throws the original bare IOOBE.
        let limit = offset.wrapping_add(length);
        if limit < 0 || limit > capacity || offset < 0 || offset > limit {
            return Err(unsafe {
                native_index_out_of_bounds_exception_sdk_new()
            });
        }
        Ok(Arc::new(Self { bytes, capacity,
            state: Mutex::new(State { mark: -1, position: offset, limit, big_endian: true }) }))
    }
    /// Original Buffer.remaining(), with no state mutation.
    pub fn remaining(&self) -> i32 {
        let state = self.state.lock().unwrap(); state.limit - state.position
    }
    /// Original Buffer.position().
    pub fn position(&self) -> i32 { self.state.lock().unwrap().position }
    /// Original Buffer.position(int); rejected values leave all fields intact.
    pub fn set_position(&self, position: i32) -> Result<(), ConstructorResult> {
        let mut state = self.state.lock().unwrap();
        if position < 0 || position > state.limit {
            let limit = state.limit;
            drop(state);
            let text: Vec<u16> = format!("Bad position {position}/{limit}").to_utf16_vec();
            return Err(unsafe {
                native_illegal_argument_exception_sdk_new_message(
                    text.as_ptr(), text.len())
            });
        }
        state.position = position;
        if state.mark > position { state.mark = -1; }
        Ok(())
    }
    /// Bounded equivalent of original NIOAccess/AutoBufferPointer at the mature
    /// synchronous Bitmap memcpy. Does not move position (Java does so afterward).
    /// # Safety
    /// Caller retains the SDK's backing-array borrow through return. `body` only
    /// invokes the synchronous native pixel copy, cannot reenter this buffer,
    /// write through/retain the pointer, or store this Arc beyond that API call.
    pub unsafe fn with_remaining_bytes<R>(&self, body: impl FnOnce(*const u8, usize) -> R) -> R {
        let state = self.state.lock().unwrap();
        debug_assert!(state.limit <= self.capacity);
        let start = if state.position == 0 { self.bytes }
            else { self.bytes.add(state.position as usize) };
        body(start, (state.limit - state.position) as usize)
    }
    /// The same original backing byte[] as an OUTPUT API argument. This is not
    /// a new Buffer state or a readonly-flag conversion.
    /// # Safety
    /// The actual SDK argument was constructed from its live exclusive mutable
    /// array borrow (not the input-only shared borrow). body is the bounded
    /// synchronous native memcpy, cannot retain/reenter, and returns before
    /// that borrow ends. No Rust reference to array elements coexists with it.
    pub unsafe fn with_remaining_mutable_bytes<R>(&self, body: impl FnOnce(*mut u8, usize) -> R) -> R {
        self.with_remaining_bytes(|data, remaining| body(data.cast_mut(), remaining))
    }
    /// Acquires the SAME HeapByteBuffer from its allocating issuer only.
    /// # Safety
    /// The buffer and original array are borrowed through the synchronous API;
    /// the returned Arc must not escape that call or outlive the public borrow.
    pub unsafe fn acquire(reference: &HeapReference) -> Option<Arc<Self>> {
        if reference.data.is_null() || !std::ptr::eq(reference.issuer, std::ptr::from_ref(&ISSUER).cast()) { return None; }
        Arc::increment_strong_count(reference.data.cast::<Self>());
        Some(Arc::from_raw(reference.data.cast::<Self>()))
    }
    fn reference(self: &Arc<Self>) -> HeapReference {
        HeapReference { issuer: std::ptr::from_ref(&ISSUER).cast(), data: Arc::into_raw(self.clone()).cast(), retain, release }
    }
}
// API: M:java.nio.ByteBuffer#wrap(byte[]), M:java.nio.ByteBuffer#wrap(byte[],int,int)
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<HeapByteBuffer>());
}
// API: M:java.nio.ByteBuffer#wrap(byte[]), M:java.nio.ByteBuffer#wrap(byte[],int,int)
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<HeapByteBuffer>()));
}

impl HeapByteBuffer {
    /// Original ByteBuffer.order(ByteOrder) field update on this same buffer.
    pub fn set_big_endian(&self, value: bool) {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).big_endian = value;
    }
    fn read_bytes<const N: usize>(&self, index: i32) -> Result<([u8; N], bool), ConstructorResult> {
        let (limit, big_endian) = {
            let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (state.limit, state.big_endian)
        };
        if index < 0 || i64::from(index) + N as i64 > i64::from(limit) {
            let text = if N == 1 {
                format!("index={index} out of bounds (limit={limit})")
            } else {
                format!("index={index} out of bounds (limit={limit}, nb={N})")
            }.to_utf16_vec();
            return Err(unsafe { native_index_out_of_bounds_exception_sdk_new_message(
                text.as_ptr(), text.len()) });
        }
        let mut value = [0; N];
        // Only the original synchronous array loan reaches this owner. Bounds
        // precede the read, and no reference into mutable storage escapes.
        unsafe { std::ptr::copy_nonoverlapping(self.bytes.add(index as usize), value.as_mut_ptr(), N); }
        Ok((value, big_endian))
    }
}

impl super::ByteBufferAccess for HeapByteBuffer {
    fn get_uint8(&self, index: i32) -> Result<i32, ConstructorResult> {
        self.read_bytes::<1>(index).map(|(bytes, _)| i32::from(bytes[0]))
    }
    fn get_uint16(&self, index: i32) -> Result<i32, ConstructorResult> {
        self.read_bytes::<2>(index).map(|(bytes, big)| i32::from(
            if big { u16::from_be_bytes(bytes) } else { u16::from_le_bytes(bytes) }))
    }
    fn get_uint32(&self, index: i32) -> Result<i64, ConstructorResult> {
        self.read_bytes::<4>(index).map(|(bytes, big)| i64::from(
            if big { u32::from_be_bytes(bytes) } else { u32::from_le_bytes(bytes) }))
    }
    fn position(&self) -> i32 { HeapByteBuffer::position(self) }
    fn set_position(&self, position: i32) -> Result<(), ConstructorResult> {
        HeapByteBuffer::set_position(self, position)
    }
    unsafe fn put_bytes(&self, bytes: &[u8]) -> Result<(), ConstructorResult> {
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if bytes.len() > (state.limit - state.position) as usize {
            drop(state);
            #[cfg(target_os = "android")]
            use crate::native_throwable_sdk_owner::native_runtime_exception_sdk_new_declared_message;
            #[cfg(not(target_os = "android"))]
            extern "C" {
                fn native_runtime_exception_sdk_new_declared_message(class: *const u8, class_len: usize,
                    message: *const u16, length: usize) -> ConstructorResult;
            }
            let class = "java.nio.BufferOverflowException";
            return Err(native_runtime_exception_sdk_new_declared_message(
                class.as_ptr(), class.len(), std::ptr::null(), 0));
        }
        if !bytes.is_empty() {
            std::ptr::copy(bytes.as_ptr(), (self.bytes as *mut u8).add(state.position as usize), bytes.len());
        }
        state.position += bytes.len() as i32;
        Ok(())
    }
}
/// # Safety
/// The SDK retains the SAME readable array (including []) for every returned
/// handle's lifetime. Output/failure are exclusive and only the selected one is written.
// API: M:java.nio.ByteBuffer#wrap(byte[]), M:java.nio.ByteBuffer#wrap(byte[],int,int)
#[no_mangle]
pub unsafe extern "C" fn native_byte_buffer_sdk_wrap(data: *const u8, capacity: i32,
    present: bool, offset: i32, length: i32, output: *mut HeapReference,
    failure: *mut ConstructorResult) -> bool {
    match HeapByteBuffer::wrap(data, capacity, present, offset, length) {
        Ok(value) => { output.write(value.reference()); true }
        Err(error) => { failure.write(error); false }
    }
}
/// # Safety
/// `buffer` is a live same-version issuer-produced HeapReference.
// API: M:java.nio.Buffer#remaining()
#[no_mangle]
pub unsafe extern "C" fn native_byte_buffer_sdk_remaining(buffer: *const HeapReference) -> i32 {
    (*(*buffer).data.cast::<HeapByteBuffer>()).remaining()
}
/// # Safety
/// `buffer` is a live same-version issuer-produced HeapReference.
// API: M:java.nio.Buffer#position()
#[no_mangle]
pub unsafe extern "C" fn native_byte_buffer_sdk_position(buffer: *const HeapReference) -> i32 {
    (*(*buffer).data.cast::<HeapByteBuffer>()).position()
}
/// # Safety
/// `buffer` is an issuer-produced live borrow; failure is exclusive output.
// API: M:java.nio.Buffer#position(int)
#[no_mangle]
pub unsafe extern "C" fn native_byte_buffer_sdk_set_position(buffer: *const HeapReference,
    position: i32, failure: *mut ConstructorResult) -> bool {
    match (*(*buffer).data.cast::<HeapByteBuffer>()).set_position(position) {
        Ok(()) => true,
        Err(error) => { failure.write(error); false }
    }
}

static ISSUER: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
