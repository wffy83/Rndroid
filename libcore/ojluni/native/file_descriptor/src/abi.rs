/*
 * Copyright (c) 1995, 2011, Oracle and/or its affiliates. All rights reserved.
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

//! Original FileDescriptor identity and atomic descriptor/owner release, without Java objects.
#![allow(missing_docs)]
use std::ffi::c_void;
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Released { pub descriptor: i32, pub owner: u64 }

extern "C" {
    pub fn native_file_descriptor_standard_acquire(index: u32) -> *const c_void;
    // Object references do not themselves own OS closure; the original stream/IoBridge does.
    pub fn native_file_descriptor_create(descriptor: i32) -> *const c_void;
    pub fn native_file_descriptor_retain(object: *const c_void);
    pub fn native_file_descriptor_release_reference(object: *const c_void);
    pub fn native_file_descriptor_get(object: *const c_void) -> i32;
    pub fn native_file_descriptor_owner(object: *const c_void) -> u64;
    pub fn native_file_descriptor_set_owner(object: *const c_void, owner: u64);
    pub fn native_file_descriptor_take(object: *const c_void, output: *mut Released);
    // False is original SyncFailedException("sync failed"); no errno text/cause or disk policy.
    #[cfg(not(target_os = "android"))]
    pub fn native_file_descriptor_sync(object: *const c_void) -> bool;
}
