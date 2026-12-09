// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! android.icu.impl.ICUBinary shared file registry and package buffer consumer.
#![allow(missing_docs)]
// File-stream Host carriers already use this shared provider; retain its native link.
#[cfg(not(target_os = "android"))]
extern crate native_unix_file_system;

use native_icu_binary_format::{Package, Error, mapped::MappedBytes};
use native_icu_binary_abi::{Result as Outcome, Failure};
use native_direct_buffer_abi as buffer;
use std::ffi::c_void;
mod file;
mod data_files;
// ICUData.PACKAGE_NAME = "icudt" + VersionInfo.ICU_DATA_VERSION_PATH, not the host endian.
const PACKAGE_NAME: &[u8] = b"icudt72b";
fn normal(pointer: *const c_void, valid: bool) -> Outcome {
    Outcome { buffer: pointer, valid, code: 0, buffer_error: 0, failure: Failure::success() }
}
fn error(error: Error) -> Outcome {
    let mut result = normal(std::ptr::null(), false);
    match error {
        Error::Buffer(code) => { result.code = 2; result.buffer_error = code; },
        Error::Bounds => result.code = 1,
        Error::Header(_) => unreachable!("validate catches only the original header IOException"),
    }
    result
}
unsafe fn release(view: *const c_void, result: Outcome) -> Outcome {
    let failure = buffer::native_direct_buffer_release(view);
    if failure.payload.is_null() { result }
    else { Outcome { buffer: std::ptr::null(), valid: false, code: 3, buffer_error: 0, failure } }
}
/// # Safety
/// bytes is a borrowed live DirectByteBuffer, initially positioned at zero. Changes order
/// and position exactly at the original readHeader boundaries; no extra buffer reference.
#[no_mangle]
pub unsafe extern "C" fn native_icu_binary_package_validate(bytes: *const c_void) -> Outcome {
    let input = MappedBytes::borrow(bytes);
    match Package::open(&input, PACKAGE_NAME) {
        Ok(package) => normal(std::ptr::null(), package.is_some()),
        Err(failure) => error(failure),
    }
}
/// # Safety
/// bytes is a live validated package view; key is readable UTF-16 (including empty).
/// Success transfers an independent mutable-position item view sharing the original MemoryRef.
#[no_mangle]
pub unsafe extern "C" fn native_icu_binary_package_get(bytes: *const c_void,
    key: *const u16, length: usize) -> Outcome {
    let input = MappedBytes::borrow(bytes);
    let state = input.state();
    let package = Package::from_validated(&input, state.position as usize, state.big_endian, PACKAGE_NAME.len());
    let index = match package.find_index(std::slice::from_raw_parts(key, length)) {
        Ok(Some(index)) => index,
        Ok(None) => return normal(std::ptr::null(), false),
        Err(failure) => return error(failure),
    };
    let mut code = 0;
    let duplicate = buffer::native_direct_buffer_duplicate(bytes, &mut code);
    if code != 0 { return error(Error::Buffer(code)); }
    let position = match package.data_position(index) {
        Ok(position) => position,
        Err(failure) => return release(duplicate, error(failure)),
    };
    code = buffer::native_direct_buffer_position(duplicate, position);
    if code != 0 { return release(duplicate, error(Error::Buffer(code))); }
    let limit = match package.data_position(index + 1) {
        Ok(limit) => limit,
        Err(failure) => return release(duplicate, error(failure)),
    };
    code = buffer::native_direct_buffer_limit(duplicate, limit);
    if code != 0 { return release(duplicate, error(Error::Buffer(code))); }
    let slice = buffer::native_direct_buffer_slice(duplicate, &mut code);
    if code != 0 { return release(duplicate, error(Error::Buffer(code))); }
    // sliceWithOrder preserves the DUPLICATE's order. In Android duplicate() starts BIG_ENDIAN,
    // independently of the validated package's endian; don't silently reuse the package order.
    let mut duplicate_state = std::mem::MaybeUninit::uninit();
    buffer::native_direct_buffer_state(duplicate, duplicate_state.as_mut_ptr());
    buffer::native_direct_buffer_order(slice, duplicate_state.assume_init().big_endian);
    release(duplicate, normal(slice, true))
}
