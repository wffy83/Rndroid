// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The non-escaping read-only Files.readAllBytes operation, in the existing Core IO owner.
//! Rust owns the byte buffer. Original UnixPath errno mapping, FileDispatcher size,
//! BlockGuard, current Thread interruptor and NativeThreadSet remain their shared owners.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use super::{encoded, errno, io_error, strerror, Path};
use crate::native_file_channel_threads::{file_dispatcher, Channel, CloseFailure, EndError, NativeThreadSet};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, atomic::{AtomicI32, Ordering}};

/// fd / member / one private readonly Unix fd / explicit TWR close, or unwind.
/// threads / member / original in-flight pthread set / operation finally and close wait.
/// close_error / member / same original close failure across Channel's thin boundary / return.
/// The Channel interruptor retains this body only while the current Thread is blocked;
/// the body has no Channel backedge. No descriptor or file channel escapes this operation.
/// Local lifetime boundary: after an unsuccessful signal-and-wait, the last body release
/// closes the residual fd once registrations are gone. Java could leave that unreachable
/// channel until finalization. The readAllBytes consumer retains the original primary;
/// ordinary success, operation failure and explicit close keep their original TWR boundary.
struct Input {
    fd: AtomicI32,
    threads: NativeThreadSet,
    close_error: Mutex<Option<CallbackFailure>>,
}
fn native_io_error(code: i32) -> CallbackFailure {
    // JNU_ThrowIOExceptionWithLastError uses the platform strerror, capped at 255 bytes.
    let message = strerror(code);
    let message = &message.as_bytes()[..message.len().min(255)];
    native_throwable_sdk::io_message(Some(&String::from_utf8_lossy(message).encode_utf16().collect::<Vec<_>>()))
}
fn closed_error(class: &str) -> CallbackFailure {
    unsafe { native_throwable_sdk::constructor_failure(
        native_core_oj::native_throwable_sdk_owner::io_subclass_message(class, None)) }
}
fn policy_error(policy: file_dispatcher::PolicyFailure) -> CallbackFailure {
    let original = policy.into_raw();
    let readout = unsafe { original.readout.cast::<native_throwable_print_abi::BorrowedException>()
        .as_ref().copied() }.unwrap_or(native_throwable_print_abi::BorrowedException::UNAVAILABLE);
    unsafe { CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
        error: native_thread_abi::Failure { payload: original.payload, destroy: original.destroy,
            describe: original.describe },
        thread_death: readout.operations.thread_death,
        // CallbackFailure's existing adapter dispatches the printer with readout.context.
        // The BlockGuard failure payload is an ownership carrier, not that print context.
        print_stack: None,
        readout,
    }) }
}
#[derive(Clone, Copy)]
enum Operation { Read, Size, Position }
impl Input {
    fn close(&self) -> Result<(), CloseFailure> {
        let result = (|| {
            self.threads.signal_and_wait().map_err(native_io_error)?;
            let fd = self.fd.swap(-1, Ordering::SeqCst);
            if fd != -1 && unsafe { libc::close(fd) } < 0 { return Err(native_io_error(errno())); }
            Ok(())
        })();
        result.map_err(|original: CallbackFailure| {
            *self.close_error.lock().unwrap_or_else(|e| e.into_inner()) = Some(original.clone());
            // The exact original IOException is retained until Channel.close returns.
            unsafe { CloseFailure::from_raw(original.into_uncaught().error, true) }
        })
    }
    fn operation(&self, channel: &Arc<Channel>, operation: Operation, bytes: &mut [u8])
        -> Result<i64, CallbackFailure> {
        if !channel.is_open() { return Err(closed_error("java.nio.channels.ClosedChannelException")); }
        let mut value = -1;
        let result = (|| {
            if let Err(error) = channel.begin() {
                drop(error);
                return Err(self.close_error.lock().unwrap_or_else(|e| e.into_inner()).take()
                    .expect("this Channel close failure was retained"));
            }
            self.threads.with_registration(|| {
                if !channel.is_open() { return Ok(()); }
                loop {
                    if matches!(operation, Operation::Size) {
                        value = match file_dispatcher::size(self.fd.load(Ordering::SeqCst)) {
                            Ok(value) => value,
                            Err(file_dispatcher::SizeError::Io(code)) => return Err(native_io_error(code)),
                            Err(file_dispatcher::SizeError::Policy(error)) => return Err(policy_error(error)),
                        };
                    } else if matches!(operation, Operation::Position) {
                        let position = unsafe { libc::lseek64(self.fd.load(Ordering::SeqCst), 0, libc::SEEK_CUR) };
                        value = if position >= 0 { position } else { match errno() {
                            libc::EINTR => -3, code => return Err(native_io_error(code)) } };
                    } else {
                        file_dispatcher::on_read_from_disk().map_err(policy_error)?;
                        // Original FileDispatcherImpl.read0/IOUtil.convertReturnVal: a single
                        // read, -3 on EINTR, -2 on EAGAIN, EOF=-1; policy repeats on each retry.
                        let count = unsafe { libc::read(self.fd.load(Ordering::SeqCst),
                            bytes.as_mut_ptr().cast(), bytes.len()) };
                        value = if count > 0 { count as i64 } else if count == 0 { -1 }
                        else { match errno() { libc::EINTR => -3, libc::EAGAIN => -2,
                            code => return Err(native_io_error(code)) } };
                    }
                    if value != -3 || !channel.is_open() { return Ok(()); }
                }
            }).map_err(|_| native_throwable_sdk::out_of_memory_failure())?
        })();
        // Original end overrides operation errors, after removing the pthread registration.
        if let Err(error) = channel.end(if matches!(operation, Operation::Read) { value > 0 } else { value > -1 }) {
            drop(result);
            return Err(closed_error(match error {
                EndError::ClosedByInterrupt => "java.nio.channels.ClosedByInterruptException",
                EndError::AsynchronousClose => "java.nio.channels.AsynchronousCloseException",
            }));
        }
        result?;
        Ok(if value == -2 { 0 } else { value })
    }
}
impl Drop for Input {
    fn drop(&mut self) {
        let fd = *self.fd.get_mut();
        if fd != -1 { unsafe { libc::close(fd); } }
    }
}

