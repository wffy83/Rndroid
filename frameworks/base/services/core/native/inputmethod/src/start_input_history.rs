// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original StartInputInfo and recyclable StartInputHistory entries, in the IMMS owner.
#[cfg(native_services_image)]
use native_framework::native_system_time;
#[cfg(not(native_services_image))]
use native_system_time_client as native_system_time;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use binder::SpIBinder;
use std::sync::atomic::{AtomicI32, Ordering};

static SEQUENCE_NUMBER: AtomicI32 = AtomicI32::new(0);

pub(super) struct StartInputInfo {
    sequence: i32,
    timestamp: i64,
    wall_time: i64,
    ime_user: i32,
    ime_token: Option<SpIBinder>,
    ime_display: i32,
    ime_id: Option<Vec<u16>>,
    reason: i32,
    restarting: bool,
    target_user: i32,
    target_display: i32,
    target_window: Option<SpIBinder>,
    editor: Option<Arc<native_framework::native_editor_info::EditorInfo>>,
    soft_mode: i32,
    client_sequence: i32,
}
impl StartInputInfo {
    #[allow(clippy::too_many_arguments)] // Original immutable StartInputInfo constructor.
    pub(super) fn new(ime_user: i32, ime_token: Option<SpIBinder>, ime_display: i32,
        ime_id: Option<Vec<u16>>, reason: i32, restarting: bool, target_user: i32,
        target_display: i32, target_window: Option<SpIBinder>,
        editor: Option<Arc<native_framework::native_editor_info::EditorInfo>>,
        soft_mode: i32, client_sequence: i32) -> Self {
        // Original field assignment order, after all constructor arguments have been evaluated.
        let sequence = SEQUENCE_NUMBER.fetch_add(1, Ordering::SeqCst);
        let timestamp = native_handler_runtime::uptime_millis() as i64;
        let wall_time = native_system_time::current_time_millis();
        Self { sequence, timestamp, wall_time, ime_user, ime_token, ime_display,
            ime_id, reason, restarting, target_user, target_display, target_window,
            editor, soft_mode, client_sequence }
    }
}

#[derive(Default)]
struct EntryFields {
    sequence: i32,
    timestamp: i64,
    wall_time: i64,
    ime_user: i32,
    ime_token_string: Option<Vec<u16>>,
    ime_display: i32,
    ime_id: Option<Vec<u16>>,
    reason: i32,
    restarting: bool,
    target_user: i32,
    target_display: i32,
    target_window_string: Option<Vec<u16>>,
    editor: Option<Arc<native_framework::native_editor_info::EditorInfo>>,
    soft_mode: i32,
    client_sequence: i32,
}
#[derive(Default)]
struct Entry { fields: Mutex<EntryFields> }
impl Entry {
    fn set(&self, original: &StartInputInfo) -> Result<(), CallbackFailure> {
        {
            let mut fields = lock(&self.fields);
            fields.sequence = original.sequence;
            fields.timestamp = original.timestamp;
            fields.wall_time = original.wall_time;
            fields.ime_user = original.ime_user;
        }
        // These are original Object.toString calls, outside the storage lock.
        // A failure/reentrant call sees the already-committed prefix in a recycled Entry.
        let token = match original.ime_token.as_ref() {
            None => "null".to_utf16_vec(),
            // BindingController's only producer is the original new Binder().
            Some(token) => unsafe { native_framework::native_binder_death::plain_binder_object_to_string_utf16(token) },
        };
        {
            let mut fields = lock(&self.fields);
            fields.ime_token_string = Some(token);
            fields.ime_display = original.ime_display;
            fields.ime_id = original.ime_id.clone();
            fields.reason = original.reason;
            fields.restarting = original.restarting;
            fields.target_user = original.target_user;
            fields.target_display = original.target_display;
        }
        let window = match original.target_window.as_ref() {
            None => "null".to_utf16_vec(),
            Some(window) => native_framework::native_binder_death::binder_proxy_object_to_string_utf16(window)
                .ok_or_else(|| boundary("StartInputHistory local target-window subclass Object.toString is not yet paired"))?,
        };
        let previous = {
            let mut fields = lock(&self.fields);
            fields.target_window_string = Some(window);
            let previous = std::mem::replace(&mut fields.editor, original.editor.clone());
            fields.soft_mode = original.soft_mode;
            fields.client_sequence = original.client_sequence;
            previous
        };
        drop(previous);
        Ok(())
    }
}
struct HistoryFields { entries: Vec<Option<Arc<Entry>>>, next: usize }
pub(super) struct StartInputHistory { fields: Mutex<HistoryFields> }
impl StartInputHistory {
    pub(super) fn new() -> Result<Self, CallbackFailure> {
        let size = if native_framework::native_activity_manager_framework::is_low_ram_device_static()? { 5 } else { 32 };
        Ok(Self { fields: Mutex::new(HistoryFields { entries: vec![None; size], next: 0 }) })
    }
    pub(super) fn add_entry(&self, original: &StartInputInfo) -> Result<(), CallbackFailure> {
        let index = lock(&self.fields).next;
        let entry = lock(&self.fields).entries[index].clone();
        if let Some(entry) = entry {
            entry.set(original)?;
        } else {
            let entry = Arc::new(Entry::default());
            entry.set(original)?;
            let previous = std::mem::replace(&mut lock(&self.fields).entries[index], Some(entry));
            drop(previous);
        }
        let mut fields = lock(&self.fields);
        // Re-read mNextIndex after the original virtual calls; do not advance
        // after a failed constructor/set and do not replace a recycled Entry.
        fields.next = (fields.next + 1) % fields.entries.len();
        Ok(())
    }
}

