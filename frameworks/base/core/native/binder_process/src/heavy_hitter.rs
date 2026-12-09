// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Binder.setHeavyHitterWatcherConfig(false, 0, 0.0f, null), used by AMS construction.
//! The original nullable Binder field remains here; the disabled call must not instantiate
//! BinderCallHeavyHitterWatcher. Enabling/sampling has not been implemented or admitted by
//! this initial-null path and must populate this same slot when its real producer is added.
use native_monitor_client::Monitor;
use once_cell::sync::Lazy;
use std::{ffi::c_void, sync::{Arc, Mutex}};

static BINDER_CLASS: Lazy<Monitor> = Lazy::new(Monitor::new);
static WATCHER: Mutex<Option<Arc<WatcherReference>>> = Mutex::new(None);

// Exact original Watcher owner reference, not a replacement implementation, listener registry
// or injected AMS callback. No dummy instance is created for the initial disabled call.
struct WatcherReference {
    owner: *const c_void,
    set_disabled: unsafe extern "C" fn(*const c_void),
    release: unsafe extern "C" fn(*const c_void),
}
// The original Watcher serializes setConfig with mLock; reference operations retain its owner.
unsafe impl Send for WatcherReference {}
unsafe impl Sync for WatcherReference {}
impl Drop for WatcherReference {
    fn drop(&mut self) { unsafe { (self.release)(self.owner); } }
}

/// Original false configuration entry; preserves Binder.class monitor and Slog before reading
/// the volatile nullable watcher. No watcher/observer/sampling thread is created here.
pub fn disable_heavy_hitter_watcher() {
    let _class = BINDER_CLASS.enter();
    crate::native_log_output::info_record(crate::native_log_output::SYSTEM, "Binder",
        "Setting heavy hitter watcher config: false, 0, 0.0");
    let watcher = WATCHER.lock().unwrap().clone();
    if let Some(watcher) = watcher {
        // Original false setConfig has no listener callback: it resets its own state under
        // mLock only when enabled. Do not clear Binder.sHeavyHitterWatcher on disable.
        unsafe { (watcher.set_disabled)(watcher.owner); }
    }
}
