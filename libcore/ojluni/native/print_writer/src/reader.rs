// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! java/io/Reader.java's abstract bulk-read/close virtual contract.
//! JsonReader calls the actual Reader with its original retained char[]; no
//! buffer, position, synchronization state, or input implementation lives here.
use crate::native_core_oj::native_print_writer::writer::CharArray;
use native_handler_runtime::CallbackFailure;

/// The original Reader receiver. Implementations own their original lock and
/// input state. Array storage locks must not span any caller or virtual callback.
/// The rest of Reader's base methods remain outside this narrow platform facet.
pub trait Reader {
    /// Original read(char[], int, int), preserving the actual array and range.
    /// The receiver may retain a clone of that same array, mutate it, or reenter
    /// the caller; no temporary slice or result-copy substitutes its identity.
    fn read_chars(&self, output: Option<&CharArray>, off: i32, len: i32)
        -> Result<i32, CallbackFailure>;
    /// Original explicit close and thrown completion. Dropping a reader does
    /// not invoke close or suppress its error.
    fn close(&self) -> Result<(), CallbackFailure>;
}
