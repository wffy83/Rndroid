// Copyright (C) 2021 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original frameworks/base/core/java/android/util/Dumpable.java.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use native_core_oj::{native_handler_runtime::CallbackFailure,
    native_print_writer::PrintWriterReceiver};

/// An object whose state can be written to the caller's actual PrintWriter.
///
/// Holding table: no reference fields or static state. `writer` and `args` are
/// synchronous loans ending when `dump` returns; neither is retained here.
/// No Send/Sync bound moves an implementation away from its original thread.
pub trait Dumpable {
    /// Original Android source declaration's binary name, supplied directly by
    /// the actual implementation (including `$` for nested declarations).
    /// This is only Dumpable's name input, with no Class/reflective metadata,
    /// runtime lookup, registry or instance identity attached to it.
    fn declaring_name(&self) -> &'static str;

    /// Original default getDumpableName. Keep the Android declaration name,
    /// since callers can also use it as a registration/command-selection key.
    /// An override still supplies arbitrary UTF-16, null, or its original error;
    /// the interface does not validate the result on a container's behalf.
    fn get_dumpable_name(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        let name = self.declaring_name();
        let mut units = Vec::new();
        // UTF-16 needs no more units than the UTF-8 declaration needs bytes.
        units.try_reserve_exact(name.len())
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        units.extend(name.encode_utf16());
        Ok(Some(units))
    }

    /// Original abstract dump. Dispatch reaches the same actual PrintWriter
    /// receiver, including subclass output and unchecked callback errors.
    /// The nullable argument array, null elements and arbitrary UTF-16 are
    /// distinct. The writer's @NonNull annotation adds no interface-level
    /// check: its actual implementation retains the original failure point.
    fn dump(&self, writer: Option<&dyn PrintWriterReceiver>,
        args: Option<&[Option<&[u16]>]>) -> Result<(), CallbackFailure>;
}
