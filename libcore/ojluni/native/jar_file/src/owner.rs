/*
 * Copyright (C) 2014 The Android Open Source Project
 * Copyright (c) 1997, 2013, Oracle and/or its affiliates. All rights reserved.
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
//! JarFile's original read-only boot-resource path. This object's monitor is ZipFile.this.
//! Signed JarVerifier/Manifest processing is not implemented yet: discovery exposes an explicit
//! implementation gap, never changes verify to false and never opens an unverified stream.
#![allow(missing_docs)]

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
#[cfg(native_framework_libcore)]
use native_core_libart::native_case_mapper as mapper;
#[cfg(not(native_framework_libcore))]
use crate::native_case_mapper_abi as mapper;
use crate::native_jar_file_abi::{ConstructionView, EntryView, Result, StreamResult};
#[cfg(native_framework_libcore)]
use crate::native_zip_file as zip;
#[cfg(not(native_framework_libcore))]
use crate::native_zip_file_abi as zip;
use std::{cell::Cell, ffi::c_void, mem::MaybeUninit, ptr, sync::Arc};

struct JarFile {
    zip: *const c_void,
    verify: Cell<bool>,
}
// verify is accessed only under the SAME inherited ZipFile monitor.
unsafe impl Send for JarFile {}
unsafe impl Sync for JarFile {}
impl Drop for JarFile {
    fn drop(&mut self) {
        unsafe {
            zip::native_zip_file_owner_release(self.zip);
        }
    }
}
struct Entry {
    _parent: Arc<JarFile>,
    zip: *const c_void,
}
unsafe impl Send for Entry {}
unsafe impl Sync for Entry {}
impl Drop for Entry {
    fn drop(&mut self) {
        unsafe {
            zip::native_zip_file_entry_release(self.zip);
        }
    }
}
struct Stream {
    _parent: Arc<JarFile>,
    zip: *const c_void,
}
unsafe impl Send for Stream {}
unsafe impl Sync for Stream {}
impl Drop for Stream {
    fn drop(&mut self) {
        unsafe {
            zip::native_zip_file_stream_release(self.zip);
        }
    }
}
unsafe fn retained<T>(value: *const c_void) -> Arc<T> {
    Arc::increment_strong_count(value.cast::<T>());
    Arc::from_raw(value.cast::<T>())
}
struct Names(*const c_void);
impl Drop for Names {
    fn drop(&mut self) {
        unsafe {
            zip::native_zip_file_meta_names_release(self.0);
        }
    }
}
#[cfg(not(native_framework_libcore))]
struct Mapped(*mut c_void);
#[cfg(not(native_framework_libcore))]
impl Drop for Mapped {
    fn drop(&mut self) {
        unsafe {
            mapper::native_case_mapper_result_destroy(self.0);
        }
    }
}
fn signature_suffix(name: &[u16]) -> bool {
    [b".DSA".as_slice(), b".RSA", b".EC", b".SF"]
        .iter()
        .any(|suffix| {
            name.len() >= suffix.len()
                && name[name.len() - suffix.len()..]
                    .iter()
                    .zip(suffix.iter())
                    .all(|(&unit, &byte)| unit == u16::from(byte))
        })
}
#[cfg(native_framework_libcore)]
fn has_signature_suffix(name: &[u16]) -> std::result::Result<bool, *mut c_void> {
    let mapped = mapper::uppercase_english(name);
    match mapped.uppercase_or_original(name) {
        Some(uppercase) => Ok(signature_suffix(uppercase)),
        None => Err(Box::into_raw(Box::new(mapped)).cast()),
    }
}

#[cfg(not(native_framework_libcore))]
fn has_signature_suffix(name: &[u16]) -> std::result::Result<bool, *mut c_void> {
    // The reference provider owns the mapping and any changed UTF-16 units.
    unsafe {
        let mapped = Mapped(mapper::native_case_mapper_english(name.as_ptr(), name.len()));
        let mut view = MaybeUninit::<crate::native_case_mapper_abi::View>::uninit();
        mapper::native_case_mapper_result_view(mapped.0, view.as_mut_ptr());
        let view = view.assume_init();
        if view.error != 0 {
            let error = mapped.0;
            std::mem::forget(mapped);
            return Err(error);
        }
        let units = if view.same != 0 {
            name
        } else if view.length == 0 {
            &[]
        } else {
            std::slice::from_raw_parts(view.units, view.length)
        };
        Ok(signature_suffix(units))
    }
}

impl JarFile {
    unsafe fn maybe_instantiate_verifier(&self) -> Result {
        if !self.verify.get() {
            return Result::zip(StreamResult::value(0));
        }
        let mut names = ptr::null();
        let result = zip::native_zip_file_meta_names(self.zip, &mut names);
        if result.code != 0 {
            return Result::zip(result);
        }
        if !names.is_null() {
            let names = Names(names);
            for i in 0..zip::native_zip_file_meta_names_count(names.0) {
                let mut length = 0;
                let name = zip::native_zip_file_meta_names_at(names.0, i, &mut length);
                let name = std::slice::from_raw_parts(name, length);
                let signed = match has_signature_suffix(name) {
                    Ok(signed) => signed,
                    Err(case_result) => return Result {
                        code: 1,
                        zip: StreamResult::value(0),
                        case_result,
                    },
                };
                if signed {
                    // Original next call is getManifest(), followed by JarVerifier as needed.
                    // Not reached by the reference boot resource artifact. This is a tracked
                    // missing branch, not a substituted exception or a successful verifier.
                    return Result {
                        code: 2,
                        zip: StreamResult::value(0),
                        case_result: ptr::null_mut(),
                    };
                }
            }
        }
        self.verify.set(false);
        Result::zip(StreamResult::value(0))
    }
}
struct Open<'a> {
    owner: &'a Arc<JarFile>,
    entry: *const c_void,
    output: *mut *const c_void,
    discovery: Option<Result>,
}
unsafe extern "C" fn open_locked(context: *mut c_void) -> StreamResult {
    let open = &mut *context.cast::<Open<'_>>();
    let discovery = open.owner.maybe_instantiate_verifier();
    if discovery.code != 0 || discovery.zip.code != 0 {
        open.discovery = Some(discovery);
        return StreamResult::value(0);
    }
    let entry = if open.entry.is_null() {
        ptr::null()
    } else {
        (*open.entry.cast::<Entry>()).zip
    };
    let mut stream = ptr::null();
    let result = zip::native_zip_file_get_input_stream(open.owner.zip, entry, &mut stream);
    if !stream.is_null() {
        *open.output = Arc::into_raw(Arc::new(Stream {
            _parent: open.owner.clone(),
            zip: stream,
        }))
        .cast();
    }
    result
}
/// # Safety
/// Same pathname/output contract as ZipFile; output remains exclusively borrowed through callbacks.
#[no_mangle]
pub unsafe extern "C" fn native_jar_file_create_read(
    path: *const u16,
    length: usize,
    enable_validator: bool,
    verify: bool,
    output: *mut *const c_void,
) -> *mut c_void {
    *output = ptr::null();
    let mut inner = ptr::null();
    let result = zip::native_zip_file_create_read(path, length, enable_validator, &mut inner);
    if !inner.is_null() {
        let mut view = MaybeUninit::<ConstructionView>::uninit();
        zip::native_zip_file_result_view(result, view.as_mut_ptr());
        // Java assigns this.verify only AFTER super returns successfully.
        let initialized = view.assume_init().code == 0;
        *output = Arc::into_raw(Arc::new(JarFile {
            zip: inner,
            verify: Cell::new(initialized && verify),
        }))
        .cast();
    }
    result
}
/// # Safety
/// Result is live and view writable; nested diagnostics borrow result.
#[no_mangle]
pub unsafe extern "C" fn native_jar_file_construction_result_view(
    result: *const c_void,
    view: *mut ConstructionView,
) {
    zip::native_zip_file_result_view(result, view);
}
/// # Safety
/// Consumes the original construction/finalization result.
#[no_mangle]
pub unsafe extern "C" fn native_jar_file_construction_result_destroy(result: *mut c_void) {
    zip::native_zip_file_result_destroy(result);
}
/// # Safety
/// Live JarFile owner.
#[no_mangle]
pub unsafe extern "C" fn native_jar_file_retain(owner: *const c_void) {
    Arc::increment_strong_count(owner.cast::<JarFile>());
}
/// # Safety
/// Consumes one reference; explicit close/finalization precedes final release.
#[no_mangle]
pub unsafe extern "C" fn native_jar_file_release(owner: *const c_void) {
    drop(Arc::from_raw(owner.cast::<JarFile>()));
}
/// # Safety
/// Live owner retained through callbacks.
#[no_mangle]
pub unsafe extern "C" fn native_jar_file_close(owner: *const c_void) -> StreamResult {
    zip::native_zip_file_owner_close((*owner.cast::<JarFile>()).zip)
}
/// # Safety
/// Live owner; returns original finalization result, including reporter failure which skips close.
#[no_mangle]
pub unsafe extern "C" fn native_jar_file_finalize(owner: *const c_void) -> *mut c_void {
    zip::native_zip_file_owner_finalize((*owner.cast::<JarFile>()).zip)
}
/// # Safety
/// Live owner; nullable name and writable output follow original ZipFile getEntry contract.
#[no_mangle]
pub unsafe extern "C" fn native_jar_file_get_entry(
    owner: *const c_void,
    name: *const u16,
    length: usize,
    output: *mut *const c_void,
) -> StreamResult {
    *output = ptr::null();
    let parent = retained::<JarFile>(owner);
    let mut entry = ptr::null();
    let result = zip::native_zip_file_get_entry(parent.zip, name, length, &mut entry);
    if !entry.is_null() {
        // Current immutable metadata can share its backing; the JarFileEntry itself has its own
        // identity and parent, as the original inner class does. No mutator/clone facade is exposed.
        *output = Arc::into_raw(Arc::new(Entry {
            _parent: parent,
            zip: entry,
        }))
        .cast();
    }
    result
}
/// # Safety
/// Live JarFileEntry.
#[no_mangle]
pub unsafe extern "C" fn native_jar_file_entry_retain(entry: *const c_void) {
    Arc::increment_strong_count(entry.cast::<Entry>());
}
/// # Safety
/// Consumes one JarFileEntry reference.
#[no_mangle]
pub unsafe extern "C" fn native_jar_file_entry_release(entry: *const c_void) {
    drop(Arc::from_raw(entry.cast::<Entry>()));
}
/// # Safety
/// Live entry and writable view; fields borrow the entry.
#[no_mangle]
pub unsafe extern "C" fn native_jar_file_entry_view(entry: *const c_void, view: *mut EntryView) {
    zip::native_zip_file_entry_view((*entry.cast::<Entry>()).zip, view);
}
/// # Safety
/// Live owner, null/live JarFileEntry (including an entry from another jar), writable output.
#[no_mangle]
pub unsafe extern "C" fn native_jar_file_get_input_stream(
    owner: *const c_void,
    entry: *const c_void,
    output: *mut *const c_void,
) -> Result {
    *output = ptr::null();
    let owner = retained::<JarFile>(owner);
    let mut open = Open {
        owner: &owner,
        entry,
        output,
        discovery: None,
    };
    let result = zip::native_zip_file_with_monitor(
        owner.zip,
        (&mut open as *mut Open<'_>).cast(),
        open_locked,
    );
    open.discovery.unwrap_or_else(|| Result::zip(result))
}
/// # Safety
/// Live stream.
#[no_mangle]
pub unsafe extern "C" fn native_jar_file_stream_retain(stream: *const c_void) {
    Arc::increment_strong_count(stream.cast::<Stream>());
}
/// # Safety
/// Close/finalize before final reference release; one reading consumer as original Inflater stream.
#[no_mangle]
pub unsafe extern "C" fn native_jar_file_stream_release(stream: *const c_void) {
    drop(Arc::from_raw(stream.cast::<Stream>()));
}
/// # Safety
/// Same buffer contract as ZipFile stream; retained for entire call.
#[no_mangle]
pub unsafe extern "C" fn native_jar_file_stream_read(
    stream: *const c_void,
    bytes: *mut u8,
    capacity: i32,
    offset: i32,
    count: i32,
) -> StreamResult {
    zip::native_zip_file_stream_read(
        (*stream.cast::<Stream>()).zip,
        bytes,
        capacity,
        offset,
        count,
    )
}
/// # Safety
/// Live stream.
#[no_mangle]
pub unsafe extern "C" fn native_jar_file_stream_available(stream: *const c_void) -> StreamResult {
    zip::native_zip_file_stream_available((*stream.cast::<Stream>()).zip)
}
/// # Safety
/// Live stream; also original finalize callback. Does not close the shared JarFile.
#[no_mangle]
pub unsafe extern "C" fn native_jar_file_stream_close(stream: *const c_void) -> StreamResult {
    zip::native_zip_file_stream_close((*stream.cast::<Stream>()).zip)
}
/// # Safety
/// Unique live result; original failed construction allocations consumed once.
#[no_mangle]
pub unsafe extern "C" fn native_jar_file_open_error_finalize(result: *mut Result) -> StreamResult {
    zip::native_zip_file_open_error_finalize(&mut (*result).zip)
}
/// # Safety
/// Unique result; any pending original allocations must already have been finalized.
#[no_mangle]
pub unsafe extern "C" fn native_jar_file_result_dispose(result: *mut Result) {
    let result = &mut *result;
    if !result.case_result.is_null() {
        #[cfg(native_framework_libcore)]
        drop(Box::from_raw(result.case_result.cast::<mapper::Mapped>()));
        #[cfg(not(native_framework_libcore))]
        mapper::native_case_mapper_result_destroy(result.case_result);
        result.case_result = ptr::null_mut();
    }
    zip::native_zip_file_stream_result_dispose(&mut result.zip);
}
/// # Safety
/// Unique result without pending constructor allocations (use open_error_finalize otherwise).
#[no_mangle]
pub unsafe extern "C" fn native_jar_file_stream_result_dispose(result: *mut StreamResult) {
    zip::native_zip_file_stream_result_dispose(result);
}
