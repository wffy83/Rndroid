/*
 * Copyright (C) 2014 The Android Open Source Project
 * Copyright (c) 1995, 2018, Oracle and/or its affiliates. All rights reserved.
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
//! Native process termination and configured-processor query in the original Runtime owner.
//! Java Thread shutdown-hook registration/list/snapshot/start/join state is retired.
#![deny(unsafe_op_in_unsafe_fn)]

#[path = "processor_error.rs"]
mod processor_error;
pub use processor_error::ProcessorQueryError;

extern "C" {
    fn native_libcore_io_configured_processors(value: *mut i64) -> i32;
    fn native_art_runtime_exit(status: i32) -> !;
}

/// Runtime.availableProcessors reads the configured count through the original OS
/// operation and applies Java's long-to-int conversion. This operation invokes no policy hook.
pub fn available_processors() -> Result<i32, ProcessorQueryError> {
    let mut processors = 0;
    // The original native OS call writes a single i64 on success and returns errno otherwise.
    let error = unsafe { native_libcore_io_configured_processors(&mut processors) };
    if error == 0 { Ok(processors as i32) } else { Err(ProcessorQueryError(error)) }
}

/// Invoke the original native exit callback and the terminal process operation.
pub fn exit(status: i32) -> ! {
    unsafe { native_art_runtime_exit(status) }
}

/// Return the configured processor count or the original errno.
/// # Safety
/// `value` is writable for one i32 through this synchronous call.
// API: M:java.lang.Runtime#availableProcessors()
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_runtime_available_processors(value: *mut i32) -> i32 {
    match available_processors() {
        Ok(processors) => { unsafe { value.write(processors) }; 0 }
        Err(error) => error.0,
    }
}

/// APP SDK entry for the original Runtime.exit terminal operation.
// API: M:java.lang.Runtime#exit(int)
#[cfg(target_os = "android")]
#[no_mangle]
pub extern "C" fn native_runtime_exit(status: i32) -> ! {
    exit(status)
}
