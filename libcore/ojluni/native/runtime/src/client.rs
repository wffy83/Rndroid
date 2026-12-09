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
//! Stateless client of the original native exit and configured-processor owners.
#![allow(missing_docs)]
extern "C" {
    fn native_runtime_available_processors(value: *mut i32) -> i32;
    fn native_runtime_exit(status: i32) -> !;
}
mod processor_error;
pub use processor_error::ProcessorQueryError;

pub fn available_processors() -> Result<i32, ProcessorQueryError> {
    let mut value = 0;
    let error = unsafe { native_runtime_available_processors(&mut value) };
    if error == 0 { Ok(value) } else { Err(ProcessorQueryError(error)) }
}
/// Invokes the original native exit callback, then the original terminal path.
/// Successful process termination never returns; there is no Java hook result.
pub fn exit(status: i32) -> ! {
    unsafe { native_runtime_exit(status) }
}
