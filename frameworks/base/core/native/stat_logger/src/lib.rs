// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/util/StatLogger.java
//   Copyright (C) 2018 The Android Open Source Project

//! core/java/com/android/internal/util/StatLogger.java, owned by Framework.
//!
//! The one-second tick belongs to the whole logger, and only the event which
//! crosses that tick is settled/reset. Dump never settles a pending interval.
//! The original owner lock covers live Writer/WTF calls. A private recursive
//! lock preserves actual same-thread reentry; short counter/label borrows end
//! before every external call. Each dump row is read at its original turn, so
//! a writer callback's updates appear in later rows rather than a full snapshot.
//!
//! Guide §11: no identity, Binder, thread, IPC, callback scheduling or persistent
//! state is added. UTF-16/null labels and tag, caller-shared label mutation,
//! Java wrapping counters, strict elapsedRealtime > tick and uptime duration
//! remain separate. Writer/Formatter/WTF errors preserve their canonical CF;
//! a failed dump keeps indentation at the original failure point (no finally).
//! Proto start/write/end stays in the shared ProtoOutputStream owner and does
//! not end an object whose write failed. There is no GC or lifetime difference.
//! No same-name StatLoggerTest was found in coretests, utiltests or CTS.

#[cfg(native_framework_libcore)]
use crate::native_system_clock_client;
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(not(native_framework_libcore))]
extern crate self as native_stat_logger;
#[cfg(not(native_framework_libcore))]
extern crate native_indenting_print_writer;
#[cfg(not(native_framework_libcore))]
extern crate native_log_wtf;
#[cfg(not(native_framework_libcore))]
extern crate native_proto_output;
#[cfg(not(native_framework_libcore))]
extern crate native_proto_output_java;
#[cfg(not(native_framework_libcore))]
extern crate native_sparse_array;

pub mod heavy_hitter_sketch;
use native_core_oj::{native_formatter_string_argument::{format_default_values, Value},
    native_handler_runtime::CallbackFailure,
    native_print_writer::writer::Writer, native_throwable_sdk as throwable};
use crate::native_indenting_print_writer::IndentingPrintWriter;
use crate::native_proto_output::Output;
use crate::native_proto_output_java::{self as proto, WriteError};
use parking_lot::ReentrantMutex;
use std::sync::{Arc, Mutex};

