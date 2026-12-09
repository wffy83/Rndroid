// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Narrow C layout for direct calls to the canonical local StatsManagerService Stub.
#![allow(missing_docs)]

use std::ffi::c_void;

pub const DESCRIPTOR: &str = "android.os.IStatsManagerService";

#[repr(C)]
pub struct StatusView {
    pub exception: i32,
    pub transport: i32,
    pub service_specific: i32,
    pub request_size: i32,
    pub message: *const u8,
    pub message_length: usize,
    /// Borrows the same producer Status's LocalException until Complete returns.
    pub local_exception: *const binder::LocalException,
}

pub type Complete = unsafe extern "C" fn(*mut c_void, *const StatusView);

#[repr(C)]
pub struct StatsManagerServiceTable {
    pub register_pull_atom_callback: unsafe extern "C" fn(
        *mut c_void,
        i32,
        i64,
        i64,
        *const i32,
        usize,
        *mut c_void,
        Complete,
        *mut c_void,
    ),
    pub unregister_pull_atom_callback:
        unsafe extern "C" fn(*mut c_void, i32, Complete, *mut c_void),
}
