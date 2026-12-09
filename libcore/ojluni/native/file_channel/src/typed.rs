// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Same FileChannel allocation, reached through the owning stream's actual getChannel.
use super::{exceptions, Failure};
use crate::native_direct_buffer_owner as native_direct_buffer;
use native_throwable_print_abi::{BorrowedException, Cause, FormatCode, PrintStreamOrWriter};
use std::{ffi::c_void, ptr::NonNull};

/// Original size/map/close failure and its positive producer category.
pub struct ChannelError {
    code: i32,
    failure: Failure,
}
// Thread's retained failure and its original readout support cross-thread ownership.
unsafe impl Send for ChannelError {}
unsafe impl Sync for ChannelError {}
impl ChannelError {
    pub(super) fn new(code: i32, failure: Failure) -> Self {
        Self { code, failure }
    }
    /// Original IOException family declared by the FileChannel producer, never errno/text.
    pub fn is_io(&self) -> bool {
        matches!(self.code, 1..=4 | 11)
    }
    /// Borrows the same original exception while this error still owns its failure.
    pub fn exception_readout(&self) -> BorrowedException {
        unsafe { exceptions::readout(&self.failure) }
    }
    /// Transfers the actual failure and its original readout through Thread's existing boundary.
    pub fn into_uncaught(self) -> native_thread_abi::UncaughtFailure {
        let readout = self.exception_readout();
        native_thread_abi::UncaughtFailure {
            error: Failure {
                payload: Box::into_raw(Box::new(self)).cast(),
                destroy: Some(release),
                describe: Some(describe),
            },
            thread_death: readout.operations.thread_death,
            print_stack: Some(print),
            readout,
        }
    }
    pub(super) fn into_cause(self) -> Cause {
        let failure = self.into_uncaught();
        Cause {
            context: failure.error.payload,
            release: failure.error.destroy,
            describe: failure.error.describe,
            print_stack: failure.print_stack,
            readout: failure.readout,
        }
    }
}
impl Drop for ChannelError {
    fn drop(&mut self) {
        super::discard(std::mem::replace(&mut self.failure, Failure::success()));
    }
}
impl std::fmt::Display for ChannelError {
    fn fmt(&self, target: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let readout = self.exception_readout();
        if let Some(root) = unsafe { readout.root() } {
            let text = unsafe { &*root.description }.text();
            if text.code == 0 {
                let units = if text.length == 0 {
                    &[][..]
                } else {
                    unsafe { std::slice::from_raw_parts(text.units, text.length) }
                };
                let result = target.write_str(&String::from_utf16_lossy(units));
                unsafe { native_throwable_text_abi::native_throwable_text_release(text) };
                return result;
            }
        }
        write!(
            target,
            "FileChannel original failure readout unavailable (code {})",
            self.code
        )
    }
}
impl std::fmt::Debug for ChannelError {
    fn fmt(&self, target: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, target)
    }
}
impl std::error::Error for ChannelError {}
// API: M:java.nio.channels.SeekableByteChannel#size(), M:java.nio.channels.FileChannel#map(java.nio.channels.FileChannel.MapMode,long,long)
unsafe extern "C" fn release(raw: *mut c_void) {
    drop(Box::from_raw(raw.cast::<ChannelError>()));
}
// API: M:java.nio.channels.SeekableByteChannel#size(), M:java.nio.channels.FileChannel#map(java.nio.channels.FileChannel.MapMode,long,long)
unsafe extern "C" fn describe(
    raw: *const c_void,
    target: *mut c_void,
    emit: native_throwable_text_abi::Text,
) {
    let text = (*raw.cast::<ChannelError>()).to_string();
    emit(target, text.as_ptr(), text.len());
}
// API: M:java.nio.channels.SeekableByteChannel#size(), M:java.nio.channels.FileChannel#map(java.nio.channels.FileChannel.MapMode,long,long)
unsafe extern "C" fn print(
    raw: *const c_void,
    target: *const PrintStreamOrWriter,
) -> native_thread_abi::OutputResult {
    let readout = (*raw.cast::<ChannelError>()).exception_readout();
    match readout.operations.print_stack {
        Some(print) if !readout.context.is_null() => print(readout.context, target),
        _ => native_thread_abi::OutputResult::FormatCode(FormatCode::UnsupportedReadout),
    }
}

