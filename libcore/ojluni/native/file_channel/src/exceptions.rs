// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The reached FileChannel throw sites retain their original shared Throwable fields.
//! Existing legacy results still carry their original Thread failure; this module only
//! preserves the producer readout that size/map/close consumers actually require.
use super::Failure;
use native_throwable_print_abi::{caused, leaf, BorrowedException, Cause, LocalExceptionReadout};
use native_throwable_text_abi::Description;
use std::ffi::c_void;

extern "C" {
    fn native_stack_trace_capture() -> *mut c_void;
}

pub(super) struct Exception {
    root: *mut c_void,
    readout: BorrowedException,
}
unsafe impl Send for Exception {}
unsafe impl Sync for Exception {}
impl Exception {
    pub(super) fn new(
        class: &'static str,
        message: Option<&str>,
        cause: Option<Exception>,
        java_error: bool,
    ) -> Self {
        let trace = unsafe { native_stack_trace_capture() };
        let description = Description::utf8(class, message);
        let has_cause = cause.is_some();
        let root = unsafe {
            match cause {
                Some(cause) => {
                    caused::native_throwable_caused_create(description, trace, cause.into_cause())
                }
                None => leaf::native_throwable_leaf_create(description, trace),
            }
        };
        let operations = LocalExceptionReadout { print_no_args: None,
            describe: Some(if has_cause {
                caused::native_throwable_caused_describe_utf8
            } else {
                leaf::native_throwable_leaf_describe_utf8
            }),
            print_stack: Some(if has_cause {
                caused::native_throwable_caused_print
            } else {
                leaf::native_throwable_leaf_print
            }),
            leaf_view: if has_cause {
                None
            } else {
                Some(leaf::native_throwable_leaf_view)
            },
            root_view: if has_cause {
                Some(caused::native_throwable_caused_root_view)
            } else {
                None
            },
            get_cause: if has_cause {
                Some(caused::native_throwable_caused_get_cause)
            } else {
                None
            },
            unknown_host: false,
            dead_system: false,
            thread_death: false,
            runtime_exception: false,
            java_error,
        };
        Self {
            root,
            readout: BorrowedException {
                context: root,
                operations,
            },
        }
    }
    #[cfg(target_os = "android")]
    pub(super) fn readout(&self) -> BorrowedException {
        self.readout
    }
    fn into_cause(self) -> Cause {
        let readout = self.readout;
        Cause {
            context: Box::into_raw(Box::new(self)).cast(),
            release: Some(release_exception),
            describe: Some(describe_exception),
            print_stack: Some(print_exception),
            readout,
        }
    }
}
impl Drop for Exception {
    fn drop(&mut self) {
        unsafe {
            if self.readout.operations.get_cause.is_some() {
                caused::native_throwable_caused_release(self.root);
            } else {
                leaf::native_throwable_leaf_release(self.root);
            }
        }
    }
}
// API: M:java.nio.channels.SeekableByteChannel#size(), M:java.nio.channels.FileChannel#map(java.nio.channels.FileChannel.MapMode,long,long)
unsafe extern "C" fn release_exception(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Exception>()));
}
// API: M:java.nio.channels.SeekableByteChannel#size(), M:java.nio.channels.FileChannel#map(java.nio.channels.FileChannel.MapMode,long,long)
unsafe extern "C" fn describe_exception(
    context: *const c_void,
    target: *mut c_void,
    emit: native_throwable_text_abi::Text,
) {
    let readout = (*context.cast::<Exception>()).readout;
    readout
        .operations
        .describe
        .expect("actual constructor description")(readout.context, target, emit);
}
// API: M:java.nio.channels.SeekableByteChannel#size(), M:java.nio.channels.FileChannel#map(java.nio.channels.FileChannel.MapMode,long,long)
unsafe extern "C" fn print_exception(
    context: *const c_void,
    target: *const native_throwable_print_abi::PrintStreamOrWriter,
) -> native_thread_abi::OutputResult {
    let readout = (*context.cast::<Exception>()).readout;
    readout
        .operations
        .print_stack
        .expect("actual constructor capture")(readout.context, target)
}

