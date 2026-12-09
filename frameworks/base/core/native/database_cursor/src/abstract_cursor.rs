// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/database/AbstractCursor.java
// Copyright (C) 2006 The Android Open Source Project

//! Original AbstractCursor ContentObservable, SelfContentObserver and explicit close prefix.

#[cfg(native_framework_libcore)]
use crate::native_system;
#[cfg(not(native_framework_libcore))]
use native_system_sdk as native_system;

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_database_cursor::contract::{CursorFailure, CursorNotificationResolver, CursorObserver, CursorSelfObserver};
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use std::sync::{Arc, Mutex, atomic::{AtomicI32, Ordering}};
use native_core_libart::native_close_guard as guard;

struct ReporterFailure(guard::Failure);
unsafe impl Send for ReporterFailure {}
unsafe impl Sync for ReporterFailure {}
impl std::fmt::Debug for ReporterFailure {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, output)
    }
}
impl std::fmt::Display for ReporterFailure {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Some(describe) = self.0.describe else { return output.write_str("original CloseGuard reporter readout unavailable"); };
        let length = unsafe { describe(self.0.payload, std::ptr::null_mut(), 0) };
        let mut bytes = vec![0; length];
        unsafe { describe(self.0.payload, bytes.as_mut_ptr(), bytes.len()); }
        output.write_str(&String::from_utf8_lossy(&bytes))
    }
}
impl std::error::Error for ReporterFailure {}
impl Drop for ReporterFailure {
    fn drop(&mut self) {
        if !self.0.payload.is_null() {
            unsafe { self.0.destroy.expect("original CloseGuard failure release")(self.0.payload); }
        }
    }
}
fn reporter_failure(failure: guard::Failure) -> CursorFailure {
    let owner = ReporterFailure(failure);
    if owner.0.callback_failure.is_null() { return original(CallbackFailure::new(owner)); }
    // The returned payload owns this readout. Retain the SAME failure before payload release.
    let failure = unsafe { CallbackFailure::from_borrowed_handle(owner.0.callback_failure) };
    drop(owner);
    original(failure)
}
/// Keeps the original CloseGuard reporter exception through its producer's release.
pub fn warn_close_guard(close_guard: &guard::CloseGuard) -> Result<(), CursorFailure> {
    close_guard.warn_if_open().map_err(|failure| reporter_failure(failure.into_abi()))
}
/// Original Daemons.doFinalize catch output for an exception escaping a native finalizer.
/// The secondary exception is logged; it never replaces a constructor/close primary in flight.
pub fn report_finalizer_failure(result: Result<(), CursorFailure>) {
    if let Err(error) = result {
        let message: Vec<u16> = "Uncaught exception thrown by finalizer".to_utf16_vec();
        if let Some(readout) = native_throwable_sdk::borrowed_readout(&error.original) {
            let _ = unsafe { native_system::log_error_with_exception(&message, readout) };
        } else {
            native_system::log_error_record(
                &"Native finalizer error has no original Throwable readout".to_utf16_vec());
        }
    }
}
struct State {
    closed: bool,
    extras: crate::native_bundle_object::BundleReference,
    observers: Vec<Arc<dyn CursorObserver>>,
    observer_mod_count: i32,
    resolver: Option<Arc<dyn CursorNotificationResolver>>,
    notify_uris: Option<Vec<native_uri_abi::UriReference>>,
    self_observer: Option<Arc<dyn CursorSelfObserver>>,
    self_observer_registered: bool,
}
/// The one original superclass state belonging to this cursor, not a resolver cache.
pub struct AbstractCursor {
    position: Arc<AtomicI32>,
    self_observer_lock: Monitor,
    observers_lock: Monitor,
    state: Mutex<State>,
    close_guard: guard::CloseGuard,
}
struct SelfObserver(std::sync::Weak<AbstractCursor>);
impl CursorObserver for SelfObserver {
    fn deliver_self_notifications(&self) -> bool { false }
    fn on_change(&self, _self_change: bool, _uris: &[Option<Vec<u16>>], _flags: i32, _user: i32)
        -> Result<(), CursorFailure> {
        // Original SelfContentObserver keeps a WeakReference<AbstractCursor> and forces false.
        if let Some(cursor) = self.0.upgrade() { cursor.on_change(false)?; }
        Ok(())
    }
}
fn original(failure: CallbackFailure) -> CursorFailure { CursorFailure::original(failure) }
// The actual User/DictionaryPack schemas and getColumnIndex inputs are ASCII and
// unqualified. Keep unpaired Unicode/table-qualified branches explicit; do not silently
// substitute ASCII folding for String.equalsIgnoreCase or skip the original diagnostic.
pub(in crate::native_database_cursor) fn column_index(columns: &[Option<Vec<u16>>], name: &[u16]) -> Result<i32, CursorFailure> {
    if name.iter().any(|value| *value > 0x7f) || name.contains(&46) {
        return Err(original(native_throwable_sdk::unsupported_operation_message(
            Some(&"AbstractCursor Unicode/table-qualified column-name owner support is not paired".to_utf16_vec()))));
    }
    for (index, column) in columns.iter().enumerate() {
        let column = column.as_ref().ok_or_else(|| original(native_throwable_sdk::null_pointer_failure()))?;
        if column.iter().any(|value| *value > 0x7f) {
            return Err(original(native_throwable_sdk::unsupported_operation_message(
                Some(&"AbstractCursor Unicode column-name owner support is not paired".to_utf16_vec()))));
        }
        if column.len() == name.len() && column.iter().zip(name).all(|(a, b)| {
            let lower = |value: u16| if (65..=90).contains(&value) { value + 32 } else { value };
            lower(*a) == lower(*b)
        }) { return Ok(index as i32); }
    }
    Ok(-1)
}
impl AbstractCursor {
    /// Original superclass constructor and CloseGuard.open("AbstractCursor.close").
    pub fn new() -> Result<Arc<Self>, CursorFailure> {
        Self::new_with_position(Arc::new(AtomicI32::new(-1)))
    }
    /// Constructs the original superclass around its single mPos slot. SQLiteCursor's
    /// existing query getters and this superclass borrow that same field, not a mirror.
    pub fn new_with_position(position: Arc<AtomicI32>) -> Result<Arc<Self>, CursorFailure> {
        let extras = crate::native_bundle_object::BundleReference::empty();
        let close_guard = guard::CloseGuard::get();
        position.store(-1, Ordering::SeqCst);
        if let Err(code) = close_guard.open_literal(guard::Closer::AbstractCursorClose, None) {
            return Err(original(if code == -12 { native_throwable_sdk::out_of_memory_failure() }
                else { CallbackFailure::new(std::io::Error::from_raw_os_error(-code)) }));
        }
        Ok(Arc::new(Self { position, self_observer_lock: Monitor::new(), observers_lock: Monitor::new(),
            state: Mutex::new(State { closed: false, extras, observers: Vec::new(), observer_mod_count: 0,
                resolver: None, notify_uris: None, self_observer: None, self_observer_registered: false }),
            close_guard }))
    }
    /// Original getExtras returns the same mExtras object, even after close.
    pub fn extras(&self) -> crate::native_bundle_object::BundleReference {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).extras.clone()
    }
    /// Original setExtras stores the same Bundle, with null restoring Bundle.EMPTY.
    /// Foreign objects in the replaced Bundle retire after the state lock is released.
    pub fn set_extras(&self, extras: Option<crate::native_bundle_object::BundleReference>) {
        let extras = extras.unwrap_or_else(crate::native_bundle_object::BundleReference::empty);
        let previous = {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::replace(&mut state.extras, extras)
        };
        drop(previous);
    }
    /// Original final getPosition reads only the superclass field.
    pub fn position(&self) -> i32 { self.position.load(Ordering::SeqCst) }
    /// Writes the original protected mPos field; no bounds check or row fetch is added.
    pub fn set_position_field(&self, value: i32) { self.position.store(value, Ordering::SeqCst); }
    /// Original final moveToPosition: getCount precedes the two range checks, an
    /// unchanged position skips onMove, and a thrown onMove leaves mPos unchanged.
    pub fn move_to(&self, position: i32, count: impl FnOnce() -> Result<i32, CursorFailure>,
        on_move: impl FnOnce(i32, i32) -> Result<bool, CursorFailure>) -> Result<bool, CursorFailure> {
        let count = count()?;
        if position >= count { self.set_position_field(count); return Ok(false); }
        if position < 0 { self.set_position_field(-1); return Ok(false); }
        let old = self.position();
        if position == old { return Ok(true); }
        let moved = on_move(old, position)?;
        self.set_position_field(if moved { position } else { -1 });
        Ok(moved)
    }
    /// Original registerContentObserver on this cursor's ContentObservable.
    pub fn register_observer(&self, observer: Arc<dyn CursorObserver>) -> Result<(), CursorFailure> {
        let _monitor = self.observers_lock.enter();
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        // Original Object identity is the allocation, not Rust's trait vtable metadata.
        if state.observers.iter().any(|value| std::ptr::eq(
            Arc::as_ptr(value) as *const (), Arc::as_ptr(&observer) as *const ())) {
            // Duplicate-registration diagnostic needs the concrete observer's original toString.
            // This is not a fake successful registration or a guessed observer identity string.
            return Err(original(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "duplicate Cursor ContentObserver.toString is not paired"))));
        }
        state.observers.push(observer);
        state.observer_mod_count = state.observer_mod_count.wrapping_add(1);
        Ok(())
    }
    /// Original unregisterContentObserver: a closed cursor has already unregistered all.
    pub fn unregister_observer(&self, observer: &Arc<dyn CursorObserver>) -> Result<(), CursorFailure> {
        let _monitor = self.observers_lock.enter();
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.closed { return Ok(()); }
        if let Some(index) = state.observers.iter().position(|value| std::ptr::eq(
            Arc::as_ptr(value) as *const (), Arc::as_ptr(observer) as *const ())) {
            state.observers.remove(index);
            state.observer_mod_count = state.observer_mod_count.wrapping_add(1);
            Ok(())
        } else {
            Err(original(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "unregistered Cursor ContentObserver.toString is not paired"))))
        }
    }
    /// Original setNotificationUri prefix, preserving partial assignment on registration failure.
    pub fn set_notification_uri(self: &Arc<Self>, resolver: Arc<dyn CursorNotificationResolver>, uri: native_uri_abi::UriReference)
        -> Result<(), CursorFailure> {
        let _monitor = self.self_observer_lock.enter();
        let previous = {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.notify_uris = Some(vec![uri.clone()]);
            state.resolver = Some(resolver.clone());
            state.self_observer.clone()
        };
        if let Some(previous) = previous {
            // Java assigns the new resolver before unregistering the old SelfContentObserver.
            resolver.unregister(&previous)?;
            self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).self_observer_registered = false;
        }
        let observer = resolver.new_self_observer(Arc::new(SelfObserver(Arc::downgrade(self))))?;
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).self_observer = Some(observer.clone());
        resolver.register(&uri, &observer)?;
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).self_observer_registered = true;
        Ok(())
    }
    /// Original protected onChange: same self-observer monitor and live ContentObservable list.
    pub fn on_change(&self, self_change: bool) -> Result<(), CursorFailure> {
        let _self_monitor = self.self_observer_lock.enter();
        {
            let _observers_monitor = self.observers_lock.enter();
            let (limit, expected) = {
                let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                (state.observers.len(), state.observer_mod_count)
            };
            for index in 0..limit {
                let observer = {
                    let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    if state.observer_mod_count != expected {
                        return Err(original(native_throwable_sdk::concurrent_modification_failure()));
                    }
                    state.observers[index].clone()
                };
                if !self_change || observer.deliver_self_notifications() {
                    // dispatchChange(selfChange,null) supplies one null URI to the remote proxy.
                    let user = binder::ThreadState::get_calling_uid() as i32 / 100_000;
                    observer.on_change(self_change, &[None], 0, user)?;
                }
            }
        }
        if self_change {
            let (resolver, uris, observer) = {
                let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                (state.resolver.clone(), state.notify_uris.clone(), state.self_observer.clone())
            };
            if let (Some(resolver), Some(uris), Some(observer)) = (resolver, uris, observer) {
                for uri in uris { resolver.notify(&uri, &observer)?; }
            }
        }
        Ok(())
    }
    /// Original close prefix; failure leaves closed/cleared state and does not close the guard.
    pub fn close(&self) -> Result<(), CursorFailure> {
        self.close_with_deactivation_tail(|| Ok(()))
    }
    /// Original virtual onDeactivateOrClose tail, before AbstractCursor closes its guard.
    /// AbstractWindowedCursor supplies closeWindow here; SQLiteCursor closes its query later.
    pub fn close_with_deactivation_tail(&self, tail: impl FnOnce() -> Result<(), CursorFailure>)
        -> Result<(), CursorFailure> {
        {
            let _monitor = self.observers_lock.enter();
            let removed = {
                let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                state.closed = true;
                state.observer_mod_count = state.observer_mod_count.wrapping_add(1);
                std::mem::take(&mut state.observers)
            };
            // Callback final releases may reenter the cursor; no Rust state mutex is held.
            drop(removed);
        }
        let (resolver, observer) = {
            let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (state.resolver.clone(), state.self_observer.clone())
        };
        if let (Some(resolver), Some(observer)) = (resolver, observer) {
            resolver.unregister(&observer)?;
            self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).self_observer_registered = false;
        }
        // The actual selected SQL cursor has no DataSetObserver consumers; its original
        // notifyInvalidated loop has zero members. No callback is fabricated or skipped.
        tail()?;
        self.close_guard.close();
        Ok(())
    }
    /// Original superclass finalizer. Unregister is outside catch(Exception); warn and
    /// virtual close are inside it. Unknown producer types are not guessed to be Exception.
    pub fn finalize(&self, close: impl FnOnce() -> Result<(), CursorFailure>)
        -> Result<(), CursorFailure> {
        let (resolver, observer, registered) = {
            let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (state.resolver.clone(), state.self_observer.clone(), state.self_observer_registered)
        };
        if registered {
            if let (Some(resolver), Some(observer)) = (resolver, observer) {
                resolver.unregister(&observer)?;
            }
        }
        let result: Result<(), CursorFailure> = (|| {
            warn_close_guard(&self.close_guard)?;
            if !self.is_closed() { close()?; }
            Ok(())
        })();
        match result {
            Err(failure) if failure.is_exception() => Ok(()),
            result => result,
        }
    }
    /// Reads original mClosed, independently of a Window or query allocation's lifetime.
    pub fn is_closed(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).closed
    }
}
