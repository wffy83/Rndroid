// Copyright (C) 2010, 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! All members of dalvik/src/main/java/dalvik/system/CloseGuard.java.
//! CoreLibart owns the sole process enabled bit, reporter and tracker. Allocation
//! diagnostics retain the original open capture, without a Throwable support graph.
use crate::native_close_guard_abi as abi;
use std::{
    any::Any,
    ffi::{c_char, c_void, CString},
    fmt,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, OnceLock,
    },
};

const MESSAGE: &str = "A resource was acquired at attached stack trace but never released. See java.io.Closeable for information on avoiding resource leaks.";
static ENABLED: AtomicBool = AtomicBool::new(true);
// Holding table: reporter / process member / current original reporting policy / replacement.
// tracker / test registration / CloseGuardSupport observer / explicit restoration or removal.
// Selected callback snapshots independently hold their target until that call finishes;
// neither state nor callbacks own protected resources. Replaced callbacks retire outside locks.
static REPORTER: OnceLock<Mutex<Arc<dyn Reporter>>> = OnceLock::new();
static TRACKER: Mutex<Option<Arc<dyn Tracker>>> = Mutex::new(None);
fn reporter_slot() -> &'static Mutex<Arc<dyn Reporter>> {
    REPORTER.get_or_init(|| Mutex::new(Arc::new(DefaultReporter)))
}

/// Holding table: failure.payload / member / actual reporter error and canonical readout /
/// transfer or last Drop. The original producer, class and error capture are never replaced.
pub struct ReportFailure(abi::Failure);
// The existing failure ABI requires concurrent readout and non-unwinding release.
unsafe impl Send for ReportFailure {}
unsafe impl Sync for ReportFailure {}
impl ReportFailure {
    /// # Safety
    /// Takes an owned original ABI failure whose callbacks remain valid until destroy.
    pub unsafe fn from_abi(failure: abi::Failure) -> Result<(), Self> {
        if failure.payload.is_null() {
            Ok(())
        } else {
            Err(Self(failure))
        }
    }
    pub fn into_abi(self) -> abi::Failure {
        let this = std::mem::ManuallyDrop::new(self);
        unsafe { std::ptr::read(&this.0) }
    }
    /// Borrow of the same optional shared Handler error, protected by this failure's payload.
    pub fn callback_failure(&self) -> *const c_void {
        self.0.callback_failure
    }
}
impl Drop for ReportFailure {
    fn drop(&mut self) {
        if let Some(destroy) = self.0.destroy {
            unsafe {
                destroy(self.0.payload);
            }
        }
    }
}
impl fmt::Debug for ReportFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}
impl fmt::Display for ReportFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Some(describe) = self.0.describe else {
            return f.write_str("CloseGuard reporter failure (producer payload retained)");
        };
        let length = unsafe { describe(self.0.payload, std::ptr::null_mut(), 0) };
        let mut bytes = vec![0; length];
        unsafe {
            describe(self.0.payload, bytes.as_mut_ptr(), bytes.len());
        }
        f.write_str(&String::from_utf8_lossy(&bytes))
    }
}
impl std::error::Error for ReportFailure {}

#[derive(Debug)]
pub enum Error {
    NullCloser,
    NullReporter,
    Capture(i32),
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NullCloser => "closer == null",
            Self::NullReporter => "reporter == null",
            Self::Capture(_) => "CloseGuard allocation stack capture failed",
        })
    }
}
impl std::error::Error for Error {}

