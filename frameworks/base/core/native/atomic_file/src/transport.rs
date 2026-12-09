// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/util/AtomicFile.java
// Copyright (C) 2009 The Android Open Source Project

//! AtomicFile's C SDK result layout shared with the original Framework issuer.
use native_application_abi::Reference;
use native_throwable_print_abi::BorrowedException;
use std::ffi::c_void;
use std::io;

/// Synchronous original error view. Its reference protects all borrowed readout operations.
#[repr(C)]
#[derive(Clone)]
pub struct FailureView {
    /// Original producer error, never an io::Error layout exposed to the consumer.
    pub reference: Reference,
    /// Actual IOException catch membership.
    pub io: bool,
    /// Actual FileNotFoundException category, not inferred from errno.
    pub file_not_found: bool,
    /// Actual unchecked RuntimeException category.
    pub runtime: bool,
    /// Whether the original producer supplies a Throwable readout.
    pub has_readout: bool,
    /// Borrowed original Throwable graph under reference.
    pub readout: BorrowedException,
    /// Stable selected Rust I/O transport kind, not an Android exception category.
    pub kind: u32,
    /// Original error diagnostic; no class inference is made from these bytes.
    pub describe: unsafe extern "C" fn(*const c_void, *mut c_void,
        unsafe extern "C" fn(*mut c_void, *const u8, usize)),
}
/// Completes once synchronously. The stream/class pointer transfers ownership only on success.
pub type ResultReceiver<T = *mut c_void> = unsafe extern "C" fn(*mut c_void, T, *const FailureView);
/// Stable transport kind, distinct from Android catch classification.
pub fn encode_kind(kind: io::ErrorKind) -> u32 {
    use io::ErrorKind::*;
    match kind { NotFound=>1, PermissionDenied=>2, ConnectionRefused=>3, ConnectionReset=>4,
        ConnectionAborted=>5, NotConnected=>6, AddrInUse=>7, AddrNotAvailable=>8, BrokenPipe=>9,
        AlreadyExists=>10, WouldBlock=>11, InvalidInput=>12, InvalidData=>13, TimedOut=>14,
        WriteZero=>15, Interrupted=>16, UnexpectedEof=>17, Unsupported=>18, OutOfMemory=>19, _=>0 }
}