/// Original WeakHashMap's weak token keys and strong nullable target values. Keys are weak
/// references to the platform Binder, like the Java Binder key: the token stays a live key
/// while the IME holds it, even after this process drops its own NDK view.
/// No class/global registry is introduced, and stale values are expunged on map access.
#[derive(Default)]
pub(super) struct ImeTargetWindowMap {
    entries: Mutex<Vec<(native_framework::native_framework_binder::PlatformBinderWeak, Option<SpIBinder>)>>,
}
impl ImeTargetWindowMap {
    /// Promotes every key once, retiring expired entries; returns the live keys in order.
    fn expunge(&self) -> Vec<Option<SpIBinder>> {
        let promoted: Vec<Option<SpIBinder>> = lock(&self.entries).iter().map(|(key, _)| key.promote()).collect();
        let retired = {
            let mut entries = lock(&self.entries);
            let mut retired = Vec::new();
            for index in (0..promoted.len()).rev() {
                if promoted[index].is_none() { retired.push(entries.remove(index)); }
            }
            retired
        };
        // Native Binder/owner release is outside the added storage lock.
        drop(retired);
        promoted.into_iter().filter(Option::is_some).collect()
    }
    pub(super) fn get(&self, token: Option<&SpIBinder>) -> Option<SpIBinder> {
        let live = self.expunge();
        let token = token?;
        let index = live.iter().position(|key| key.as_ref() == Some(token))?;
        let window = lock(&self.entries).get(index).and_then(|(_, window)| window.clone());
        drop(live);
        window
    }
    pub(super) fn put(&self, token: &mut SpIBinder, window: Option<SpIBinder>) {
        let live = self.expunge();
        let index = live.iter().position(|key| key.as_ref() == Some(&*token));
        let previous = {
            let mut entries = lock(&self.entries);
            match index {
                Some(index) => entries.get_mut(index).map(|entry| std::mem::replace(&mut entry.1, window)),
                None => {
                    if let Some(key) = native_framework::native_framework_binder::PlatformBinderWeak::new(token) {
                        entries.push((key, window));
                    }
                    None
                }
            }
        };
        drop(previous);
        drop(live);
    }
}
