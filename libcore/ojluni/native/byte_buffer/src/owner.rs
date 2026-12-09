/*
 * Copyright (C) 2014 The Android Open Source Project
 * Copyright (c) 2000, 2011, Oracle and/or its affiliates. All rights reserved.
 * DO NOT ALTER OR REMOVE COPYRIGHT NOTICES OR THIS FILE HEADER.
 *
 * This code is free software; you can redistribute it and/or modify it
 * under the terms of the GNU General Public License version 2 only, as
 * published by the Free Software Foundation.  Oracle designates this
 * particular file as subject to the "Classpath" exception as provided
 * by Oracle in the LICENSE file that accompanied this code.
 *
 * This code is distributed in the hope that it will be useful, but WITHOUT
 * ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or
 * FITNESS FOR A PARTICULAR PURPOSE.  See the GNU General Public License
 * version 2 for more details (a copy is included in the LICENSE file that
 * accompanied this code).
 *
 * You should have received a copy of the GNU General Public License version
 * 2 along with this work; if not, write to the Free Software Foundation,
 * Inc., 51 Franklin St, Fifth Floor, Boston, MA 02110-1301 USA.
 *
 * Please contact Oracle, 500 Oracle Parkway, Redwood Shores, CA 94065 USA
 * or visit www.oracle.com if you need additional information or have any
 * questions.
 */

//! java.nio.DirectByteBuffer mapped views. Native references replace only VM
//! reachability: slices/duplicates share MemoryRef, not the original view or stream.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_direct_buffer_owner;
#[cfg(not(native_framework_libcore))]
extern crate native_byte_array_storage;
#[cfg(not(native_framework_libcore))]
extern crate native_throwable_sdk_owner;

pub mod geometry;
pub mod heap;

