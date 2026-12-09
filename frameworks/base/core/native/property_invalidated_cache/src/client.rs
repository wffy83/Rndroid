// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/PropertyInvalidatedCache.java
// Copyright (C) 2019 The Android Open Source Project

//! Stateless Rust access to the single Framework PropertyInvalidatedCache DSO.

use std::ffi::{c_char, c_void, CString, NulError};
pub use native_system_properties_write::{Error as PropertyWriteError, WriteResult};

type Emit = unsafe extern "C" fn(*mut c_void, *const u8, usize, u8) -> i32;
type Recompute = unsafe extern "C" fn(*mut c_void, Emit, *mut c_void) -> i32;
extern "C" {
    fn native_property_auto_corker_create(property: *const c_char, delay: i32) -> *const c_void;
    fn native_property_auto_corker_cork(handle: *const c_void) -> i32;
    fn native_property_auto_corker_release(handle: *const c_void);
    fn native_property_cache_create(
        property: *const c_char,
        name: *const c_char,
        capacity: usize,
    ) -> *const c_void;
    fn native_property_cache_release(cache: *const c_void);
    fn native_property_cache_clear(cache: *const c_void);
    fn native_property_cache_query(
        cache: *const c_void,
        key: *const u8,
        key_length: usize,
        bypass: u8,
        recompute: Recompute,
        recompute_context: *mut c_void,
        output: Emit,
        output_context: *mut c_void,
    ) -> i32;
    fn native_property_cache_disable_local(name: *const c_char);
    fn native_property_cache_invalidate(property: *const c_char) -> WriteResult;
    fn native_property_cache_cork(property: *const c_char) -> i32;
    fn native_property_cache_uncork(property: *const c_char) -> i32;
}

/// One original AutoCorker; state, Handler and queued-message retention live in the shared owner.
pub struct AutoCorker { handle: *const c_void }
unsafe impl Send for AutoCorker {}
unsafe impl Sync for AutoCorker {}
impl AutoCorker {
    /// Creates without requiring a main Looper. The original default delay is 50 milliseconds.
    pub fn new(property: &str, delay_ms: i32) -> Result<Self, NulError> {
        let property = CString::new(property)?;
        Ok(Self { handle: unsafe { native_property_auto_corker_create(property.as_ptr(), delay_ms) } })
    }
    /// Invalidates immediately before main preparation, otherwise uses the original cork timer.
    pub fn auto_cork(&self) -> Result<(), i32> {
        let code = unsafe { native_property_auto_corker_cork(self.handle) };
        if code == 0 { Ok(()) } else { Err(code) }
    }
    /// Borrows this same allocating owner's AutoCorker handle for a synchronous platform call.
    /// No state/layout is exposed; retain self until the original owner's call returns.
    pub fn borrowed_handle(&self) -> *const c_void { self.handle }
}
impl Drop for AutoCorker {
    fn drop(&mut self) { unsafe { native_property_auto_corker_release(self.handle) }; }
}

/// A backing query failure is retained without converting it into a cache miss or null result.
#[derive(Debug)]
pub enum QueryError<E> {
    /// Original backing operation error (for example, a Binder exception).
    Recompute(E),
    /// Internal C boundary rejected the request/result protocol.
    Protocol(i32),
}

/// An owned handle; all data and synchronization live in the shared Framework owner.
pub struct PropertyInvalidatedCache {
    handle: *const c_void,
}

// The owner synchronizes queries/disable and never retains a borrowed caller callback.
unsafe impl Send for PropertyInvalidatedCache {}
unsafe impl Sync for PropertyInvalidatedCache {}

impl PropertyInvalidatedCache {
    /// Borrows the same allocating cache for its same-artifact typed Rust query.
    /// Keep this client alive throughout the synchronous owner call.
    pub fn borrowed_handle(&self) -> *const c_void { self.handle }
    /// Original clear(): discard this instance's entries and increment mClears only.
    pub fn clear(&self) { unsafe { native_property_cache_clear(self.handle) }; }
    /// Creates one original cache instance, registered under the given process-local cache name.
    pub fn new(property: &str, name: &str, capacity: usize) -> Result<Self, NulError> {
        let property = CString::new(property)?;
        let name = CString::new(name)?;
        Ok(Self {
            handle: unsafe {
                native_property_cache_create(property.as_ptr(), name.as_ptr(), capacity)
            },
        })
    }

