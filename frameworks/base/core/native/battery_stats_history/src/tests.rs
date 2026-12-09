// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Necessary P0 cases based on AOSP BatteryStatsHistoryTest.testConstruct/testStartNextFile
//! plus the original recordCurrentTimeChange/readHistoryBuffer control flow. Not a CTS substitute.
use super::*;
use std::{
    fs,
    sync::{
        atomic::{AtomicI64, Ordering},
        Arc, Mutex,
    },
};

#[derive(Default)]
struct TestClock {
    elapsed: AtomicI64,
}
impl Clock for TestClock {
    fn current_time_millis(&self) -> i64 {
        1_700_000_000_000 + self.elapsed_realtime_millis()
    }
    fn elapsed_realtime_millis(&self) -> i64 {
        self.elapsed.load(Ordering::Relaxed)
    }
    fn uptime_millis(&self) -> i64 {
        self.elapsed_realtime_millis()
    }
}
#[derive(Default)]
struct TestDiagnostics {
    messages: Mutex<Vec<String>>,
}
impl Diagnostics for TestDiagnostics {
    fn warning(&self, message: &str) {
        self.messages.lock().unwrap().push(message.to_owned());
    }
    fn error(&self, message: &str) {
        self.warning(message);
    }
    fn wtf(&self, message: &str) -> Result<()> {
        self.warning(message);
        Ok(())
    }
    fn commit_sys_config_file(&self, name: &str, _: i64) {
        assert_eq!(name, "batterystats");
    }
}
#[derive(Default)]
struct TestCalculator {
    requests: usize,
}
impl StepDetailsCalculator for TestCalculator {
    fn get_history_step_details(&mut self) -> Result<Option<HistoryStepDetails>> {
        self.requests += 1;
        // Original test fixture uses an explicit mocked calculator; no production fallback.
        Ok(Some(HistoryStepDetails::default()))
    }
    fn clear(&mut self) {
        self.requests = 0;
    }
}
fn history(
    path: &std::path::Path,
    clock: Arc<TestClock>,
    calc: &mut TestCalculator,
) -> BatteryStatsHistory {
    BatteryStatsHistory::new(
        path,
        32,
        1024,
        clock,
        Arc::new(TestDiagnostics::default()),
        None,
        calc,
    )
    .unwrap()
}

#[test]
fn original_construct_next_file_rescan_and_reset() {
    let dir = tempfile::tempdir().unwrap();
    let clock = Arc::new(TestClock::default());
    let mut calc = TestCalculator::default();
    let mut h = history(dir.path(), clock.clone(), &mut calc);
    assert_eq!(h.test_file_numbers(), &[0]);
    assert_eq!(h.test_active_file().file_name().unwrap(), "0.bin");
    fs::File::create(h.test_active_file()).unwrap();
    for next in 1..34 {
        h.start_next_file().unwrap();
        assert_eq!(
            h.test_file_numbers(),
            &(i32::max(0, next - 31)..=next).collect::<Vec<_>>()
        );
        assert!(h.test_active_file().exists());
    }
    assert!(!dir.path().join("battery-history/0.bin").exists());
    assert!(!dir.path().join("battery-history/1.bin").exists());
    assert_eq!(h.history_used_size(), 0);
    let mut restored = history(dir.path(), clock, &mut calc);
    assert_eq!(restored.test_file_numbers(), h.test_file_numbers());
    assert_eq!(restored.test_active_file().file_name().unwrap(), "33.bin");
    restored.reset(&mut calc).unwrap();
    assert_eq!(restored.test_file_numbers(), &[0]);
    assert_eq!(
        fs::read_dir(dir.path().join("battery-history"))
            .unwrap()
            .count(),
        0
    );
}

