// Copyright (C) 2006 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! frameworks/base/core/java/android/util/Printer.java.
use native_handler_runtime::CallbackFailure;
/// Original interface; implementations supply their real destination and errors.
/// A borrowed nullable UTF-16 line is valid only through this synchronous call.
pub trait Printer {
    /// Writes a line; the caller need not provide a trailing newline.
    fn println(&self,text:Option<&[u16]>)->Result<(),CallbackFailure>;
}
