// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original FileLog class fields and its file-logger Handler callback.
//! Calendar, formatter and stream authority remain in their shared SDK owners.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_client::InwardApplicationContext;

use native_calendar_client::Calendar;
use native_file_path_client::{FilePath, OperationError};
use native_handler_runtime::{callback_failure_from_io, CallbackFailure, HandlerError,
    HandlerThread, MessageOptions, TypedEventDispatcher, TypedHandler};
use native_monitor_client::Monitor;
use native_print_writer_output_sdk::FilePrintWriter;
use native_simple_date_format_client::SimpleDateFormat;
use std::sync::{Arc, Mutex, MutexGuard};

const WRITE: i32 = 1;
const CLOSE: i32 = 2;

pub struct FileLog;
pub(crate) struct FileLogClass {
    formatter: Mutex<SimpleDateFormat>,
    // The original DATE_FORMAT object's monitor, not a queue/worker lock.
    date_format_monitor: Monitor,
    handler: Mutex<Option<Arc<HandlerRecord>>>,
    directory: Mutex<Option<Arc<FilePath>>>,
    // Image-only code, never a permanent full Application root. Framework's
    // bound Callback capability retains it beyond dispatcher.release RETURN.
    
}
struct HandlerRecord {
    thread: Arc<HandlerThread>,
    messages: TypedHandler<Arc<LogMessage>>,
}
struct LogMessage {
    context: InwardApplicationContext,
    text: Option<Vec<u16>>,
}
#[derive(Default)]
struct WriterFields { name: Option<String>, writer: Option<Arc<FilePrintWriter>> }
struct LogWriter(Mutex<WriterFields>);

