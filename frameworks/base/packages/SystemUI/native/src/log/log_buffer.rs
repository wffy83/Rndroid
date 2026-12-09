// Copyright (C) 2020 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original NearbyMediaDevicesLog constructor and recyclable message/echo path.
//! Dump/freeze and printers from unselected buffers are not advertised here.
use super::logcat_echo_tracker::{EchoTracker, LogLevel};
use crate::dump_manager::{Dumpable, DumpManager};
use native_application_abi::{Reference, SharedReference};
use native_application_client::InwardApplicationContext;
use native_array_blocking_queue_client::{ArrayBlockingQueue, Error as QueueError};
use native_handler_runtime::CallbackFailure;
use native_thread_client::{Run, Thread, UncaughtFailure};
use parking_lot::ReentrantMutex;
use std::{ffi::c_void, sync::{Arc, Mutex, MutexGuard}};

const TRACE_TAG_APP: u64 = 1 << 12;
#[derive(Clone, Copy)]
pub enum NearbyPrinter { Registered, Unregistered, BinderDied }
#[derive(Clone, Copy)]
enum Printer { Default, Nearby(NearbyPrinter), Frozen, Unfrozen }
// These original reusable fields are reset even where this selected printer
// does not read them. They are not additional log consumers or fake reads.
#[allow(dead_code)]
struct MessageFields {
    level: LogLevel, tag: String, timestamp: i64, printer: Printer,
    exception: Option<CallbackFailure>, str1: Option<String>, str2: Option<String>,
    str3: Option<String>, int1: i32, int2: i32, long1: i64, long2: i64,
    double1: f64, bool1: bool, bool2: bool, bool3: bool, bool4: bool,
}
impl MessageFields {
    fn created() -> Self {
        Self { level: LogLevel::Debug, tag: "UnknownTag".into(), timestamp: 0,
            printer: Printer::Default, exception: None, str1: None, str2: None,
            str3: None, int1: 0, int2: 0, long1: 0, long2: 0, double1: 0.0,
            bool1: false, bool2: false, bool3: false, bool4: false }
    }
}
/// Same LogMessageImpl object is reset in the ring and queued by identity.
/// No immutable message snapshot replaces the original mutable allocation.
struct LogMessage { fields: Mutex<MessageFields> }
impl LogMessage {
    fn create() -> Arc<Self> { Arc::new(Self { fields: Mutex::new(MessageFields::created()) }) }
    fn reset(&self, tag: &str, level: LogLevel, printer: Printer) {
        let timestamp = native_system_time_client::current_time_millis();
        let mut fields = lock(&self.fields);
        fields.level = level; fields.tag = tag.to_owned(); fields.timestamp = timestamp;
        fields.printer = printer;
        // Selected callers pass the original null exception. The other reset
        // fields still clear on each recycle, just as LogMessageImpl.reset.
        let retired = fields.exception.take();
        fields.str1 = None; fields.str2 = None; fields.str3 = None;
        fields.int1 = 0; fields.int2 = 0; fields.long1 = 0; fields.long2 = 0;
        fields.double1 = 0.0; fields.bool1 = false; fields.bool2 = false;
        fields.bool3 = false; fields.bool4 = false;
        drop(fields); drop(retired);
    }
    fn reference(self: &Arc<Self>) -> SharedReference {
        // The original mutable LogMessage fields are protected by their mutex.
        unsafe { SharedReference::from_owned(Reference::from_class_parts(
            Arc::into_raw(self.clone()).cast(), message_retain, message_release, MESSAGE_REFERENCE_CLASS.identity())) }
    }
    fn render(&self) -> Result<String, CallbackFailure> {
        // The original printer reads int1 when invoked, not when enqueued.
        let fields = lock(&self.fields);
        Ok(match fields.printer {
            Printer::Nearby(NearbyPrinter::Registered) =>
                format!("Provider registered; total providers = {}", fields.int1),
            Printer::Nearby(NearbyPrinter::Unregistered) =>
                format!("Provider unregistered; total providers = {}", fields.int1),
            Printer::Nearby(NearbyPrinter::BinderDied) =>
                format!("Provider binder died; total providers = {}", fields.int1),
            Printer::Frozen => format!("{} frozen", fields.str1.as_deref().unwrap_or("null")),
            Printer::Unfrozen => format!("{} unfrozen", fields.str1.as_deref().unwrap_or("null")),
            Printer::Default => return Err(boundary("default LogMessage.toString printer is unselected")),
        })
    }
}
// API: M:java.util.concurrent.ArrayBlockingQueue#put(E)
unsafe extern "C" fn message_retain(data: *const c_void) {
    unsafe { Arc::increment_strong_count(data.cast::<LogMessage>()) };
}
// API: M:java.util.concurrent.ArrayBlockingQueue#put(E)
unsafe extern "C" fn message_release(data: *const c_void) {
    drop(unsafe { Arc::from_raw(data.cast::<LogMessage>()) });
}
struct RingFields { slots: Vec<Option<Arc<LogMessage>>>, omega: i64, frozen: bool }
static FROZEN_MESSAGE: once_cell::sync::Lazy<Arc<LogMessage>> =
    once_cell::sync::Lazy::new(LogMessage::create);
