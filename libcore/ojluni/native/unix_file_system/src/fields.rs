// Copyright (c) 1998, 2018, Oracle and/or its affiliates. All rights reserved.
// SPDX-License-Identifier: GPL-2.0-only WITH Classpath-exception-2.0
//! UnixFileSystem's retained absolute-path directory value, shared with StaticProperty.
//! No duplicate cache and no Java class-init gate for separators or VM installation paths.
use crate::native_static_property_abi::native_static_property_user_dir;
#[cfg(native_framework_libcore)]
use crate::native_unix_file_system_abi::InitializationError;
#[cfg(not(native_framework_libcore))]
use native_unix_file_system_abi::InitializationError;

/// Borrows StaticProperty's permanent directory for relative-to-absolute resolution.
pub fn user_dir() -> Result<&'static [u16], InitializationError> {
    let value = unsafe { native_static_property_user_dir() };
    if value.code != 0 {
        return Err(InitializationError { code: value.code, index: value.index });
    }
    Ok(unsafe { std::slice::from_raw_parts(value.units, value.length) })
}
