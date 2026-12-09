// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! MessageNanoPrinter's API-34 text projection for the existing CriticalEventLog proto.
//! This is the owner-specific system_server trace consumer, not a new generic proto printer.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_critical_event_log_proto::critical_event_log::{
    CriticalEventProto, CriticalEventProto_ProcessClass as ProcessClass, CriticalEventProto_oneof_event as Event,
};
use super::StoredEvent;
use std::fmt::Write;
use protobuf::Clear;

fn string(value: &str) -> String {string_units(&value.to_utf16_vec())}
fn string_units(value:&[u16])->String {
    // Original substring is in code units, even if it splits a surrogate pair.
    let mut units=value.to_vec();
    if !value.starts_with(&[104,116,116,112]) && units.len() > 200 {
        units.truncate(200);
        units.extend("[...]".encode_utf16());
    }
    let mut out = String::with_capacity(units.len());
    for unit in units {
        if (b' ' as u16..=b'~' as u16).contains(&unit)
            && unit != b'"' as u16 && unit != b'\'' as u16
        {
            out.push(char::from_u32(u32::from(unit)).expect("printable ASCII"));
        } else {
            write!(out, "\\u{unit:04x}").expect("String write");
        }
    }
    out
}

fn text_field(output: &mut String, level: usize, name: &str, value: &str) {
    let _ = writeln!(output, "{}{}: \"{}\"", "  ".repeat(level), name, string(value));
}

fn text_units(output:&mut String,level:usize,name:&str,value:&[u16]) {
    let _=writeln!(output,"{}{}: \"{}\"","  ".repeat(level),name,string_units(value));
}

fn number_field(output: &mut String, level: usize, name: &str, value: impl std::fmt::Display) {
    let _ = writeln!(output, "{}{}: {}", "  ".repeat(level), name, value);
}

fn event_text(output:&mut String,event:&StoredEvent) {
    match event {
        StoredEvent::Proto(value)=>proto_event_text(output,value),
        StoredEvent::Anr(value)=>{
            output.push_str("events <\n");
            number_field(output,1,"timestamp_ms",value.timestamp_ms);
            output.push_str("  anr <\n");
            number_field(output,2,"pid",value.pid);
            text_field(output,2,"process",&value.process);
            number_field(output,2,"process_class",value.class as i32);
            text_units(output,2,"subject",&value.subject);
            number_field(output,2,"uid",value.uid);
            output.push_str("  >\n>\n");
        },
    }
}

fn proto_event_text(output: &mut String, event: &CriticalEventProto) {
    output.push_str("events <\n");
    number_field(output, 1, "timestamp_ms", event.get_timestamp_ms());
    match &event.event {
        Some(Event::watchdog(value)) => {
            output.push_str("  watchdog <\n");
            text_field(output, 2, "subject", value.get_subject());
            text_field(output, 2, "uuid", value.get_uuid());
        }
        Some(Event::half_watchdog(value)) => {
            output.push_str("  half_watchdog <\n");
            text_field(output, 2, "subject", value.get_subject());
        }
        Some(Event::anr(value)) => {
            output.push_str("  anr <\n");
            number_field(output, 2, "pid", value.get_pid());
            text_field(output, 2, "process", value.get_process());
            number_field(output, 2, "process_class", value.get_process_class() as i32);
            text_field(output, 2, "subject", value.get_subject());
            number_field(output, 2, "uid", value.get_uid());
        }
        Some(Event::java_crash(value)) => {
            output.push_str("  java_crash <\n");
            text_field(output, 2, "exception_class", value.get_exception_class());
            number_field(output, 2, "pid", value.get_pid());
            text_field(output, 2, "process", value.get_process());
            number_field(output, 2, "process_class", value.get_process_class() as i32);
            number_field(output, 2, "uid", value.get_uid());
        }
        Some(Event::native_crash(value)) => {
            output.push_str("  native_crash <\n");
            number_field(output, 2, "pid", value.get_pid());
            text_field(output, 2, "process", value.get_process());
            number_field(output, 2, "process_class", value.get_process_class() as i32);
            number_field(output, 2, "uid", value.get_uid());
        }
        None => {}
    }
    if event.event.is_some() { output.push_str("  >\n"); }
    output.push_str(">\n");
}

pub(super) fn system_server_lines(
    events: &[StoredEvent], now: i64, window_ms: i64, capacity: usize,
) -> String {
    // The original finds the first in-window insertion, then retains every later insertion;
    // wall-clock adjustments can leave later events with older timestamps.
    let recent = events.iter().position(|event| event.get_timestamp_ms() >= now - window_ms)
        .map_or(&[][..], |start| &events[start..]);
    let mut output = String::from("--- CriticalEventLog ---\n");
    number_field(&mut output, 0, "capacity", capacity);
    for event in recent { event_text(&mut output, event); }
    number_field(&mut output, 0, "timestamp_ms", now);
    number_field(&mut output, 0, "window_ms", window_ms);
    output.push('\n');
    output
}

// Original LogSanitizer only redacts across distinct DATA_APP identities. A new proto
// preserves timestamp/class/uid/pid; no subject/process/exception or unknown fields leak.
fn proto_sanitized(event: &CriticalEventProto, class: ProcessClass, process: &str, uid: i32)
    -> CriticalEventProto {
    let redact = |other_class, other_process: &str, other_uid| {
        class == ProcessClass::DATA_APP && other_class == ProcessClass::DATA_APP
            && (other_process != process || other_uid != uid)
    };
    let mut result = CriticalEventProto::new();
    result.set_timestamp_ms(event.get_timestamp_ms());
    match &event.event {
        Some(Event::anr(value)) if redact(value.get_process_class(), value.get_process(), value.get_uid()) => {
            let mut value = value.clone();
            value.clear_subject(); value.clear_process(); value.unknown_fields.clear();
            result.set_anr(value);
        }
        Some(Event::java_crash(value)) if redact(value.get_process_class(), value.get_process(), value.get_uid()) => {
            let mut value = value.clone();
            value.clear_exception_class(); value.clear_process(); value.unknown_fields.clear();
            result.set_java_crash(value);
        }
        Some(Event::native_crash(value)) if redact(value.get_process_class(), value.get_process(), value.get_uid()) => {
            let mut value = value.clone();
            value.clear_process(); value.unknown_fields.clear();
            result.set_native_crash(value);
        }
        _ => return event.clone(),
    }
    result
}

fn sanitized(event:&StoredEvent,class:ProcessClass,process:&str,uid:i32)->StoredEvent {
    match event {
        StoredEvent::Proto(value)=>StoredEvent::from_proto(proto_sanitized(value,class,process,uid)),
        StoredEvent::Anr(value)=>{
            let mut value=value.clone();
            if class==ProcessClass::DATA_APP && value.class==ProcessClass::DATA_APP
                && (value.process!=process || value.uid!=uid) {
                // Redact the single canonical subject, never a disconnected proto copy.
                value.subject.clear();value.process.clear();
            }
            StoredEvent::Anr(value)
        },
    }
}

pub(super) fn trace_lines(events: &[StoredEvent], now: i64, window_ms: i64,
    capacity: usize, class: ProcessClass, process: &str, uid: i32) -> String {
    let events = events.iter().map(|event| sanitized(event, class, process, uid)).collect::<Vec<_>>();
    system_server_lines(&events, now, window_ms, capacity)
}