static DATE_FORMAT: once_cell::sync::OnceCell<Result<native_icu_simple_date_format_client::SimpleDateFormat,
    CallbackFailure>> = once_cell::sync::OnceCell::new();
pub struct LogBuffer {
    name: String, max_size: i32, tracker: Arc<dyn EchoTracker>, systrace: bool,
    ring_monitor: ReentrantMutex<()>, ring: Mutex<RingFields>,
    echo_queue: Option<ArrayBlockingQueue>, context: InwardApplicationContext,
}
impl Dumpable for LogBuffer {}
impl LogBuffer {
    pub fn new(name: &str, max_size: i32, tracker: Arc<dyn EchoTracker>, systrace: bool,
        context: InwardApplicationContext) -> Result<Arc<Self>, CallbackFailure> {
        // LogBuffer's static FROZEN_MESSAGE is initialized on first class use,
        // before its RingBuffer instance fields. It does not read wall time.
        let _ = &*FROZEN_MESSAGE;
        if max_size < 0 {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &format!("Illegal Capacity: {max_size}").encode_utf16().collect::<Vec<_>>())));
        }
        let slots = (0..max_size).map(|_| None).collect();
        // Original calls the tracker getter separately here and in init.
        let echo_queue = if tracker.in_background_thread() {
            Some(ArrayBlockingQueue::new(10)?)
        } else { None };
        let buffer = Arc::new(Self { name: name.to_owned(), max_size, tracker, systrace,
            ring_monitor: ReentrantMutex::new(()), ring: Mutex::new(RingFields {
                slots, omega: 0, frozen: false }), echo_queue, context });
        if buffer.tracker.in_background_thread() && buffer.echo_queue.is_some() {
            buffer.start_echo_thread()?;
        }
        Ok(buffer)
    }
    fn start_echo_thread(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let source = self.context.rooted()?;
        let application = source.application_reference();
        let body = Box::into_raw(Box::new(EchoThread { body: Mutex::new(Some(self.clone())) }));
        let run = Run { context: body.cast(), invoke: echo_thread_run, release: echo_thread_release };
        let name = format!("LogBuffer-{}", self.name).encode_utf16().collect::<Vec<_>>();
        // Resident Thread retains the whole original Application BEFORE start,
        // outside the foreign Run allocation and final release-return interval.
        let thread = match unsafe { Thread::create_named_with_source(&name, 0, Some(run),
            Some(&application)) } {
            Ok(thread) => thread,
            Err(error) => {
                // Constructor failure did not transfer this one Run reference.
                unsafe { echo_thread_release(body.cast()); }
                return Err(construction_failure(error));
            }
        };
        // kotlin.concurrent.thread changes daemon only when true (default is
        // false, retaining constructor inheritance), and explicitly sets 5.
        unsafe { thread.set_unstarted_priority(5); }
        let result = unsafe { thread.start() };
        if result.code == 0 { Ok(()) } else {
            let original = match native_thread_client::start_failure_uncaught(&result) {
                Some(original) => unsafe { CallbackFailure::from_uncaught(original) },
                None => CallbackFailure::new(NativeStartFailure(result)),
            };
            Err(original)
        }
        // No Thread back-field is added to LogBuffer: the original init also
        // discards the returned Thread, whose accepted target keeps running.
    }
    fn mutable(&self) -> bool { !lock(&self.ring).frozen && self.max_size > 0 }

    pub(crate) fn dump(&self, tail: usize,
        line: &mut impl FnMut(&[u16]) -> Result<(), CallbackFailure>,
    ) -> Result<(), CallbackFailure> {
        let _monitor = self.ring_monitor.lock();
        let ring = lock(&self.ring);
        if ring.slots.is_empty() { return Ok(()); }
        let count = ring.slots.len().min(ring.omega.max(0) as usize);
        let first = if tail == 0 { 0 } else { count.saturating_sub(tail) };
        let beginning = ring.omega - count as i64;
        let messages: Vec<_> = (first..count).filter_map(|index| {
            let slot = (beginning + index as i64).rem_euclid(ring.slots.len() as i64) as usize;
            ring.slots[slot].clone()
        }).collect();
        drop(ring);

        for message in messages {
            let (timestamp, level, tag, exception) = {
                let fields = lock(&message.fields);
                (fields.timestamp, fields.level, fields.tag.clone(), fields.exception.clone())
            };
            let formatter = DATE_FORMAT.get_or_init(|| {
                native_icu_simple_date_format_client::SimpleDateFormat::new(
                    &"MM-dd HH:mm:ss.SSS".encode_utf16().collect::<Vec<_>>(),
                    &native_locale_client::LocaleValue::us())
            }).as_ref().map_err(Clone::clone)?;
            let mut text = formatter.format(timestamp)?;
            let level = match level {
                LogLevel::Verbose => "V",
                LogLevel::Debug => "D",
                LogLevel::Info => "I",
                LogLevel::Warning => "W",
                LogLevel::Error => "E",
                LogLevel::Wtf => "WTF",
            };
            text.extend(format!(" {level} {tag}: ").encode_utf16());
            text.extend(message.render()?.encode_utf16());
            line(&text)?;
            if let Some(original) = exception {
                let reason = native_throwable_sdk::borrowed_readout(&original)
                    .ok_or_else(|| original.clone())?;
                let trace = crate::log_buffer_eulogizer::stack_trace(reason)?;
                for text in trace.split_terminator('\n') {
                    line(&text.encode_utf16().collect::<Vec<_>>())?;
                }
            }
        }
        Ok(())
    }
    fn obtain(&self, tag: &str, printer: Printer) -> Arc<LogMessage> {
        let _monitor = self.ring_monitor.lock();
        if !self.mutable() { return FROZEN_MESSAGE.clone(); }
        let message = {
            let mut ring = lock(&self.ring);
            let index = (ring.omega % i64::from(self.max_size)) as usize;
            ring.omega = ring.omega.wrapping_add(1);
            ring.slots[index].get_or_insert_with(LogMessage::create).clone()
        };
        message.reset(tag, LogLevel::Debug, printer);
        message
    }
    pub fn log_nearby(&self, printer: NearbyPrinter, providers: i32) -> Result<(), CallbackFailure> {
        let message = self.obtain("NearbyMediaDevices", Printer::Nearby(printer));
        // Original initializer runs even when obtain returned FROZEN_MESSAGE.
        lock(&message.fields).int1 = providers;
        self.commit(message)
    }
    fn log_freeze_state(&self, printer: Printer) -> Result<(), CallbackFailure> {
        let message = self.obtain("LogBuffer", printer);
        lock(&message.fields).str1 = Some(self.name.clone());
        self.commit(message)
    }

    /// Original freeze logs first, then stops both ring writes and echo admission.
    pub(crate) fn freeze(&self) -> Result<(), CallbackFailure> {
        let _monitor = self.ring_monitor.lock();
        if !lock(&self.ring).frozen {
            self.log_freeze_state(Printer::Frozen)?;
            lock(&self.ring).frozen = true;
        }
        Ok(())
    }

    /// Original unfreeze makes the ring writable before recording its own log.
    pub(crate) fn unfreeze(&self) -> Result<(), CallbackFailure> {
        let _monitor = self.ring_monitor.lock();
        if std::mem::take(&mut lock(&self.ring).frozen) {
            self.log_freeze_state(Printer::Unfrozen)?;
        }
        Ok(())
    }
    fn commit(&self, message: Arc<LogMessage>) -> Result<(), CallbackFailure> {
        let _monitor = self.ring_monitor.lock();
        if !self.mutable() { return Ok(()); }
        if let Some(queue) = &self.echo_queue {
            if queue.remaining_capacity()? > 0 {
                let value = message.reference();
                // The accepted Thread owns the whole Application across all
                // takes. Each queue value additionally leases its image code
                // outside final element-release, without a permanent inward
                // queue->Application cycle when interruption ends the thread.
                return match queue.put(&value, self.context.source_binding().weak_owner()) {
                    Ok(()) => Ok(()),
                    Err(QueueError::Interrupted) => self.echo(&message),
                    Err(QueueError::Original(original)) => Err(original),
                };
            }
        }
        self.echo(&message)
    }
    fn echo(&self, message: &LogMessage) -> Result<(), CallbackFailure> {
        let level = lock(&message.fields).level;
        let in_logcat = self.tracker.is_buffer_loggable(&self.name, level)? || {
            let fields = lock(&message.fields);
            let (tag, level) = (fields.tag.clone(), fields.level);
            drop(fields);
            self.tracker.is_tag_loggable(&tag, level)?
        };
        if !in_logcat && !self.systrace { return Ok(()); }
        let text = message.render()?;
        if self.systrace && native_trace_client::is_tag_enabled(TRACE_TAG_APP) {
            let (tag, level) = { let fields = lock(&message.fields);
                (fields.tag.clone(), fields.level) };
            let short = match level { LogLevel::Verbose => "V", LogLevel::Debug => "D",
                LogLevel::Info => "I", LogLevel::Warning => "W", LogLevel::Error => "E", LogLevel::Wtf => "WTF" };
            let text = format!("{} - {short} {tag}: {text}", self.name).encode_utf16().collect::<Vec<_>>();
            native_trace_client::instant_for_track_utf16(TRACE_TAG_APP,
                Some(&"UI Events".encode_utf16().collect::<Vec<_>>()), Some(&text));
        }
        if in_logcat {
            let (tag, level) = { let fields = lock(&message.fields);
                (fields.tag.encode_utf16().collect::<Vec<_>>(), fields.level) };
            let text = text.encode_utf16().collect::<Vec<_>>();
            // Only the real Nearby logger's DEBUG/null-exception calls reach
            // this component. No unselected level/WTF overload is mapped to d.
            if level != LogLevel::Debug { return Err(boundary("unselected log level reached Nearby buffer")); }
            // LogBuffer uses the three-argument d overload even with its actual
            // null Throwable. That path still appends/splits via Log.printlns.
            native_log_output::debug_without_throwable(&tag, &text)?;
        }
        Ok(())
    }
}
struct EchoThread { body: Mutex<Option<Arc<LogBuffer>>> }
// API: C:java.lang.Thread#<init>(Runnable,String)
unsafe extern "C" fn echo_thread_release(data: *mut c_void) {
    drop(unsafe { Box::from_raw(data.cast::<EchoThread>()) });
}
// API: C:java.lang.Thread#<init>(Runnable,String)
unsafe extern "C" fn echo_thread_run(data: *mut c_void, _: *const c_void) -> UncaughtFailure {
    let buffer = lock(unsafe { &(*data.cast::<EchoThread>()).body }).take()
        .expect("original started Thread.run body is consumed once");
    let result = (|| {
        let queue = buffer.echo_queue.as_ref().expect("original init checked nonnull queue");
        loop {
            let element = match queue.take() {
                Ok(element) => element,
                Err(QueueError::Interrupted) => {
                    let failure = Thread::current().interrupt();
                    return if failure.payload.is_null() { Ok(()) } else { Err(interrupt_failure(failure)) };
                }
                Err(QueueError::Original(original)) => return Err(original),
            };
            // This queue is private to the same actual LogBuffer. Validate its
            // issuing callbacks before borrowing the removed original object;
            // value/source stay live through echo and final foreign release.
            let value = element.value.as_reference();
            if !value.has_class(MESSAGE_REFERENCE_CLASS.identity()) {
                return Err(boundary("LogBuffer queue returned a different allocating owner"));
            }
            buffer.echo(unsafe { &*value.as_ptr().cast::<LogMessage>() })?;
        }
    })();
    match result {
        Ok(()) => UncaughtFailure::success(),
        Err(original) => original_uncaught(original),
    }
}
fn construction_failure(error: native_thread_client::ConstructionError) -> CallbackFailure {
    match error.uncaught() {
        Some(original) => unsafe { CallbackFailure::from_uncaught(original) },
        None => CallbackFailure::new(NativeConstructionFailure(error)),
    }
}
// Unknown producer outcomes remain those exact owning results, not replacement
// Throwable text/class. Their Drops retain the original final failure release.
#[derive(Debug)]
struct NativeConstructionFailure(native_thread_client::ConstructionError);
impl std::fmt::Display for NativeConstructionFailure {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "Native Thread construction outcome without Throwable readout: {:?}", self.0)
    }
}
impl std::error::Error for NativeConstructionFailure {}
#[derive(Debug)]
struct NativeStartFailure(native_thread_client::StartResult);
impl std::fmt::Display for NativeStartFailure {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "Native Thread start outcome without Throwable readout: {:?}", self.0)
    }
}
impl std::error::Error for NativeStartFailure {}
fn interrupt_failure(error: native_thread_client::Failure) -> CallbackFailure {
    unsafe { CallbackFailure::from_uncaught(UncaughtFailure { error, thread_death: false,
        print_stack: Some(unsupported_stack), readout: native_throwable_print_abi::BorrowedException::UNAVAILABLE }) }
}
fn original_uncaught(original: CallbackFailure) -> UncaughtFailure {
    if let Some(lease) = original.uncaught() { return lease; }
    // Keep an opaque Native producer opaque. The actual CF allocation survives;
    // no message-to-Throwable classification or replacement capture is made.
    UncaughtFailure { error: native_thread_client::Failure {
        payload: Box::into_raw(Box::new(original)).cast(), destroy: Some(opaque_release), describe: None },
        thread_death: false, print_stack: Some(unsupported_stack),
        readout: native_throwable_print_abi::BorrowedException::UNAVAILABLE }
}
// API: C:java.lang.Thread#<init>(Runnable,String)
unsafe extern "C" fn opaque_release(data: *mut c_void) { drop(unsafe { Box::from_raw(data.cast::<CallbackFailure>()) }); }
// API: C:java.lang.Thread#<init>(Runnable,String)
unsafe extern "C" fn unsupported_stack(_: *const c_void,
    _: *const native_throwable_print_abi::PrintStreamOrWriter) -> native_throwable_print_abi::CallResult {
    native_throwable_print_abi::CallResult::FormatCode(native_throwable_print_abi::FormatCode::UnsupportedReadout)
}
pub struct LogBufferFactory { dump: Arc<DumpManager>, tracker: Arc<dyn EchoTracker>,
    context: InwardApplicationContext }
impl LogBufferFactory {
    pub fn new(dump: Arc<DumpManager>, tracker: Arc<dyn EchoTracker>,
        context: InwardApplicationContext) -> Arc<Self> { Arc::new(Self { dump, tracker, context }) }
    pub fn create(&self, name: &str, requested: i32) -> Result<Arc<LogBuffer>, CallbackFailure> {
        (|| {
            let low_ram = native_activity_manager_user_sdk::is_low_ram_device_static_original()?;
            let size = if low_ram { requested.min(20) } else { requested };
            let buffer = LogBuffer::new(name, size, self.tracker.clone(), true, self.context.clone())?;
            self.dump.register_buffer(name, buffer.clone())?;
            Ok(buffer)
        })()
    }
}
fn boundary(text: &str) -> CallbackFailure { CallbackFailure::new(std::io::Error::new(
    std::io::ErrorKind::Unsupported, format!("NativeBoundary: {text}"))) }
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

static MESSAGE_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