/// One external reference to the same cached FileChannel; it retains that channel's parent.
pub struct FileChannel(NonNull<c_void>);
// Core and the parent callbacks retain the original synchronized descriptor/channel objects.
unsafe impl Send for FileChannel {}
unsafe impl Sync for FileChannel {}
impl FileChannel {
    /// Adopts the actual original getChannel result, not a duplicated fd or new channel state.
    /// # Safety
    /// `channel` transfers an external reference from this FileChannel allocator.
    pub unsafe fn from_owned(channel: *const c_void) -> Self {
        Self(NonNull::new(channel.cast_mut()).expect("owned FileChannel reference"))
    }
    /// Original size() through the same position lock, thread registration and descriptor.
    pub fn size(&self) -> Result<i64, ChannelError> {
        let result = unsafe { super::size(self.0.as_ptr()) };
        if result.code == 0 {
            Ok(result.value)
        } else {
            Err(ChannelError::new(result.code, result.failure))
        }
    }
    /// The operation reached by ProcFileReader: original position(0), on the same
    /// channel and positionLock. Some(self) preserves returned identity; None is the
    /// original concurrent-close early return, before BlockGuard or the native seek.
    pub fn rewind(&self) -> Result<Option<&Self>, ChannelError> {
        use super::{file_dispatcher, io_failure, Core, EndError, OperationReference};
        extern "C" {
            // ABI-INTEROP: original FileChannelImpl.position0's native lseek64 operation.
            fn native_file_channel_position(fd: i32, offset: i64, error: *mut i32) -> i64;
        }
        let channel = self.0.as_ptr().cast_const();
        let core = unsafe { &*channel.cast::<Core>() };
        if !core.channel.is_open() { return Err(ChannelError::new(2, exceptions::closed(2))); }
        let _position = core.position_lock.enter();
        let mut position = -1;
        let mut returned_self = false;
        let outcome = (|| -> Result<(), ChannelError> {
            unsafe { super::acquire(channel); }
            core.channel.begin_with_keep_alive(Some(Box::new(OperationReference(channel))))
                .map_err(|error| ChannelError::new(1, error.into_raw()))?;
            core.owner.threads.with_registration(|| {
                if !core.channel.is_open() { return Ok(()); }
                // Unlike size(), original position invokes policy once BEFORE its EINTR loop.
                file_dispatcher::on_read_from_disk().map_err(|error|
                    ChannelError::new(6, exceptions::policy(error.into_raw())))?;
                loop {
                    let mut errno = 0;
                    position = unsafe { native_file_channel_position(
                        core.owner.descriptor_number(), 0, &mut errno) };
                    if errno != 0 { return Err(ChannelError::new(1, io_failure("Position failed", errno))); }
                    if position != -3 || !core.channel.is_open() { break; }
                }
                returned_self = true;
                Ok(())
            }).map_err(|_| ChannelError::new(5, Failure::success()))?
        })();
        // Registration has ended. Original end(p > -1) overrides a pending failure.
        if let Err(error) = core.channel.end(position > -1) {
            drop(outcome);
            let code = match error { EndError::ClosedByInterrupt => 3, EndError::AsynchronousClose => 4 };
            return Err(ChannelError::new(code, exceptions::closed(code)));
        }
        outcome?;
        Ok(if returned_self { Some(self) } else { None })
    }
    /// Original READ_ONLY map; null remains the original legal concurrently-closed result.
    pub fn map_readonly(
        &self,
        position: i64,
        size: i64,
    ) -> Result<Option<native_direct_buffer::MappedByteBuffer>, ChannelError> {
        let result = unsafe {
            super::mapping::map_readonly(self.0.as_ptr(), position, size)
        };
        match result.code {
            0 if result.buffer.is_null() => Ok(None),
            0 => Ok(Some(unsafe {
                native_direct_buffer::MappedByteBuffer::from_owned(
                    result.buffer,
                    exceptions::cleaner,
                )
            })),
            12 => {
                let failure = unsafe { exceptions::cleaner_outcome(result.failure) };
                let failure = match failure {
                    Some(failure) => exceptions::forward(failure.error, failure.readout),
                    // An already-running Runtime shutdown can return; this legacy outcome
                    // lacks end's closed category, so retain that explicit unpaired boundary.
                    None => Failure::success(),
                };
                Err(ChannelError::new(12, failure))
            }
            _ => Err(ChannelError::new(result.code, result.failure)),
        }
    }
}
impl Drop for FileChannel {
    fn drop(&mut self) {
        unsafe { super::release(self.0.as_ptr()) };
    }
}

/// FileInputStream's resident close dispatcher borrows only this allocator's close result.
/// # Safety
/// Failure is still owned by the caller and was emitted by this owner's close method.
pub unsafe fn close_failure_readout(failure: &Failure) -> BorrowedException {
    exceptions::readout(failure)
}