fn with_input<T>(path: &[u16], body: impl FnOnce(&Input, &Arc<Channel>)
    -> Result<T, CallbackFailure>) -> Result<T, CallbackFailure> {
    let path = Path { bytes: encoded(path)? };
    let spelling = path.syscalls();
    let fd = loop {
        let fd = unsafe { libc::open(spelling.as_ptr(), libc::O_RDONLY) };
        if fd >= 0 { break fd; }
        let code = errno();
        if code != libc::EINTR { return Err(io_error(&path, code)); }
    };
    let input = Arc::new(Input { fd: AtomicI32::new(fd), threads: NativeThreadSet::new(),
        close_error: Mutex::new(None) });
    let close_input = input.clone();
    let channel = Channel::new(move || close_input.close());
    let result = body(&input, &channel);
    let close = channel.close().map_err(|error| {
        drop(error);
        input.close_error.lock().unwrap_or_else(|e| e.into_inner()).take()
            .expect("this Channel close failure was retained")
    });
    match (result, close) {
        (result, Ok(())) => result,
        (Ok(_), Err(close)) => Err(close),
        (Err(primary), Err(close)) => Err(native_throwable_sdk::suppress_close(primary, close)),
    }
}

/// The initial Path value is encoded/normalized by the original UnixPath owner. No Files
/// object/provider lookup/Java stream hierarchy is constructed for this fixed operation.
pub fn read_all_bytes(path: &[u16]) -> Result<Vec<u8>, CallbackFailure> {
    with_input(path, |input, channel| {
        const MAX: usize = i32::MAX as usize - 8;
        let too_large = || native_throwable_sdk::out_of_memory_message(Some(
            &"Required array size too large".encode_utf16().collect::<Vec<_>>()));
        let size = input.operation(&channel, Operation::Size, &mut [])?;
        if size > MAX as i64 { return Err(too_large()); }
        let mut bytes = Vec::new();
        let mut capacity = size as usize;
        bytes.try_reserve_exact(capacity).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        bytes.resize(capacity, 0);
        let mut read = 0;
        loop {
            let mut count = 0;
            while read < capacity {
                count = input.operation(&channel, Operation::Read, &mut bytes[read..])?;
                if count <= 0 { break; }
                read += count as usize;
            }
            if count < 0 { break; }
            let mut extra = [0];
            if input.operation(&channel, Operation::Read, &mut extra)? < 0 { break; }
            let next = if capacity <= MAX - capacity { (capacity * 2).max(8192) }
                else if capacity == MAX { return Err(too_large()); } else { MAX };
            bytes.try_reserve_exact(next - bytes.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            bytes.resize(next, 0);
            capacity = next;
            bytes[read] = extra[0]; read += 1;
        }
        bytes.truncate(read);
        Ok(bytes)
    })
}

/// Files.newBufferedReader's scoped, original read completion boundaries. The existing
/// StreamDecoder algorithm serves both REPORT and FileReader REPLACE; this facet adds only
/// this unescaped BufferedReader's private fill/direct-copy decisions. No Java stream class,
/// provider hierarchy, callback registration or codec implementation is created or copied.
/// The callback borrows the read primitive through EOF, then publishes its successful prefix
/// before the original TWR channel close. Borrowed output spans cannot escape a read.
pub fn with_utf8_reads(path: &[u16], body: &mut dyn FnMut(
    &mut dyn FnMut(&mut [u16]) -> Result<i32, CallbackFailure>) -> Result<(), CallbackFailure>)
    -> Result<(), CallbackFailure> {
    use native_core_oj::native_input_stream_reader::Utf8ReadState;
    // Files constructs the REPORT decoder before opening its input.
    let mut decode = Utf8ReadState::new(true)?;
    with_input(path, |input, channel| {
        let mut read_bytes = |bytes: &mut [u8], offset: usize| input.operation(channel, Operation::Read, &mut bytes[offset..]).map(|n| n as i32);
        let mut ready = || {
            let size = input.operation(channel, Operation::Size, &mut [])?;
            let position = input.operation(channel, Operation::Position, &mut [])?;
            Ok(size > position)
        };
        let mut buffer = [0u16; 8192];
        let (mut position, mut limit) = (0usize, 0usize);
        fn read1(decode: &mut Utf8ReadState, buffer: &mut [u16], position: &mut usize, limit: &mut usize,
            read: &mut dyn FnMut(&mut [u8], usize) -> Result<i32, CallbackFailure>,
            ready: &mut dyn FnMut() -> Result<bool, CallbackFailure>, output: &mut [u16]) -> Result<i32, CallbackFailure> {
            if *position >= *limit {
                if output.len() >= buffer.len() { return decode.read(output, read, ready); }
                // A failed private fill never reaches the original mBuf. A direct read above
                // writes the caller's actual buffer, including its prefix before a failure.
                let mut n = decode.read(buffer, read, ready)?;
                while n == 0 { n = decode.read(buffer, read, ready)?; }
                if n > 0 { *position = 0; *limit = n as usize; }
            }
            if *position >= *limit { return Ok(-1); }
            let count = output.len().min(*limit - *position);
            output[..count].copy_from_slice(&buffer[*position..*position + count]);
            *position += count; Ok(count as i32)
        }
        body(&mut |output| {
            if output.is_empty() { return Ok(0); }
            let count = read1(&mut decode, &mut buffer, &mut position, &mut limit,
                &mut read_bytes, &mut ready, output)?;
            if count <= 0 { return Ok(count); }
            let mut total = count as usize;
            while total < output.len() && decode.ready(&mut ready)? {
                let count = read1(&mut decode, &mut buffer, &mut position, &mut limit,
                    &mut read_bytes, &mut ready, &mut output[total..])?;
                if count <= 0 { break; }
                total += count as usize;
            }
            Ok(total as i32)
        })
    })
}
