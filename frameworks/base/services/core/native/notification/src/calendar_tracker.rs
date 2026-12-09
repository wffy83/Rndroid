// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/notification/CalendarTracker.java
// Copyright (C) 2015 The Android Open Source Project

//! EventConditionProvider's per-user CalendarTracker. Queries use that user's Context resolver;
//! observer registration uses the system Context resolver and the original three Calendar URIs.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_framework::native_content_runtime::{allocate_content_observer_id, ContentCursorQuery,
    ContentError, ContentObserverServiceEndpoint, ContentObserverTransport, ContentUri,
    NativeContentObserverTransport};
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_database_cursor::contract::{CrossProcessCursor, CursorFailure};
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_zen_mode_config::condition_ids::EventInfo;
use std::sync::{Arc, Mutex, Weak};

const TAG: &str = "ConditionProviders.CT";
const CALENDAR_URI: &str = "content://com.android.calendar/calendars";
const ATTENDEE_URI: &str = "content://com.android.calendar/attendees";
const INSTANCE_URI: &str = "content://com.android.calendar/instances/when";
const EVENT_URI: &str = "content://com.android.calendar/events";
const LOOKAHEAD: i64 = 24 * 60 * 60 * 1000;

fn calendar_diag(message: impl FnOnce() -> String) {
    if native_framework::native_log_output::is_loggable("NativeCalendarDiag", 3) {
        let _ = native_framework::native_log_output::debug(
            native_framework::native_log_output::SYSTEM, "NativeCalendarDiag", &message());
    }
}

pub(in crate::notification_manager_service) type Changed = dyn Fn() -> Result<(), CallbackFailure> + Send + Sync;

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}
fn resolver(context: &NativeApplicationContext)
    -> Result<native_framework::native_content_runtime::NativeContentResolver, ContentError> {
    context.content_resolver().map_err(ContentError::Operation)
}
fn uri(value: impl Into<String>) -> Result<ContentUri, ContentError> { ContentUri::parse(value) }
fn cursor_uri(value: &str) -> native_framework::UriReference {
    native_framework::native_uri::sdk_reference(Arc::new(
        native_framework::native_uri::Uri::parse(&value.to_utf16_vec())))
}
fn log_query_error(message: &str, error: &CursorFailure) -> Result<(), CursorFailure> {
    let readout = native_framework::native_throwable_sdk::borrowed_readout(&error.original)
        .ok_or_else(|| CursorFailure::original(error.original.clone()))?;
    // The caught producer and its code lease remain owned by error through the
    // complete Slog.w print; neither its class nor its text is reconstructed here.
    unsafe { native_framework::native_log_output::write_exception_utf16(
        native_framework::native_log_output::SYSTEM, 5,
        &TAG.to_utf16_vec(), &message.to_utf16_vec(), readout) }
        .map_err(|failure| CursorFailure::original(
            native_framework::native_log_output::LogPrintFailure::into_callback_failure(failure)))?;
    Ok(())
}

/// Original CheckEventResult, including next 24-hour recheck after a caught query exception.
pub(in crate::notification_manager_service) struct CheckEventResult {
    pub(in crate::notification_manager_service) in_event: bool,
    pub(in crate::notification_manager_service) recheck_at: i64,
}

/// One original CalendarTracker for one user, retaining the system/user Context distinction.
pub(in crate::notification_manager_service) struct CalendarTracker {
    system_context: NativeApplicationContext,
    user_context: NativeApplicationContext,
    callback: Mutex<Option<Arc<Changed>>>,
    registered: Mutex<bool>,
    observer: Mutex<Option<Arc<NativeContentObserverTransport>>>,
    observer_service: Mutex<Option<Arc<dyn ContentObserverServiceEndpoint>>>,
}

