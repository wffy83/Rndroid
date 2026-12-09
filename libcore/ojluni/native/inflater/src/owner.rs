/*
 * Copyright (C) 2014 The Android Open Source Project
 * Copyright (c) 1996, 2013, Oracle and/or its affiliates. All rights reserved.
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
//! Inflater.java selected ZIP input path. The mature Inflater.c peer still owns zlib.
//! zsRef is the original lock, distinct from ZipFile.this and the raw C ZIP cache mutex.
#![allow(missing_docs)]

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
use native_core_libart::native_close_guard as guard;
use crate::native_inflater_abi::{Created, Input, Query, Result};
use native_monitor_client::Monitor;
use std::{cell::{Cell, RefCell, UnsafeCell}, ffi::{c_char, c_void}, ptr, sync::Arc};

#[repr(C)]
struct Init { address: *mut c_void, code: i32, message: *const c_char }
#[repr(C)]
struct Step {
    code: i32, consumed: i32, produced: i32, finished: u8,
    need_dictionary: u8, message: *const c_char,
}
extern "C" {
    fn native_inflater_init(nowrap: u8) -> Init;
    fn native_inflater_step(address: *mut c_void, input: *const u8, input_length: i32,
        output: *mut u8, output_length: i32) -> Step;
    fn native_inflater_reset(address: *mut c_void) -> i32;
    fn native_inflater_end(address: *mut c_void) -> i32;
}
enum InputReference {
    Foreign(Input),
    Rust(Arc<InputBytes>),
}
impl InputReference {
    fn bytes(&self) -> *const u8 {
        match self { Self::Foreign(input) => input.bytes, Self::Rust(input) => unsafe { (*input.0.get()).as_ptr() } }
    }
}
impl Drop for InputReference {
    fn drop(&mut self) {
        if let Self::Foreign(input) = self { unsafe { (input.release)(input.context) }; }
    }
}
struct Inflater {
    zs_monitor: Monitor,
    zs_initialized: bool,
    address: Cell<*mut c_void>,
    input: RefCell<Option<InputReference>>,
    off: Cell<i32>, len: Cell<i32>,
    finished: Cell<bool>, need_dict: Cell<bool>,
    bytes_read: Cell<i64>, bytes_written: Cell<i64>,
    guard: guard::CloseGuard,
}
// Fields are accessed under zs_monitor; close guard has its original independent field lock.
unsafe impl Send for Inflater {}
unsafe impl Sync for Inflater {}
fn error(code: i32) -> Result { Result::error(code, ptr::null()) }
fn closed() -> Result { Result::error(3, b"Inflater has been closed\0".as_ptr().cast()) }
impl Inflater {
    fn replace_input(&self, input: Option<InputReference>) {
        let old = std::mem::replace(&mut *self.input.borrow_mut(), input);
        drop(old);
    }
    unsafe fn end(&self) -> Result {
        // Failed init never assigned zsRef: synchronized(null) fails before guard.close.
        if !self.zs_initialized { return error(1); }
        let _lock = self.zs_monitor.enter();
        self.guard.close();
        // Clearing address precedes native end, including when that peer fails.
        let address = self.address.replace(ptr::null_mut());
        if !address.is_null() {
            if native_inflater_end(address) != 0 { return error(6); }
            self.replace_input(None);
        }
        // off/len/flags/counters are NOT reset by end.
        Result::value(0)
    }
}
impl Drop for Inflater {
    fn drop(&mut self) {
        drop(self.input.take());
    }
}
/// # Safety
/// The returned unique allocation requires end/finalize and then destroy, even on failure.
#[no_mangle]
pub unsafe extern "C" fn native_inflater_create(nowrap: bool) -> Created {
    // Original guard field precedes constructor init; open("end") follows zsRef assignment.
    let guard = guard::CloseGuard::get();
    let init = native_inflater_init(nowrap as u8);
    let owner = Box::into_raw(Box::new(Inflater { zs_monitor: Monitor::new(),
        zs_initialized: init.code == 0,
        address: Cell::new(init.address), input: RefCell::new(None),
        off: Cell::new(0), len: Cell::new(0), finished: Cell::new(false),
        need_dict: Cell::new(false), bytes_read: Cell::new(0), bytes_written: Cell::new(0), guard }));
    let result = if init.code != 0 {
        Result::error(if init.code == 1 { 5 } else { 6 }, init.message)
    } else if (*owner).guard.open_literal(guard::Closer::End, None).is_err() {
        error(5)
    } else { Result::value(0) };
    Created { owner: owner.cast(), result }
}
/// # Safety
/// owner is live; input is null or a borrowed valid byte-storage reference, length >= 0.
#[no_mangle]
pub unsafe extern "C" fn native_inflater_set_input(owner: *const c_void,
    input: *const Input, offset: i32, length: i32) -> Result {
    if input.is_null() { return error(1); }
    let input = *input;
    if offset < 0 || length < 0 || offset > input.length - length { return error(2); }
    let owner = &*owner.cast::<Inflater>();
    let _lock = owner.zs_monitor.enter();
    // setInput deliberately permits an ended inflater.
    (input.retain)(input.context);
    owner.replace_input(Some(InputReference::Foreign(input)));
    owner.off.set(offset); owner.len.set(length);
    Result::value(0)
}
/// # Safety
/// owner is live; bytes is null or writable for capacity>=0, without conflicting accesses.
#[no_mangle]
pub unsafe extern "C" fn native_inflater_inflate(owner: *const c_void,
    bytes: *mut u8, capacity: i32, offset: i32, length: i32) -> Result {
    if bytes.is_null() { return error(1); }
    if offset < 0 || length < 0 || offset > capacity - length { return error(2); }
    let owner = &*owner.cast::<Inflater>();
    let _lock = owner.zs_monitor.enter();
    if owner.address.get().is_null() { return closed(); }
    let input = owner.input.borrow().as_ref().map_or(ptr::NonNull::<u8>::dangling().as_ptr().cast_const(),
        |input| input.bytes().add(owner.off.get() as usize));
    let step = native_inflater_step(owner.address.get(), input, owner.len.get(),
        bytes.add(offset as usize), length);
    if step.code != 0 {
        return Result::error(match step.code { 1 => 4, 2 => 5, _ => 6 }, step.message);
    }
    owner.off.set(owner.off.get().wrapping_add(step.consumed));
    owner.len.set(owner.len.get().wrapping_sub(step.consumed));
    if step.finished != 0 { owner.finished.set(true); }
    if step.need_dictionary != 0 { owner.need_dict.set(true); }
    owner.bytes_read.set(owner.bytes_read.get().wrapping_add(step.consumed as i64));
    owner.bytes_written.set(owner.bytes_written.get().wrapping_add(step.produced as i64));
    Result::value(step.produced as i64)
}
/// # Safety
/// owner is live throughout the query.
#[no_mangle]
pub unsafe extern "C" fn native_inflater_query(owner: *const c_void, query: Query) -> Result {
    let owner = &*owner.cast::<Inflater>();
    let _lock = owner.zs_monitor.enter();
    Result::value(match query {
        Query::Remaining => owner.len.get() as i64,
        Query::NeedsInput => (owner.len.get() <= 0) as i64,
        Query::NeedsDictionary => owner.need_dict.get() as i64,
        Query::Finished => owner.finished.get() as i64,
        Query::Ended => owner.address.get().is_null() as i64,
        Query::BytesRead | Query::BytesWritten => {
            if owner.address.get().is_null() { return closed(); }
            match query { Query::BytesRead => owner.bytes_read.get(), _ => owner.bytes_written.get() }
        }
    })
}
/// # Safety
/// owner is live throughout the reset.
#[no_mangle]
pub unsafe extern "C" fn native_inflater_owner_reset(owner: *const c_void) -> Result {
    let owner = &*owner.cast::<Inflater>();
    let _lock = owner.zs_monitor.enter();
    if owner.address.get().is_null() { return closed(); }
    if native_inflater_reset(owner.address.get()) != 0 { return error(6); }
    owner.replace_input(None);
    owner.finished.set(false); owner.need_dict.set(false);
    owner.off.set(0); owner.len.set(0);
    owner.bytes_read.set(0); owner.bytes_written.set(0);
    Result::value(0)
}
/// # Safety
/// owner is live throughout end, including repeat calls.
#[no_mangle]
pub unsafe extern "C" fn native_inflater_owner_end(owner: *const c_void) -> Result {
    (*owner.cast::<Inflater>()).end()
}
/// # Safety
/// owner remains live through reporter reentry; finalization scheduling belongs to its consumer.
#[no_mangle]
pub unsafe extern "C" fn native_inflater_finalize(owner: *const c_void) -> Result {
    let owner = &*owner.cast::<Inflater>();
    let failure = owner.guard.warn_if_open().err()
        .map_or_else(guard::Failure::success, guard::ReportFailure::into_abi);
    if !failure.payload.is_null() {
        return Result { code: 7, value: 0, message: ptr::null(), failure };
    }
    owner.end()
}
/// # Safety
/// Consumes a unique handle after end/finalization; no other use of the handle is permitted.
#[no_mangle]
pub unsafe extern "C" fn native_inflater_destroy(owner: *mut c_void) {
    drop(Box::from_raw(owner.cast::<Inflater>()));
}

/// Same original Inflater object for core-oj Rust stream owners. No callback/C
/// projection is introduced for its resident byte array. Explicit end is still
/// the consumer's finally operation; Drop only destroys the original fields.
pub struct OwnedInflater { owner: *mut c_void }
/// Original resident mutable byte[] of an InflaterInputStream. Shared across
/// retained input references; unsafe fill excludes every concurrent read/write.
pub struct InputBytes(UnsafeCell<Vec<u8>>);
// The allocation never resizes. Mutations require the explicit unsafe exclusion
// contract below, just like the pre-existing foreign byte[] storage reference.
unsafe impl Send for InputBytes {}
unsafe impl Sync for InputBytes {}
impl InputBytes {
    pub fn new(bytes: Vec<u8>) -> Self { Self(UnsafeCell::new(bytes)) }
    /// # Safety
    /// Input fits the array. This stream's fill and inflate never overlap. The array is fixed length;
    /// its allocation and all outstanding original input references stay live.
    pub unsafe fn fill(&self, input: &[u8]) {
        (&mut *self.0.get())[..input.len()].copy_from_slice(input);
    }
}
impl OwnedInflater {
    pub fn new(nowrap: bool) -> (Self, Result) {
        let created = unsafe { native_inflater_create(nowrap) };
        (Self { owner: created.owner }, created.result)
    }
    pub fn set_input(&self, bytes: Arc<InputBytes>, offset: i32, length: i32) -> Result {
        if offset < 0 || length < 0 || offset as i64 + length as i64 > unsafe { (*bytes.0.get()).len() } as i64 {
            return error(2);
        }
        let owner = unsafe { &*self.owner.cast::<Inflater>() };
        let _lock = owner.zs_monitor.enter();
        owner.replace_input(Some(InputReference::Rust(bytes)));
        owner.off.set(offset); owner.len.set(length);
        Result::value(0)
    }
    pub fn inflate(&self, output: &mut [u8]) -> Result {
        unsafe { native_inflater_inflate(self.owner, output.as_mut_ptr(), output.len() as i32,
            0, output.len() as i32) }
    }
    pub fn query(&self, query: Query) -> Result {
        unsafe { native_inflater_query(self.owner, query) }
    }
    pub fn reset(&self) -> Result { unsafe { native_inflater_owner_reset(self.owner) } }
    pub fn end(&self) -> Result { unsafe { native_inflater_owner_end(self.owner) } }
    /// Original finalize: warnIfOpen first; reporter failure skips end.
    pub fn finalize(&self) -> Result { unsafe { native_inflater_finalize(self.owner) } }
}
impl Drop for OwnedInflater {
    fn drop(&mut self) { unsafe { native_inflater_destroy(self.owner) }; }
}
