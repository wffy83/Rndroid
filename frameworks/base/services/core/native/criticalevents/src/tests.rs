// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use super::*;
use native_framework::native_handler_runtime::HandlerExecutor;
use std::sync::mpsc;
use std::time::Duration;

// CriticalEventLogTest.logLinesForTraceFile: the original MessageNanoPrinter text layout is
// observable in ANR/watchdog files. Use its fixed wall times, UUID and capacity sample.
#[test]
fn system_server_trace_lines_match_aosp_sample() {
    let mut watchdog = CriticalEventProto::new();
    watchdog.set_timestamp_ms(1_577_880_001_000);
    let mut full = native_critical_event_log_proto::critical_event_log::CriticalEventProto_Watchdog::new();
    full.set_subject("Watchdog subject".to_owned());
    full.set_uuid("123e4567-e89b-12d3-a456-556642440000".to_owned());
    watchdog.set_watchdog(full);
    let mut half = CriticalEventProto::new();
    half.set_timestamp_ms(1_577_880_002_000);
    let mut half_body = native_critical_event_log_proto::critical_event_log::CriticalEventProto_HalfWatchdog::new();
    half_body.set_subject("Half watchdog subject".to_owned());
    half.set_half_watchdog(half_body);
    assert_eq!(trace_text::system_server_lines(
        &[StoredEvent::from_proto(watchdog), StoredEvent::from_proto(half)], 1_577_880_003_000, 300_000, 5),
        "--- CriticalEventLog ---\ncapacity: 5\nevents <\n  timestamp_ms: 1577880001000\n  watchdog <\n    subject: \"Watchdog subject\"\n    uuid: \"123e4567-e89b-12d3-a456-556642440000\"\n  >\n>\nevents <\n  timestamp_ms: 1577880002000\n  half_watchdog <\n    subject: \"Half watchdog subject\"\n  >\n>\ntimestamp_ms: 1577880003000\nwindow_ms: 300000\n\n");
}

fn drain_current_work(owner: &CriticalEventLog) {
    let (send, receive) = mpsc::channel();
    HandlerExecutor::new(&owner._thread.create_handler(false, false))
        .execute(move || send.send(()).unwrap())
        .unwrap();
    receive.recv_timeout(Duration::from_secs(5)).unwrap();
}

// Port of CriticalEventLogTest's capacity and simulateReboot_saveAndLoadCycle cases.
// Uses the actual Handler and disk path, but is not an AMS startup/whole-device acceptance test.
#[test]
fn disk_restore_retains_ring_order_and_crash_save_round_trips() {
    // Same oneof message must merge its fields, as the original nano mergeFrom does.
    let merged =
        CriticalEventProto::parse_from_bytes(&[0x2a, 3, 0x0a, 1, b'a', 0x2a, 3, 0x12, 1, b'b'])
            .unwrap();
    assert_eq!(merged.get_java_crash().get_exception_class(), "a");
    assert_eq!(merged.get_java_crash().get_process(), "b");
    let wrong_wire = CriticalEventProto::parse_from_bytes(&[0x0a, 0, 0x08, 7]).unwrap();
    assert_eq!(wrong_wire.get_timestamp_ms(), 7);
    // Original StringFactory UTF-8 maximal-subpart example, through a nested proto string.
    let invalid_utf8 = [
        0x0a, 12, 0x2a, 10, 0x0a, 8, 0x41, 0xc0, 0xaf, 0x41, 0xf4, 0x80, 0x80, 0x41,
    ];
    assert!(CriticalEventLogStorageProto::parse_from_bytes(&invalid_utf8).is_err());
    let replaced = parse_storage(&invalid_utf8).unwrap();
    assert_eq!(
        replaced.events[0].get_java_crash().get_exception_class(),
        "A\u{fffd}\u{fffd}A\u{fffd}A"
    );
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("critical_event_log.pb");
    let mut initial = CriticalEventLogStorageProto::new();
    for index in 0..25 {
        let mut event = CriticalEventProto::new();
        event.set_timestamp_ms(index + 1);
        let mut watchdog = native_critical_event_log_proto::critical_event_log::CriticalEventProto_HalfWatchdog::new();
        watchdog.set_subject(format!("Old subject {index}"));
        event.set_half_watchdog(watchdog);
        initial.events.push(event);
    }
    fs::write(&path, initial.write_to_bytes().unwrap()).unwrap();
    let owner = CriticalEventLog::new(directory.path()).unwrap();
    drain_current_work(&owner);
    assert_eq!(lock(&owner.state.events).len(), 20);
    assert_eq!(
        lock(&owner.state.events)
            .front()
            .unwrap()
            .get_timestamp_ms(),
        6
    );
    owner.log_crash(
        "io::Error",
        ProcessClass::SYSTEM_SERVER,
        "system_server",
        -1,
        -1,
    );
    drain_current_work(&owner);
    let saved = CriticalEventLogStorageProto::parse_from_bytes(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(saved.events.len(), 20);
    assert_eq!(saved.events[0].get_timestamp_ms(), 7);
    let last = saved.events[19].get_java_crash();
    assert_eq!(last.get_exception_class(), "io::Error");
    assert_eq!(last.get_process(), "system_server");
    assert_eq!((last.get_uid(), last.get_pid()), (-1, -1));
    owner._thread.quit(false).unwrap();
    assert_eq!(owner._thread.join().unwrap(), Ok(()));

    let restored = CriticalEventLog::new(directory.path()).unwrap();
    drain_current_work(&restored);
    assert_eq!(
        lock(&restored.state.events)
            .iter()
            .cloned()
            .collect::<Vec<_>>(),
        saved.events.into_vec().into_iter().map(StoredEvent::from_proto).collect::<Vec<_>>()
    );
    restored._thread.quit(false).unwrap();
    assert_eq!(restored._thread.join().unwrap(), Ok(()));
}
