// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Activity.java
// Copyright (C) 2006 The Android Open Source Project

//! Original generated FrameworkStatsLog overloads reached by Activity/Window callers.
//! Caller authorities decide their fields; this writer uses the one shared StatsEvent owner.

/// Generated APP_USAGE_EVENT_OCCURRED (269), the same UsageStats activity event fields.
pub fn app_usage_event_occurred(uid: i32, package: &str, class: &str, event_type: i32) {
    let mut event = native_stats_event::Builder::new_builder();
    event.set_atom_id(269);
    event.write_int(uid).add_bool_annotation(1, true)
        .write_string(Some(package)).write_string(Some(class)).write_int(event_type);
    event.write();
}

/// Original AppIdleHistory generated write(258,String,int,int,int,int).
pub fn app_standby_bucket_changed(package: &str, user: i32, bucket: i32, reason: i32) {
    let mut event = native_stats_event::Builder::new_builder();
    event.set_atom_id(258);
    event.write_string(Some(package)).write_int(user).write_int(bucket)
        .write_int(reason & 0xff00).write_int(reason & 0x00ff);
    event.write();
}

/// Original DEVICE_ROTATED (333), actual sensor timestamp and generated orientation enum.
/// Keep the original long argument unchanged despite the schema field's millis name.
pub fn device_rotated(timestamp: i64, rotation: i32) {
    let mut event = native_stats_event::Builder::new_builder();
    event.set_atom_id(333);
    event.write_long(timestamp).write_int(rotation + 1).write_int(2);
    event.write();
}

/// Original APP_COMPAT_STATE_CHANGED (386) generated three-int overload.
/// UID is both is_uid and primary; state is exclusive and non-nested. Annotation
/// order, pooled buffer and void StatsLog delivery remain the shared writer's contract.
pub fn app_compat_state_changed(uid: i32, state: i32, letterbox_position: i32) {
    let mut event = native_stats_event::Builder::new_builder();
    event.set_atom_id(386);
    event.write_int(uid).add_bool_annotation(1, true).add_bool_annotation(3, true)
        .write_int(state).add_bool_annotation(4, true).add_bool_annotation(8, false)
        .write_int(letterbox_position);
    event.write();
}

/// Original ACTIVITY_FOREGROUND_STATE_CHANGED (42) generated overload. The UID annotation
/// precedes package/class/state writes, and delivery uses the existing void StatsLog contract.
pub fn activity_foreground_state_changed(uid: i32, package: &str, class: &str, state: i32) {
    let mut event = native_stats_event::Builder::new_builder();
    event.set_atom_id(42);
    event.write_int(uid).add_bool_annotation(1, true)
        .write_string(Some(package)).write_string(Some(class)).write_int(state);
    event.write();
}

/// APP_START_CANCELED atom 49: uid annotation, package, transition enum, activity class.
/// Uses the shared StatsEvent owner and original void StatsLog.write socket/error contract.
pub fn app_start_canceled(uid: i32, package: &str, transition_type: i32, class: &str) {
    let mut event = native_stats_event::Builder::new_builder();
    event.set_atom_id(49);
    event.write_int(uid).add_bool_annotation(1, true)
        .write_string(Some(package))
        .write_int(transition_type)
        .write_string(Some(class));
    event.write();
}