    /// Queries with the default identity refresh. `key` contains only equality-significant
    /// fields; the synchronous closure may capture the remaining original query inputs.
    pub fn query<E>(
        &self,
        key: &[u8],
        bypass: bool,
        compute: impl FnMut() -> Result<Option<Vec<u8>>, E>,
    ) -> Result<Option<Vec<u8>>, QueryError<E>> {
        struct Query<F, E> {
            compute: F,
            error: Option<E>,
        }
        unsafe extern "C" fn recompute<F, E>(
            context: *mut c_void,
            emit: Emit,
            output: *mut c_void,
        ) -> i32
        where
            F: FnMut() -> Result<Option<Vec<u8>>, E>,
        {
            let query = &mut *context.cast::<Query<F, E>>();
            match (query.compute)() {
                Err(error) => {
                    query.error = Some(error);
                    1
                }
                Ok(None) => emit(output, std::ptr::null(), 0, 0),
                Ok(Some(value)) => emit(output, value.as_ptr(), value.len(), 1),
            }
        }
        unsafe extern "C" fn output(
            context: *mut c_void,
            bytes: *const u8,
            length: usize,
            present: u8,
        ) -> i32 {
            let value = if present == 0 {
                None
            } else if length == 0 {
                Some(Vec::new())
            } else {
                Some(std::slice::from_raw_parts(bytes, length).to_vec())
            };
            *context.cast::<Option<Option<Vec<u8>>>>() = Some(value);
            0
        }
        // This helper fixes F for the C thunk without storing any Rust ABI in the owner.
        fn run<F, E>(
            handle: *const c_void,
            key: &[u8],
            bypass: bool,
            compute: F,
        ) -> Result<Option<Vec<u8>>, QueryError<E>>
        where
            F: FnMut() -> Result<Option<Vec<u8>>, E>,
        {
            let mut query = Query {
                compute,
                error: None,
            };
            let mut value: Option<Option<Vec<u8>>> = None;
            let status = unsafe {
                native_property_cache_query(
                    handle,
                    key.as_ptr(),
                    key.len(),
                    u8::from(bypass),
                    recompute::<F, E>,
                    (&mut query as *mut Query<F, E>).cast(),
                    output,
                    (&mut value as *mut Option<Option<Vec<u8>>>).cast(),
                )
            };
            if let Some(error) = query.error {
                return Err(QueryError::Recompute(error));
            }
            if status != 0 {
                return Err(QueryError::Protocol(status));
            }
            value.ok_or(QueryError::Protocol(-3))
        }
        run(self.handle, key, bypass, compute)
    }
}

impl Drop for PropertyInvalidatedCache {
    fn drop(&mut self) {
        unsafe { native_property_cache_release(self.handle) };
    }
}

/// Disables existing and future instances with this name in the shared owner, not just this crate.
pub fn disable_local(name: &str) -> Result<(), NulError> {
    let name = CString::new(name)?;
    unsafe { native_property_cache_disable_local(name.as_ptr()) };
    Ok(())
}

/// Invalidates through the real system property, subject to the process's shared cork count.
pub fn invalidate(property: &std::ffi::CStr) -> Result<(), PropertyWriteError> {
    unsafe { native_property_cache_invalidate(property.as_ptr()).into_result() }
}

/// Starts a cork interval without creating a private Permission or Package counter.
pub fn cork(property: &std::ffi::CStr) -> Result<(), i32> {
    let status = unsafe { native_property_cache_cork(property.as_ptr()) };
    if status == 0 {
        Ok(())
    } else {
        Err(status)
    }
}

/// Ends one cork interval; the final uncork invalidates even when no mutation was recorded.
pub fn uncork(property: &std::ffi::CStr) -> Result<(), i32> {
    let status = unsafe { native_property_cache_uncork(property.as_ptr()) };
    if status == 0 {
        Ok(())
    } else {
        Err(status)
    }
}
