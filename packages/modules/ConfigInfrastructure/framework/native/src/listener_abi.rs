// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Internal C ABI of DeviceConfig's one process-shared listener table.
use std::ffi::c_void;

/// Borrowed immutable String view.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct View {
    /// Borrowed UTF-8 spelling of the existing immutable wire String.
    pub data: *const u8,
    /// Backing length.
    pub len: usize,
}
impl View {
    /// Borrows a live String value.
    pub fn of(value: &str) -> Self { Self { data: value.as_ptr(), len: value.len() } }
    /// Reads the synchronous borrowed value.
    /// # Safety
    /// Its UTF-8 backing remains valid throughout the borrow.
    pub unsafe fn text<'a>(self) -> &'a str {
        std::str::from_utf8(std::slice::from_raw_parts(self.data, self.len)).unwrap()
    }
}
/// Original ErrorSink C value; no owner state or Rust vtable crosses this projection.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ErrorSink {
    /// Original object/receiver identity.
    pub context: *mut c_void,
    /// Synchronous original Status fields and owned local-exception lease.
    pub set: unsafe extern "C" fn(*mut c_void, i32, i32, i32, View, i32, bool,
        *mut c_void, *const c_void, Option<unsafe extern "C" fn(*mut c_void)>,
        Option<unsafe extern "C" fn(*mut c_void)>),
}
/// Original Property C value; no owner state or Rust vtable crosses this projection.
#[repr(C)]
pub struct Property {
    /// Original key.
    pub key: View,
    /// Nullable value's borrowed spelling.
    pub value: View,
    /// Present non-null value; separate from a present-null map entry.
    pub has_value: bool,
}
/// Original Properties C value; no owner state or Rust vtable crosses this projection.
#[repr(C)]
pub struct Properties {
    /// Original namespace.
    pub namespace: View,
    /// Existing snapshot generation.
    pub generation: u64,
    /// Borrowed entries, including present-null values. The backing is non-null and aligned
    /// even when len is zero (the sole producer uses Vec::as_ptr), and stays live until the
    /// synchronous execute callback returns. Queued delivery owns its copied immutable map.
    pub values: *const Property,
    /// Entry count.
    pub len: usize,
}
/// Original Listener C value; no owner state or Rust vtable crosses this projection.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Listener {
    /// Original object/receiver identity.
    pub context: *mut c_void,
    /// Retains this same original object.
    pub retain: unsafe extern "C" fn(*mut c_void),
    /// Releases its original object lease, not registration.
    pub release: unsafe extern "C" fn(*mut c_void),
    /// Calls the consumer-local Executor override with borrowed immutable properties.
    pub execute: unsafe extern "C" fn(*mut c_void, *const Properties, ErrorSink) -> bool,
}
/// Original Observer C value; no owner state or Rust vtable crosses this projection.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Observer {
    /// Original object/receiver identity.
    pub context: *mut c_void,
    /// Explicitly unregisters this original transport.
    pub unregister: unsafe extern "C" fn(*mut c_void, ErrorSink) -> bool,
    /// Releases its original object lease, not registration.
    pub release: unsafe extern "C" fn(*mut c_void),
}
/// Synchronous namespace registration, producing a lease only on success.
pub type Register = unsafe extern "C" fn(*mut c_void, View, *mut Observer, ErrorSink) -> bool;
