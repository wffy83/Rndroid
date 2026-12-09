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
//! Original System.initUnchangeableSystemProperties platform inputs, before specialProperties.
//! Original Linux and libcore ICU peers own data collection; System only assigns its properties.
use super::{InitialProperties, InitResult};
use std::ffi::c_char;
#[repr(C)]
struct NativeString {
    code: i32,
    units: *mut u16,
    length: usize,
}
impl NativeString {
    unsafe fn units(&self) -> Option<&[u16]> {
        if self.units.is_null() {
            None
        } else {
            Some(std::slice::from_raw_parts(self.units, self.length))
        }
    }
}
#[repr(C)]
struct Passwd {
    code: i32,
    error_number: i32,
    name: NativeString,
    uid: i32,
    gid: i32,
    directory: NativeString,
    shell: NativeString,
}
impl Drop for Passwd {
    fn drop(&mut self) {
        unsafe {
            native_libcore_io_passwd_release(self);
        }
    }
}
#[repr(C)]
struct Utsname {
    code: i32,
    error_number: i32,
    fields: [NativeString; 5],
}
impl Drop for Utsname {
    fn drop(&mut self) {
        unsafe {
            native_libcore_io_uname_release(self);
        }
    }
}
extern "C" {
    fn native_libcore_io_getuid() -> i32;
    fn native_libcore_io_getpwuid(uid: i32) -> Passwd;
    fn native_libcore_io_passwd_release(result: *mut Passwd);
    fn native_libcore_io_uname() -> Utsname;
    fn native_libcore_io_uname_release(result: *mut Utsname);
    fn native_libcore_icu_version(kind: i32, output: *mut c_char) -> i32;
    fn native_libcore_icu_version_capacity() -> i32;
}
fn failure(code: i32, error_number: i32, index: usize) -> InitResult {
    InitResult {
        code,
        error_number,
        index,
    }
}
pub(super) fn put(
    owner: &InitialProperties,
    key: &str,
    value: Option<&[u16]>,
    index: usize,
) -> InitResult {
    let mut units = Vec::new();
    if units.try_reserve_exact(key.len()).is_err() {
        return InitResult::new(2, index);
    }
    units.extend(key.encode_utf16());
    InitResult::new(
        match owner.put(&units, value) {
            0 => 0,
            1 => 5,
            _ => 2,
        },
        index,
    )
}
/// # Safety
/// Live retained System configuration Properties; no java.vm version is synthesized.
pub(super) unsafe fn apply_platform_properties(
    owner: &InitialProperties,
) -> InitResult {
    // ForwardingOs has no state/hook on getuid/getpwuid. Only the original ErrnoException
    // from getpwuid is caught by System and replaced with its literal "unknown".
    let passwd = native_libcore_io_getpwuid(native_libcore_io_getuid());
    const UNKNOWN: [u16; 7] = [117, 110, 107, 110, 111, 119, 110];
    if passwd.code != 0 && passwd.code != 3 {
        return InitResult::new(if passwd.code == 1 { 2 } else { 3 }, 2);
    }
    let r = put(
        owner,
        "user.name",
        if passwd.code == 3 {
            Some(&UNKNOWN)
        } else {
            passwd.name.units()
        },
        2,
    );
    if r.code != 0 {
        return r;
    }
    let info = native_libcore_io_uname();
    if info.code != 0 {
        return failure(
            match info.code {
                1 => 2,
                2 => 3,
                _ => 6,
            },
            info.error_number,
            3,
        );
    }
    // Actual makeStructUtsname constructs all five Strings before System reads these three.
    for (index, (key, field)) in [("os.arch", 4), ("os.name", 0), ("os.version", 2)]
        .iter()
        .enumerate()
    {
        let r = put(owner, key, info.fields[*field].units(), index + 3);
        if r.code != 0 {
            return r;
        }
    }
    for (kind, key) in [
        "android.icu.library.version",
        "android.icu.unicode.version",
        "android.icu.cldr.version",
    ]
    .iter()
    .enumerate()
    {
        let mut bytes = Vec::new();
        let capacity = native_libcore_icu_version_capacity() as usize;
        if bytes.try_reserve_exact(capacity).is_err() {
            return InitResult::new(2, kind + 6);
        }
        bytes.resize(capacity, 0);
        let error = native_libcore_icu_version(kind as i32, bytes.as_mut_ptr());
        if error != 0 {
            return failure(7, error, kind + 6);
        }
        let length = super::native_string_utf_length(bytes.as_ptr());
        let mut units = Vec::new();
        if units.try_reserve_exact(length).is_err() {
            return InitResult::new(2, kind + 6);
        }
        units.resize(length, 0);
        let used = super::native_platform_string_decode(bytes.as_ptr(), units.as_mut_ptr());
        units.truncate(used);
        let r = put(owner, key, Some(&units), kind + 6);
        if r.code != 0 {
            return r;
        }
    }
    InitResult::new(0, 0)
}
