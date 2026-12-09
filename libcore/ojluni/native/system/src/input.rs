/*
 * Copyright (C) 2014 The Android Open Source Project
 * Copyright (c) 1994, 2013, Oracle and/or its affiliates. All rights reserved.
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
//! Original System.in field for its actual initial BufferedInputStream. This is not a
//! substitute for arbitrary InputStream/setIn dispatch, which is not connected here yet.
#![allow(missing_docs)]
#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_buffered_input_stream as bis;
#[cfg(not(native_framework_libcore))]
use native_buffered_input_stream_abi as bis;
use std::{
    ffi::c_void,
    sync::{Arc, Mutex},
};
struct Input(*const c_void);
// The original BIS provides its own synchronization and reference lifetime.
unsafe impl Send for Input {}
unsafe impl Sync for Input {}
impl Drop for Input {
    fn drop(&mut self) {
        unsafe {
            bis::native_buffered_input_stream_release(self.0);
        }
    }
}
static IN: Mutex<Option<Arc<Input>>> = Mutex::new(None);
/// # Safety
/// stream is null or a borrowed live original BIS. Reference replacement never calls close.
#[no_mangle]
#[cfg(not(native_framework_libcore))]
pub unsafe extern "C" fn native_system_input_set_bis(stream: *const c_void) {
    unsafe { set_bis(stream) };
}

/// The stream is null or a borrowed live original BufferedInputStream.
pub(crate) unsafe fn set_bis(stream: *const c_void) {
    let value = if stream.is_null() {
        None
    } else {
        unsafe { bis::native_buffered_input_stream_retain(stream) };
        Some(Arc::new(Input(stream)))
    };
    let previous = std::mem::replace(&mut *IN.lock().unwrap(), value);
    drop(previous); // Original input release/finalization must run outside the field lock.
}