struct Forwarded {
    original: Failure,
    // Host's unchanged legacy caller does not yet project the retained original metadata.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    readout: BorrowedException,
}
unsafe impl Send for Forwarded {}
unsafe impl Sync for Forwarded {}
impl Drop for Forwarded {
    fn drop(&mut self) {
        super::discard(std::mem::replace(&mut self.original, Failure::success()));
    }
}
// API: M:java.nio.channels.SeekableByteChannel#size(), M:java.nio.channels.FileChannel#map(java.nio.channels.FileChannel.MapMode,long,long)
unsafe extern "C" fn release_forwarded(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Forwarded>()));
}
// API: M:java.nio.channels.SeekableByteChannel#size(), M:java.nio.channels.FileChannel#map(java.nio.channels.FileChannel.MapMode,long,long)
unsafe extern "C" fn describe_forwarded(
    context: *const c_void,
    target: *mut c_void,
    emit: native_throwable_text_abi::Text,
) {
    let original = &(*context.cast::<Forwarded>()).original;
    if let Some(describe) = original.describe {
        describe(original.payload, target, emit);
    }
}
pub(super) fn forward(original: Failure, readout: BorrowedException) -> Failure {
    let describe = original.describe.map(|_| describe_forwarded as _);
    Failure {
        payload: Box::into_raw(Box::new(Forwarded { original, readout })).cast(),
        destroy: Some(release_forwarded),
        describe,
    }
}
pub(super) fn policy(original: native_block_guard_abi::Failure) -> Failure {
    let readout = unsafe {
        original
            .readout
            .cast::<BorrowedException>()
            .as_ref()
            .copied()
    }
    .unwrap_or(BorrowedException::UNAVAILABLE);
    forward(
        Failure {
            payload: original.payload,
            destroy: original.destroy,
            describe: original.describe,
        },
        readout,
    )
}
pub(super) fn closed(code: i32) -> Failure {
    let class = match code {
        2 => "java.nio.channels.ClosedChannelException",
        3 => "java.nio.channels.ClosedByInterruptException",
        4 => "java.nio.channels.AsynchronousCloseException",
        _ => unreachable!("only original IOException constructors"),
    };
    let exception = Exception::new(class, None, None, false);
    Failure {
        payload: Box::into_raw(Box::new(exception)).cast(),
        destroy: Some(release_exception),
        describe: Some(describe_exception),
    }
}
/// Borrows metadata only after recognizing this owner's resident failure operations.
/// Parent failures were forwarded while their actual allocating-owner lease was still live.
#[cfg(target_os = "android")]
pub(super) unsafe fn readout(failure: &Failure) -> BorrowedException {
    match failure.destroy {
        Some(release) if release as usize == release_exception as usize => {
            (*failure.payload.cast::<Exception>()).readout
        }
        Some(release) if release as usize == release_forwarded as usize => {
            (*failure.payload.cast::<Forwarded>()).readout
        }
        Some(release) if release as usize == super::destroy as usize => {
            (*failure.payload.cast::<super::IoError>())
                .exception
                .readout()
        }
        _ => BorrowedException::UNAVAILABLE,
    }
}

/// Original Cleaner.clean fatal disposition. The same Unmapper failure remains the cause;
/// null System.err skips Error construction/printing but never skips Runtime.exit(1).
#[cfg(target_os = "android")]
pub(super) unsafe fn cleaner(failure: Failure, drop_context: bool) -> Option<native_thread_abi::UncaughtFailure> {
    let outcome = cleaner_outcome(failure);
    if drop_context {
        if let Some(failure) = outcome { native_thread_client::pend_uncaught(failure); }
        None
    } else { outcome }
}

/// Synchronous Cleaner.clean also lets print/exit failures escape its actual caller.
#[cfg(target_os = "android")]
pub(super) unsafe fn cleaner_outcome(failure: Failure) -> Option<native_thread_abi::UncaughtFailure> {
    crate::native_sun_misc_cleaner::failed(super::ChannelError::new(1, failure).into_cause())
}