/// Borrowed class facts from the two real Native ByteBuffer owners. This view adds no storage,
/// mapping, lifetime root or class registry; DirectByteBuffer readonly/slice views retain their
/// actual Direct class, while HeapByteBuffer is a known non-Direct buffer.
pub enum ByteBufferView<'a> {
    /// Same real Core DirectByteBuffer/MemoryRef, including readonly and sliced views.
    Direct(&'a MappedByteBuffer),
    /// Same real Core HeapByteBuffer, rejected by NioUtils.freeDirectBuffer's caller.
    Heap(&'a heap::HeapByteBuffer),
}
impl<'a> From<&'a MappedByteBuffer> for ByteBufferView<'a> {
    fn from(value: &'a MappedByteBuffer) -> Self { Self::Direct(value) }
}
impl<'a> From<&'a heap::HeapByteBuffer> for ByteBufferView<'a> {
    fn from(value: &'a heap::HeapByteBuffer) -> Self { Self::Heap(value) }
}

/// Original abstract ByteBuffer operations used by platform clients. Each
/// implementation supplies its actual storage, byte order and original errors;
/// this declaration adds no state, buffer copy or dispatch registry.
pub trait ByteBufferAccess {
    /// Absolute get(index), widened without sign extension.
    fn get_uint8(&self, index: i32) -> Result<i32, native_throwable_reference_sdk::ConstructorResult>;
    /// Absolute getShort(index), honoring this buffer's byte order.
    fn get_uint16(&self, index: i32) -> Result<i32, native_throwable_reference_sdk::ConstructorResult>;
    /// Absolute getInt(index), honoring this buffer's byte order.
    fn get_uint32(&self, index: i32) -> Result<i64, native_throwable_reference_sdk::ConstructorResult>;
    /// Reads the original position without mutation.
    fn position(&self) -> i32;
    /// Updates position and mark, or returns the original exception.
    fn set_position(&self, position: i32) -> Result<(), native_throwable_reference_sdk::ConstructorResult>;
    /// Relative bulk put; overflow does not commit a partial copy.
    /// # Safety
    /// The caller retains an exclusive writable backing-array loan for the
    /// synchronous call, as in the original writable ByteBuffer SDK projection.
    unsafe fn put_bytes(&self, bytes: &[u8]) -> Result<(), native_throwable_reference_sdk::ConstructorResult>;
}
use native_direct_buffer_abi::{Cleanup, Failure, State, UncaughtFailure};
/// Existing producer's Cleaner failure disposition. Only that producer interprets its opaque
/// Unmapper payload. An explicit call returns its same uncaught print/exit failure; a Drop call
/// delivers it to that producer's existing uncaught boundary and returns None.
pub type CleanerDisposition = unsafe fn(Failure, bool) -> Option<UncaughtFailure>;
use std::{
    ffi::c_void,
    sync::atomic::{fence, AtomicBool, AtomicI32, AtomicUsize, Ordering},
};
struct MemoryRef {
    references: AtomicUsize,
    address: i64,
    accessible: AtomicBool,
    freed: AtomicBool,
    cleanup: Option<Cleanup>,
    // Original MappedByteBuffer.fd and language backing lifetime. Shared by
    // aliases until the last MemoryRef, independently of explicit unmap.
    _attachment: Option<std::sync::Arc<dyn Send + Sync>>,
}
unsafe impl Send for MemoryRef {}
unsafe impl Sync for MemoryRef {}
struct Buffer {
    references: AtomicUsize,
    memory: *mut MemoryRef,
    offset: i32,
    capacity: i32,
    mark: AtomicI32,
    position: AtomicI32,
    limit: AtomicI32,
    big: AtomicBool,
    read_only: bool,
}

/// One original mapped ByteBuffer view. All views retain the same MemoryRef;
/// no font file is copied and no Rust slice is manufactured over externally mutable mmap.
pub struct MappedByteBuffer {
    buffer: std::ptr::NonNull<c_void>,
    cleaner: CleanerDisposition,
}
// Resident memory/view metadata uses its original atomic lifetime/state. This
// transport does NOT authorize concurrent writable accesses: put/get and explicit
// unmap retain their documented serialized unsafe-caller contracts below.
unsafe impl Send for MappedByteBuffer {}
unsafe impl Sync for MappedByteBuffer {}
impl MappedByteBuffer {
    /// Original absolute get(index), preserving this view's position.
    /// # Safety
    /// Caller serializes accesses to this same backing memory and does not race unmap.
    #[cfg(target_os = "android")]
    pub unsafe fn get(&self, index: i32) -> Result<i8, native_throwable_reference_sdk::ConstructorResult> {
        let mut value = 0;
        match native_direct_buffer_read(self.buffer.as_ptr(), index, &mut value, 1) {
            0 => Ok(value as i8), error => Err(self.access_error(error, index)),
        }
    }
    /// Original absolute put(index, byte), preserving position and the original check order.
    /// # Safety
    /// Caller serializes writable accesses and every alias, and does not race unmap.
    #[cfg(target_os = "android")]
    pub unsafe fn put(&self, index: i32, value: i8) -> Result<(), native_throwable_reference_sdk::ConstructorResult> {
        let buffer = &*self.buffer.as_ptr().cast::<Buffer>();
        if !(*buffer.memory).accessible.load(Ordering::Relaxed) { return Err(self.access_error(1, index)); }
        if buffer.read_only { return Err(self.access_error(7, index)); }
        if index < 0 || index >= buffer.limit.load(Ordering::Relaxed) { return Err(self.access_error(2, index)); }
        let address = (*buffer.memory).address.wrapping_add(i64::from(buffer.offset))
            .wrapping_add(i64::from(index)) as usize as *mut u8;
        std::ptr::write_volatile(address, value as u8);
        Ok(())
    }
    #[cfg(target_os = "android")]
    unsafe fn access_error(&self, code: i32, index: i32)
        -> native_throwable_reference_sdk::ConstructorResult {
        use crate::native_throwable_sdk_owner as throwable;
        match code {
            1 => {
                let text: Vec<u16> = "buffer is inaccessible".encode_utf16().collect();
                throwable::native_illegal_state_exception_sdk_new_message(text.as_ptr(), text.len())
            },
            7 => throwable::read_only_buffer(),
            2 => {
                let limit = (*self.buffer.as_ptr().cast::<Buffer>()).limit.load(Ordering::Relaxed);
                let text: Vec<u16> = format!("index={index} out of bounds (limit={limit})").encode_utf16().collect();
                throwable::native_index_out_of_bounds_exception_sdk_new_message(text.as_ptr(), text.len())
            },
            _ => unreachable!("same Core absolute DirectByteBuffer access completion"),
        }
    }
    /// Original per-view isReadOnly flag, independent of later ashmem protection changes.
    pub fn is_read_only(&self) -> bool {
        unsafe { (*self.buffer.as_ptr().cast::<Buffer>()).read_only }
    }
    /// Original Buffer.position(int), including its original detailed IllegalArgumentException.
    #[cfg(target_os = "android")]
    pub fn position_original(&self, position: i32)
        -> Result<(), native_throwable_reference_sdk::ConstructorResult> {
        self.position(position).map_err(|_| unsafe {
            let limit = (*self.buffer.as_ptr().cast::<Buffer>()).limit.load(Ordering::Relaxed);
            let message = format!("Bad position {position}/{limit}");
            let units: Vec<u16> = message.encode_utf16().collect();
            crate::native_throwable_sdk_owner::native_illegal_argument_exception_sdk_new_message(
                units.as_ptr(), units.len())
        })
    }
    /// Original DirectByteBuffer.get(byte[],offset,length), retaining null/bounds before
    /// remaining checks and using this owner's single bulk-copy/position body.
    /// # Safety
    /// output is null or an exclusive writable array of array_length bytes. Caller serializes
    /// this buffer's accesses and excludes unmap throughout the synchronous operation.
    #[cfg(target_os = "android")]
    pub unsafe fn get_array(&self, output: *mut u8, array_length: usize, offset: i32, count: i32)
        -> Result<(), native_throwable_reference_sdk::ConstructorResult> {
        if !self.is_accessible() { return Err(self.access_error(1, 0)); }
        self.array_bounds(output.cast(), array_length, offset, count)?;
        self.get_bytes(std::slice::from_raw_parts_mut(output.add(offset as usize), count as usize))
            .map_err(|code| self.bulk_error(code))
    }
    /// Original DirectByteBuffer.put(byte[],offset,length), with readonly before src.length.
    /// # Safety
    /// input is null or borrowed for array_length bytes; every backing alias and unmap is
    /// serialized for this synchronous call. The input cannot overlap this mapped destination.
    #[cfg(target_os = "android")]
    pub unsafe fn put_array(&self, input: *const u8, array_length: usize, offset: i32, count: i32)
        -> Result<(), native_throwable_reference_sdk::ConstructorResult> {
        if !self.is_accessible() { return Err(self.access_error(1, 0)); }
        if self.is_read_only() { return Err(self.access_error(7, 0)); }
        self.array_bounds(input, array_length, offset, count)?;
        self.put_bytes(std::slice::from_raw_parts(input.add(offset as usize), count as usize))
            .map_err(|code| self.bulk_error(code))
    }
    /// Same original bulk get for an actual shared fixed byte array. Only the
    /// final primitive copy borrows its elements; errors are built after that loan.
    /// # Safety
    /// Serialize this view and all mapping aliases against access and unmap.
    #[cfg(target_os="android")]
    pub unsafe fn get_shared_array(&self,output:Option<&crate::native_byte_array_storage::ByteArray>,
        offset:i32,count:i32)->Result<(),native_throwable_reference_sdk::ConstructorResult>{
        if !self.is_accessible(){return Err(self.access_error(1,0))}
        self.array_bounds_length(output.map(|bytes|bytes.len()as usize),offset,count)?;
        let output=output.expect("original array bounds accepted a non-null array");
        let result=output.with_bytes_mut(|bytes|self.get_bytes(&mut bytes[offset as usize..(offset+count)as usize]));
        result.map_err(|code|self.bulk_error(code))
    }
    /// Same original readonly/access/bounds/remaining/copy/position sequence.
    /// # Safety
    /// Same original writable mapping serialization and non-overlap contract.
    #[cfg(target_os="android")]
    pub unsafe fn put_shared_array(&self,input:Option<&crate::native_byte_array_storage::ByteArray>,
        offset:i32,count:i32)->Result<(),native_throwable_reference_sdk::ConstructorResult>{
        if !self.is_accessible(){return Err(self.access_error(1,0))}
        if self.is_read_only(){return Err(self.access_error(7,0))}
        self.array_bounds_length(input.map(|bytes|bytes.len()as usize),offset,count)?;
        let input=input.expect("original array bounds accepted a non-null array");
        let result=input.with_bytes(|bytes|self.put_bytes(&bytes[offset as usize..(offset+count)as usize]));
        result.map_err(|code|self.bulk_error(code))
    }
    #[cfg(target_os = "android")]
    unsafe fn is_accessible(&self) -> bool {
        (*(*self.buffer.as_ptr().cast::<Buffer>()).memory).accessible.load(Ordering::Relaxed)
    }
    #[cfg(target_os = "android")]
    unsafe fn array_bounds(&self, array: *const u8, size: usize, offset: i32, count: i32)
        -> Result<(), native_throwable_reference_sdk::ConstructorResult> {
        self.array_bounds_length(if array.is_null(){None}else{Some(size)},offset,count)
    }
    #[cfg(target_os="android")]
    unsafe fn array_bounds_length(&self,size:Option<usize>,offset:i32,count:i32)
        ->Result<(),native_throwable_reference_sdk::ConstructorResult>{
        use crate::native_throwable_sdk_owner as throwable;
        let Some(size)=size else{

            let text: Vec<u16> = "Attempt to get length of null array".encode_utf16().collect();
            return Err(throwable::native_null_pointer_exception_sdk_new_message(text.as_ptr(), text.len()));
        };
        // Buffer.checkBounds deliberately uses Java wrapping int arithmetic and bitwise OR.
        let end = offset.wrapping_add(count);
        if (offset | count | end | (size as i32).wrapping_sub(end)) < 0 {
            let text: Vec<u16> = format!("off={offset}, len={count} out of bounds (size={size})")
                .encode_utf16().collect();
            return Err(throwable::native_index_out_of_bounds_exception_sdk_new_message(text.as_ptr(), text.len()));
        }
        Ok(())
    }
    #[cfg(target_os = "android")]
    unsafe fn bulk_error(&self, code: i32) -> native_throwable_reference_sdk::ConstructorResult {
        match code {
            5 => crate::native_throwable_sdk_owner::native_buffer_underflow_exception_sdk_new(),
            6 => crate::native_throwable_sdk_owner::buffer_overflow(),
            _ => self.access_error(code, 0),
        }
    }
    /// Adopts one view from this allocator and its original Cleaner's failure disposition.
    /// # Safety
    /// `buffer` is one live owned view; `cleaner` consumes a non-null Unmapper failure and
    /// preserves Cleaner.clean's original print/Runtime.exit boundary without unwinding.
    /// Its Drop role (second argument true) must consume/deliver any uncaught completion and
    /// return None; its explicit role returns that original completion to the caller.
    pub unsafe fn from_owned(buffer: *const c_void, cleaner: CleanerDisposition) -> Self {
        Self {
            buffer: std::ptr::NonNull::new(buffer.cast_mut()).expect("owned mapped buffer"),
            cleaner,
        }
    }
    /// Original DirectByteBufferR.asReadOnlyBuffer creates another view of the same MemoryRef.
    pub fn as_read_only_buffer(&self) -> Result<Self, i32> {
        let mut error = 0;
        let buffer = unsafe { native_direct_buffer_duplicate(self.buffer.as_ptr(), &mut error) };
        if error == 0 {
            unsafe { (*(buffer.cast_mut().cast::<Buffer>())).read_only=true; }
            Ok(unsafe { Self::from_owned(buffer, self.cleaner) })
        } else {
            Err(error)
        }
    }
    /// Original DirectByteBuffer(length,address,fd,unmapper,readOnly) used by
    /// SharedMemory.map. Only its language-independent mapping metadata enters
    /// this owner; SharedMemory retains FD and mmap authority separately.
    /// # Safety
    /// Mapping is live for capacity bytes; cleanup owns its one original
    /// Unmapper and is resident/non-unwinding. Attachment is the SAME canonical
    /// FileDescriptor's resident referent/Closer lifetime, not an APP object or
    /// alternate descriptor. Explicit unmap invalidates aliases, not that FD.
    pub unsafe fn from_shared_memory(address:i64,capacity:i32,cleanup:Cleanup,
        attachment:std::sync::Arc<dyn Send+Sync>,read_only:bool,cleaner:CleanerDisposition)->Self {
        let memory=Box::into_raw(Box::new(MemoryRef{references:AtomicUsize::new(1),address,
            accessible:AtomicBool::new(true),freed:AtomicBool::new(false),cleanup:Some(cleanup),
            _attachment:Some(attachment)}));
        Self::from_owned(view(memory,0,-1,0,capacity,capacity,read_only),cleaner)
    }
    /// Original Buffer.position. Position does not copy/replace the mapping.
    pub fn position(&self,position:i32)->Result<(),i32>{
        match unsafe{native_direct_buffer_position(self.buffer.as_ptr(),position)}{0=>Ok(()),error=>Err(error)}
    }
    /// Original DirectByteBuffer.get(byte[],offset,length), at current position.
    /// The caller serializes this original per-view position as Java requires.
    /// # Safety
    /// Caller serializes this same buffer's accesses and does not race unmap.
    pub unsafe fn get_bytes(&self,output:&mut[u8])->Result<(),i32>{
        let buffer=&*self.buffer.as_ptr().cast::<Buffer>();
        if !(*buffer.memory).accessible.load(Ordering::Relaxed){return Err(1);}
        let position=buffer.position.load(Ordering::Relaxed);
        let limit=buffer.limit.load(Ordering::Relaxed);
        if output.len()>(limit-position).max(0)as usize{return Err(5);}
        let result=native_direct_buffer_read(self.buffer.as_ptr(),position,output.as_mut_ptr(),output.len()as i32);
        if result!=0{return Err(result);}
        buffer.position.store(position+output.len()as i32,Ordering::Relaxed);Ok(())
    }
    /// Original writable DirectByteBuffer.put(byte[],offset,length). Raw stores
    /// do not manufacture a mutable Rust slice over a shared ashmem mapping.
    /// # Safety
    /// Caller serializes this same writable buffer's accesses and no unmap races.
    pub unsafe fn put_bytes(&self,input:&[u8])->Result<(),i32>{
        let buffer=&*self.buffer.as_ptr().cast::<Buffer>();
        if !(*buffer.memory).accessible.load(Ordering::Relaxed){return Err(1);}
        if buffer.read_only{return Err(7);}
        let position=buffer.position.load(Ordering::Relaxed);
        let limit=buffer.limit.load(Ordering::Relaxed);
        if input.len()>(limit-position).max(0)as usize{return Err(6);}
        let address=(*buffer.memory).address.wrapping_add(i64::from(buffer.offset))
            .wrapping_add(i64::from(position))as usize as *mut u8;
        for(index,byte)in input.iter().enumerate(){std::ptr::write_volatile(address.add(index),*byte);}
        buffer.position.store(position+input.len()as i32,Ordering::Relaxed);Ok(())
    }
    /// Original NioUtils.freeDirectBuffer: clean this same MemoryRef's mapping
    /// once, then invalidate every duplicate/slice. Last reference is not unmap.
    /// # Safety
    /// No concurrent buffer access/duplicate may be in progress at explicit unmap.
    pub unsafe fn free(&self)->Result<(),Failure>{
        let memory=&*(*self.buffer.as_ptr().cast::<Buffer>()).memory;
        if !memory.freed.swap(true,Ordering::SeqCst){
            if let Some(cleanup)=&memory.cleanup{let failure=(cleanup.run)(cleanup.context);
                if !failure.payload.is_null(){return Err(failure);}}
        }
        self.finish_free();Ok(())
    }
    /// Original NioUtils.freeDirectBuffer, including this actual producer's Cleaner.clean.
    /// The opaque cleanup result is never interpreted by another producer. A failed print or
    /// Runtime.exit propagates before MemoryRef.free; a normal return invalidates all aliases.
    /// # Safety
    /// No access or duplicate/slice use races this explicit release of the same MemoryRef.
    pub unsafe fn clean(&self)->Result<(),UncaughtFailure>{
        if let Err(failure)=self.free(){
            if let Some(original)=(self.cleaner)(failure,false){return Err(original);}
            self.finish_free();
        }
        Ok(())
    }
    /// Completes MemoryRef.free only after the same Cleaner's failed Runnable
    /// disposition has returned normally. A print/exit failure skips this step.
    /// # Safety
    /// Called only by the original explicit-unmap caller after free's failure
    /// was consumed by Cleaner.clean and that invocation returned normally.
    pub unsafe fn finish_free(&self){
        let memory=&*(*self.buffer.as_ptr().cast::<Buffer>()).memory;
        memory.accessible.store(false,Ordering::Relaxed);
    }
    /// Same view capacity, independent of position/limit.
    pub fn capacity(&self) -> i32 {
        unsafe { (*self.buffer.as_ptr().cast::<Buffer>()).capacity }
    }
    /// Same original unchecked direct-buffer address/capacity used by Font.Builder's native call.
    /// # Safety
    /// Only raw reads permitted. The view remains strongly retained until the native
    /// consumer is finished with the address; external file changes retain original OS faults.
    pub unsafe fn native_memory(&self) -> (*const c_void, i64) {
        let buffer = &*self.buffer.as_ptr().cast::<Buffer>();
        let address = (*buffer.memory)
            .address
            .wrapping_add(i64::from(buffer.offset));
        (
            address as usize as *const c_void,
            i64::from(buffer.capacity),
        )
    }
    /// Writable direct-buffer address for the original JNI/native writer boundary.
    /// # Safety
    /// Caller serializes writes and all aliases, retains the buffer, and does not
    /// race explicit unmap. This supplies raw storage, never a Rust mutable slice.
    pub unsafe fn native_writable_memory(&self) -> Result<(*mut c_void, i64), i32> {
        let buffer = &*self.buffer.as_ptr().cast::<Buffer>();
        if !(*buffer.memory).accessible.load(Ordering::Relaxed) { return Err(1); }
        if buffer.read_only { return Err(7); }
        let (address, size) = self.native_memory();
        Ok((address.cast_mut(), size))
    }
}
impl Clone for MappedByteBuffer {
    fn clone(&self) -> Self {
        unsafe { native_direct_buffer_retain(self.buffer.as_ptr()) };
        Self {
            buffer: self.buffer,
            cleaner: self.cleaner,
        }
    }
}
impl Drop for MappedByteBuffer {
    fn drop(&mut self) {
        let failure = unsafe { native_direct_buffer_release(self.buffer.as_ptr()) };
        if !failure.payload.is_null() {
            let outcome = unsafe { (self.cleaner)(failure, true) };
            assert!(outcome.is_none(), "Drop cleaner must deliver its own uncaught completion");
        }
    }
}
fn retain_count(count: &AtomicUsize) {
    // Same overflow guard as Arc; live borrowed references prevent zero-to-one resurrection.
    if count.fetch_add(1, Ordering::Relaxed) > isize::MAX as usize { std::process::abort(); }
}
unsafe fn retain_memory(memory: *mut MemoryRef) -> *mut MemoryRef {
    retain_count(&(*memory).references); memory
}
fn view(
    memory: *mut MemoryRef,
    offset: i32,
    mark: i32,
    position: i32,
    limit: i32,
    capacity: i32,
    read_only: bool,
) -> *const c_void {
    Box::into_raw(Box::new(Buffer {
        references: AtomicUsize::new(1),
        memory,
        offset,
        capacity,
        mark: AtomicI32::new(mark),
        position: AtomicI32::new(position),
        limit: AtomicI32::new(limit),
        big: AtomicBool::new(true),
        read_only,
    }))
    .cast()
}
/// # Safety
/// capacity >= 0; address is the original mapped buffer address. Optional cleanup transfers
/// one context and may run on any releasing thread, without unwinding across C.
#[no_mangle]
pub unsafe extern "C" fn native_direct_buffer_mapped(
    address: i64,
    capacity: i32,
    cleanup: *const Cleanup,
) -> *const c_void {
    let cleanup = if cleanup.is_null() {
        None
    } else {
        Some(std::ptr::read(cleanup))
    };
    let memory = Box::into_raw(Box::new(MemoryRef {
        references: AtomicUsize::new(1),
        address,
        accessible: AtomicBool::new(true),
        freed: AtomicBool::new(false),
        cleanup,
        _attachment: None,
    }));
    view(memory, 0, -1, 0, capacity, capacity, true)
}
/// # Safety
/// buffer is borrowed live storage; creates one additional reference to the same view.
#[no_mangle]
pub unsafe extern "C" fn native_direct_buffer_retain(buffer: *const c_void) {
    retain_count(&(*buffer.cast::<Buffer>()).references);
}
/// # Safety
/// Consumes one reference. A returned cleanup failure MUST be routed to the original
/// Cleaner fatal Runtime boundary. No user IOException recovery is permitted for it.
#[no_mangle]
pub unsafe extern "C" fn native_direct_buffer_release(buffer: *const c_void) -> Failure {
    if (*buffer.cast::<Buffer>()).references.fetch_sub(1, Ordering::Release) == 1 {
        fence(Ordering::Acquire);
        let buffer = Box::from_raw(buffer as *mut Buffer);
        if (*buffer.memory).references.fetch_sub(1, Ordering::Release) == 1 {
            fence(Ordering::Acquire);
            let memory = Box::from_raw(buffer.memory);
            if !memory.freed.swap(true,Ordering::SeqCst){
                if let Some(cleanup) = memory.cleanup { return (cleanup.run)(cleanup.context); }
            }
        }
    }
    Failure::success()
}
/// # Safety
/// buffer is borrowed live storage and state writable. Fields are original per-view state.
#[no_mangle]
pub unsafe extern "C" fn native_direct_buffer_state(buffer: *const c_void, state: *mut State) {
    let b = &*buffer.cast::<Buffer>();
    *state = State {
        position: b.position.load(Ordering::Relaxed),
        limit: b.limit.load(Ordering::Relaxed),
        capacity: b.capacity,
        big_endian: b.big.load(Ordering::Relaxed),
    };
}
/// # Safety
/// buffer is a borrowed live view.
#[no_mangle]
pub unsafe extern "C" fn native_direct_buffer_position(
    buffer: *const c_void,
    position: i32,
) -> i32 {
    let b = &*buffer.cast::<Buffer>();
    if position < 0 || position > b.limit.load(Ordering::Relaxed) {
        return 3;
    }
    b.position.store(position, Ordering::Relaxed);
    if b.mark.load(Ordering::Relaxed) > position {
        b.mark.store(-1, Ordering::Relaxed);
    }
    0
}
/// # Safety
/// buffer is a borrowed live view.
#[no_mangle]
pub unsafe extern "C" fn native_direct_buffer_limit(buffer: *const c_void, limit: i32) -> i32 {
    let b = &*buffer.cast::<Buffer>();
    if limit < 0 || limit > b.capacity { return 4; }
    b.limit.store(limit, Ordering::Relaxed);
    if b.position.load(Ordering::Relaxed) > limit { b.position.store(limit, Ordering::Relaxed); }
    if b.mark.load(Ordering::Relaxed) > limit { b.mark.store(-1, Ordering::Relaxed); }
    0
}
/// # Safety
/// buffer is a borrowed live view.
#[no_mangle]
pub unsafe extern "C" fn native_direct_buffer_order(buffer: *const c_void, big_endian: bool) {
    (*buffer.cast::<Buffer>()).big.store(big_endian, Ordering::Relaxed);
}
/// # Safety
/// buffer is borrowed live storage; error writable; transfers one new view reference.
#[no_mangle]
pub unsafe extern "C" fn native_direct_buffer_duplicate(
    buffer: *const c_void,
    error: *mut i32,
) -> *const c_void {
    let b = &*buffer.cast::<Buffer>();
    *error = 0;
    if (*b.memory).freed.load(Ordering::Relaxed) {
        *error = 1;
        return std::ptr::null();
    }
    view(
        retain_memory(b.memory),
        b.offset,
        b.mark.load(Ordering::Relaxed),
        b.position.load(Ordering::Relaxed),
        b.limit.load(Ordering::Relaxed),
        b.capacity,
        b.read_only,
    )
}
/// # Safety
/// buffer is borrowed live storage; error writable; transfers one new view reference.
#[no_mangle]
pub unsafe extern "C" fn native_direct_buffer_slice(
    buffer: *const c_void,
    error: *mut i32,
) -> *const c_void {
    let b = &*buffer.cast::<Buffer>();
    *error = 0;
    if !(*b.memory).accessible.load(Ordering::Relaxed) {
        *error = 1;
        return std::ptr::null();
    }
    let position = b.position.load(Ordering::Relaxed);
    let limit = b.limit.load(Ordering::Relaxed);
    let remaining = if position <= limit {
        limit - position
    } else {
        0
    };
    view(
        retain_memory(b.memory),
        b.offset.wrapping_add(position),
        -1,
        0,
        remaining,
        remaining,
        b.read_only,
    )
}
/// # Safety
/// buffer is borrowed throughout; output holds length writable bytes and does not alias
/// mapped storage. Original OS faults from externally invalidated mapping are not hidden.
#[no_mangle]
pub unsafe extern "C" fn native_direct_buffer_read(
    buffer: *const c_void,
    index: i32,
    output: *mut u8,
    length: i32,
) -> i32 {
    let b = &*buffer.cast::<Buffer>();
    if !(*b.memory).accessible.load(Ordering::Relaxed) {
        return 1;
    }
    let limit = b.limit.load(Ordering::Relaxed);
    if index < 0 || length < 0 || index > limit || length > limit - index {
        return 2;
    }
    // Raw per-byte loads preserve mutable mmap semantics without manufacturing shared Rust
    // references over OS-backed memory. Views keep the allocation live for the whole access.
    let address = (*b.memory)
        .address
        .wrapping_add(b.offset as i64)
        .wrapping_add(index as i64);
    for i in 0..length as usize {
        output.add(i).write(std::ptr::read_volatile(
            (address as usize as *const u8).wrapping_add(i),
        ));
    }
    0
}
