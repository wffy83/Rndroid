// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityThread.java
// Copyright (C) 2006 The Android Open Source Project

//! Original bind-time SharedMemory input and ActivityThread font initialization.
//! The Binder callback only retains its descriptor/error; the original H consumes
//! it before resource configuration. No application or font authority lives here.
#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_core_libart::native_errno_exception_message;
#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::ParcelFileDescriptor;
use native_handler_runtime::CallbackFailure;
use crate::native_shared_memory::{MemoryError, SharedMemory};
use std::sync::Arc;

#[derive(Clone, Debug)]
pub(super) enum BindFontMap {
    Memory(Arc<SharedMemory>),
    // The concrete duplication producer supplies the ErrnoException fact.
    // Keep its original Throwable until the original main-thread catch, rather
    // than stringify it into a protocol fatal on the Binder pool thread.
    ErrnoFailure(CallbackFailure),
    NativeFailure(CallbackFailure),
}
impl PartialEq for BindFontMap {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Memory(left), Self::Memory(right)) => Arc::ptr_eq(left, right),
            (Self::ErrnoFailure(left), Self::ErrnoFailure(right))
                | (Self::NativeFailure(left), Self::NativeFailure(right)) => left == right,
            _ => false,
        }
    }
}
impl Eq for BindFontMap {}
impl BindFontMap {
    pub(super) fn from_wire(descriptor: &ParcelFileDescriptor) -> Self {
        // The AIDL method borrows its transaction input; H and mBoundApplication
        // need their owned descriptor after that transaction returns.
        match descriptor.as_ref().try_clone() {
            Ok(file) => match SharedMemory::from_file(file) {
                Ok(memory) => Self::Memory(memory),
                Err(error) => Self::NativeFailure(error),
            },
            Err(error) => {
                let Some(errno) = error.raw_os_error() else {
                    return Self::NativeFailure(CallbackFailure::new(error));
                };
                // std File::try_clone uses F_DUPFD_CLOEXEC on this Android target.
                let error = native_errno_exception_message::ErrnoException::new("fcntl", errno);
                let cause = error.retained_cause();
                let original = native_thread_abi::UncaughtFailure {
                    error: native_thread_abi::Failure { payload: cause.context,
                        destroy: cause.release, describe: cause.describe },
                    print_stack: cause.print_stack, thread_death: false, readout: cause.readout,
                };
                Self::ErrnoFailure(unsafe { CallbackFailure::from_uncaught(original) })
            },
        }
    }
}

pub(super) fn initialize(input: Option<&BindFontMap>) -> Result<(), CallbackFailure> {
    // ENABLE_LAZY_TYPEFACE_INITIALIZATION is true in the original Android14 tree.
    // Only the concrete descriptor ErrnoException or the existing IOException
    // producer facts enter this catch; Error and opaque failures cannot fake fallback.
    let result = match input {
        Some(BindFontMap::ErrnoFailure(error) | BindFontMap::NativeFailure(error)) =>
            Err(MemoryError::Other(error.clone())),
        Some(BindFontMap::Memory(memory)) =>
            crate::native_graphics_typeface::set_system_font_map_from_bind_memory(Some(memory.clone())),
        None => crate::native_graphics_typeface::set_system_font_map_from_bind_memory(None),
    };
    let errno = result.as_ref().err().map_or(false, MemoryError::is_errno);
    match result.map_err(MemoryError::into_callback_failure) {
        Err(error) if errno || matches!(input, Some(BindFontMap::ErrnoFailure(_)))
            || native_throwable_sdk::catch_membership(&error)
                == Some(native_throwable_sdk::CatchMembership::IOException) => {
            // Original Slog.e has this message only, not the caught Throwable.
            native_log_println::println_buffer(3, 6,
                &"ActivityThread".to_utf16_vec(),
                &"Failed to parse serialized system font map".to_utf16_vec());
            crate::native_graphics_typeface::load_preinstalled_system_font_map(
                crate::native_system_fonts::FontPageAdvice::Default)
        },
        other => other,
    }
}
