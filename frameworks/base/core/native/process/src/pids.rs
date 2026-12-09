// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/Process.java
// Copyright (C) 2006 The Android Open Source Project

//! Process.getPids: original C++ scan and Rust-owned fixed caller array / grown result.
use super::commands::platform_string;
use native_handler_runtime::CallbackFailure;
use std::ffi::{c_char, c_void};
/// The original lastArray is reused until capacity is exhausted. Grown arrays are new
/// owned storage; any already-written prefix remains in the caller's supplied array.
/// Holding table: Reused / borrow / original fixed array / returned borrow ends;
/// Owned / member / original replacement array / last result owner releases.
pub enum Pids<'a> { Reused(&'a mut [i32]), Owned(Vec<i32>) }
impl Pids<'_> {
    pub fn as_slice(&self) -> &[i32] { match self { Self::Reused(v) => v, Self::Owned(v) => v } }
    fn as_mut_slice(&mut self) -> &mut [i32] { match self { Self::Reused(v) => v, Self::Owned(v) => v } }
}
/// Holding table: data / member or borrowed / original lastArray / return;
/// failure / member / OOM before closedir / propagated after closedir.
struct Scan<'a> { data: Option<Pids<'a>>, position: usize, failure: Option<CallbackFailure> }
extern "C" {
    fn native_process_get_pids_impl(file: *const c_char, context: *mut c_void,
        append: unsafe extern "C" fn(*mut c_void, i32) -> bool) -> i32;
}
// ABI-INTEROP: android_os_Process_getPids
unsafe extern "C" fn append(context: *mut c_void, pid: i32) -> bool {
    let scan = &mut *context.cast::<Scan<'_>>();
    let count = scan.data.as_ref().map_or(0, |v| v.as_slice().len());
    if scan.position >= count {
        let next = if count == 0 { Some(10) } else { count.checked_mul(2) };
        let grown = next.filter(|v| *v <= i32::MAX as usize).and_then(|next| {
            let mut data = Vec::new();
            data.try_reserve_exact(next).ok()?;
            if let Some(previous) = scan.data.as_ref() { data.extend_from_slice(previous.as_slice()); }
            data.resize(next, 0);
            Some(data)
        });
        match grown {
            Some(data) => scan.data = Some(Pids::Owned(data)),
            None => { scan.failure = Some(native_throwable_sdk::out_of_memory_failure()); return false; }
        }
    }
    if let Some(data) = scan.data.as_mut() { data.as_mut_slice()[scan.position] = pid; }
    scan.position += 1;
    true
}
/// Null file throws; an open failure returns null without writing the caller's array.
/// A successful empty directory returns the supplied empty array, or null if none was supplied.
/// Numeric names, capacity 10/doubling, sorted live prefix and trailing -1 match the JNI entry.
pub fn get_pids<'a>(file: Option<&[u16]>, last: Option<&'a mut [i32]>)
    -> Result<Option<Pids<'a>>, CallbackFailure> {
    let file = file.ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
    let file = platform_string(file)?;
    let mut scan = Scan { data: last.map(Pids::Reused), position: 0, failure: None };
    let result = unsafe { native_process_get_pids_impl(file.as_ptr().cast(),
        (&mut scan as *mut Scan<'_>).cast(), append) };
    if let Some(error) = scan.failure { return Err(error); }
    if result == 0 { return Ok(None); }
    if let Some(data) = scan.data.as_mut() {
        let data = data.as_mut_slice();
        data[..scan.position].sort_unstable();
        data[scan.position..].fill(-1);
    }
    Ok(scan.data)
}
