// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Opt-in release check under `debug.native.lifetime`, the system_server counterpart of the
//! View leak report. ActivityRecord, Task and WindowState removals record only a Weak and a
//! label; at each later removal, records removed at least `MIN_AGE` (30 s) earlier that are still
//! alive are logged with their strong count (`event=wm_retained`). Nothing is retained.
//! Records are only checked at a later removal, so a run ends with one removal after MIN_AGE.
use std::any::Any;
use std::sync::{atomic::{AtomicU64, Ordering}, Arc, Mutex, Weak};
use std::time::{Duration, Instant};

// Longer than every queued per-record timeout (destroy 10 s, stop 11 s), so a pending
// timeout is not reported as retention.
const MIN_AGE: Duration = Duration::from_secs(30);
struct Removed { id: u64, kind: &'static str, label: String, at: Instant, object: Weak<dyn Any + Send + Sync> }
static REMOVED: Mutex<Vec<Removed>> = Mutex::new(Vec::new());
static NEXT: AtomicU64 = AtomicU64::new(1);

pub(in crate::window_manager) fn removed<T: Any + Send + Sync>(kind: &'static str, object: &Arc<T>, label: impl FnOnce() -> String) {
    if !native_framework::native_system_properties::get_boolean("debug.native.lifetime", false).unwrap_or(false) {
        return;
    }
    let due: Vec<Removed> = {
        let mut removed = REMOVED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let (due, keep) = std::mem::take(&mut *removed).into_iter().partition(|entry| entry.at.elapsed() >= MIN_AGE);
        *removed = keep;
        due
    };
    let checked = due.len();
    let mut retained = 0;
    for entry in due {
        let strong = entry.object.strong_count();
        if strong == 0 { continue; }
        retained += 1;
        log(&format!("event=wm_retained kind={} label={} strong={strong} age_ms={} id={}",
            entry.kind, entry.label, entry.at.elapsed().as_millis(), entry.id));
    }
    let object: Weak<T> = Arc::downgrade(object);
    let object: Weak<dyn Any + Send + Sync> = object;
    let label = label();
    let (id, pending, oldest_pending) = {
        let mut removed = REMOVED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        removed.push(Removed { id, kind, label, at: Instant::now(), object });
        (id, removed.len(), removed.iter().map(|entry| entry.id).min().unwrap_or(0))
    };
    // Log every registration, including checked=0. A later removal can add several new
    // records; coverage is complete for a cutoff only when no pending id precedes it.
    log(&format!("event=wm_release_check checked={checked} retained={retained} pending={pending} registered={id} oldest_pending={oldest_pending}"));
}
fn log(message: &str) {
    native_framework::native_log_output::info_record(native_framework::native_log_output::SYSTEM, "NativeLifetime", message);
}