impl CalendarTracker {
    pub(in crate::notification_manager_service) fn new(system_context: NativeApplicationContext,
        user_context: NativeApplicationContext) -> Arc<Self> {
        Arc::new(Self { system_context, user_context, callback: Mutex::new(None),
            registered: Mutex::new(false), observer: Mutex::new(None),
            observer_service: Mutex::new(None) })
    }

    pub(in crate::notification_manager_service) fn user_id(&self) -> i32 { self.user_context.registration_user_id() }

    /// `setCallback` compares callback identity, then unregisters the old observer (if any)
    /// before changing registration. A new registration obtains a new Binder transport from
    /// this same ContentObserver object after release, as the Java ContentObserver does.
    pub(in crate::notification_manager_service) fn set_callback(self: &Arc<Self>, callback: Option<Arc<Changed>>)
        -> Result<(), CallbackFailure> {
        let mut current = lock(&self.callback);
        let same = match (&*current, &callback) {
            (None, None) => true,
            // Java compares the callback object, not the trait vtable metadata. The same
            // closure allocation can be viewed through multiple trait-object vtables.
            (Some(old), Some(new)) => std::ptr::eq(
                Arc::as_ptr(old).cast::<()>(), Arc::as_ptr(new).cast::<()>()),
            _ => false,
        };
        calendar_diag(|| format!("phase=tracker.callback.decision tracker_local={} same={same} present={}",
            Arc::as_ptr(self) as usize, callback.is_some()));
        if same { return Ok(()); }
        let previous = std::mem::replace(&mut *current, callback);
        drop(current);
        drop(previous);
        let desired = lock(&self.callback).is_some();
        self.set_registered(desired)
    }

