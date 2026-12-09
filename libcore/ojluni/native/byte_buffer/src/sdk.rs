// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Pure original ByteBuffer API, preserving the SAME wrapped byte[] borrow.
use native_direct_buffer_abi::{self as abi, HeapReference};
use native_handler_runtime::CallbackFailure;
use std::{marker::PhantomData, mem::MaybeUninit};

/// One HeapByteBuffer and its exact original backing byte-array lifetime.
/// This is not the mapped readonly DirectByteBuffer or a copied byte buffer.
pub struct ByteBuffer<'a> { reference: HeapReference, array: PhantomData<&'a [u8]> }
/// The SAME HeapByteBuffer API object with an exclusive writable backing-array
/// loan for output APIs. This type parameter transports Rust borrow direction;
/// it does not introduce an Android Buffer class/readonly state or another copy.
pub struct WritableByteBuffer<'a> { reference: HeapReference, array: PhantomData<&'a mut [u8]> }
impl<'a> WritableByteBuffer<'a> {
    /// Original wrap(byte[]), borrowing the original mutable array without
    /// first deriving a shared-only pointer and later writing through it.
    pub fn wrap(array: Option<&'a mut [u8]>) -> Result<Self, CallbackFailure> {
        let length = array.as_ref().map_or(0, |array| array.len());
        if length > i32::MAX as usize {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                "Native byte-array length exceeds the Android array range")));
        }
        let present = array.is_some();
        let pointer = array.map_or(std::ptr::null_mut(), <[u8]>::as_mut_ptr);
        let mut output = MaybeUninit::uninit();
        let mut failure = MaybeUninit::uninit();
        if !unsafe { abi::native_byte_buffer_sdk_wrap(pointer.cast_const(), length as i32,
            present, 0, length as i32, output.as_mut_ptr(), failure.as_mut_ptr()) } {
            return Err(unsafe { native_throwable_sdk::constructor_failure(failure.assume_init()) });
        }
        Ok(Self { reference: unsafe { output.assume_init() }, array: PhantomData })
    }
    /// Same object's original Buffer.remaining().
    pub fn remaining(&self) -> i32 { unsafe { abi::native_byte_buffer_sdk_remaining(&self.reference) } }
    /// Same object's original Buffer.position().
    pub fn position(&self) -> i32 { unsafe { abi::native_byte_buffer_sdk_position(&self.reference) } }
    /// The exclusive SDK API loan; the receiver cannot retain it after return.
    pub fn as_reference(&mut self) -> &HeapReference { &self.reference }
}
impl Drop for WritableByteBuffer<'_> {
    fn drop(&mut self) { unsafe { (self.reference.release)(self.reference.data); } }
}
impl<'a> ByteBuffer<'a> {
    /// Original ByteBuffer.wrap(byte[]), including its original null dereference.
    pub fn wrap(array: Option<&'a [u8]>) -> Result<Self, CallbackFailure> {
        Self::wrap_range(array, 0, array.map_or(0, |array| array.len() as i32))
    }
    /// Original wrap(byte[],offset,length); bounds failure is original IOOBE.
    pub fn wrap_range(array: Option<&'a [u8]>, offset: i32, length: i32)
        -> Result<Self, CallbackFailure> {
        if matches!(array, Some(array) if array.len() > i32::MAX as usize) {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                "Native byte-array length exceeds the Android array range")));
        }
        let mut output = MaybeUninit::uninit();
        let mut failure = MaybeUninit::uninit();
        if !unsafe { abi::native_byte_buffer_sdk_wrap(array.map_or(std::ptr::null(), <[u8]>::as_ptr),
            array.map_or(0, |array| array.len() as i32), array.is_some(), offset, length,
            output.as_mut_ptr(), failure.as_mut_ptr()) } {
            return Err(unsafe { native_throwable_sdk::constructor_failure(failure.assume_init()) });
        }
        Ok(Self { reference: unsafe { output.assume_init() }, array: PhantomData })
    }
    /// Original Buffer.remaining().
    pub fn remaining(&self) -> i32 { unsafe { abi::native_byte_buffer_sdk_remaining(&self.reference) } }
    /// Original Buffer.position().
    pub fn position(&self) -> i32 { unsafe { abi::native_byte_buffer_sdk_position(&self.reference) } }
    /// Original Buffer.position(int), returning this same object on success.
    pub fn set_position(&self, position: i32) -> Result<&Self, CallbackFailure> {
        let mut failure = MaybeUninit::uninit();
        if !unsafe { abi::native_byte_buffer_sdk_set_position(&self.reference, position,
            failure.as_mut_ptr()) } {
            return Err(unsafe { native_throwable_sdk::constructor_failure(failure.assume_init()) });
        }
        Ok(self)
    }
    /// Synchronous Android API argument. The borrowed array remains alive until
    /// the receiving API returns; the receiver cannot retain this raw capability.
    pub fn as_reference(&self) -> &HeapReference { &self.reference }
}
impl Clone for ByteBuffer<'_> {
    fn clone(&self) -> Self {
        unsafe { (self.reference.retain)(self.reference.data); }
        Self { reference: HeapReference { issuer: self.reference.issuer, data: self.reference.data,
            retain: self.reference.retain, release: self.reference.release }, array: PhantomData }
    }
}
impl Drop for ByteBuffer<'_> {
    fn drop(&mut self) { unsafe { (self.reference.release)(self.reference.data); } }
}