impl FileLogClass {
    pub(crate) fn new() -> Result<Arc<Self>, CallbackFailure> {
        // Class initialization evaluates this before any FileLog method body.
        let formatter = SimpleDateFormat::short_date_time()?;
        Ok(Arc::new(Self { formatter: Mutex::new(formatter),
            date_format_monitor: Monitor::new(), handler: Mutex::new(None), directory: Mutex::new(None) }))
    }
    fn handler(&self, context: &InwardApplicationContext) -> Result<Arc<HandlerRecord>, CallbackFailure> {
        {
            let _monitor = self.date_format_monitor.enter();
            let current = { lock(&self.handler).clone() };
            if current.is_none() {
                // Invoking Executors.createAndStartNewLooper initializes that
                // original class first (including MAIN/UI_HELPER/MODEL).
                let _executors = crate::image::class_fields()?.executors(context)?;
                let thread = Arc::new(HandlerThread::start("file-logger", 0)
                    .map_err(callback_failure_from_io)?);
                let queue = thread.looper_queue().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let handler = queue.create_handler(false, false);
                let messages = handler.typed(Arc::new(LogWriter(Mutex::new(WriterFields::default()))));
                let retired = lock(&self.handler).replace(Arc::new(HandlerRecord { thread, messages }));
                drop(retired);
            }
        }
        // Java returns sHandler after leaving synchronized(DATE_FORMAT). A
        // concurrent setDir may clear it; do not return a saved local instead.
        self.current_handler()
    }
    fn current_handler(&self) -> Result<Arc<HandlerRecord>, CallbackFailure> {
        let current = { lock(&self.handler).clone() };
        current.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn print(&self, context: &InwardApplicationContext, tag: &[u16], message: &[u16])
        -> Result<(), CallbackFailure> {
        let millis = native_system_time_client::current_time_millis();
        let mut text = lock(&self.formatter).format(millis)?;
        text.push(32); text.extend_from_slice(tag);
        text.push(32); text.extend_from_slice(message);
        let handler = self.handler(context)?;
        send(&handler, context, Some(text), WRITE, 0)
    }
}

impl FileLog {
    pub fn set_dir(context: &InwardApplicationContext, directory: Option<FilePath>)
        -> Result<(), CallbackFailure> {
        let _application = context.rooted()?;
        let class = crate::image::class_fields()?.file_log()?;
        {
            let _monitor = class.date_format_monitor.enter();
            let current = { lock(&class.handler).clone() };
            if let Some(current) = current {
                let directory = directory.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let old_directory = { lock(&class.directory).clone() };
                if old_directory.as_ref().map(|old| old.as_utf16()) != Some(directory.as_utf16()) {
                    current.thread.quit(false).map_err(|error| match error {
                        native_handler_runtime::LooperError::CallbackFailed(original) => original,
                        other => CallbackFailure::new(other),
                    })?;
                    let retired = lock(&class.handler).take();
                    drop(retired);
                }
            }
        }
        // This assignment is deliberately outside the original monitor.
        let retired = std::mem::replace(&mut *lock(&class.directory), directory.map(Arc::new));
        drop(retired);
        Ok(())
    }
    pub fn d(context: &InwardApplicationContext, tag: &str, message: &str) -> Result<(), CallbackFailure> {
        Self::record(context, tag, message, native_log_output::debug_nullable)
    }
    pub(crate) fn d_units(context: &InwardApplicationContext, tag: &str, message: &[u16]) -> Result<(), CallbackFailure> {
        Self::record_units(context, &tag.to_utf16_vec(), message,
            native_log_output::debug_nullable)
    }
    pub fn i(context: &InwardApplicationContext, tag: &str, message: &str) -> Result<(), CallbackFailure> {
        Self::record(context, tag, message, native_log_output::info_nullable)
    }
    pub fn w(context: &InwardApplicationContext, tag: &str, message: &str) -> Result<(), CallbackFailure> {
        Self::record(context, tag, message, native_log_output::warning_nullable)
    }
    pub fn e(context: &InwardApplicationContext, tag: &str, message: &str) -> Result<(), CallbackFailure> {
        Self::record(context, tag, message, native_log_output::error_nullable)
    }
    pub(crate) fn e_units(context:&InwardApplicationContext,tag:&str,message:&[u16])->Result<(),CallbackFailure>{
        Self::record_units(context,&tag.to_utf16_vec(),message,native_log_output::error_nullable)
    }
    fn record(context: &InwardApplicationContext, tag: &str, message: &str,
        log: fn(i32, Option<&[u16]>, Option<&[u16]>) -> Result<i32, CallbackFailure>)
        -> Result<(), CallbackFailure> {
        Self::record_units(context, &tag.to_utf16_vec(),
            &message.to_utf16_vec(), log)
    }
    fn record_units(context: &InwardApplicationContext, tag: &[u16], message: &[u16],
        log: fn(i32, Option<&[u16]>, Option<&[u16]>) -> Result<i32, CallbackFailure>)
        -> Result<(), CallbackFailure> {
        let _application = context.rooted()?;
        let class = crate::image::class_fields()?.file_log()?;
        log(native_log_output::MAIN, Some(tag), Some(message))?;
        class.print(context, tag, message)
    }
}

impl LogWriter {
    fn close_writer(&self) -> Result<(), CallbackFailure> {
        let writer = { lock(&self.0).writer.clone() };
        if let Some(writer) = writer {
            match writer.close() {
                Ok(()) => {},
                Err(original) if native_throwable_sdk::has_catch_membership(&original,
                    native_throwable_sdk::CatchMembership::IOException) => {},
                Err(original) => return Err(original),
            }
        }
        // IOUtils.closeSilently is not a finally: a non-IO throw leaves the
        // original field intact. The Studio-only diagnostic is not selected.
        let retired = lock(&self.0).writer.take();
        drop(retired);
        Ok(())
    }
    fn write(&self, class: &FileLogClass, context: &InwardApplicationContext,
        text: &[u16]) -> Result<(), CallbackFailure> {
        // Calendar creation, filename selection and rotation close are outside
        // the original writing try/catch.
        let mut calendar = Calendar::get_instance()
            .map_err(|error| error.into_callback_failure())?;
        let file_name = format!("log-{}", calendar.year_and_day_of_year()[1] % 4);
        let same_name = { lock(&self.0).name.as_ref() == Some(&file_name) };
        if !same_name { self.close_writer()?; }
        let result = (|| {
            let writer = { lock(&self.0).writer.clone() };
            let writer = match writer {
                Some(writer) => writer,
                None => {
                    // This prefix remains committed if File/stream opening fails.
                    lock(&self.0).name = Some(file_name.clone());
                    // new File(sLogsDirectory,fileName) reads the mutable static
                    // again here, not the earlier null guard. A concurrently
                    // assigned null parent selects File(child), not an NPE.
                    let directory = { lock(&class.directory).clone() };
                    let name = file_name.to_utf16_vec();
                    let file = match directory {
                        Some(directory) => directory.child(Some(&name)),
                        None => FilePath::new(Some(&name)),
                    }.map_err(file_failure)?;
                    let mut append = false;
                    if file.exists().map_err(file_failure)? {
                        let mut modified = Calendar::get_instance()
                            .map_err(|error| error.into_callback_failure())?;
                        modified.set_time_in_millis(file.last_modified().map_err(file_failure)?);
                        modified.add_hours(36).map_err(|failure| failure)?;
                        append = calendar.before_completed(&modified)
                            .map_err(|failure| failure)?
                            && file.length().map_err(file_failure)? < (8 << 20);
                    }
                    let stream = native_file_writer_client::SdkFileWriter::open(&file, append)?;
                    let writer = Arc::new(FilePrintWriter::new(&stream)?);
                    let retired = lock(&self.0).writer.replace(writer.clone());
                    drop(retired);
                    writer
                },
            };
            writer.println(Some(text))?;
            writer.flush()?;
            // Two distinct sHandler reads, as in the original. setDir can
            // replace it in between; never silently use this dispatch's Handler.
            class.current_handler()?.messages.handler().remove_messages(CLOSE);
            let current = class.current_handler()?;
            send(&current, context, None, CLOSE, 5000)
        })();
        match result {
            Ok(()) => Ok(()),
            Err(original) if native_throwable_sdk::is_exception(&original) => {
                let readout = native_throwable_sdk::failure_throwable(&original)
                    .expect("actual Exception membership supplies the original readout");
                native_log_output::write_failure_throwable(native_log_output::MAIN,6,
                    &"FileLog".to_utf16_vec(),
                    &"Error writing logs to file".to_utf16_vec(), &readout)?;
                self.close_writer()
            },
            Err(original) => Err(original),
        }
    }
}
impl TypedEventDispatcher<Arc<LogMessage>> for LogWriter {
    fn dispatch(&self, _event: Arc<LogMessage>) { unreachable!("paired explicit failure dispatcher") }
    fn try_dispatch(&self, event: Arc<LogMessage>) -> Result<(), CallbackFailure> {
        let _application = event.context.rooted()?;
        let class = crate::image::class_fields()?.file_log()?;
        let no_directory = { lock(&class.directory).is_none() };
        if no_directory { return Ok(()); }
        match &event.text {
            Some(text) => self.write(&class, &event.context, text),
            None => self.close_writer(),
        }
    }
}
fn send(handler: &HandlerRecord, context: &InwardApplicationContext, text: Option<Vec<u16>>,
    what: i32, delay: u64) -> Result<(), CallbackFailure> {
    let application = context.rooted()?;
    let source = application.application_reference();
    let event = Arc::new(LogMessage { context: context.clone(), text });
    match handler.messages.send_message_delayed_with_source(event, delay,
        MessageOptions { what, ..MessageOptions::default() }, &source) {
        Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
        Err(HandlerError::CallbackFailed(original)) => Err(original),
        Err(other) => Err(CallbackFailure::new(other)),
    }
}
fn file_failure(error: impl Into<OperationError>) -> CallbackFailure {
    match error.into().into_uncaught() {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(original) => CallbackFailure::new(original),
    }
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub fn possible_maximum_window_metrics(context: &InwardApplicationContext,
    metrics: &[native_context_sdk::WindowMetrics]) -> Result<(), CallbackFailure> {
    let mut text = "possibleMaximumWindowMetrics: [".to_utf16_vec();
    for (index, metrics) in metrics.iter().enumerate() {
        if index != 0 { text.extend(", ".encode_utf16()); }
        text.extend(metrics.diagnostic_text()?);
    }
    text.push(93);
    // This original text consists of Java strings, including possible lone
    // surrogates. The actual FileLog UTF-16 route is used without Rust Display.
    FileLog::d_units(context, "b/283944974", &text)
}
