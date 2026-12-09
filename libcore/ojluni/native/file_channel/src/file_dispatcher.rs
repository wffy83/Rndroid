/*
 * Copyright (c) 2000, 2012, Oracle and/or its affiliates. All rights reserved.
 * DO NOT ALTER OR REMOVE COPYRIGHT NOTICES OR THIS FILE HEADER.
 *
 * This code is free software; you can redistribute it and/or modify it
 * under the terms of the GNU General Public License version 2 only, as
 * published by the Free Software Foundation.  Oracle designates this
 * particular file as subject to the "Classpath" exception as provided
 * by Oracle in the LICENSE file that accompanied this code.
 *
 * This code is distributed in the hope that it will be useful, but WITHOUT
 * ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or
 * FITNESS FOR A PARTICULAR PURPOSE.  See the GNU General Public License
 * version 2 for more details (a copy is included in the LICENSE file that
 * accompanied this code).
 *
 * You should have received a copy of the GNU General Public License version
 * 2 along with this work; if not, write to the Free Software Foundation,
 * Inc., 51 Franklin St, Fifth Floor, Boston, MA 02110-1301 USA.
 *
 * Please contact Oracle, 500 Oracle Parkway, Redwood Shores, CA 94065 USA
 * or visit www.oracle.com if you need additional information or have any
 * questions.
 */

//! Original FileDispatcherImpl.size: one policy callback followed by one native attempt.
#![allow(missing_docs)]
use native_block_guard_abi::{Failure, Operation};
#[cfg(native_framework_libcore)]
use crate::native_block_guard::thread_operation;
#[cfg(not(native_framework_libcore))]
use native_block_guard_abi::thread_operation;

extern "C" { fn native_file_dispatcher_size(fd: i32, error: *mut i32) -> i64; }

/// Keeps the original BlockGuard owner's failure payload, not an errno/string substitute.
pub struct PolicyFailure(Failure);
// Required by BlockGuard's ABI contract: retained payloads support cross-thread diagnostics
// and final-owner destruction, just as the original exception reference does.
unsafe impl Send for PolicyFailure {}
unsafe impl Sync for PolicyFailure {}
impl PolicyFailure {
    pub fn into_raw(mut self) -> Failure { std::mem::replace(&mut self.0, Failure::success()) }
}
impl Drop for PolicyFailure {
    fn drop(&mut self) {
        if !self.0.payload.is_null() {
            unsafe { self.0.destroy.expect("policy failure destructor")(self.0.payload); }
        }
    }
}
pub enum SizeError { Policy(PolicyFailure), Io(i32) }

/// Shared original policy callback. FileChannel.map invokes this only on its first attempt;
/// FileDispatcher.size invokes it on EVERY retry. This helper has no policy state or cache.
pub fn on_read_from_disk() -> Result<(), PolicyFailure> {
    let failure = thread_operation(Operation::Read);
    if failure.payload.is_null() { Ok(()) } else { Err(PolicyFailure(failure)) }
}

/// A negative IOStatus.INTERRUPTED (-3) is returned intact for FileChannel's isOpen/retry loop.
/// Do not replace this with BlockGuardOs.fstat, whose own EINTR retry has different callbacks.
pub fn size(fd: i32) -> Result<i64, SizeError> {
    on_read_from_disk().map_err(SizeError::Policy)?;
    let mut error = 0;
    let result = unsafe { native_file_dispatcher_size(fd, &mut error) };
    if error == 0 { Ok(result) } else { Err(SizeError::Io(error)) }
}
