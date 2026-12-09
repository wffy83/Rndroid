/*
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

//! Original FileChannelImpl map0/unmap0 ABI; policy/retry/Unmapper ownership stays in Rust caller.
#![allow(missing_docs)]
extern "C" {
    fn native_file_channel_page_size() -> i64;
    fn native_file_channel_map_readonly(fd: i32, offset: i64, length: i64,
        kind: *mut i32, error: *mut i32) -> i64;
    fn native_file_channel_unmap(address: i64, length: i64, error: *mut i32) -> i32;
}
#[derive(Debug, PartialEq, Eq)]
pub enum MapError { Io(i32), OutOfMemory(i32) }
pub fn page_size() -> i64 { unsafe { native_file_channel_page_size() } }

/// Original raw return, including IOStatus.INTERRUPTED (-3); no Rust slice is manufactured here.
/// # Safety
/// The caller must own the file operation registration and account for every successful mapping.
/// The address must not be dereferenced without validating original map status and bounds.
pub unsafe fn map_readonly(fd: i32, offset: i64, length: i64) -> Result<i64, MapError> {
    let mut kind = 0;
    let mut error = 0;
    let address = native_file_channel_map_readonly(fd, offset, length, &mut kind, &mut error);
    match kind {
        0 | 3 => Ok(address),
        1 => Err(MapError::Io(error)),
        2 => Err(MapError::OutOfMemory(error)),
        _ => unreachable!("native map outcome"),
    }
}

/// # Safety
/// The address/length must refer to a mapping whose final access has completed. No retry is done;
/// the original interrupted sentinel is returned, and original errno accompanies other errors.
pub unsafe fn unmap(address: i64, length: i64) -> Result<i32, i32> {
    let mut error = 0;
    let result = native_file_channel_unmap(address, length, &mut error);
    if error == 0 { Ok(result) } else { Err(error) }
}