#[test]
fn original_recording_gates_current_time_parcel_and_event_rotation() {
    // The real noteEvent caller uses BatteryStats.HistoryEventTracker before the writer.
    // Reuse this existing recording check for start/finish dedup and the retained pool index.
    let mut active = HistoryEventTracker::default();
    let name: Vec<u16> = "reason".encode_utf16().collect();
    assert!(active.update_state(0x8011, &name, 10001, 7).unwrap());
    assert!(!active.update_state(0x8011, &name, 10001, 9).unwrap());
    assert_eq!(active.state_for_event(0x11).unwrap().unwrap()[&name][&10001], 7);
    assert!(active.update_state(0x4011, &name, 10001, 0).unwrap());
    assert!(!active.update_state(0x4011, &name, 10001, 0).unwrap());
    assert!(active.state_for_event(0x11).unwrap().unwrap().is_empty());
    assert!(active.update_state(0xc011, &name, 10001, 3).unwrap());
    active.remove_events(0xc011).unwrap();
    assert!(active.state_for_event(0x11).unwrap().is_none());
    assert!(active.update_state(0x0016, &name, 10001, 0).unwrap());
    assert!(matches!(active.update_state(0x8016, &name, 10001, 0), Err(Error::EventTypeOutOfBounds(0x16))));
    assert!(matches!(active.state_for_event(0x8011), Err(Error::EventTypeOutOfBounds(0x8011))));
    let dir = tempfile::tempdir().unwrap();
    let clock = Arc::new(TestClock::default());
    let mut calc = TestCalculator::default();
    let mut h = history(dir.path(), clock.clone(), &mut calc);
    h.record_current_time_change(10, 10, 1000, &mut calc)
        .unwrap();
    h.record_event(
        10,
        10,
        0x8011,
        "reason".encode_utf16().collect(),
        10001,
        &mut calc,
    )
    .unwrap();
    assert_eq!(h.history_used_size(), 0);
    assert_eq!(calc.requests, 0);
    // Merely receiving a battery value does not enable history; only the Impl policy can do so.
    h.set_battery_state(BatteryState {
        level: 80,
        voltage: 4000,
        ..BatteryState::default()
    });
    h.record_event(
        20,
        20,
        0x4011,
        "reason".encode_utf16().collect(),
        10001,
        &mut calc,
    )
    .unwrap();
    assert_eq!(h.history_used_size(), 0);
    h.set_history_recording_enabled(true);
    h.record_current_time_change(30, 30, 123456, &mut calc)
        .unwrap();
    // Original absolute Parcel: DELTA_TIME_ABS followed by HistoryItem; pending event from
    // the disabled interval is not silently cleared by the recording gate.
    let mut p = parcel::Parcel::from_bytes(h.buffer.bytes()).unwrap();
    assert_eq!(p.read_i32(), 0x7fffd);
    assert_eq!(p.read_i64(), 30);
    let battery_and_command = p.read_i32();
    assert_eq!(battery_and_command & 0xff, 5);
    assert_ne!(battery_and_command & 0x40000000, 0);
    assert_eq!(
        &h.buffer.bytes()[h.buffer.size() - 8..],
        &123456_i64.to_ne_bytes()
    );
    assert_eq!(calc.requests, 0); // CMD_CURRENT_TIME does not call the step calculator.
    for i in 1..250 {
        let time = 1200 * i;
        clock.elapsed.store(time, Ordering::Relaxed);
        h.record_event(
            time,
            time,
            if i % 2 == 0 { 0x8011 } else { 0x4011 },
            "reason".encode_utf16().collect(),
            10001,
            &mut calc,
        )
        .unwrap();
        // Rotation is checked before appending the next item, not a truncating hard byte cap.
        assert!(h.history_used_size() < 1024 + 256);
    }
    assert!(h.test_file_numbers().len() > 1);
    assert!(calc.requests > 0);
    h.write_history().unwrap();
    let raw = fs::read(h.test_active_file()).unwrap();
    assert_eq!(&raw[..4], &209_i32.to_ne_bytes());
    assert_eq!(&raw[12..16], &(h.buffer.size() as i32).to_ne_bytes());
    assert_eq!(&raw[16..], h.buffer.bytes());
}

#[test]
fn original_atomic_restore_bad_header_reset_and_clock_rebase() {
    let dir = tempfile::tempdir().unwrap();
    let clock = Arc::new(TestClock::default());
    let mut calc = TestCalculator::default();
    let mut h = history(dir.path(), clock.clone(), &mut calc);
    h.start_recording_history(100, 100, true, &mut calc)
        .unwrap();
    h.write_history().unwrap();
    let file = h.test_active_file().to_owned();
    let expected = h.buffer.bytes().to_vec();
    // Same AtomicFile restore rule as Java: legacy .bak wins; stale .new is removed.
    fs::copy(&file, file.with_extension("bin.bak")).unwrap();
    fs::write(&file, b"invalid main").unwrap();
    fs::write(file.with_extension("bin.new"), b"interrupted").unwrap();
    clock.elapsed.store(500, Ordering::Relaxed);
    let mut restored = history(dir.path(), clock, &mut calc);
    assert!(restored.read_summary(&mut calc).unwrap());
    assert_eq!(restored.buffer.bytes(), expected);
    assert_eq!(restored.records.base_time, 100 - 500 + 1);
    assert!(!file.with_extension("bin.new").exists());
    restored.continue_recording_history(&mut calc).unwrap();
    assert!(restored.is_recording_history());
    assert_eq!(restored.records.last_elapsed, 500);

    // android.os.Parcel.readInt uses libbinder's value overload: a short version header
    // reads as zero without advancing, so it takes the version-mismatch path, NOT reset.
    // A wrong exception here deletes saved history and makes the service reset all stats.
    let continued = restored.buffer.bytes().to_vec();
    for length in 1..4 {
        fs::write(&file, &209_i32.to_ne_bytes()[..length]).unwrap();
        assert!(restored.read_summary(&mut calc).unwrap());
        assert_eq!(restored.buffer.bytes(), continued);
        assert!(file.exists());
    }
    // A complete version with missing long/size similarly supplies zeros. The original
    // clears the buffer, accepts a zero-length append, and keeps the file; do not "repair"
    // the format policy by resetting all statistics for this input.
    fs::write(&file, 209_i32.to_ne_bytes()).unwrap();
    assert!(restored.read_summary(&mut calc).unwrap());
    assert_eq!(restored.history_used_size(), 0);
    assert_eq!(restored.records.base_time, 0);
    assert!(file.exists());

    let mut bad = parcel::Parcel::new().unwrap();
    bad.i32(209).unwrap();
    bad.i64(5).unwrap();
    bad.i32(3).unwrap();
    fs::write(&file, bad.bytes()).unwrap();
    assert!(!restored.read_summary(&mut calc).unwrap());
    assert_eq!(restored.history_used_size(), 0);
    assert!(!file.exists());
    assert_eq!(restored.test_file_numbers(), &[0]);
}
