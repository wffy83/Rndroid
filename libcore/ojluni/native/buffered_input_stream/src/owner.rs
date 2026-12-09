/*
 * Copyright (c) 1994, 2020, Oracle and/or its affiliates. All rights reserved.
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

//! java/io/BufferedInputStream.java's complete buffering, mark and release owner.
//! A private recursive read lock preserves actual input-callback reentry and the
//! ProcessPipeInputStream reaper domain. Short buf/in publication locks never
//! span callbacks; close never waits for the read lock or frees an in-flight buffer.
//! The Android typed path passes its same fixed ByteArray to the actual input.
//! Legacy FIS C callers retain their existing raw-array ABI, not an IO authority.
//!
//! Guide §11: read/read1/fill/skip retain the original evaluation and mutation
//! prefixes, including available after a successful bulk prefix and pos re-read
//! after input callbacks. mark invalidation is only fill's no-space branch;
//! EOF/errors do not eagerly invalidate it. close unpublishes buf then in once,
//! before virtual close; errors never reopen either field. No new thread, Binder
//! call, identity change, ABI, finalizer or GC is introduced. The existing FIS
//! last-holder RAII boundary remains its resource owner; BIS has no finalizer.
//! Tests: harmony BufferedInputStreamTest, OldAndroidBufferedInputStreamTest,
//! and this batch's OldInputStreamTest mark/markSupported/reset methods.
#![allow(missing_docs)]
// File-stream Host carriers already use this shared provider; retain its native link.

#[cfg(native_core_oj_image)]
use crate::native_core_oj as core_oj_root;
#[cfg(not(native_core_oj_image))]
use crate as core_oj_root;
#[cfg(not(native_core_oj_image))]
extern crate self as native_buffered_input_stream;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(not(target_os = "android"))]
extern crate native_unix_file_system;

use crate::native_buffered_input_stream_abi::{Failure, ReadResult as InputReadResult, Result as AbiResult};
#[cfg(native_framework_libcore)]
use core_oj_root::native_file_input_stream as fis;
#[cfg(not(native_framework_libcore))]
use native_file_input_stream_abi as fis;
use native_handler_runtime::CallbackFailure;
use parking_lot::ReentrantMutex;
use std::{
    cell::{Cell, UnsafeCell},
    ffi::c_void,
    ptr,
    sync::{Arc, Mutex},
};
const CAPACITY: usize = 8192;
/// buf / fixed primitive allocation / member plus in-flight snapshots / close,
/// growth replacement or last independent holder. No primitive loan crosses a
/// typed virtual input call. Raw is solely the existing FIS C-array boundary.
enum Buffer {
    Raw(UnsafeCell<Box<[u8]>>),
    #[cfg(target_os = "android")]
    Shared(ByteArray),
}
// Raw elements are accessed only under this stream's recursive read lock;
// close only unpublishes the Arc. Shared elements use their own short data lock.
unsafe impl Send for Buffer {}
unsafe impl Sync for Buffer {}
impl Buffer {
    fn raw(size: i32) -> std::result::Result<Self, ()> {
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(size as usize).map_err(|_| ())?;
        bytes.resize(size as usize, 0);
        Ok(Self::Raw(UnsafeCell::new(bytes.into_boxed_slice())))
    }
    fn new(size: i32) -> std::result::Result<Self, CallbackFailure> {
        #[cfg(target_os = "android")]
        {
            ByteArray::new(size)
                .map(Self::Shared)
                .map_err(|_| native_throwable_sdk::out_of_memory_failure())
        }
        #[cfg(not(target_os = "android"))]
        {
            Self::raw(size).map_err(|_| native_throwable_sdk::out_of_memory_failure())
        }
    }
    fn len(&self) -> i32 {
        match self {
            Self::Raw(bytes) => unsafe { (&*bytes.get()).len() as i32 },
            #[cfg(target_os = "android")]
            Self::Shared(bytes) => bytes.len(),
        }
    }
    unsafe fn get(&self, position: i32) -> u8 {
        match self {
            Self::Raw(bytes) => (*bytes.get())[position as usize],
            #[cfg(target_os = "android")]
            Self::Shared(bytes) => bytes.get(position).expect("range already checked"),
        }
    }
    unsafe fn move_prefix(
        &self,
        position: i32,
        count: i32,
    ) -> std::result::Result<(), CallbackFailure> {
        // Reentrant input reads can increase pos/count beyond this allocation.
        // Preserve System.arraycopy's failure before changing pos or markpos.
        if position < 0
            || count < 0
            || position > self.len()
            || count > self.len() - position
            || count > self.len()
        {
            return Err(arraycopy_error(self.len(), position, self.len(), 0, count));
        }
        match self {
            Self::Raw(bytes) => {
                (*bytes.get()).copy_within(position as usize..(position + count) as usize, 0)
            }
            #[cfg(target_os = "android")]
            Self::Shared(bytes) => bytes
                .copy_from(0, Some(bytes), position, count)
                .map_err(|_| arraycopy_error(bytes.len(), position, bytes.len(), 0, count))?,
        }
        Ok(())
    }
    unsafe fn grow(&self, size: i32, count: i32) -> std::result::Result<Self, CallbackFailure> {
        // Original allocation precedes System.arraycopy's source/dest checks.
        let result = match self {
            Self::Raw(_) => {
                Self::raw(size).map_err(|_| native_throwable_sdk::out_of_memory_failure())?
            }
            #[cfg(target_os = "android")]
            Self::Shared(_) => Self::new(size)?,
        };
        if count < 0 || count > self.len() || count > size {
            return Err(arraycopy_error(self.len(), 0, size, 0, count));
        }
        match (self, &result) {
            (Self::Raw(source), Self::Raw(target)) => ptr::copy_nonoverlapping(
                (*source.get()).as_ptr(),
                (*target.get()).as_mut_ptr(),
                count as usize,
            ),
            #[cfg(target_os = "android")]
            (Self::Shared(source), Self::Shared(target)) => target
                .copy_from(0, Some(source), 0, count)
                .map_err(|_| arraycopy_error(source.len(), 0, target.len(), 0, count))?,
            #[cfg(target_os = "android")]
            _ => unreachable!("growth preserves the original buffer representation"),
        }
        Ok(result)
    }
    unsafe fn copy_to_raw(&self, position: i32, target: *mut u8, count: i32) {
        match self {
            Self::Raw(bytes) => ptr::copy(
                (*bytes.get()).as_ptr().add(position as usize),
                target,
                count as usize,
            ),
            #[cfg(target_os = "android")]
            Self::Shared(bytes) => bytes.with_bytes(|bytes| {
                ptr::copy(
                    bytes.as_ptr().add(position as usize),
                    target,
                    count as usize,
                )
            }),
        }
    }
    #[cfg(target_os = "android")]
    unsafe fn copy_to_array(
        &self,
        position: i32,
        target: &ByteArray,
        offset: i32,
        count: i32,
    ) -> std::result::Result<(), CallbackFailure> {
        match self {
            Self::Shared(bytes) => target
                .copy_from(offset, Some(bytes), position, count)
                .map_err(|_| {
                    native_throwable_sdk::array_index_out_of_bounds_message(Some(
                        &format!(
                    "src.length={} srcPos={position} dst.length={} dstPos={offset} length={count}",
                    bytes.len(),target.len())
                        .to_utf16_vec(),
                    ))
                }),
            Self::Raw(bytes) => {
                target.with_bytes_mut(|target| {
                    ptr::copy(
                        (*bytes.get()).as_ptr().add(position as usize),
                        target.as_mut_ptr().add(offset as usize),
                        count as usize,
                    )
                });
                Ok(())
            }
        }
    }
}
fn arraycopy_error(
    source: i32,
    source_position: i32,
    target: i32,
    target_position: i32,
    count: i32,
) -> CallbackFailure {
    native_throwable_sdk::array_index_out_of_bounds_message(Some(&format!(
        "src.length={source} srcPos={source_position} dst.length={target} dstPos={target_position} length={count}"
    ).to_utf16_vec()))
}
/// Same fixed primitive array shared by the original Core stream owners.
#[cfg(target_os = "android")]
pub use crate::native_byte_array_storage::ByteArray;
/// Actual InputStream virtual calls used by the Core stream owners and their
/// Android consumers. Frame owns AutoCloseInputStream's overrides.
pub trait InputStream: Send + Sync {
    /// Same original bulk read; callback runs within the caller's BIS monitor.
    /// # Safety
    /// bytes is writable for length; offset/count follow the same original bounds.
    /// Keep the actual receiver and mapping aliases valid/serialized throughout
    /// dispatched IO; alias access must not be required for that IO to complete.
    unsafe fn read(
        &self,
        bytes: *mut u8,
        length: usize,
        offset: i32,
        count: i32,
    ) -> std::result::Result<i32, CallbackFailure>;
    /// Original abstract single-byte read, implemented by each actual receiver.
    /// # Safety
    /// Retain the receiver and meet its original Native access/mapping conditions.
    #[cfg(target_os = "android")]
    unsafe fn read_one(&self) -> std::result::Result<i32, CallbackFailure>;
    /// Original virtual read(byte[],off,len) with the actual aliased byte array.
    /// No array/field loan spans the implementation's policy or user callbacks.
    /// # Safety
    /// Meet the receiver's Native mapping/access conditions and serialize the
    /// same array's aliases through each blocking primitive IO interval; avoid
    /// cycles in which such an alias access is required to complete that IO.
    #[cfg(target_os = "android")]
    unsafe fn read_array(
        &self,
        bytes: Option<&ByteArray>,
        offset: i32,
        count: i32,
    ) -> std::result::Result<i32, CallbackFailure>;
    /// Original independently overridable one-array overload.
    /// # Safety
    /// Preserve the actual receiver's Native conditions through its virtual read.
    #[cfg(target_os = "android")]
    unsafe fn read_all(
        &self,
        bytes: Option<&ByteArray>,
    ) -> std::result::Result<i32, CallbackFailure> {
        let length = bytes
            .ok_or_else(|| {
                native_throwable_sdk::null_pointer_message(Some(
                    &"Attempt to get length of null array".to_utf16_vec(),
                ))
            })?
            .len();
        self.read_array(bytes, 0, length)
    }
    /// Original InputStream.skip virtual call. Its inherited implementation
    /// discards at most 2048 bytes per read, propagating the actual failure.
    /// # Safety
    /// Same original receiver conditions hold through every dispatched read.
    unsafe fn skip(&self, count: i64) -> std::result::Result<i64, CallbackFailure> {
        if count <= 0 {
            return Ok(0);
        }
        let length = count.min(2048) as usize;
        #[cfg(target_os = "android")]
        let bytes = ByteArray::new(length as i32)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        #[cfg(not(target_os = "android"))]
        let mut bytes = {
            let mut bytes = Vec::new();
            bytes
                .try_reserve_exact(length)
                .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            bytes.resize(length, 0);
            bytes
        };
        let mut remaining = count;
        while remaining > 0 {
            let wanted = remaining.min(length as i64) as i32;
            #[cfg(target_os = "android")]
            let read = self.read_array(Some(&bytes), 0, wanted)?;
            #[cfg(not(target_os = "android"))]
            let read = self.read(bytes.as_mut_ptr(), length, 0, wanted)?;
            if read < 0 {
                break;
            }
            remaining -= i64::from(read);
        }
        Ok(count - remaining)
    }
    /// The actual original FileInputStream base, only for Android's existing
    /// instanceof/getFD consumers. FIS subclasses return their same canonical
    /// base; callers retain and dispatch IO on the original receiver. This is
    /// neither file-type inference nor permission to replace its read/close.
    #[cfg(target_os = "android")]
    fn file_input_stream(&self) -> Option<core_oj_root::native_file_input_stream::FileInputStream> {
        None
    }
    /// InputStream's original default is unsupported, not an unimplemented path.
    fn mark_supported(&self) -> bool {
        false
    }
    /// Original synchronized no-op. No state or lock is needed without effects.
    fn mark(&self, _read_limit: i32) -> std::result::Result<(), CallbackFailure> {
        Ok(())
    }
    /// Original InputStream.reset always throws this IOException.
    fn reset(&self) -> std::result::Result<(), CallbackFailure> {
        Err(native_throwable_sdk::io_message(Some(
            &"mark/reset not supported".to_utf16_vec(),
        )))
    }
    /// Original input's available, not a synthesized EOF test.
    fn available(&self) -> std::result::Result<i32, CallbackFailure>;
    /// Original input close at the successful buf publication point.
    fn close(&self) -> std::result::Result<(), CallbackFailure>;
}
enum Input {
    File(*const c_void),
    Original(Arc<dyn InputStream>),
}
unsafe impl Send for Input {}
unsafe impl Sync for Input {}
impl Drop for Input {
    fn drop(&mut self) {
        unsafe {
            if let Self::File(stream) = self {
                fis::native_file_input_stream_release(*stream);
            }
        }
    }
}
struct Result {
    code: i32,
    input: InputReadResult,
    original: Option<CallbackFailure>,
}
impl Result {
    fn input(input: InputReadResult) -> Self {
        Self {
            code: 0,
            input,
            original: None,
        }
    }
    fn value(count: i32) -> Self {
        Self::input(InputReadResult::value(count))
    }
    fn closed() -> Self {
        Self::failure(1)
    }
    fn failure(code: i32) -> Self {
        Self {
            code,
            input: InputReadResult::value(0),
            original: None,
        }
    }
    fn original(value: std::result::Result<i32, CallbackFailure>) -> Self {
        match value {
            Ok(count) => Self::value(count),
            Err(original) => Self {
                code: 5,
                input: InputReadResult::value(0),
                original: Some(original),
            },
        }
    }
    fn into_abi(self) -> AbiResult {
        assert!(
            self.original.is_none(),
            "only the original file constructor issues ABI handles"
        );
        AbiResult {
            code: self.code,
            input: self.input,
        }
    }
    fn into_count(self) -> std::result::Result<i32, CallbackFailure> {
        if let Some(original) = self.original {
            return Err(original);
        }
        if self.code == 0 && self.input.kind == 0 {
            return Ok(self.input.count);
        }
        if self.code == 1 {
            return Err(native_throwable_sdk::io_message(Some(
                &"Stream closed".to_utf16_vec(),
            )));
        }
        let original = if self.code == 0 {
            SdkOriginalError::Read(self.input)
        } else {
            return Err(match self.code {
                2 => native_throwable_sdk::null_pointer_message(Some(
                    &"Attempt to get length of null array".to_utf16_vec(),
                )),
                3 => native_throwable_sdk::index_out_of_bounds_failure(),
                4 => native_throwable_sdk::array_index_out_of_bounds_message(None),
                _ => unreachable!("all BufferedInputStream failures are explicit"),
            });
        };
        Err(stream_error(original))
    }
}
/// Transfers the same original FIS producer failure at a direct platform Rust call.
/// No new capture/type inference or IO state is introduced.
pub fn stream_error(error: SdkOriginalError) -> CallbackFailure {
    match error.into_uncaught() {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(original) => CallbackFailure::new(original),
    }
}
#[cfg(not(native_framework_libcore))]
impl InputStream for native_file_input_stream_client::FileInputStream {
    #[cfg(target_os = "android")]
    fn file_input_stream(&self) -> Option<core_oj_root::native_file_input_stream::FileInputStream> {
        // Same Core allocation and descriptor; transfer this retained reference
        // into the direct Rust representation, without constructing another FIS.
        unsafe {
            fis::native_file_input_stream_retain(self.as_raw());
            Some(core_oj_root::native_file_input_stream::FileInputStream::from_owned_handle(self.as_raw()))
        }
    }
    unsafe fn read(
        &self,
        bytes: *mut u8,
        length: usize,
        offset: i32,
        count: i32,
    ) -> std::result::Result<i32, CallbackFailure> {
        self.read_region(bytes, length, offset, count)
            .map_err(stream_error)
    }
    #[cfg(target_os = "android")]
    unsafe fn read_one(&self) -> std::result::Result<i32, CallbackFailure> {
        core_oj_root::native_file_input_stream::read_single_byte_with(|bytes| self.read_array(Some(bytes), 0, 1))
    }
    #[cfg(target_os = "android")]
    unsafe fn read_array(
        &self,
        bytes: Option<&ByteArray>,
        offset: i32,
        count: i32,
    ) -> std::result::Result<i32, CallbackFailure> {
        core_oj_root::native_file_input_stream::read_array(self.as_raw(), bytes, offset, count)
    }
    unsafe fn skip(&self, count: i64) -> std::result::Result<i64, CallbackFailure> {
        native_file_input_stream_client::FileInputStream::skip(self, count).map_err(stream_error)
    }
    fn available(&self) -> std::result::Result<i32, CallbackFailure> {
        native_file_input_stream_client::FileInputStream::available(self).map_err(stream_error)
    }
    fn close(&self) -> std::result::Result<(), CallbackFailure> {
        native_file_input_stream_client::FileInputStream::close(self).map_err(stream_error)
    }
}
#[cfg(target_os = "android")]
impl InputStream for core_oj_root::native_file_input_stream::FileInputStream {
    fn file_input_stream(&self) -> Option<core_oj_root::native_file_input_stream::FileInputStream> {
        Some(self.clone())
    }
    unsafe fn read(
        &self,
        bytes: *mut u8,
        length: usize,
        offset: i32,
        count: i32,
    ) -> std::result::Result<i32, CallbackFailure> {
        self.read_region(bytes, length, offset, count)
            .map_err(stream_error)
    }
    unsafe fn read_one(&self) -> std::result::Result<i32, CallbackFailure> {
        core_oj_root::native_file_input_stream::read_single_byte_with(|bytes| {
            core_oj_root::native_file_input_stream::read_array(self.as_raw(), Some(bytes), 0, 1)
        })
    }
    unsafe fn read_array(
        &self,
        bytes: Option<&ByteArray>,
        offset: i32,
        count: i32,
    ) -> std::result::Result<i32, CallbackFailure> {
        core_oj_root::native_file_input_stream::read_array(self.as_raw(), bytes, offset, count)
    }
    unsafe fn skip(&self, count: i64) -> std::result::Result<i64, CallbackFailure> {
        self.skip(count).map_err(stream_error)
    }
    fn available(&self) -> std::result::Result<i32, CallbackFailure> {
        self.available().map_err(stream_error)
    }
    fn close(&self) -> std::result::Result<(), CallbackFailure> {
        self.close().map_err(stream_error)
    }
}
enum CloseResult {
    File(Failure),
    Original(std::result::Result<(), CallbackFailure>),
}
impl Input {
    unsafe fn skip(&self, count: i64) -> std::result::Result<i64, CallbackFailure> {
        match self {
            Self::Original(input) => input.skip(count),
            Self::File(stream) => unsafe {
                // Borrow the existing same Core stream; no descriptor dup or
                // reopen. Its own skip preserves seek/ESPIPE/BlockGuard order.
                #[cfg(native_framework_libcore)]
                let input = fis::FileInputStream::retain_handle(*stream);
                #[cfg(not(native_framework_libcore))]
                let input = {
                    fis::native_file_input_stream_retain(*stream);
                    native_file_input_stream_client::FileInputStream::from_owned_handle(*stream)
                };
                input.skip(count).map_err(stream_error)
            },
        }
    }
    unsafe fn read(&self, bytes: *mut u8, length: usize, offset: i32, count: i32) -> Result {
        match self {
            Self::File(stream) => Result::input(fis::native_file_input_stream_read(
                *stream, bytes, length, offset, count,
            )),
            Self::Original(input) => Result::original(input.read(bytes, length, offset, count)),
        }
    }
    #[cfg(target_os = "android")]
    unsafe fn read_array(
        &self,
        bytes: Option<&ByteArray>,
        offset: i32,
        count: i32,
    ) -> std::result::Result<i32, CallbackFailure> {
        match self {
            Self::Original(input) => input.read_array(bytes, offset, count),
            Self::File(stream) => {
                core_oj_root::native_file_input_stream::read_array(*stream, bytes, offset, count)
            }
        }
    }
    fn available(&self) -> Result {
        match self {
            Self::File(stream) => {
                Result::input(unsafe { fis::native_file_input_stream_available(*stream) })
            }
            Self::Original(input) => Result::original(input.available()),
        }
    }
    fn close(&self) -> CloseResult {
        match self {
            Self::File(stream) => {
                CloseResult::File(unsafe { fis::native_file_input_stream_close(*stream) })
            }
            Self::Original(input) => CloseResult::Original(input.close()),
        }
    }
}
/// Same Core BufferedInputStream algorithm and buffer over one actual original
/// InputStream subclass. No new C ABI or APP implementation is introduced.
pub struct BufferedInputStream(Arc<Stream>);
/// Original subclass access to FilterInputStream.in and BufferedInputStream.buf.
/// This view exists only while the same original recursive read lock is held;
/// no native reference-storage/array loan survives a virtual IO call.
pub struct InputFields<'a>(&'a Stream);
/// One retained actual input reference selected from the original `in` field.
pub struct InputReference(Arc<Input>);
impl InputReference {
    #[cfg(target_os = "android")]
    pub unsafe fn read_array(
        &self,
        bytes: Option<&ByteArray>,
        offset: i32,
        count: i32,
    ) -> std::result::Result<i32, CallbackFailure> {
        self.0.read_array(bytes, offset, count)
    }
    pub fn available(&self) -> std::result::Result<i32, CallbackFailure> {
        self.0.available().into_count()
    }
    pub fn close(&self) -> std::result::Result<(), CallbackFailure> {
        match self.0.close() {
            CloseResult::Original(result) => result,
            CloseResult::File(error) if error.payload.is_null() => Ok(()),
            CloseResult::File(error) => Err(stream_error(SdkOriginalError::Close(error))),
        }
    }
}
impl InputFields<'_> {
    pub fn input(&self) -> Option<InputReference> {
        self.0.input().map(InputReference)
    }
    pub fn replace_input(&self, input: Option<Arc<dyn InputStream>>) {
        let input = input.map(|input| Arc::new(Input::Original(input)));
        let old = std::mem::replace(&mut *self.0.input.lock().unwrap(), input);
        drop(old);
    }
    pub fn buffer_is_closed(&self) -> bool {
        self.0.buffer().is_none()
    }
    /// Retains the same protected fixed byte[] for an original subclass. Growth
    /// replaces the field without changing an independently retained old array.
    #[cfg(target_os = "android")]
    pub fn buffer(&self) -> Option<ByteArray> {
        match self.0.buffer().as_deref() {
            Some(Buffer::Shared(bytes)) => Some(bytes.clone()),
            _ => None,
        }
    }
}
impl BufferedInputStream {
    /// Original synchronized subclass body, sharing the same private read lock
    /// as blocking read. close independently publishes null buf/in.
    pub fn with_input_lock<T>(&self, body: impl FnOnce(&InputFields<'_>) -> T) -> T {
        let _monitor = self.0.read_lock.lock();
        body(&InputFields(&self.0))
    }
    /// Original default-sized constructor over the actual retained input.
    pub fn new(input: Arc<dyn InputStream>) -> std::result::Result<Self, CallbackFailure> {
        Self::new_sized(Some(input), CAPACITY as i32)
    }
    /// Original nullable-input, explicit-size constructor. Size validation occurs
    /// before allocation; a null input is diagnosed only at its original use.
    pub fn new_sized(
        input: Option<Arc<dyn InputStream>>,
        size: i32,
    ) -> std::result::Result<Self, CallbackFailure> {
        if size <= 0 {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"Buffer size <= 0".to_utf16_vec(),
            )));
        }
        let buffer = Buffer::new(size)?;
        Ok(Self(Arc::new(Stream {
            read_lock: ReentrantMutex::new(()),
            buffer: Mutex::new(Some(Arc::new(buffer))),
            input: Mutex::new(input.map(|input| Arc::new(Input::Original(input)))),
            pos: Cell::new(0),
            count: Cell::new(0),
            markpos: Cell::new(-1),
            marklimit: Cell::new(0),
        })))
    }
    /// Original mark changes its fields even after close; reset still rejects it.
    pub fn mark(&self, read_limit: i32) -> std::result::Result<(), CallbackFailure> {
        let _read = self.0.read_lock.lock();
        self.0.marklimit.set(read_limit);
        self.0.markpos.set(self.0.pos.get());
        Ok(())
    }
    /// Reset keeps the mark available for subsequent resets, including EOF.
    pub fn reset(&self) -> std::result::Result<(), CallbackFailure> {
        let _read = self.0.read_lock.lock();
        if self.0.buffer().is_none() {
            return Result::closed().into_count().map(|_| ());
        }
        if self.0.markpos.get() < 0 {
            return Err(native_throwable_sdk::io_message(Some(
                &"Resetting to invalid mark".to_utf16_vec(),
            )));
        }
        self.0.pos.set(self.0.markpos.get());
        Ok(())
    }
    pub fn mark_supported(&self) -> bool {
        true
    }
    /// Original synchronized read(), including input EOF/error dispatch.
    /// # Safety
    /// The wrapped receiver's Native access/mapping conditions hold during read.
    pub unsafe fn read_byte(&self) -> std::result::Result<i32, CallbackFailure> {
        unsafe { self.0.read_byte().into_count() }
    }
    /// Original independent close publication and virtual input close.
    pub fn close(&self) -> std::result::Result<(), CallbackFailure> {
        match unsafe { self.0.close() } {
            CloseResult::Original(result) => result,
            CloseResult::File(error) if error.payload.is_null() => Ok(()),
            CloseResult::File(error) => Err(stream_error(SdkOriginalError::Close(error))),
        }
    }
}
impl InputStream for BufferedInputStream {
    unsafe fn read(
        &self,
        bytes: *mut u8,
        length: usize,
        offset: i32,
        count: i32,
    ) -> std::result::Result<i32, CallbackFailure> {
        self.0.read(bytes, length, offset, count).into_count()
    }
    #[cfg(target_os = "android")]
    unsafe fn read_one(&self) -> std::result::Result<i32, CallbackFailure> {
        self.read_byte()
    }
    #[cfg(target_os = "android")]
    unsafe fn read_array(
        &self,
        bytes: Option<&ByteArray>,
        offset: i32,
        count: i32,
    ) -> std::result::Result<i32, CallbackFailure> {
        unsafe { self.0.read_array(bytes, offset, count) }
    }
    unsafe fn skip(&self, count: i64) -> std::result::Result<i64, CallbackFailure> {
        let _read = self.0.read_lock.lock();
        if self.0.buffer().is_none() {
            return Result::closed().into_count().map(i64::from);
        }
        if count <= 0 {
            return Ok(0);
        }
        let mut available = self.0.count.get().wrapping_sub(self.0.pos.get());
        if available <= 0 {
            if self.0.markpos.get() < 0 {
                return match self.0.input() {
                    Some(input) => input.skip(count),
                    None => Result::closed().into_count().map(i64::from),
                };
            }
            self.0.fill().into_count()?;
            available = self.0.count.get().wrapping_sub(self.0.pos.get());
            if available <= 0 {
                return Ok(0);
            }
        }
        let skipped = i64::from(available).min(count);
        self.0
            .pos
            .set(self.0.pos.get().wrapping_add(skipped as i32));
        Ok(skipped)
    }
    fn mark_supported(&self) -> bool {
        true
    }
    fn mark(&self, read_limit: i32) -> std::result::Result<(), CallbackFailure> {
        self.mark(read_limit)
    }
    fn reset(&self) -> std::result::Result<(), CallbackFailure> {
        self.reset()
    }
    fn available(&self) -> std::result::Result<i32, CallbackFailure> {
        unsafe { self.0.available().into_count() }
    }
    fn close(&self) -> std::result::Result<(), CallbackFailure> {
        BufferedInputStream::close(self)
    }
}
/// Reference fields:
/// - buffer / fixed allocation / member / read-ahead and marked contents / close,
///   growth replacement or final holder; snapshots retain an in-flight allocation.
/// - input / actual source / member / virtual IO and resource close / successful
///   close publication, original pipe source replacement, or final holder.
/// - read_lock / private Native recursive lock / member / same original read and
///   pipe-reaper exclusion / stream retirement. close never acquires it.
/// Scalar cells are accessed only under read_lock. Short reference locks end
/// before virtual calls and before releasing displaced input references.
struct Stream {
    read_lock: ReentrantMutex<()>,
    buffer: Mutex<Option<Arc<Buffer>>>,
    input: Mutex<Option<Arc<Input>>>,
    pos: Cell<i32>,
    count: Cell<i32>,
    markpos: Cell<i32>,
    marklimit: Cell<i32>,
}
unsafe impl Send for Stream {}
unsafe impl Sync for Stream {}
impl Stream {
    fn buffer(&self) -> Option<Arc<Buffer>> {
        self.buffer.lock().unwrap().clone()
    }
    fn input(&self) -> Option<Arc<Input>> {
        self.input.lock().unwrap().clone()
    }
    unsafe fn fill(&self) -> Result {
        let Some(mut buffer) = self.buffer() else {
            return Result::closed();
        };
        if self.markpos.get() < 0 {
            self.pos.set(0)
        } else if self.pos.get() >= buffer.len() {
            if self.markpos.get() > 0 {
                let count = self.pos.get() - self.markpos.get();
                if let Err(error) = buffer.move_prefix(self.markpos.get(), count) {
                    return Result::original(Err(error));
                }
                self.pos.set(count);
                self.markpos.set(0);
            } else if buffer.len() >= self.marklimit.get() {
                self.markpos.set(-1);
                self.pos.set(0);
            } else {
                // ArraysSupport.newLength(pos,1,pos), then cap at marklimit.
                // pos is a positive original array length; use a wide sum to
                // preserve its MAX_ARRAY_LENGTH/hugeLength arithmetic safely.
                let preferred = i64::from(self.pos.get()) * 2;
                let minimum = i64::from(self.pos.get()) + 1;
                if minimum > i64::from(i32::MAX) {
                    return Result::original(Err(native_throwable_sdk::out_of_memory_message(
                        Some(
                            &format!("Required array length {} + 1 is too large", self.pos.get())
                                .to_utf16_vec(),
                        ),
                    )));
                }
                let soft = i64::from(i32::MAX - 8);
                let size = if preferred <= soft {
                    preferred as i32
                } else {
                    minimum.max(soft) as i32
                }
                .min(self.marklimit.get());
                let next = match buffer.grow(size, self.pos.get()) {
                    Ok(next) => Arc::new(next),
                    Err(error) => return Result::original(Err(error)),
                };
                let old = {
                    let mut published = self.buffer.lock().unwrap();
                    if published.is_none() {
                        return Result::closed();
                    }
                    // The read lock excludes another grow; only close can
                    // unpublish while allocation/copy is in progress.
                    published.replace(next.clone())
                };
                drop(old);
                buffer = next;
            }
        }
        self.count.set(self.pos.get());
        let Some(input) = self.input() else {
            return Result::closed();
        };
        let offset = self.pos.get();
        let count = buffer.len() - offset;
        let result = match &*buffer {
            #[cfg(target_os = "android")]
            Buffer::Shared(bytes) => Result::original(input.read_array(Some(bytes), offset, count)),
            Buffer::Raw(bytes) => input.read(
                (*bytes.get()).as_mut_ptr(),
                buffer.len() as usize,
                offset,
                count,
            ),
        };
        if result.code == 0 && result.input.kind == 0 && result.input.count > 0 {
            self.count
                .set(result.input.count.wrapping_add(self.pos.get()));
        }
        result
    }
    unsafe fn read_byte(&self) -> Result {
        let _monitor = self.read_lock.lock();
        if self.pos.get() >= self.count.get() {
            let result = self.fill();
            if result.code != 0 || result.input.kind != 0 {
                return result;
            }
            if self.pos.get() >= self.count.get() {
                return Result::value(-1);
            }
        }
        let buffer = match self.buffer() {
            Some(buffer) => buffer,
            None => return Result::closed(),
        };
        // getBufIfOpen() precedes pos++; the increment precedes the array bounds check.
        let pos = self.pos.get();
        self.pos.set(pos.wrapping_add(1));
        if pos < 0 || pos >= buffer.len() {
            return Result::failure(4);
        }
        Result::value(i32::from(buffer.get(pos)))
    }
    unsafe fn read1(&self, bytes: *mut u8, length: usize, offset: i32, count: i32) -> Result {
        let mut available = self.count.get().wrapping_sub(self.pos.get());
        if available <= 0 {
            let capacity = match self.buffer() {
                Some(buffer) => buffer.len(),
                None => return Result::closed(),
            };
            if count >= capacity && self.markpos.get() < 0 {
                let input = match self.input() {
                    Some(v) => v,
                    None => return Result::closed(),
                };
                return input.read(bytes, length, offset, count);
            }
            let result = self.fill();
            if result.code != 0 || result.input.kind != 0 {
                return result;
            }
            available = self.count.get().wrapping_sub(self.pos.get());
            if available <= 0 {
                return Result::value(-1);
            }
        }
        let copied = available.min(count);
        let buffer = match self.buffer() {
            Some(v) => v,
            None => return Result::closed(),
        };
        // Original arraycopy range check remains necessary after a reentrant input callback.
        if self.pos.get() < 0
            || self
                .pos
                .get()
                .checked_add(copied)
                .map_or(true, |end| end > buffer.len())
        {
            return Result::failure(4);
        }
        buffer.copy_to_raw(self.pos.get(), bytes.add(offset as usize), copied);
        self.pos.set(self.pos.get().wrapping_add(copied));
        Result::value(copied)
    }
    unsafe fn read(&self, bytes: *mut u8, length: usize, offset: i32, count: i32) -> Result {
        let _monitor = self.read_lock.lock();
        if self.buffer().is_none() {
            return Result::closed();
        }
        if bytes.is_null() {
            return Result::failure(2);
        }
        let end = offset.wrapping_add(count);
        if (offset | count | end | (length as i32).wrapping_sub(end)) < 0 {
            return Result::failure(3);
        }
        if count == 0 {
            return Result::value(0);
        }
        let mut total = 0;
        loop {
            let result = self.read1(bytes, length, offset + total, count - total);
            if result.code != 0 || result.input.kind != 0 {
                return result;
            }
            let read = result.input.count;
            if read <= 0 {
                return Result::value(if total == 0 { read } else { total });
            }
            total += read;
            if total >= count {
                return Result::value(total);
            }
            // Null in is deliberately NOT treated as EOF: continue and let read1 observe buf.
            if let Some(input) = self.input() {
                let available = input.available();
                if available.code != 0 || available.input.kind != 0 {
                    return available;
                }
                if available.input.count <= 0 {
                    return Result::value(total);
                }
            }
        }
    }
    // Same marked/unmarked read1/read control flow. The shared caller array is only
    // borrowed for the final primitive copy, never across fill/input/available.
    #[cfg(target_os = "android")]
    unsafe fn read1_array(
        &self,
        bytes: &ByteArray,
        offset: i32,
        count: i32,
    ) -> std::result::Result<i32, CallbackFailure> {
        let mut available = self.count.get().wrapping_sub(self.pos.get());
        if available <= 0 {
            let Some(buffer) = self.buffer() else {
                return Result::closed().into_count();
            };
            if count >= buffer.len() && self.markpos.get() < 0 {
                let Some(input) = self.input() else {
                    return Result::closed().into_count();
                };
                return input.read_array(Some(bytes), offset, count);
            }
            self.fill().into_count()?;
            available = self.count.get().wrapping_sub(self.pos.get());
            if available <= 0 {
                return Ok(-1);
            }
        }
        let copied = available.min(count);
        let Some(buffer) = self.buffer() else {
            return Result::closed().into_count();
        };
        let position = self.pos.get();
        if position < 0 || position > buffer.len() || copied > buffer.len() - position {
            return Err(native_throwable_sdk::array_index_out_of_bounds_message(
                Some(
                    &format!(
                "src.length={} srcPos={position} dst.length={} dstPos={offset} length={copied}",
                buffer.len(),bytes.len())
                    .to_utf16_vec(),
                ),
            ));
        }
        buffer.copy_to_array(position, bytes, offset, copied)?;
        self.pos.set(self.pos.get().wrapping_add(copied));
        Ok(copied)
    }
    #[cfg(target_os = "android")]
    unsafe fn read_array(
        &self,
        bytes: Option<&ByteArray>,
        offset: i32,
        count: i32,
    ) -> std::result::Result<i32, CallbackFailure> {
        let _monitor = self.read_lock.lock();
        if self.buffer().is_none() {
            return Result::closed().into_count();
        }
        let bytes = bytes.ok_or_else(|| {
            native_throwable_sdk::null_pointer_message(Some(
                &"Attempt to get length of null array".to_utf16_vec(),
            ))
        })?;
        let end = offset.wrapping_add(count);
        if (offset | count | end | bytes.len().wrapping_sub(end)) < 0 {
            return Err(native_throwable_sdk::index_out_of_bounds_failure());
        }
        if count == 0 {
            return Ok(0);
        }
        let mut total = 0;
        loop {
            let read = self.read1_array(bytes, offset + total, count - total)?;
            if read <= 0 {
                return Ok(if total == 0 { read } else { total });
            }
            total += read;
            if total >= count {
                return Ok(total);
            }
            if let Some(input) = self.input() {
                if input.available().into_count()? <= 0 {
                    return Ok(total);
                }
            }
        }
    }
    unsafe fn available(&self) -> Result {
        let _monitor = self.read_lock.lock();
        let count = self.count.get().wrapping_sub(self.pos.get());
        let input = match self.input() {
            Some(v) => v,
            None => return Result::closed(),
        };
        let result = input.available();
        if result.code != 0 || result.input.kind != 0 {
            return result;
        }
        Result::value(if count > i32::MAX.wrapping_sub(result.input.count) {
            i32::MAX
        } else {
            count.wrapping_add(result.input.count)
        })
    }
    unsafe fn close(&self) -> CloseResult {
        // take is the original successful non-null→null buf CAS. The grow
        // publication checks the same slot. Keep buf and in as separate points.
        let buffer = self.buffer.lock().unwrap().take();
        if buffer.is_none() {
            return CloseResult::File(Failure::success());
        }
        let input = self.input.lock().unwrap().take();
        match input {
            Some(input) => input.close(),
            None => CloseResult::File(Failure::success()),
        }
    }
}
/// # Safety
/// input is null or a borrowed live FIS; failure returns null without retaining it.
#[no_mangle]
pub unsafe extern "C" fn native_buffered_input_stream_create_file(
    input: *const c_void,
) -> *const c_void {
    let mut error = 0;
    native_buffered_input_stream_create_file_sized(input, CAPACITY as i32, &mut error)
}
/// Original explicit-size FileInputStream constructor over the existing C-array boundary.
/// # Safety
/// input is null or a borrowed live FIS; error is writable (1 size<=0, 2 allocation).
#[no_mangle]
pub unsafe extern "C" fn native_buffered_input_stream_create_file_sized(
    input: *const c_void,
    size: i32,
    error: *mut i32,
) -> *const c_void {
    match new_file_buffer(input, size) {
        Ok(stream) => { *error = 0; Arc::into_raw(stream).cast() }
        Err(code) => { *error = code; ptr::null() }
    }
}

unsafe fn new_file_buffer(input: *const c_void, size: i32) -> std::result::Result<Arc<Stream>, i32> {
    if size <= 0 {
        return Err(1);
    }
    let buffer = Buffer::raw(size).map_err(|()| 2)?;
    let input = if input.is_null() {
        None
    } else {
        fis::native_file_input_stream_retain(input);
        Some(Arc::new(Input::File(input)))
    };
    Ok(Arc::new(Stream {
        read_lock: ReentrantMutex::new(()),
        buffer: Mutex::new(Some(Arc::new(buffer))),
        input: Mutex::new(input),
        pos: Cell::new(0),
        count: Cell::new(0),
        markpos: Cell::new(-1),
        marklimit: Cell::new(0),
    }))
}
/// # Safety
/// stream is live. Releasing a BIS reference does not call close (BIS has no finalizer).
#[no_mangle]
pub unsafe extern "C" fn native_buffered_input_stream_retain(stream: *const c_void) {
    Arc::increment_strong_count(stream.cast::<Stream>());
}
/// # Safety
/// Consumes one live reference; in-flight operations retain their own lifetime.
#[no_mangle]
pub unsafe extern "C" fn native_buffered_input_stream_release(stream: *const c_void) {
    drop(Arc::from_raw(stream.cast::<Stream>()));
}
/// # Safety
/// stream is live; bytes is null or writable for length<=i32::MAX through all callbacks.
#[no_mangle]
pub unsafe extern "C" fn native_buffered_input_stream_read(
    stream: *const c_void,
    bytes: *mut u8,
    length: usize,
    offset: i32,
    count: i32,
) -> AbiResult {
    (*stream.cast::<Stream>())
        .read(bytes, length, offset, count)
        .into_abi()
}
/// # Safety
/// stream remains live throughout the input operation and any reentrant callbacks.
#[no_mangle]
pub unsafe extern "C" fn native_buffered_input_stream_read_byte(
    stream: *const c_void,
) -> AbiResult {
    (*stream.cast::<Stream>()).read_byte().into_abi()
}
/// # Safety
/// stream remains live throughout the call.
#[no_mangle]
pub unsafe extern "C" fn native_buffered_input_stream_available(
    stream: *const c_void,
) -> AbiResult {
    (*stream.cast::<Stream>()).available().into_abi()
}
/// # Safety
/// stream remains live throughout input close and its callbacks; this can race with read.
#[no_mangle]
pub unsafe extern "C" fn native_buffered_input_stream_close(stream: *const c_void) -> Failure {
    match (*stream.cast::<Stream>()).close() {
        CloseResult::File(result) => result,
        CloseResult::Original(_) => {
            unreachable!("Rust subclass is never issued as a file ABI handle")
        }
    }
}

#[cfg(native_framework_libcore)]
#[path = "sdk_records.rs"]
mod sdk;
#[cfg(not(native_framework_libcore))]
use native_buffered_input_stream_sdk as sdk;
#[cfg(native_framework_libcore)]
use fis::Error as SdkOriginalError;
#[cfg(not(native_framework_libcore))]
use native_file_input_stream_client::Error as SdkOriginalError;
use native_file_path_client::FailureReference as SdkFailure;
fn sdk_success() -> SdkFailure {
    SdkFailure {
        data: std::ptr::null_mut(),
        release: None,
        description: sdk_description,
        readout: native_throwable_print_abi::BorrowedException::UNAVAILABLE,
        status: 0,
        runtime_exception: 0,
        errno: 0,
    }
}

struct SdkBufferedFailure {
    code: i32,
    input: SdkOriginalError,
}
// API: M:java.io.InputStream#read(byte[],int,int)
unsafe extern "C" fn sdk_release_error(data: *mut c_void) {
    drop(Box::from_raw(data.cast::<SdkBufferedFailure>()));
}
// API: M:java.lang.Throwable#getMessage()
unsafe extern "C" fn sdk_description(
    data: *const c_void,
) -> native_throwable_text_abi::Description {
    use native_throwable_text_abi::Description;
    if data.is_null() {
        return Description::failed(1);
    }
    let original = &*data.cast::<SdkBufferedFailure>();
    match original.code {
        0 => original.input.description(),
        1 => Description::owned_utf16("java.io.IOException", Some(&"Stream closed".to_utf16_vec())),
        2 => Description::owned_utf16(
            "java.lang.NullPointerException",
            Some(&"Attempt to get length of null array".to_utf16_vec()),
        ),
        3 => Description::utf16("java.lang.IndexOutOfBoundsException", None),
        4 => Description::utf16("java.lang.ArrayIndexOutOfBoundsException", None),
        _ => Description::failed(1),
    }
}
fn sdk_error(code: i32, input: SdkOriginalError) -> SdkFailure {
    let oom = matches!(
        &input,
        SdkOriginalError::Allocation | SdkOriginalError::ArrayLength
    ) || matches!(&input, SdkOriginalError::Open(error) if error.code == 3);
    let io = code == 1 || (code == 0 && input.is_io());
    let runtime = matches!(code, 2..=4) || (code == 0 && input.is_runtime_exception());
    let readout = input
        .exception_readout()
        .unwrap_or(native_throwable_print_abi::BorrowedException::UNAVAILABLE);
    SdkFailure {
        data: Box::into_raw(Box::new(SdkBufferedFailure { code, input })).cast(),
        release: Some(sdk_release_error),
        description: sdk_description,
        readout,
        status: if oom {
            3
        } else if io {
            4
        } else if runtime {
            2
        } else {
            1
        },
        runtime_exception: u8::from(runtime),
        errno: 0,
    }
}

/// The original buffered file stream over a retained FileInputStream, on the
/// same constructor and C-array path as the public FileInputStream overload.
#[cfg(native_framework_libcore)]
pub struct BufferedFileInput(Arc<Stream>);

#[cfg(native_framework_libcore)]
impl BufferedFileInput {
    /// Default-size constructor, retaining the same input cursor and close duty.
    pub fn new(input: &fis::FileInputStream) -> std::result::Result<Self, native_file_path_client::Failure> {
        unsafe { new_file_buffer(input.as_raw(), CAPACITY as i32) }
            .map(Self)
            .map_err(|_| Self::failure(0, SdkOriginalError::Allocation))
    }

    pub fn read(&self, bytes: &mut [u8]) -> std::result::Result<i32, native_file_path_client::Failure> {
        let count = i32::try_from(bytes.len()).map_err(|_| native_file_path_client::Failure::array_length())?;
        let result = unsafe { self.0.read(bytes.as_mut_ptr(), bytes.len(), 0, count) };
        Self::count(result)
    }

    pub fn read_byte(&self) -> std::result::Result<i32, native_file_path_client::Failure> {
        Self::count(unsafe { self.0.read_byte() })
    }

    pub fn available(&self) -> std::result::Result<i32, native_file_path_client::Failure> {
        Self::count(unsafe { self.0.available() })
    }

    pub fn close(&self) -> std::result::Result<(), native_file_path_client::Failure> {
        match unsafe { self.0.close() } {
            CloseResult::File(error) if error.payload.is_null() => Ok(()),
            CloseResult::File(error) => Err(Self::failure(0, SdkOriginalError::Close(error))),
            CloseResult::Original(_) => unreachable!("buffered file input owns a FileInputStream"),
        }
    }

    fn count(result: Result) -> std::result::Result<i32, native_file_path_client::Failure> {
        debug_assert!(result.original.is_none());
        if result.code == 0 && result.input.kind == 0 {
            Ok(result.input.count)
        } else {
            Err(Self::failure(result.code, SdkOriginalError::Read(result.input)))
        }
    }

    fn failure(code: i32, error: SdkOriginalError) -> native_file_path_client::Failure {
        unsafe { native_file_path_client::Failure::from_owned(sdk_error(code, error)) }
    }
}

fn sdk_count(result: crate::native_buffered_input_stream_abi::Result) -> sdk::ReadResult {
    if result.code == 0 && result.input.kind == 0 {
        sdk::ReadResult {
            count: result.input.count,
            error: sdk_success(),
        }
    } else {
        sdk::ReadResult {
            count: 0,
            error: sdk_error(result.code, SdkOriginalError::Read(result.input)),
        }
    }
}
// API: M:java.io.InputStream#read(byte[],int,int)
unsafe extern "C" fn sdk_read(
    data: *const c_void,
    bytes: *mut u8,
    length: usize,
    count: i32,
) -> sdk::ReadResult {
    sdk_count(native_buffered_input_stream_read(
        data, bytes, length, 0, count,
    ))
}
// API: M:java.io.InputStream#available()
unsafe extern "C" fn sdk_available(data: *const c_void) -> sdk::ReadResult {
    sdk_count(native_buffered_input_stream_available(data))
}
// API: M:java.io.FilterInputStream#read()
unsafe extern "C" fn sdk_read_byte(data: *const c_void) -> sdk::ReadResult {
    sdk_count(native_buffered_input_stream_read_byte(data))
}
// API: M:java.io.InputStream#close()
unsafe extern "C" fn sdk_close(data: *const c_void) -> SdkFailure {
    let result = native_buffered_input_stream_close(data);
    if result.payload.is_null() {
        sdk_success()
    } else {
        sdk_error(0, SdkOriginalError::Close(result))
    }
}
static SDK_OPERATIONS: sdk::Operations = sdk::Operations {
    read: sdk_read,
    available: sdk_available,
    read_byte: sdk_read_byte,
    close: sdk_close,
};

// API: C:java.io.BufferedInputStream#<init>(java.io.InputStream)
unsafe extern "C" fn sdk_retain(data: *const c_void) {
    native_buffered_input_stream_retain(data);
}
// API: C:java.io.BufferedInputStream#<init>(java.io.InputStream)
unsafe extern "C" fn sdk_release(data: *const c_void) {
    native_buffered_input_stream_release(data);
}
#[cfg(native_framework_libcore)]
use fis::sdk::Reference as FileInputReference;
#[cfg(not(native_framework_libcore))]
use native_file_input_stream_sdk::Reference as FileInputReference;
/// Original default-sized BufferedInputStream constructor over the actual selected input stream.
/// Null input follows the original nullable wrapper construction; subsequent use diagnoses it.
/// # Safety
/// Non-null source is a live canonical unbuffered stream reference, borrowed for this call.
// API: C:java.io.BufferedInputStream#<init>(java.io.InputStream)
#[no_mangle]
pub unsafe extern "C" fn native_buffered_input_stream_sdk_new(
    source: *const FileInputReference,
) -> sdk::ConstructorResult {
    let raw = if source.is_null() {
        std::ptr::null()
    } else {
        (*source).data
    };
    let stream = native_buffered_input_stream_create_file(raw);
    let error = if stream.is_null() {
        sdk_error(0, SdkOriginalError::Allocation)
    } else {
        sdk_success()
    };
    sdk::ConstructorResult {
        stream: sdk::Reference {
            data: stream,
            retain: sdk_retain,
            release: sdk_release,
            operations: &SDK_OPERATIONS,
        },
        error,
    }
}