// Arbitrary API strings retain exact UTF-16. Existing fixed ASCII closer literals borrow
// static data; normal resource open does not copy them or preformat an allocation message.
#[derive(Clone)]
enum Text {
    Utf16(Arc<[u16]>),
    Literal(&'static str),
}
impl Text {
    fn append_to(&self, output: &mut Vec<u16>) {
        match self {
            Self::Utf16(text) => output.extend_from_slice(text),
            Self::Literal(text) => output.extend(text.encode_utf16()),
        }
    }
}

/// Diagnostic captured at the original open, independently retainable by Reporter/Tracker.
/// Holding table: closer / member / exact method text or borrowed fixed literal / last site hold.
/// stack / member / raw NativeTrace and its immutable code facts / last site hold.
/// No resource/owner back-reference, Java Throwable hierarchy or eager stack symbolization.
pub struct AllocationSite {
    closer: Text,
    stack: Stack,
}
struct Stack(*mut c_void);
unsafe impl Send for Stack {}
unsafe impl Sync for Stack {}
impl Drop for Stack {
    fn drop(&mut self) {
        unsafe {
            abi::native_stack_destroy(self.0);
        }
    }
}
impl AllocationSite {
    pub fn message(&self) -> Vec<u16> {
        let mut result: Vec<u16> = "Explicit termination method '".encode_utf16().collect();
        self.closer.append_to(&mut result);
        result.extend("' not called".encode_utf16());
        result
    }
    /// Borrows the existing lazily resolved NativeTrace while this site remains held.
    pub fn native_stack(&self) -> *const c_void {
        self.stack.0
    }
}

/// Original Reporter overloads, including the message-only overload's default no-op.
/// Any allows the original StrictMode check of its actual concrete reporter implementation;
/// it is Rust type identity, without a Java Class model or consumer-specific Core policy.
pub trait Reporter: Any + Send + Sync {
    fn report(
        &self,
        message: &[u16],
        allocation_site: &Arc<AllocationSite>,
    ) -> Result<(), ReportFailure>;
    fn report_message(&self, _message: &[u16]) -> Result<(), ReportFailure> {
        Ok(())
    }
}
/// Only CloseGuardSupport installs this test observer, as required by the original source.
/// Native development constraint / sole local diagnostic lifetime difference: Java's interface
/// could throw unchecked failures; these observers must not fail or unwind, and the Rust type
/// offers no failure return. No existing fallible callback is adapted or silently ignored.
/// The sole consumer keeps its original test-thread filter and allocation-site identity set;
/// explicit close removes that same site, and the rule restores the prior shared observer.
/// Reporter/API/capture failures are outside this constraint and keep their original paths.
pub trait Tracker: Send + Sync {
    fn open(&self, allocation_site: &Arc<AllocationSite>);
    fn close(&self, allocation_site: &Arc<AllocationSite>);
}
pub fn set_enabled(enabled: bool) {
    ENABLED.store(enabled, Ordering::SeqCst);
}
pub fn is_enabled() -> bool {
    ENABLED.load(Ordering::SeqCst)
}
pub fn get_reporter() -> Arc<dyn Reporter> {
    reporter_slot().lock().unwrap().clone()
}
pub fn set_reporter(reporter: Option<Arc<dyn Reporter>>) -> Result<(), Error> {
    let reporter = reporter.ok_or(Error::NullReporter)?;
    let old = std::mem::replace(&mut *reporter_slot().lock().unwrap(), reporter);
    drop(old);
    Ok(())
}
pub fn get_tracker() -> Option<Arc<dyn Tracker>> {
    TRACKER.lock().unwrap().clone()
}
pub fn set_tracker(tracker: Option<Arc<dyn Tracker>>) {
    let old = std::mem::replace(&mut *TRACKER.lock().unwrap(), tracker);
    drop(old);
}

#[derive(Clone)]
enum Info {
    Name(Text),
    Allocation(Arc<AllocationSite>),
}
/// Holding table: info / member / closer, explicit callsite or original allocation diagnostic /
/// close, successful replacement open, or last guard hold. The protected resource stays in its
/// original owner. Drop only retires diagnostic storage; it neither warns nor closes a resource.
/// The short field lock never crosses a callback or the last release of replaced information.
#[derive(Default)]
pub struct CloseGuard {
    info: Mutex<Option<Info>>,
}
impl CloseGuard {
    pub fn get() -> Self {
        Self::default()
    }
    pub fn open(&self, closer: Option<&[u16]>) -> Result<(), Error> {
        self.open_with_call_site(closer, None)
    }
    pub fn open_with_call_site(
        &self,
        closer: Option<&[u16]>,
        callsite: Option<&[u16]>,
    ) -> Result<(), Error> {
        let closer = Text::Utf16(Arc::from(closer.ok_or(Error::NullCloser)?));
        if !is_enabled() {
            self.replace(Info::Name(closer));
            return Ok(());
        }
        self.open_enabled(
            closer,
            callsite.map(|callsite| move || Text::Utf16(Arc::from(callsite))),
        ).map_err(Error::Capture)
    }
    /// Opens an original Native resource guard with its fixed Android closer name.
    pub fn open_literal(
        &self,
        closer: abi::Closer,
        callsite: Option<&str>,
    ) -> Result<(), i32> {
        let closer = Text::Literal(closer.name());
        if !is_enabled() {
            self.replace(Info::Name(closer));
            return Ok(());
        }
        self.open_enabled(
            closer,
            callsite.map(|callsite| {
                move || Text::Utf16(Arc::from(callsite.encode_utf16().collect::<Vec<_>>()))
            }),
        )
    }
    fn open_enabled<F: FnOnce() -> Text>(
        &self,
        closer: Text,
        callsite: Option<F>,
    ) -> Result<(), i32> {
        let tracker = get_tracker();
        if tracker.is_none() {
            if let Some(callsite) = callsite {
                self.replace(Info::Name(callsite()));
                return Ok(());
            }
        }
        let mut stack = std::ptr::null_mut();
        // NativeCapture.cpp with this valid out pointer returns only 0 or -ENOMEM.
        let capture = unsafe { abi::native_stack_capture(&mut stack) };
        if capture != 0 {
            return Err(capture);
        }
        let allocation = Arc::new(AllocationSite {
            closer,
            stack: Stack(stack),
        });
        self.replace(Info::Allocation(allocation.clone()));
        if let Some(tracker) = tracker {
            tracker.open(&allocation);
        }
        Ok(())
    }
    fn replace(&self, info: Info) {
        let old = self.info.lock().unwrap().replace(info);
        drop(old);
    }
    pub fn close(&self) {
        let tracker = get_tracker();
        let info = self.info.lock().unwrap().clone();
        if let (Some(tracker), Some(Info::Allocation(allocation))) = (tracker, info.as_ref()) {
            tracker.close(allocation);
        }
        // Read the current tracker, notify, then unconditionally clear at the original point.
        // A selected site stays alive through reentry, including replacement of this field.
        let old = self.info.lock().unwrap().take();
        drop(old);
    }
    pub fn warn_if_open(&self) -> Result<(), ReportFailure> {
        let info = self.info.lock().unwrap().clone();
        match info.as_ref() {
            None => Ok(()),
            Some(Info::Allocation(allocation)) => {
                get_reporter().report(&MESSAGE.encode_utf16().collect::<Vec<_>>(), allocation)
            }
            Some(Info::Name(name)) if is_enabled() => {
                let mut message: Vec<u16> =
                    format!("{MESSAGE} Callsite: ").encode_utf16().collect();
                name.append_to(&mut message);
                get_reporter().report_message(&message)
            }
            Some(Info::Name(name)) => {
                let mut message: Vec<u16> = "A resource failed to call ".encode_utf16().collect();
                name.append_to(&mut message);
                message.extend(". ".encode_utf16());
                log_utf16(&message);
                Ok(())
            }
        }
    }
}

struct DefaultReporter;
extern "C" {
    fn __android_log_write(priority: i32, tag: *const c_char, message: *const c_char) -> i32;
    fn native_platform_string_encoded_length(input: *const u16, length: usize) -> usize;
    fn native_platform_string_encode(
        input: *const u16,
        length: usize,
        output: *mut c_char,
    ) -> usize;
}
fn log_bytes(message: &[u8]) {
    let text =
        CString::new(message).expect("NativeTrace symbols and diagnostic literals exclude NUL");
    unsafe {
        __android_log_write(5, b"System\0".as_ptr().cast(), text.as_ptr());
    }
}
fn platform_bytes(message: &[u16]) -> Vec<u8> {
    // Same existing platform-string codec as original System.log(W): non-short U+0000,
    // supplementary pairs and isolated surrogate bytes are not replaced by Rust lossy UTF-8.
    let length = unsafe { native_platform_string_encoded_length(message.as_ptr(), message.len()) };
    let mut bytes = vec![0; length + 1];
    unsafe {
        native_platform_string_encode(message.as_ptr(), message.len(), bytes.as_mut_ptr().cast());
    }
    bytes
}
fn log_utf16(message: &[u16]) {
    let bytes = platform_bytes(message);
    unsafe {
        __android_log_write(5, b"System\0".as_ptr().cast(), bytes.as_ptr().cast());
    }
}
impl Reporter for DefaultReporter {
    fn report(
        &self,
        message: &[u16],
        allocation: &Arc<AllocationSite>,
    ) -> Result<(), ReportFailure> {
        log_utf16(message);
        let mut message: Vec<u16> = "java.lang.Throwable: ".encode_utf16().collect();
        message.extend(allocation.message());
        // Original System.logW writes the message header, then jniLogException writes
        // the entire summary/stack as ONE liblog record. Keep its truncation and
        // interleaving boundary, and retain Native symbol bytes without a lossy decode.
        let mut record = platform_bytes(&message);
        record.pop(); // temporary platform C terminator; log_bytes terminates the full record.
        record.push(b'\n');
        let stack = allocation.native_stack();
        // Only actual diagnostic readout resolves frames; normal open/close does not.
        for index in 0..unsafe { abi::native_stack_frame_count(stack) } {
            let mut frame = std::mem::MaybeUninit::uninit();
            if unsafe { abi::native_stack_frame(stack, index, frame.as_mut_ptr()) } != 0 {
                break;
            }
            let frame = unsafe { frame.assume_init() };
            let mut line = format!("  #{index:02} pc {:x} ", frame.relative_pc).into_bytes();
            if frame.map_name_present != 0 {
                line.extend_from_slice(unsafe {
                    std::slice::from_raw_parts(frame.map_name, frame.map_name_length)
                });
            }
            line.extend_from_slice(b" (");
            if frame.function_name_present != 0 {
                line.extend_from_slice(unsafe {
                    std::slice::from_raw_parts(frame.function_name, frame.function_name_length)
                });
            }
            line.extend_from_slice(format!("+{})", frame.function_offset).as_bytes());
            record.extend(line);
            record.push(b'\n');
        }
        log_bytes(&record);
        Ok(())
    }
    fn report_message(&self, message: &[u16]) -> Result<(), ReportFailure> {
        log_utf16(message);
        Ok(())
    }
}