/// Original caller-shared fixed-length String[]. Replacing an element changes
/// subsequent dump reads of that same array; the array cannot change length.
pub type EventLabels = Arc<Mutex<[Option<Arc<Vec<u16>>>]>>;
enum Labels { Static(&'static [&'static str]), Shared(EventLabels) }
enum Label { Static(Vec<u16>), Shared(Option<Arc<Vec<u16>>>) }
enum Tag { Static(&'static [u16]), Shared(Arc<Vec<u16>>) }
impl Tag {
    fn units(&self) -> &[u16] { match self { Self::Static(text) => text, Self::Shared(text) => text } }
}
impl Label {
    fn units(&self) -> Option<&[u16]> { match self {
        Self::Static(text) => Some(text), Self::Shared(text) => text.as_deref().map(Vec::as_slice),
    } }
}
impl Labels {
    fn len(&self) -> usize { match self {
        Self::Static(labels) => labels.len(),
        Self::Shared(labels) => labels.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len(),
    } }
    fn get(&self, index: usize) -> Result<Label, CallbackFailure> {
        match self {
            Self::Static(labels) => units(labels[index]).map(Label::Static),
            Self::Shared(labels) => Ok(Label::Shared(labels.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[index].clone())),
        }
    }
}
/// Original SystemClock uptime, in the logger's internal microseconds.
pub fn get_time() -> i64 { native_system_clock_client::uptime_nanos() / 1000 }
/// Original elapsedRealtime, including suspend, for the shared tick.
pub fn elapsed_realtime() -> i64 { native_system_clock_client::elapsed_realtime() }

#[derive(Clone, Copy, Default)]
struct Event {
    count: i32, duration: i64, calls_per_second: i32, duration_per_second: i64,
    max_calls_per_second: i32, max_duration_per_second: i64, max_duration: i64,
}
enum Events<const N: usize> { Fixed([Event; N]), Dynamic(Vec<Event>) }
impl<const N: usize> std::ops::Deref for Events<N> {
    type Target = [Event];
    fn deref(&self) -> &[Event] { match self { Self::Fixed(events) => events, Self::Dynamic(events) => events } }
}
impl<const N: usize> std::ops::DerefMut for Events<N> {
    fn deref_mut(&mut self) -> &mut [Event] { match self { Self::Fixed(events) => events, Self::Dynamic(events) => events } }
}
struct State<const N: usize> { events: Events<N>, next_tick: i64 }
// Only the plain storage adapter is generic. Statistics/output/WTF algorithms
// below are non-generic and supplied once by Framework, including for SS's
// embedded fixed-size array. This private view borrows only this same instance.
trait Counters {
    fn with_state(&self, action: &mut dyn FnMut(&mut [Event], &mut i64));
}
impl<const N: usize> Counters for Mutex<State<N>> {
    fn with_state(&self, action: &mut dyn FnMut(&mut [Event], &mut i64)) {
        let mut state = self.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let State { events, next_tick } = &mut *state;
        action(events, next_tick);
    }
}
/// Original StatLogger, with exactly one set of event counters.
/// - lock / member / original mLock exclusion across output and WTF reentry / instance drop.
/// - state.events / member, owned primitive values / all seven original arrays / instance drop.
/// - labels / member, same caller-shared array or fixed static literal data / live label reads / last holder.
/// - stats_tag / member, immutable nullable UTF-16 data / dump heading / instance or last holder.
/// All operations are synchronous on their actual calling thread; no callback is retained.
pub struct StatLogger<const N: usize = 0> {
    fields: Fields, state: Mutex<State<N>>,
}
struct Fields { lock: ReentrantMutex<()>, labels: Labels, stats_tag: Option<Tag> }
impl<const N: usize> StatLogger<N> {
    /// Existing ServiceManager/ShortcutService constructors supply fixed literals.
    /// Their immutable arrays need no Java String objects or copied label cache.
    /// Counters are inline Rust values: this constructor makes no allocation
    /// and therefore has no former seven-new-array OOM operation to propagate.
    pub fn new(labels: &'static [&'static str; N]) -> Self {
        Self::new_with_tag(None, labels)
    }
    /// The original two-argument constructor for fixed platform literals. A
    /// borrowed UTF-16 tag and the inline counters require no allocation.
    pub fn new_with_tag(stats_tag: Option<&'static [u16]>, labels: &'static [&'static str; N]) -> Self {
        let next_tick = elapsed_realtime().wrapping_add(1000);
        Self { fields: Fields { lock: ReentrantMutex::new(()), labels: Labels::Static(labels), stats_tag: stats_tag.map(Tag::Static) },
            state: Mutex::new(State {
            events: Events::Fixed([Event::default(); N]), next_tick }),
        }
    }
}
impl StatLogger {
    /// Both original dynamic constructors: None tag is the one-argument form.
    /// Read the clock initializer before dereferencing eventLabels, as in Java.
    pub fn with_tag(stats_tag: Option<Arc<Vec<u16>>>, labels: Option<EventLabels>)
        -> Result<Self, CallbackFailure> {
        let next_tick = elapsed_realtime().wrapping_add(1000);
        let labels = Labels::Shared(labels.ok_or_else(throwable::null_pointer_failure)?);
        let mut events = Vec::new();
        events.try_reserve_exact(labels.len()).map_err(|_| throwable::out_of_memory_failure())?;
        events.resize(labels.len(), Event::default());
        Ok(Self { fields: Fields { lock: ReentrantMutex::new(()), labels, stats_tag: stats_tag.map(Tag::Shared) },
            state: Mutex::new(State { events: Events::Dynamic(events), next_tick }) })
    }
}
impl<const N: usize> StatLogger<N> {
    /// Original instance getTime, without acquiring mLock.
    pub fn get_time(&self) -> i64 { get_time() }
    /// Returns the measured duration even after a normally returning Slog.wtf.
    /// A failed WTF handler propagates its same failure, while counters stay unchanged.
    pub fn log_duration_stat(&self, event_id: i32, start: i64) -> Result<i64, CallbackFailure> {
        self.fields.log_duration_stat(&self.state, event_id, start)
    }
    /// Original dump(PrintWriter,String); delegates to the one Framework algorithm.
    pub fn dump_with_prefix(&self, writer: Option<&dyn Writer>, prefix: Option<&[u16]>)
        -> Result<(), CallbackFailure> { self.fields.dump_with_prefix(&self.state, writer, prefix) }
    /// Original live IndentingPrintWriter dump in the same Framework owner.
    pub fn dump(&self, writer: Option<&IndentingPrintWriter<'_>>) -> Result<(), CallbackFailure> {
        self.fields.dump(&self.state, writer)
    }
    /// Original dumpProto through the same shared Framework encoder.
    pub fn dump_proto(&self, output: &mut Output, field_id: i64) -> Result<(), WriteError> {
        self.fields.dump_proto(&self.state, output, field_id)
    }
}
impl Fields {
    fn log_duration_stat(&self, counters: &dyn Counters, event_id: i32, start: i64) -> Result<i64, CallbackFailure> {
        let _exclusive = self.lock.lock();
        let duration = get_time().wrapping_sub(start);
        let mut recorded = false;
        counters.with_state(&mut |events, next_tick| {
            if let Some(event) = usize::try_from(event_id).ok().and_then(|id| events.get_mut(id)) {
                event.count = event.count.wrapping_add(1);
                event.duration = event.duration.wrapping_add(duration);
                if event.max_duration < duration { event.max_duration = duration; }
                let now = elapsed_realtime();
                if now > *next_tick {
                    if event.max_calls_per_second < event.calls_per_second {
                        event.max_calls_per_second = event.calls_per_second;
                    }
                    if event.max_duration_per_second < event.duration_per_second {
                        event.max_duration_per_second = event.duration_per_second;
                    }
                    event.calls_per_second = 0;
                    event.duration_per_second = 0;
                    event.calls_per_second = event.calls_per_second.wrapping_add(1);
                    event.duration_per_second = event.duration_per_second.wrapping_add(duration);
                    *next_tick = now.wrapping_add(1000);
                } else {
                    event.calls_per_second = event.calls_per_second.wrapping_add(1);
                    event.duration_per_second = event.duration_per_second.wrapping_add(duration);
                }
                recorded = true;
            }
        }); // End the data borrow before the replaceable WTF handler may reenter.
        if recorded { return Ok(duration); }
        // The fixed prefix plus any signed int needs at most 29 ASCII bytes.
        // Preserve the concat's OOM before entering WTF; formatting an i32 into
        // a pre-reserved String cannot allocate or return a fmt writer error.
        use std::fmt::Write as _;
        let mut message = String::new();
        message.try_reserve_exact(29).map_err(|_| throwable::out_of_memory_failure())?;
        write!(&mut message, "Invalid event ID: {event_id}")
            .expect("i32 formatting into the reserved String cannot fail");
        crate::native_log_wtf::wtf_message(crate::native_log_wtf::SYSTEM, "StatLogger",
            &message)
            .map_err(crate::native_log_wtf::LogPrintFailure::into_callback_failure)?;
        Ok(duration)
    }
    /// Original dump(PrintWriter,String), using the SAME Core Writer and the
    /// actual shared android.util.IndentingPrintWriter implementation.
    fn dump_with_prefix(&self, counters: &dyn Counters, writer: Option<&dyn Writer>, prefix: Option<&[u16]>)
        -> Result<(), CallbackFailure> {
        let writer = IndentingPrintWriter::with_indent(writer, Some(&[32,32]))?;
        writer.set_indent_text(prefix)?;
        self.dump(counters, Some(&writer))
    }
    /// Original dump(IndentingPrintWriter), including live per-row reads and
    /// the original increase/println/decrease failure prefixes.
    fn dump(&self, counters: &dyn Counters, writer: Option<&IndentingPrintWriter<'_>>) -> Result<(), CallbackFailure> {
        let _exclusive = self.lock.lock();
        let heading = match self.stats_tag.as_ref().map(Tag::units).filter(|tag| !tag.is_empty()) {
            Some(tag) => { let mut text = Vec::new();
                text.try_reserve_exact(tag.len() + 1).map_err(|_| throwable::out_of_memory_failure())?;
                text.extend_from_slice(tag); text.push(58); text },
            None => units("Stats:")?,
        };
        let writer = writer.ok_or_else(throwable::null_pointer_failure)?;
        writer.println(Some(&heading))?;
        writer.increase_indent()?;
        for i in 0..self.labels.len() {
            let event = event(counters, i);
            let label = self.labels.get(i)?;
            let duration_ms = event.duration as f64 / 1000.0;
            let text = format_default_values(&units("%s: count=%d, total=%.1fms, avg=%.3fms, max calls/s=%d max dur/s=%.1fms max time=%.1fms")?, &[
                Value::String(label.units()), Value::Integer(Some(event.count)),
                Value::Double(Some(duration_ms)),
                Value::Double(Some(if event.count == 0 { 0.0 } else { duration_ms / f64::from(event.count) })),
                Value::Integer(Some(event.max_calls_per_second)),
                Value::Double(Some(event.max_duration_per_second as f64 / 1000.0)),
                Value::Double(Some(event.max_duration as f64 / 1000.0)),
            ])?;
            writer.println(Some(&text))?;
        }
        writer.decrease_indent()?;
        Ok(())
    }
    /// Original dumpProto. Generated StatLoggerProto/Event constants retain
    /// their complete field IDs; storage/wire/default omission remain shared.
    fn dump_proto(&self, counters: &dyn Counters, output: &mut Output, field_id: i64) -> Result<(), WriteError> {
        let _exclusive = self.lock.lock();
        proto::message(output, field_id, |output| {
            for i in 0..self.labels.len() {
                proto::message(output, 0x20b_0000_0001, |output| {
                    proto::write_int(output, 0x105_0000_0001, i as i32)?;
                    let label = self.labels.get(i)?;
                    proto::write_string(output, 0x109_0000_0002, label.units())?;
                    let event = event(counters, i);
                    proto::write_int(output, 0x105_0000_0003, event.count)?;
                    proto::write_long(output, 0x103_0000_0004, event.duration)?;
                    proto::write_int(output, 0x105_0000_0005, event.max_calls_per_second)?;
                    proto::write_long(output, 0x103_0000_0006, event.max_duration_per_second)?;
                    proto::write_long(output, 0x103_0000_0007, event.max_duration)?;
                    Ok(())
                })?;
            }
            Ok(())
        })
    }
}
fn event(counters: &dyn Counters, index: usize) -> Event {
    let mut result = Event::default();
    counters.with_state(&mut |events, _| result = events[index]);
    result
}
fn units(text: &str) -> Result<Vec<u16>, CallbackFailure> {
    let mut output = Vec::new();
    output.try_reserve(text.len()).map_err(|_| throwable::out_of_memory_failure())?;
    output.extend(text.encode_utf16()); Ok(output)
}
