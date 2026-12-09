// Copyright (C) 2020 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original debug LogModule choice and the two actual ContentObserver registrations.
use native_application_client::InwardApplicationContext;
use native_context_sdk::{ContentObserverChange, ContentResolver, ContentUri,
    NativeContentObserverTransport};
use native_handler_runtime::{CallbackFailure, MessageQueue};
use parking_lot::ReentrantMutex;
use std::{collections::BTreeMap, sync::{Arc, Mutex, MutexGuard}};

const TRACE_TAG_APP: u64 = 1 << 12;
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LogLevel { Verbose, Debug, Info, Warning, Error, Wtf }
pub trait EchoTracker: Send + Sync {
    fn in_background_thread(&self) -> bool;
    fn is_buffer_loggable(&self, name: &str, level: LogLevel) -> Result<bool, CallbackFailure>;
    fn is_tag_loggable(&self, name: &str, level: LogLevel) -> Result<bool, CallbackFailure>;
}
struct Fields {
    buffer_levels: BTreeMap<String, LogLevel>,
    tag_levels: BTreeMap<String, LogLevel>,
}
pub struct LogcatEchoTrackerDebug {
    resolver: ContentResolver,
    resolver_user: i32,
    context: InwardApplicationContext,
    monitor: ReentrantMutex<()>,
    fields: Mutex<Fields>,
}
/// Accepted original ContentObserver subclass keeps its same enclosing tracker
/// and complete published Application, not a replacement current generation.
struct RootedObserver { tracker: Arc<LogcatEchoTrackerDebug>, application: native_application_abi::SharedReference }
impl LogcatEchoTrackerDebug {
    pub fn create(resolver: ContentResolver, resolver_user: i32,
        context: InwardApplicationContext, main_looper: &MessageQueue)
        -> Result<Arc<Self>, CallbackFailure> {
        let tracker = Arc::new(Self { resolver, resolver_user, context,
            monitor: ReentrantMutex::new(()), fields: Mutex::new(Fields {
                buffer_levels: BTreeMap::new(), tag_levels: BTreeMap::new() }) });
        tracker.attach(main_looper)?;
        Ok(tracker)
    }
    fn attach(self: &Arc<Self>, main_looper: &MessageQueue) -> Result<(), CallbackFailure> {
        native_trace_client::trace_begin(TRACE_TAG_APP, Some("LogcatEchoTrackerDebug#attach"));
        // Exact original order: buffer Uri before first new observer/Handler;
        // first registration completes before constructing the tag observer.
        for tag_path in [false, true] {
            let uri = native_settings_app_sdk::global_log_echo_uri(tag_path);
            let uri = ContentUri::from_uri(&uri).map_err(|error| error.into_callback_failure())?;
            let handler = main_looper.create_handler(false, false);
            let tracker = Arc::downgrade(self);
            let binding = self.context.source_binding().clone();
            let factory = Arc::new(move || {
                // Before the original getContentObserver publication/accepted
                // delivery: acquire source, then the same subclass owner.
                let application = binding.rooted_shared().ok_or_else(retired_source)?;
                let tracker = tracker.upgrade().ok_or_else(retired_source)?;
                let rooted = Arc::new(RootedObserver { tracker, application });
                let callback: Arc<dyn Fn(ContentObserverChange) -> Result<(), CallbackFailure> + Send + Sync> =
                    Arc::new(move |_change| {
                        // Original onChange(selfChange, Uri) calls the empty
                        // base overload first, then clearCache. Entire rooted
                        // allocation is captured, not merely a raw field.
                        rooted.tracker.clear_cache()
                    });
                Ok(callback)
            });
            // This constructor's resident inward factory needs independent
            // image metadata, NOT a permanent whole-Application back-edge.
            // The factory's accepted callback above owns the actual strong root.
            let observer = NativeContentObserverTransport::new_fallible_handler_rooted(
                handler, factory, self.context.source_binding().reference())
                .map_err(|error| error.into_callback_failure())?;
            self.resolver.register_content_observer(&uri, true, observer)
                .map_err(|error| error.into_callback_failure())?;
        }
        // Original attach is not try/finally. An escaping registration leaves
        // the previous original observer published and skips this traceEnd.
        native_trace_client::trace_end(TRACE_TAG_APP);
        Ok(())
    }
    fn clear_cache(&self) -> Result<(), CallbackFailure> {
        native_trace_client::trace_begin(TRACE_TAG_APP, Some("LogcatEchoTrackerDebug#clearCache"));
        // Both original observers clear ONLY buffer levels. clearCache does
        // not acquire the original synchronized isLoggable monitor. The short
        // Rust field guard never spans a callback/query/foreign destruction.
        lock(&self.fields).buffer_levels.clear();
        native_trace_client::trace_end(TRACE_TAG_APP);
        Ok(())
    }
    fn log_level(&self, name: &str, tag: bool) -> Result<LogLevel, CallbackFailure> {
        let cached = {
            let fields = lock(&self.fields);
            (if tag { &fields.tag_levels } else { &fields.buffer_levels }).get(name).copied()
        };
        if let Some(level) = cached { return Ok(level); }
        let key = format!("systemui/{}/{name}", if tag { "tag" } else { "buffer" });
        native_trace_client::trace_begin(TRACE_TAG_APP, Some("LogcatEchoTrackerDebug#readSetting"));
        // Global.getString does not produce SettingNotFoundException (unlike
        // getInt without a default). Preserve its actual nullable string and
        // original provider failure, rather than broadening that checked catch.
        let result = native_settings_app_sdk::read_app(&self.resolver.resolver_client(),
            0, self.resolver_user, &key).map_err(|error| error.into_callback_failure());
        // Original readSetting's finally runs on normal and unchecked failure.
        native_trace_client::trace_end(TRACE_TAG_APP);
        let level = parse_prop(result?.as_deref());
        let mut fields = lock(&self.fields);
        (if tag { &mut fields.tag_levels } else { &mut fields.buffer_levels }).insert(name.to_owned(), level);
        Ok(level)
    }
}
impl EchoTracker for LogcatEchoTrackerDebug {
    fn in_background_thread(&self) -> bool { true }
    fn is_buffer_loggable(&self, name: &str, level: LogLevel) -> Result<bool, CallbackFailure> {
        let _monitor = self.monitor.lock();
        self.log_level(name, false).map(|minimum| level >= minimum)
    }
    fn is_tag_loggable(&self, name: &str, level: LogLevel) -> Result<bool, CallbackFailure> {
        let _monitor = self.monitor.lock();
        self.log_level(name, true).map(|minimum| level >= minimum)
    }
}
/// Original non-debug implementation, selected only by actual Build.isDebuggable.
pub struct LogcatEchoTrackerProd;
impl EchoTracker for LogcatEchoTrackerProd {
    fn in_background_thread(&self) -> bool { false }
    fn is_buffer_loggable(&self, _: &str, level: LogLevel) -> Result<bool, CallbackFailure> {
        Ok(level >= LogLevel::Warning)
    }
    fn is_tag_loggable(&self, _: &str, level: LogLevel) -> Result<bool, CallbackFailure> {
        Ok(level >= LogLevel::Warning)
    }
}
fn parse_prop(value: Option<&str>) -> LogLevel {
    // Only these original ASCII aliases can select a nondefault level. Unicode
    // lowercasing cannot turn the other source spellings into these aliases.
    match value.map(str::to_lowercase).as_deref() {
        Some("verbose" | "v") => LogLevel::Verbose,
        Some("debug" | "d") => LogLevel::Debug,
        Some("info" | "i") => LogLevel::Info,
        Some("warning" | "warn" | "w") => LogLevel::Warning,
        Some("error" | "e") => LogLevel::Error,
        Some("assert" | "wtf") => LogLevel::Wtf,
        _ => LogLevel::Warning,
    }
}
fn retired_source() -> CallbackFailure { CallbackFailure::new(std::io::Error::new(
    std::io::ErrorKind::BrokenPipe, "Native SystemUI echo observer source is retired")) }
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
