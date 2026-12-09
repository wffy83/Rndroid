// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Same-process `INotificationManager.Stub.asInterface` branch. The shared Framework class
//! DSO stores this owner-specific callback only alongside the matching published Binder.
//! Every payload pointer is borrowed for one synchronous call and has an owner-defined C
//! layout. Remote Binder calls never use this ABI.
use std::ffi::c_void;

/// One immutable C-layout local Stub callback and its originating owner lease.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct LocalServiceReference {
    /// Opaque callback owner; only its originating image dereferences it.
    pub data: *const c_void,
    /// Retain one callback owner reference before leaving the shared slot lock.
    pub retain: unsafe extern "C" fn(*const c_void),
    /// Release that exact reference after dispatch or unregistration.
    pub release: unsafe extern "C" fn(*const c_void),
    /// Synchronous original enqueue local interface call.
    pub enqueue: unsafe extern "C" fn(
        *const c_void, *const u8, usize, *const u8, usize, bool, *const u8, usize,
        i32, *const c_void, i32,
    ) -> *mut c_void,
    /// Synchronous original cancel local interface call.
    pub cancel: unsafe extern "C" fn(
        *const c_void, *const u8, usize, *const u8, usize, bool, *const u8, usize,
        i32, i32,
    ) -> *mut c_void,
    /// Synchronous channel-list call with original-owner C views.
    pub create_channels: unsafe extern "C" fn(
        *const c_void, *const u8, usize, *const c_void, usize,
    ) -> *mut c_void,
    /// Synchronous one-channel delete local interface call.
    pub delete_channel: unsafe extern "C" fn(
        *const c_void, *const u8, usize, *const u8, usize,
    ) -> *mut c_void,
}

// Only the owning image creates callbacks and retains their context. The shared DSO invokes
// them synchronously while the matching Binder remains alive; the vtable itself is immutable.
unsafe impl Send for LocalServiceReference {}
unsafe impl Sync for LocalServiceReference {}
