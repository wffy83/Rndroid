// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/display/BrightnessTracker.java
// Copyright 2017 The Android Open Source Project

//! BrightnessTracker's actual constructor and retained inputs. start/backgroundStart,
//! sensor collection, persisted events and dump formatting are still unfinished.
#![allow(missing_docs, dead_code)]
use crate::display_service::display_device_config::Result;
use native_framework::native_context_impl::{NativeApplicationContext, NativeContextUserManager};
use native_framework::native_handler_runtime::Handler;
use native_monitor_client::Monitor;
use native_framework::native_core_oj::native_calendar::{self, SelectedCalendar};
use native_locale_client::{Category, LocaleValue};
use once_cell::sync::Lazy;
use std::{collections::VecDeque, sync::{Arc, Mutex, atomic::AtomicBool}};
struct FormatInputs { locale: LocaleValue, calendar: SelectedCalendar, pattern: &'static str }
static FORMAT: Lazy<Mutex<Option<Arc<Mutex<FormatInputs>>>>> = Lazy::new(|| Mutex::new(None));
#[derive(Debug)]
struct LocaleFailure(native_locale_client::DefaultError);
impl std::fmt::Display for LocaleFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { self.0.fmt(f) }
}
impl std::error::Error for LocaleFailure {}

// DMS's stored brightness-event values. No Binder/Parcelable or event-production API is
// exposed by this constructor; these fields must be paired when collection is implemented.
struct RecordedBrightness {
    brightness: f32, timestamp: i64, package: Option<String>, user: i32, unique_display_id: Option<String>,
    lux_values: Option<Vec<f32>>, lux_timestamps: Option<Vec<i64>>, battery_level: f32,
    power_brightness_factor: f32, night_mode: bool, color_temperature: i32,
    reduce_bright_colors: bool, reduce_bright_colors_strength: i32, reduce_bright_colors_offset: f32,
    last_brightness: f32, default_brightness_config: bool, user_set_brightness: bool,
    color_value_buckets: Option<Vec<i64>>, color_sample_duration: i64,
}
struct EventState { values: VecDeque<Arc<RecordedBrightness>>, dirty: bool }
struct CollectionState { battery_level: f32, last_brightness: f32, started: bool }
pub(in crate::display_service) struct BrightnessTracker {
    context: NativeApplicationContext,
    // ContextImpl.getContentResolver is a pure return of its pre-existing Context-bound
    // resolver. Retain that Context, not another provider connection or Settings cache.
    // Actual resolver operations must use the original Context binding when start is paired.
    resolver_context: NativeApplicationContext,
    handler: Handler,
    user_manager: Option<NativeContextUserManager>,
    format: Arc<Mutex<FormatInputs>>,
    events_lock: Monitor,
    events: Mutex<EventState>,
    collection_lock: Monitor,
    collection: Mutex<CollectionState>,
    write_scheduled: AtomicBool,
    current_user: i32,
}
impl BrightnessTracker {
    pub(in crate::display_service) fn new(context: NativeApplicationContext) -> Result<Arc<Self>> {
        // Only retain the default inputs that are observable by the original static FORMAT.
        // Reuse shared libcore/ICU owners; no classloader or private formatter algorithm chain.
        let format = {
            let mut slot = FORMAT.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(format) = &*slot { format.clone() } else {
                let locale = LocaleValue::default_category(Category::Format).map_err(LocaleFailure)?;
                let calendar = native_calendar::get_instance_for_locale_owned(&locale)?;
                let format = Arc::new(Mutex::new(FormatInputs { locale, calendar, pattern: "MM-dd HH:mm:ss.SSS" }));
                *slot = Some(format.clone());
                format
            }
        };
        let events_lock = Monitor::new();
        let events = Mutex::new(EventState { values: VecDeque::with_capacity(100), dirty: false });
        let collection_lock = Monitor::new();
        let collection = Mutex::new(CollectionState { battery_level: f32::NAN, last_brightness: -1.0, started: false });
        let resolver_context = context.clone();
        let background = native_framework::native_background_thread::BackgroundThread::process_shared()?;
        let handler = background.handler().create_handler(true, false);
        let user_manager = context.user_manager()?;
        Ok(Arc::new(Self { context, resolver_context, handler, user_manager, format, events_lock, events,
            collection_lock, collection, write_scheduled: AtomicBool::new(false), current_user: -10000 }))
    }
}