/// Original APP_START_OCCURRED (48) generated overload, including uid annotation
/// and the deprecated long field. Null strings and malformed UTF-16 use the
/// original shared StatsEvent/getBytes(UTF_8) encoding, not an activity-local sink.
#[allow(clippy::too_many_arguments)] // The actual generated atom has 25 ordered fields.
pub fn app_start_occurred(uid: i32, package: &str, transition_type: i32, class: &str,
    calling_package: Option<&str>, instant: bool, deprecated_uptime_ms: i64,
    reason: i32, transition_delay: i32, starting_window_delay: i32, bind_delay: i32,
    windows_drawn_delay: i32, launch_token: Option<&[u16]>, compilation_reason: i32,
    compilation_filter: i32, source_type: i32, source_delay: i32, hibernating: bool,
    incremental: bool, loading: bool, class_hash: i32, timestamp_ms: i64,
    process_state: i32, oom_adj: i32, stopped_state: i32) {
    let token = launch_token.map(|units| std::char::decode_utf16(units.iter().copied())
        .map(|unit| unit.unwrap_or('?')).collect::<String>());
    let mut event = native_stats_event::Builder::new_builder();
    event.set_atom_id(48);
    event.write_int(uid).add_bool_annotation(1, true)
        .write_string(Some(package)).write_int(transition_type).write_string(Some(class))
        .write_string(calling_package).write_boolean(instant).write_long(deprecated_uptime_ms)
        .write_int(reason).write_int(transition_delay).write_int(starting_window_delay)
        .write_int(bind_delay).write_int(windows_drawn_delay).write_string(token.as_deref())
        .write_int(compilation_reason).write_int(compilation_filter).write_int(source_type)
        .write_int(source_delay).write_boolean(hibernating).write_boolean(incremental)
        .write_boolean(loading).write_int(class_hash).write_long(timestamp_ms)
        .write_int(process_state).write_int(oom_adj).write_int(stopped_state);
    event.write();
}

/// Original IN_TASK_ACTIVITY_STARTED extension (685), with the same uid annotation.
pub fn in_task_activity_started(uid: i32, transition_type: i32, opaque: bool,
    transition_delay: i32, windows_drawn_delay: i32, timestamp_ms: i64) {
    let mut event = native_stats_event::Builder::new_builder();
    event.set_atom_id(685);
    event.write_int(uid).add_bool_annotation(1, true).write_int(transition_type)
        .write_boolean(opaque).write_int(transition_delay).write_int(windows_drawn_delay)
        .write_long(timestamp_ms);
    event.write();
}

/// Original APP_START_MEMORY_STATE_CAPTURED (55) ordered nullable-string/long overload.
#[allow(clippy::too_many_arguments)] // The actual generated atom has eight ordered fields.
pub fn app_start_memory_state_captured(uid: i32, process_name: &str, class: &str,
    page_fault: i64, major_fault: i64, rss_bytes: i64, cache_bytes: i64, swap_bytes: i64) {
    let mut event = native_stats_event::Builder::new_builder();
    event.set_atom_id(55);
    event.write_int(uid).add_bool_annotation(1, true).write_string(Some(process_name))
        .write_string(Some(class)).write_long(page_fault).write_long(major_fault)
        .write_long(rss_bytes).write_long(cache_bytes).write_long(swap_bytes);
    event.write();
}

/// ACTIVITY_MANAGER_SLEEP_STATE_CHANGED atom 14: the original state enum field,
/// exclusive-state annotation 4 and non-nested-state annotation 8.
pub fn activity_manager_sleep_state_changed(state: i32) {
    let mut event = native_stats_event::Builder::new_builder();
    event.set_atom_id(14);
    event.write_int(state).add_bool_annotation(4, true).add_bool_annotation(8, false);
    event.write();
}

/// Original generated EXCLUSION_RECT_STATE_CHANGED overload (atom 223).
/// StatsEvent writes nullable String as empty and String.getBytes(UTF_8) replaces
/// each malformed UTF-16 input with '?', not with the Unicode replacement character.
/// Conversion is local to this original generated writer; the shared encoder/pool
/// and StatsLog delivery remain the existing StatsD owner.
#[allow(clippy::too_many_arguments)]
pub fn exclusion_rect_state_changed(package: Option<&[u16]>, requested: i32,
    rejected: i32, side: i32, landscape: bool, in_split_screen: bool, duration: i32) {
    let package = package.map(|units| std::char::decode_utf16(units.iter().copied())
        .map(|unit| unit.unwrap_or('?')).collect::<String>());
    let mut event = native_stats_event::Builder::new_builder();
    event.set_atom_id(223);
    event.write_string(package.as_deref()).write_int(requested).write_int(rejected)
        .write_int(side).write_boolean(landscape).write_boolean(in_split_screen)
        .write_int(duration);
    event.write();
}

/// Original UI_ACTION_LATENCY_REPORTED (306), generated int/long overload.
pub fn ui_action_latency_reported(action: i32, duration: i32) {
    let mut event = native_stats_event::Builder::new_builder();
    event.set_atom_id(306);
    event.write_int(action).write_long(i64::from(duration));
    event.write();
}