    fn set_registered(self: &Arc<Self>, desired: bool) -> Result<(), CallbackFailure> {
        let registered = lock(&self.registered);
        calendar_diag(|| format!("phase=tracker.observer.decision tracker_local={} registered={} desired={desired}",
            Arc::as_ptr(self) as usize, *registered));
        if *registered == desired { return Ok(()); }
        let old = *registered;
        drop(registered);
        // Original setRegistered obtains the resolver and user ID before unregistering the
        // old transport or changing mRegistered, including the false transition.
        let resolver = resolver(&self.system_context)
            .map_err(ContentError::into_callback_failure)?;
        let user_id = self.user_id();
        if old {
            // Original unregister precedes assignment of mRegistered=false. The resolver
            // releases the same observer Binder before its service call, even on failure.
            let observer = lock(&self.observer).take();
            let service = lock(&self.observer_service).take();
            calendar_diag(|| format!("phase=tracker.observer.unregister_ready tracker_local={} observer_present={} service_present={}",
                Arc::as_ptr(self) as usize, observer.is_some(), service.is_some()));
            if let (Some(observer), Some(service)) = (observer, service) {
                let transport: Arc<dyn ContentObserverTransport> = observer;
                let result = resolver.unregister_retained_content_observer(&service, &transport);
                calendar_diag(|| format!("phase=tracker.observer.unregister_return tracker_local={} observer_local={} user={user_id} result={}",
                    Arc::as_ptr(self) as usize, Arc::as_ptr(&transport).cast::<()>() as usize,
                    if result.is_ok() { "ok" } else { "error" }));
                result.map_err(ContentError::into_callback_failure)?;
            }
        }
        let mut registered = lock(&self.registered);
        *registered = desired;
        drop(registered);
        if !desired { return Ok(()); }
        let service = native_framework::native_content_adapter::framework_content_service()
            .map_err(CallbackFailure::new)?;
        let weak: Weak<Self> = Arc::downgrade(self);
        let observer = NativeContentObserverTransport::new_fallible_direct_original(
            allocate_content_observer_id(), Arc::new(move |change| {
                let Some(owner) = weak.upgrade() else { return Ok(()); };
                calendar_diag(|| format!("phase=tracker.observer.changed tracker_local={} uri_count={}",
                    Arc::as_ptr(&owner) as usize, change.uris.len()));
                // ContentObserver(null) dispatches each URI synchronously; the no-URI overload
                // has no callback override in CalendarTracker and is intentionally a no-op.
                for _ in &change.uris {
                    let callback = lock(&owner.callback).clone().ok_or_else(||
                        CallbackFailure::new(binder::Status::new_exception_str(
                            binder::ExceptionCode::NULL_POINTER,
                            Some("CalendarTracker mCallback is null"))))?;
                    callback()?;
                }
                Ok(())
            })).map_err(ContentError::into_callback_failure)?;
        *lock(&self.observer) = Some(observer.clone());
        *lock(&self.observer_service) = Some(service.clone());
        let target_sdk = self.system_context.application_target_sdk()
            .map_err(|error| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Other, error)))?;
        for raw_uri in [INSTANCE_URI, EVENT_URI, CALENDAR_URI] {
            calendar_diag(|| format!("phase=tracker.observer.register_call tracker_local={} observer_local={} user={user_id} operation={}",
                Arc::as_ptr(self) as usize, Arc::as_ptr(&observer) as usize,
                if raw_uri == INSTANCE_URI { "instances" } else if raw_uri == EVENT_URI { "events" } else { "calendars" }));
            let result = resolver.register_retained_content_observer(&service, &uri(raw_uri)
                .map_err(ContentError::into_callback_failure)?, true, observer.clone(),
                user_id, target_sdk);
            calendar_diag(|| format!("phase=tracker.observer.register_return tracker_local={} observer_local={} user={user_id} operation={} result={}",
                Arc::as_ptr(self) as usize, Arc::as_ptr(&observer) as usize,
                if raw_uri == INSTANCE_URI { "instances" } else if raw_uri == EVENT_URI { "events" } else { "calendars" },
                match &result {
                    Ok(true) => "accepted_true", Ok(false) => "accepted_false", Err(_) => "error",
                }));
            result.map_err(ContentError::into_callback_failure)?;
        }
        Ok(())
    }

    fn query(&self, operation: &str, query: ContentCursorQuery)
        -> Result<Option<Arc<dyn CrossProcessCursor>>, CursorFailure> {
        let resolver = match resolver(&self.user_context) {
            Ok(resolver) => resolver,
            Err(error) => {
                calendar_diag(|| format!("phase=tracker.query.skip tracker_local={} operation={operation} reason=resolver_error",
                    self as *const Self as usize));
                return Err(CursorFailure::original(error.into_callback_failure()));
            }
        };
        let user_id = self.user_id();
        calendar_diag(|| format!("phase=tracker.query.call tracker_local={} user={user_id} operation={operation}",
            self as *const Self as usize));
        let result = resolver.query_cursor(&query, user_id);
        calendar_diag(|| {
            let (outcome, cursor_local) = match &result {
                Ok(Some(cursor)) => ("nonnull", Arc::as_ptr(cursor).cast::<()>() as usize),
                Ok(None) => ("null", 0), Err(_) => ("error", 0),
            };
            format!("phase=tracker.query.return tracker_local={} user={user_id} operation={operation} result={outcome} cursor_local={cursor_local}",
                self as *const Self as usize)
        });
        result
    }

    fn calendars_with_access(&self) -> Result<Vec<i64>, CursorFailure> {
        let mut accessible = Vec::new();
        let mut cursor = None;
        let read = (|| {
            cursor = self.query("calendars", ContentCursorQuery { uri: cursor_uri(CALENDAR_URI),
                projection: Some(vec![Some("_id".to_utf16_vec())]),
                selection: Some("calendar_access_level >= 500 AND sync_events = 1".to_utf16_vec()),
                selection_args: None, sort_order: None })?;
            if let Some(cursor) = &cursor {
                while cursor.move_to(cursor.position().wrapping_add(1))? {
                    let id = cursor.long(0)?;
                    if !accessible.contains(&id) { accessible.push(id); }
                }
            }
            Ok::<(), CursorFailure>(())
        })();
        let read = match read {
            Err(error) if error.class.is_sqlite_exception() => {
                calendar_diag(|| format!("phase=tracker.query.catch tracker_local={} operation=calendars caught=sqlite",
                    self as *const Self as usize));
                log_query_error("error querying calendar content provider", &error)
            },
            result => result,
        };
        // This finally is outside the catch, including a failed Slog.w. A close
        // failure overrides that pending result, as the original Java finally does.
        if let Some(cursor) = cursor {
            calendar_diag(|| format!("phase=tracker.close.call tracker_local={} operation=calendars cursor_local={}",
                self as *const Self as usize, Arc::as_ptr(&cursor).cast::<()>() as usize));
            let closed = cursor.close();
            calendar_diag(|| format!("phase=tracker.close.return tracker_local={} operation=calendars cursor_local={} result={}",
                self as *const Self as usize, Arc::as_ptr(&cursor).cast::<()>() as usize,
                if closed.is_ok() { "ok" } else { "error" }));
            closed?;
        } else {
            calendar_diag(|| format!("phase=tracker.close.skip tracker_local={} operation=calendars reason=no_cursor", self as *const Self as usize));
        }
        read?;
        Ok(accessible)
    }

    fn meets_attendee(&self, filter: &EventInfo, event_id: i32,
        owner: Option<&[u16]>) -> Result<bool, CursorFailure> {
        let event_id_text: Vec<_> = event_id.to_string().to_utf16_vec();
        let args = vec![Some(event_id_text), owner.map(<[u16]>::to_vec)];
        let mut cursor = None;
        let read = (|| {
            cursor = self.query("attendees", ContentCursorQuery { uri: cursor_uri(ATTENDEE_URI),
                projection: Some(["event_id", "attendeeEmail", "attendeeStatus"]
                    .iter().map(|value| Some(value.to_utf16_vec())).collect()),
                selection: Some("event_id = ? AND attendeeEmail = ?".to_utf16_vec()),
                selection_args: Some(args), sort_order: None })?;
            let Some(cursor) = &cursor else { return Ok(true); };
            if cursor.count()? == 0 { return Ok(true); }
            let mut matches = false;
            while cursor.move_to(cursor.position().wrapping_add(1))? {
                let row_id = cursor.long(0)?;
                let email = cursor.string(1)?;
                let status = cursor.int(2)?;
                let meets_reply = match filter.reply {
                    2 => status == 1,                  // REPLY_YES / ACCEPTED
                    1 => status == 1 || status == 4,   // REPLY_YES_OR_MAYBE / TENTATIVE
                    0 => status != 2,                  // REPLY_ANY_EXCEPT_NO / DECLINED
                    _ => false,
                };
                matches |= row_id == i64::from(event_id) && email.as_deref() == owner && meets_reply;
            }
            Ok::<bool, CursorFailure>(matches)
        })();
        let read = match read {
            Err(error) if error.class.is_sqlite_exception() => {
                calendar_diag(|| format!("phase=tracker.query.catch tracker_local={} operation=attendees caught=sqlite",
                    self as *const Self as usize));
                log_query_error("error querying attendees content provider", &error).map(|()| false)
            },
            result => result,
        };
        if let Some(cursor) = cursor {
            calendar_diag(|| format!("phase=tracker.close.call tracker_local={} operation=attendees cursor_local={}",
                self as *const Self as usize, Arc::as_ptr(&cursor).cast::<()>() as usize));
            let closed = cursor.close();
            calendar_diag(|| format!("phase=tracker.close.return tracker_local={} operation=attendees cursor_local={} result={}",
                self as *const Self as usize, Arc::as_ptr(&cursor).cast::<()>() as usize,
                if closed.is_ok() { "ok" } else { "error" }));
            closed?;
        } else {
            calendar_diag(|| format!("phase=tracker.close.skip tracker_local={} operation=attendees reason=no_cursor", self as *const Self as usize));
        }
        read
    }

    /// Original `checkEvent` catches Exception after setting the 24-hour recheck, but lets
    /// Error escape.  The two nested SQLite-only catches live in their own query methods.
    pub(in crate::notification_manager_service) fn check_event(&self, filter: &EventInfo,
        time: i64) -> Result<CheckEventResult, CallbackFailure> {
        calendar_diag(|| format!("phase=tracker.check.enter tracker_local={} time={time} named_calendar={}",
            self as *const Self as usize, filter.calendar_name.is_some()));
        let end = time.wrapping_add(LOOKAHEAD);
        let instance_uri = cursor_uri(&format!("{INSTANCE_URI}/{time}/{end}"));
        let mut cursor = None;
        let mut result = CheckEventResult { in_event: false,
            recheck_at: end };
        let read = (|| {
            cursor = self.query("instances", ContentCursorQuery { uri: instance_uri,
                projection: Some(["begin", "end", "title", "visible", "event_id",
                    "calendar_displayName", "ownerAccount", "calendar_id", "availability"]
                    .iter().map(|value| Some(value.to_utf16_vec())).collect()),
                selection: None, selection_args: None,
                sort_order: Some("begin ASC".to_utf16_vec()) })?;
            // The SAME Instances cursor remains live across both nested queries,
            // even when it is null (the Calendars query still precedes the loop).
            let calendars = self.calendars_with_access()?;
            if let Some(cursor) = &cursor {
                while cursor.move_to(cursor.position().wrapping_add(1))? {
                    let begin = cursor.long(0)?;
                    let end = cursor.long(1)?;
                    let _title = cursor.string(2)?;
                    let visible = cursor.int(3)? == 1;
                    let event_id = cursor.int(4)?;
                    let name = cursor.string(5)?;
                    let owner = cursor.string(6)?;
                    let calendar_id = cursor.long(7)?;
                    let availability = cursor.int(8)?;
                    let meets_time = time >= begin && time < end;
                    let meets_calendar = visible && calendars.contains(&calendar_id)
                        && ((filter.calendar_name.is_none() && filter.calendar_id.is_none())
                            || filter.calendar_id == Some(calendar_id)
                            || filter.calendar_name.as_deref() == name.as_deref());
                    if meets_calendar && availability != 1
                        && self.meets_attendee(filter, event_id, owner.as_deref())? {
                        if meets_time { result.in_event = true; }
                        if begin > time && begin < result.recheck_at { result.recheck_at = begin; }
                        else if end > time && end < result.recheck_at { result.recheck_at = end; }
                    }
                }
            }
            Ok::<(), CursorFailure>(())
        })();
        let read = match read {
            Err(error) if error.is_exception() => {
                calendar_diag(|| format!("phase=tracker.query.catch tracker_local={} operation=instances_scope caught=exception",
                    self as *const Self as usize));
                log_query_error("error reading calendar", &error)
            },
            result => result,
        };
        if let Some(cursor) = cursor {
            calendar_diag(|| format!("phase=tracker.close.call tracker_local={} operation=instances cursor_local={}",
                self as *const Self as usize, Arc::as_ptr(&cursor).cast::<()>() as usize));
            let closed = cursor.close();
            calendar_diag(|| format!("phase=tracker.close.return tracker_local={} operation=instances cursor_local={} result={}",
                self as *const Self as usize, Arc::as_ptr(&cursor).cast::<()>() as usize,
                if closed.is_ok() { "ok" } else { "error" }));
            closed.map_err(|error| error.original)?;
        } else {
            calendar_diag(|| format!("phase=tracker.close.skip tracker_local={} operation=instances reason=no_cursor", self as *const Self as usize));
        }
        read.map_err(|error| error.original)?;
        calendar_diag(|| format!("phase=tracker.check.return tracker_local={} in_event={} recheck_at={}",
            self as *const Self as usize, result.in_event, result.recheck_at));
        Ok(result)
    }
}
