// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/StatFs.java
//   Copyright (C) 2007 The Android Open Source Project

//! Complete core/java/android/os/StatFs.java, through the original shared Os.
//!
//! Holding table: mStat / instance-owned immutable StructStatVfs snapshot / all
//! queries / replaced only after successful restat, released with this object.
//! Path / call-scoped nullable UTF-16 loan / original BlockGuard and Linux path /
//! call end; no path, FD, cache, policy or second filesystem authority is retained.
//! An Os policy failure transfers its same producer payload into CallbackFailure;
//! that lease retains its readout until the last failure reference is released.
//! Native restat uses an exclusive instance borrow. Callers must finish their
//! data locks before its external BlockGuard callbacks; StorageStats H keeps
//! its nonescaping snapshot as a value and commits only after doStat returns.
#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_core_libart::native_errno_exception_message;
use native_block_guard_os_abi as os;
use native_handler_runtime::CallbackFailure;

/// Original filesystem snapshot. Queries never perform additional filesystem I/O.
pub struct StatFs {
    value: os::StatVfs,
}
impl StatFs {
    /// Original constructor, including nullable path and the exact doStat catch.
    pub fn new(path: Option<&[u16]>) -> Result<Self, CallbackFailure> {
        Ok(Self {
            value: do_stat(path)?,
        })
    }
    /// Original assignment follows successful doStat; any failure keeps mStat.
    pub fn restat(&mut self, path: Option<&[u16]>) -> Result<(), CallbackFailure> {
        self.value = do_stat(path)?;
        Ok(())
    }
    /// Original deprecated int getBlockSize, narrowing f_frsize without a clamp.
    pub fn block_size(&self) -> i32 {
        self.value.frsize as i32
    }
    /// Original getBlockSizeLong: f_frsize, rather than f_bsize or host page size.
    pub fn block_size_long(&self) -> i64 {
        self.value.frsize as i64
    }
    /// Original deprecated int getBlockCount.
    pub fn block_count(&self) -> i32 {
        self.value.blocks as i32
    }
    /// Original getBlockCountLong.
    pub fn block_count_long(&self) -> i64 {
        self.value.blocks as i64
    }
    /// Original deprecated int getFreeBlocks, including reserved blocks.
    pub fn free_blocks(&self) -> i32 {
        self.value.bfree as i32
    }
    /// Original getFreeBlocksLong, including reserved blocks.
    pub fn free_blocks_long(&self) -> i64 {
        self.value.bfree as i64
    }
    /// Original getFreeBytes, including Java signed-long multiplication overflow.
    pub fn free_bytes(&self) -> i64 {
        self.free_blocks_long().wrapping_mul(self.block_size_long())
    }
    /// Original deprecated int getAvailableBlocks.
    pub fn available_blocks(&self) -> i32 {
        self.value.bavail as i32
    }
    /// Original getAvailableBlocksLong, excluding reserved blocks.
    pub fn available_blocks_long(&self) -> i64 {
        self.value.bavail as i64
    }
    /// Original getAvailableBytes, including Java signed-long multiplication overflow.
    pub fn available_bytes(&self) -> i64 {
        self.available_blocks_long()
            .wrapping_mul(self.block_size_long())
    }
    /// Original getTotalBytes, including Java signed-long multiplication overflow.
    pub fn total_bytes(&self) -> i64 {
        self.block_count_long().wrapping_mul(self.block_size_long())
    }
}

fn do_stat(path: Option<&[u16]>) -> Result<os::StatVfs, CallbackFailure> {
    let mut value = os::StatVfs {
        frsize: 0,
        bavail: 0,
        blocks: 0,
        bfree: 0,
    };
    // Original BlockGuardOs.onReadFromDisk -> VM onPathAccess -> ScopedUtfChars
    // null/allocation handling -> TEMP_FAILURE_RETRY(statvfs). A null path must
    // therefore reach both original policies before Linux produces its NPE.
    #[cfg(native_framework_libcore)]
    let result = crate::native_core_oj::native_core_libart::native_block_guard_os::statvfs_snapshot(path, &mut value);
    #[cfg(not(native_framework_libcore))]
    let result = unsafe {
        os::native_block_guard_os_statvfs_snapshot(
            path.map_or(std::ptr::null(), <[u16]>::as_ptr),
            path.map_or(0, <[u16]>::len),
            &mut value,
        )
    };
    match result.kind {
        0 => Ok(value),
        1 => {
            // Only ErrnoException enters the original catch. Retain its actual
            // Throwable as cause; do not fold its class/message into IAE text.
            let errno =
                native_errno_exception_message::ErrnoException::new("statvfs", result.errno);
            let prefix = "Invalid path: ";
            let path = path.unwrap_or(&[110, 117, 108, 108]);
            let length = prefix
                .len()
                .checked_add(path.len())
                .ok_or_else(native_throwable_sdk::out_of_memory_failure)?;
            let mut message = Vec::new();
            message
                .try_reserve_exact(length)
                .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            message.extend(prefix.encode_utf16());
            message.extend_from_slice(path);
            Err(native_throwable_sdk::illegal_argument_message_cause(
                Some(&message),
                errno.retained_cause(),
            ))
        }
        3 => Err(native_throwable_sdk::out_of_memory_failure()),
        4 => Err(native_throwable_sdk::null_pointer_failure()),
        5 => {
            // The policy owns its original immutable readout and concurrent
            // release operations. Thread's shared failure transport adopts the
            // same payload; it does not dispatch, recapture or manufacture a
            // Throwable when a producer has no structured readout.
            let original = result.policy;
            let readout = unsafe {
                original
                    .readout
                    .cast::<native_throwable_print_abi::BorrowedException>()
                    .as_ref()
                    .copied()
            }
            .unwrap_or(native_throwable_print_abi::BorrowedException::UNAVAILABLE);
            Err(unsafe {
                CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
                    error: native_thread_abi::Failure {
                        payload: original.payload,
                        destroy: original.destroy,
                        describe: original.describe,
                    },
                    thread_death: readout.operations.thread_death,
                    print_stack: None,
                    readout,
                })
            })
        }
        _ => unreachable!("Os.statvfs returned an error outside its original contract"),
    }
}

/// Original SQLiteGlobal fused new StatFs(path).getBlockSize(), using the same algorithm.
pub fn block_size(path: Option<&[u16]>) -> Result<i32, CallbackFailure> {
    StatFs::new(path).map(|value| value.block_size())
}
