// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DictionaryService's stale-metadata gate and UpdateHandler.tryUpdate.
//! This is APP control flow over its real metadata database, not another download
//! service or a manufactured no-update result.
use super::{dictionary_pack_context::DictionaryPackContext,
    metadata_db_helper::MetadataDbHelper};
use native_handler_runtime::CallbackFailure;
use std::collections::BTreeSet;
use std::{cell::RefCell, sync::Arc};
use once_cell::sync::Lazy;
use parking_lot::ReentrantMutex;

const VERY_LONG_TIME_MILLIS: i64 = 14 * 24 * 60 * 60 * 1_000;

/// Original UpdateHandler listener, not a replacement broadcast/observer owner.
pub(crate) trait UpdateEventListener: Send + Sync {
    fn downloaded_metadata(&self, succeeded: bool) -> Result<(), CallbackFailure>;
    fn word_list_download_finished(&self, word_list_id: &[u16], succeeded: bool)
        -> Result<(), CallbackFailure>;
    fn update_cycle_completed(&self) -> Result<(), CallbackFailure>;
}
type Listeners = ReentrantMutex<RefCell<Vec<Arc<dyn UpdateEventListener>>>>;
static LISTENERS: Lazy<Listeners> = Lazy::new(|| ReentrantMutex::new(RefCell::new(Vec::new())));
// Original DictionarySettingsFragment resume/pause registers this same list.
// No such UI consumer is selected by the startup metadata notification.
#[allow(dead_code)]
pub(crate) fn register_update_event_listener(listener: Arc<dyn UpdateEventListener>) {
    LISTENERS.lock().borrow_mut().push(listener);
}
#[allow(dead_code)]
pub(crate) fn unregister_update_event_listener(listener: &Arc<dyn UpdateEventListener>) {
    let removed = {
        let monitor = LISTENERS.lock();
        let mut listeners = monitor.borrow_mut();
        listeners.iter().position(|current| std::ptr::eq(Arc::as_ptr(current) as *const (),
            Arc::as_ptr(listener) as *const ())).map(|index| listeners.remove(index))
    };
    // Logical removal commits under the original synchronized-list monitor;
    // retire the callback outside it rather than introducing a Drop reentry lock.
    drop(removed);
}
fn listener_snapshot() -> Vec<Arc<dyn UpdateEventListener>> {
    LISTENERS.lock().borrow().clone()
}
pub(crate) fn publish_update_metadata_completed(context: &DictionaryPackContext,
    succeeded: bool) -> Result<(), CallbackFailure> {
    for listener in listener_snapshot() { listener.downloaded_metadata(succeeded)?; }
    // Original second linkedCopyOfList occurs after callbacks in the first
    // snapshot; additions/removals there affect this distinct second snapshot.
    for listener in listener_snapshot() { listener.update_cycle_completed()?; }
    let intent = native_context_sdk::Intent {
        action: Some("com.android.inputmethod.dictionarypack.aosp.newdict".into()),
        ..Default::default()
    };
    context.context.send_broadcast(&intent)
        .map_err(native_context_sdk::Error::into_callback_failure)
}

pub(crate) fn update_now_if_not_updated_in_a_very_long_time(
    context: &DictionaryPackContext) -> Result<(), CallbackFailure> {
    // Original System.currentTimeMillis precedes opening/reading the primary
    // helper. No elapsed/monotonic replacement or clock read after the query.
    let now = native_system_time_client::current_time_millis();
    let last = MetadataDbHelper::oldest_update_time(context)
        .map_err(native_sqlite_runtime_client::DatabaseError::into_callback_failure)?;
    // PrivateLog.DEBUG is this original product's false constant, but the query
    // and time reads above are still evaluated. Java long addition wraps.
    if last.wrapping_add(VERY_LONG_TIME_MILLIS) >= now { return Ok(()); }
    let _ = try_update(context)?;
    Ok(())
}

fn try_update(context: &DictionaryPackContext) -> Result<bool, CallbackFailure> {
    let mut uris = BTreeSet::new();
    let cursor = MetadataDbHelper::client_ids(context)
        .map_err(native_sqlite_runtime_client::DatabaseError::into_callback_failure)?;
    let result: Result<bool, CallbackFailure> = (|| {
        if !cursor.move_to_first().map_err(|error| error.into_callback_failure())? { return Ok(false); }
        loop {
            let client = cursor.string(0).map_err(|error| error.into_callback_failure())?;
            let uri = MetadataDbHelper::metadata_uri(context, client.as_deref())
                .map_err(native_sqlite_runtime_client::DatabaseError::into_callback_failure)?;
            // Original TreeSet<String>.add rejects null here (including a
            // concurrent disappearing client), before the later empty-URI gate.
            // Do not convert unknown/missing URI into an absent download request.
            uris.insert(uri.ok_or_else(native_throwable_sdk::null_pointer_failure)?);
            if !cursor.move_to_next().map_err(|error| error.into_callback_failure())? { break; }
        }
        Ok(true)
    })();
    // Original finally closes the actual Cursor before iterating the URI set.
    cursor.close().map_err(|error| error.into_callback_failure())?;
    if !result? { return Ok(false); }
    let mut started = false;
    for uri in uris {
        if !uri.is_empty() {
            // This must be the original APP UpdateHandler implementation; no
            // no-op callback is supplied by this helper or the Provider factory.
            update_clients_with_metadata_uri(context, &uri)?;
            started = true;
        }
    }
    Ok(started)
}

fn update_clients_with_metadata_uri(_context: &DictionaryPackContext, _uri: &[u16])
    -> Result<(), CallbackFailure> {
    // The selected Latin resource supplies an empty metadata URI, so tryUpdate
    // does not enter this DownloadManager path. A positive URI must not be
    // mistaken for a successfully requested download; its original Request,
    // cancellation, enqueue and shared-ID commit remain a later component.
    Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
        "UpdateHandler metadata download receiver is not paired")))
}

pub(crate) fn install_if_never_requested(_context: &DictionaryPackContext,
    _client_id: Option<&[u16]>, _word_list_id: &[u16]) -> Result<(), CallbackFailure> {
    // This is only reached for a real STATUS_AVAILABLE row. The selected
    // reinitialization writes PREINSTALLED rows, not AVAILABLE download entries.
    // Do not substitute false/success for the unimplemented original download
    // action, preferences and provisioning/toast gate on a positive row.
    Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
        "UpdateHandler available dictionary download receiver is not paired")))
}
