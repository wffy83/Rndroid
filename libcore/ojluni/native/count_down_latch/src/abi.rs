// SPDX-License-Identifier: GPL-2.0-only WITH Classpath-exception-2.0
use native_thread_abi::UncaughtFailure;
use std::ffi::c_void;

/// The original latch and the allocator's matching release operation.
#[repr(C)]
pub(super) struct OwnedLatch {
    pub(super) object: *mut c_void,
    pub(super) destroy: unsafe extern "C" fn(*mut c_void),
}

/// The current Thread was interrupted before or during the wait; AQS cleared the flag.
pub struct Interrupted(Option<UncaughtFailure>);
impl Interrupted {
    pub(super) fn new(failure: UncaughtFailure) -> Self { Self(Some(failure)) }
    /// Transfers the original AQS throw-site exception and readout, without a new capture.
    pub fn into_uncaught(mut self) -> UncaughtFailure { self.0.take().unwrap() }
}
impl Drop for Interrupted {
    fn drop(&mut self) {
        if let Some(error) = self.0.take() { unsafe {
            error.error.destroy.expect("original InterruptedException release")(error.error.payload);
        } }
    }
}
impl std::fmt::Debug for Interrupted {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("InterruptedException")
    }
}
impl std::fmt::Display for Interrupted {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("CountDownLatch.await interrupted")
    }
}
impl std::error::Error for Interrupted {}
