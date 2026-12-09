// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! UsageStatsProtoV2's currently consumed persisted records, through shared Proto streams.
use native_proto_input::{Error as InputError, Input};
use native_proto_output::{Error as OutputError, Output};
use native_configuration::{Configuration, ProtoWriteError};

#[derive(Clone, Debug)]
pub(in crate::native_usage_stats_service) struct Event {
    pub package: String,
    pub class_name: Option<String>,
    pub elapsed: i64,
    pub flags: i32,
    pub kind: i32,
    pub bucket_reason: i32,
    pub configuration: Option<Configuration>,
    pub shortcut_id: Option<String>,
    pub notification_channel_id: Option<String>,
    pub instance_id: i32,
    pub task_root_package: Option<String>,
    pub task_root_class: Option<String>,
}
impl Event {
    pub(in crate::native_usage_stats_service) fn simple(package: String, elapsed: i64, kind: i32,
        bucket_reason: i32) -> Self {
        Self { package, class_name: None, elapsed, flags: 0, kind, bucket_reason,
            configuration: None, shortcut_id: None, notification_channel_id: None,
            instance_id: 0, task_root_package: None, task_root_class: None }
    }
}

pub(in crate::native_usage_stats_service) fn pending<E: std::ops::Deref<Target = Event>>(
    events: impl IntoIterator<Item = E>) -> super::Result<Vec<u8>> {
    let mut out = Output::new()?;
    for event in events {
        let mut config_failure = None;
        let written = out.repeated(23, |out| {
            out.string(1, &event.package)?;
            if let Some(class) = &event.class_name { out.string(2, class)?; }
            out.int64(3, event.elapsed)?;
            out.int32(4, event.flags)?;
            out.int32(5, event.kind)?;
            out.int32(10, event.instance_id)?;
            if let Some(package) = &event.task_root_package { out.string(11, package)?; }
            if let Some(class) = &event.task_root_class { out.string(12, class)?; }
            match event.kind {
                5 => if let Some(config) = &event.configuration {
                    match config.dump_debug(out, 6) {
                        Ok(()) => {},
                        Err(ProtoWriteError::Output(cause)) => return Err(cause),
                        Err(cause) => {
                            config_failure = Some(cause);
                            return Err(OutputError::Encoding);
                        }
                    }
                },
                11 if event.bucket_reason != 0 => out.int32(8, event.bucket_reason)?,
                8 => if let Some(shortcut) = &event.shortcut_id { out.string(7, shortcut)?; },
                12 => if let Some(channel) = &event.notification_channel_id {
                    out.string(9, channel)?;
                },
                _ => {},
            }
            Ok(())
        });
        if let Some(cause) = config_failure { return Err(Box::new(cause)); }
        written?;
    }
    Ok(out.bytes()?)
}

/// UsageStatsProtoV2.readPendingEvents' per-file parse. The caller keeps each file's events
/// in a temporary list and publishes them only after the complete AtomicFile read succeeds.
/// A malformed protobuf escapes to that file's catch; earlier complete files stay published.
pub(in crate::native_usage_stats_service) fn read_pending(bytes: &[u8]) -> super::Result<Vec<Event>> {
    let mut input = Input::from_stream_bytes(bytes)?;
    let mut events = Vec::new();
    loop {
        match input.next_field()? {
            -1 => return Ok(events),
            23 => {
                let token = input.start(23)?;
                let event = read_pending_event(&mut input)?;
                input.end(token)?;
                if let Some(event) = event { events.push(event); }
            }
            _ => {},
        }
    }
}

fn read_pending_event(input: &mut Input<'_>) -> super::Result<Option<Event>> {
    let mut event = Event::simple(String::new(), 0, 0, 0);
    let mut has_package = false;
    loop {
        match input.next_field()? {
            -1 => {
                match event.kind {
                    5 if event.configuration.is_none() =>
                        event.configuration = Some(Configuration::default()),
                    8 if event.shortcut_id.is_none() => event.shortcut_id = Some(String::new()),
                    12 if event.notification_channel_id.is_none() =>
                        event.notification_channel_id = Some(String::new()),
                    _ => {},
                }
                return Ok(has_package.then_some(event));
            }
            1 => { event.package = input.read_string(1)?; has_package = true; },
            2 => event.class_name = Some(input.read_string(2)?),
            3 => event.elapsed = input.read_long(3)?,
            4 => event.flags = input.read_int(4)?,
            5 => event.kind = input.read_int(5)?,
            6 => {
                let mut config = Configuration::default();
                config.read_from_proto(input, 6)?;
                event.configuration = Some(config);
            }
            7 => event.shortcut_id = Some(input.read_string(7)?),
            8 => event.bucket_reason = input.read_int(8)?,
            9 => event.notification_channel_id = Some(input.read_string(9)?),
            10 => event.instance_id = input.read_int(10)?,
            11 => event.task_root_package = Some(input.read_string(11)?),
            12 => event.task_root_class = Some(input.read_string(12)?),
            _ => {},
        }
    }
}

pub(in crate::native_usage_stats_service) fn read_global(bytes: &[u8]) -> Result<Vec<(String, i64)>, InputError> {
    let mut input = Input::from_stream_bytes(bytes)?;
    let mut values = Vec::new();
    loop {
        match input.next_field()? {
            -1 => return Ok(values),
            24 => {
                let token = input.start(24)?;
                let mut name = String::new();
                let mut time = 0;
                loop {
                    match input.next_field()? {
                        -1 => break,
                        1 => name = input.read_string(1)?,
                        2 => time = input.read_long(2)?,
                        _ => {}, // nextField performs the original unknown-field skip.
                    }
                }
                input.end(token)?;
                if !name.is_empty() && time > 0 { put(&mut values, name, time, false); }
            }
            _ => {},
        }
    }
}

// ArrayMap's signed String.hashCode order, with insertion order among hash collisions.
pub(in crate::native_usage_stats_service) fn hash(name: &str) -> i32 {
    name.encode_utf16().fold(0_i32, |hash, unit| hash.wrapping_mul(31).wrapping_add(i32::from(unit)))
}
pub(in crate::native_usage_stats_service) fn put(values: &mut Vec<(String, i64)>, name: String, time: i64, if_absent: bool) {
    if let Some(value) = values.iter_mut().find(|value| value.0 == name) {
        if !if_absent { value.1 = time; }
        return;
    }
    let position = values.iter().position(|value| hash(&value.0) > hash(&name)).unwrap_or(values.len());
    values.insert(position, (name, time));
}

#[cfg(native_services_image)]
use native_framework::{native_configuration, native_proto_input, native_proto_output};
