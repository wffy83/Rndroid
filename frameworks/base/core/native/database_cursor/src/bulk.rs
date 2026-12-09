// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original provider-side and client-side bulk adaptors and observer death cleanup.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_database_cursor::abstract_cursor::AbstractCursor;
use crate::native_database_cursor::contract::{Cell, CrossProcessCursor, CursorFailure, CursorNotificationResolver, CursorObserver, CursorWindow};
use crate::native_database_cursor::protocol::{BnBulkCursor, BnContentObserver, Descriptor, IBulkCursor, IContentObserver, WireOwners};
use binder::{Interface, Strong};
use native_binder_death::BinderDeathRecipient;
use native_monitor_client::Monitor;
use std::sync::{Arc, Mutex, Weak};

struct RemoteObserver(Strong<dyn IContentObserver>);
impl CursorObserver for RemoteObserver {
    fn deliver_self_notifications(&self) -> bool { false }
    fn on_change(&self, self_change: bool, uris: &[Option<Vec<u16>>], flags: i32, user: i32)
        -> Result<(), CursorFailure> {
        match self.0.on_change(self_change, Some(uris.to_vec()), flags, user) {
            Err(error) => {
                let error = CursorFailure::status(error);
                if error.is_remote() { Ok(()) } else { Err(error) }
            },
            Ok(()) => Ok(()),
        }
    }
}
struct ProviderState {
    cursor: Option<Arc<dyn CrossProcessCursor>>,
    observer: Option<Arc<dyn CursorObserver>>,
    filled: Option<Arc<dyn CursorWindow>>,
}
/// Original CursorToBulkCursorAdaptor. The original mLock is reentrant; no Rust
/// state mutex is held while invoking the cursor, observer, unlink or close callbacks.
pub struct ProviderAdaptor {
    monitor: Monitor,
    state: Mutex<ProviderState>,
    observer: Strong<dyn IContentObserver>,
    recipient: BinderDeathRecipient,
    // The external death registration, not a resident inward reference, roots this adaptor.
    // Clear only after actual unlink or after obituary completion; not a weak escape substitute.
    death_root: Arc<Mutex<Option<Arc<ProviderAdaptor>>>>,
    name: Vec<u16>,
    readers: WireOwners,
    binder: Mutex<Option<binder::Weak<dyn IBulkCursor>>>,
}
impl Interface for ProviderAdaptor {}
impl ProviderAdaptor {
    /// Creates the original observer proxy, links its death, then registers on the same cursor.
    pub fn new(cursor: Arc<dyn CrossProcessCursor>, observer: Strong<dyn IContentObserver>,
        name: Vec<u16>, readers: WireOwners) -> Result<Arc<Self>, CursorFailure> {
        let death_root: Arc<Mutex<Option<Arc<Self>>>> = Arc::new(Mutex::new(None));
        let root = death_root.clone();
        let recipient = BinderDeathRecipient::new_fallible(move |_| {
            let owner = root.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            let result = owner.as_ref().map_or(Ok(()), |owner| owner.close_locked());
            // The actual obituary has completed its callback even if cursor close throws.
            // Its registration no longer roots the partial-state adaptor after this return.
            let retired = root.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
            drop(retired);
            result.map_err(|failure| failure.original)
        });
        let owner = Arc::new(Self { monitor: Monitor::new(),
            state: Mutex::new(ProviderState { cursor: Some(cursor.clone()), observer: None, filled: None }),
            observer, recipient, death_root, name, readers, binder: Mutex::new(None) });
        let _monitor = owner.monitor.enter();
        let remote = owner.observer.as_binder();
        if remote.is_remote() {
            // Root BEFORE link: a death callback is allowed before linkToDeath returns.
            *owner.death_root.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(owner.clone());
        }
        match owner.recipient.link(&remote) {
            Ok(()) => {},
            // ContentObserverProxy's constructor catches RemoteException ONLY.
            Err(error) => {
                let retired = owner.death_root.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
                drop(retired);
                if !error.is_remote_failure() {
                    return Err(CursorFailure::status(error.original_link_exception_status()));
                }
            },
        }
        let proxy: Arc<dyn CursorObserver> = Arc::new(RemoteObserver(owner.observer.clone()));
        owner.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).observer = Some(proxy.clone());
        cursor.register_observer(proxy)?;
        drop(_monitor);
        Ok(owner)
    }
    fn cursor(&self) -> Result<Arc<dyn CrossProcessCursor>, CursorFailure> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).cursor.clone()
            .ok_or_else(crate::native_database_cursor::failure::stale)
    }
    fn close_filled(&self) {
        let window = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).filled.clone();
        if let Some(window) = window {
            window.release_reference();
            let retired = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).filled.take();
            drop(retired);
        }
    }
    fn close_locked(&self) -> Result<(), CursorFailure> {
        let _monitor = self.monitor.enter();
        let cursor = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).cursor.clone();
        if let Some(cursor) = cursor {
            let observer = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).observer.clone();
            if let Some(observer) = observer {
                cursor.unregister_observer(&observer)?;
                let unlinked = self.recipient.unlink_registration(&self.observer.as_binder())
                    .map_err(|error| CursorFailure::status(error.unlink_exception_status()))?;
                if unlinked.registration_cleared() {
                    let retired = self.death_root.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
                    drop(retired);
                }
                let retired = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).observer.take();
                drop(retired);
            }
            cursor.close()?;
            let retired = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).cursor.take();
            drop(retired);
        }
        self.close_filled();
        Ok(())
    }
    /// Original explicit adaptor close used by ContentProviderNative's construction finally.
    pub fn close_cursor(&self) -> Result<(), CursorFailure> { self.close_locked() }
    /// Original columnNames→wantsAll→getCount→getWindow, under the same mLock.
    pub fn descriptor(self: &Arc<Self>) -> Result<Descriptor, CursorFailure> {
        let _monitor = self.monitor.enter();
        let cursor = self.cursor()?;
        let binder = {
            let mut slot = self.binder.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(binder) = slot.as_ref().and_then(|value| value.upgrade().ok()) { binder }
            else {
                let binder = BnBulkCursor::new_binder(ProviderReceiver(self.clone()), binder::BinderFeatures::default());
                *slot = Some(Strong::downgrade(&binder));
                binder
            }
        };
        let columns = cursor.columns()?;
        let wants_all_on_move = cursor.wants_all_on_move();
        let count = cursor.count()?;
        let window = cursor.window()?;
        if let Some(window) = &window { window.acquire_reference()?; }
        Ok(Descriptor { cursor: Some(binder), columns: Some(columns), wants_all_on_move, count, window })
    }
    fn get_window(&self, position: i32) -> Result<Option<Arc<dyn CursorWindow>>, CursorFailure> {
        let _monitor = self.monitor.enter();
        let cursor = self.cursor()?;
        if !cursor.move_to(position)? { self.close_filled(); return Ok(None); }
        let window = if let Some(window) = cursor.window()? { self.close_filled(); window } else {
            let filled = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).filled.clone();
            let window = if let Some(window) = filled {
                if position < window.start_position()
                    || position >= window.start_position().wrapping_add(window.row_count()?) {
                    window.clear()?;
                }
                window
            } else {
                let window = (self.readers.new_window)(&self.name)?;
                self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).filled = Some(window.clone());
                window
            };
            crate::native_database_cursor::fill::fill(cursor.as_ref(), position, window.as_ref())?;
            window
        };
        window.acquire_reference()?;
        Ok(Some(window))
    }
}
struct ProviderReceiver(Arc<ProviderAdaptor>);
impl Interface for ProviderReceiver {}
impl IBulkCursor for ProviderReceiver {
    fn wire_owners(&self) -> Option<WireOwners> { Some(self.0.readers) }
    fn get_window(&self, position: i32, _: WireOwners) -> Result<Option<Arc<dyn CursorWindow>>, CursorFailure> {
        self.0.get_window(position)
    }
    fn on_move(&self, position: i32, _: WireOwners) -> Result<(), CursorFailure> {
        let _monitor = self.0.monitor.enter();
        let cursor = self.0.cursor()?;
        cursor.on_move(cursor.position(), position)?;
        Ok(())
    }
    fn close(&self, _: WireOwners) -> Result<(), CursorFailure> { self.0.close_locked() }
}

struct ClientState {
    bulk: Option<Strong<dyn IBulkCursor>>,
    columns: Option<Vec<Option<Vec<u16>>>>,
    wants_all: bool,
    count: i32,
    window: Option<Arc<dyn CursorWindow>>,
}
/// Original BulkCursorToCursorAdaptor with its own AbstractCursor superclass object.
/// Window replacement closes the previous peer; no row data or provider cache is copied here.
pub struct ClientAdaptor {
    superclass: Arc<AbstractCursor>,
    state: Mutex<ClientState>,
    observer: Strong<dyn IContentObserver>,
    readers: WireOwners,
}
struct ClientObserver(Weak<ClientAdaptor>);
impl Interface for ClientObserver {}
impl IContentObserver for ClientObserver {
    fn on_change(&self, _: bool, uris: Option<Vec<Option<Vec<u16>>>>, _: i32, _: i32) -> binder::Result<()> {
        // Transport.dispatchChange takes Arrays.asList before SelfContentObserver ignores URIs.
        if uris.is_none() {
            return Err(native_binder_failure_sdk::callback_failure_to_status(native_throwable_sdk::null_pointer_failure()));
        }
        if let Some(cursor) = self.0.upgrade() {
            cursor.superclass.on_change(false).map_err(|error|
                native_binder_failure_sdk::callback_failure_to_status(error.original))?;
        }
        Ok(())
    }
}
impl ClientAdaptor {
    /// Original allocation precedes Provider.query, including its null-Handler observer bridge.
    pub fn new(readers: WireOwners) -> Result<Arc<Self>, CursorFailure> {
        let superclass = AbstractCursor::new()?;
        Ok(Arc::new_cyclic(|weak| Self { superclass,
            state: Mutex::new(ClientState { bulk: None, columns: None, wants_all: false,
                count: 0, window: None }),
            observer: BnContentObserver::new_binder(ClientObserver(weak.clone()), binder::BinderFeatures::default()), readers }))
    }
    /// Same observer identity supplied once to the provider-side adaptor.
    pub fn observer(&self) -> Strong<dyn IContentObserver> { self.observer.clone() }
    /// Original initialize assigns descriptor fields before installing a supplied window.
    pub fn initialize(&self, descriptor: Descriptor) {
        {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.bulk = descriptor.cursor;
            state.columns = descriptor.columns;
            state.wants_all = descriptor.wants_all_on_move;
            state.count = descriptor.count;
        }
        if descriptor.window.is_some() { self.set_window(descriptor.window); }
    }
    fn bulk(&self) -> Result<Strong<dyn IBulkCursor>, CursorFailure> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).bulk.clone()
            .ok_or_else(crate::native_database_cursor::failure::stale)
    }
    fn set_window(&self, window: Option<Arc<dyn CursorWindow>>) {
        let old = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).window.clone();
        // Same original CursorWindow object; separately emitted vtables are not identity.
        if old.as_ref().zip(window.as_ref()).map_or(false, |(a, b)| std::ptr::eq(
            Arc::as_ptr(a) as *const (), Arc::as_ptr(b) as *const ())) { return; }
        if let Some(old) = old { old.release_reference(); }
        let retired = {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::replace(&mut state.window, window)
        };
        drop(retired);
    }
    fn checked_window(&self) -> Result<(i32, Arc<dyn CursorWindow>), CursorFailure> {
        let position = self.position();
        let count = self.count()?;
        if position == -1 || position == count { return Err(crate::native_database_cursor::failure::index(position, count)); }
        let window = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).window.clone();
        window.map(|window| (position, window)).ok_or_else(crate::native_database_cursor::failure::closed_window)
    }
}
impl CrossProcessCursor for ClientAdaptor {
    fn count(&self) -> Result<i32, CursorFailure> {
        self.bulk()?;
        Ok(self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).count)
    }
    fn position(&self) -> i32 { self.superclass.position() }
    fn move_to(&self, position: i32) -> Result<bool, CursorFailure> {
        self.superclass.move_to(position, || self.count(), |old, new| self.on_move(old, new))
    }
    fn columns(&self) -> Result<Vec<Option<Vec<u16>>>, CursorFailure> {
        self.bulk()?;
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).columns.clone()
            .ok_or_else(|| CursorFailure::original(native_throwable_sdk::null_pointer_failure()))
    }
    fn column_index(&self, name: &[u16]) -> Result<i32, CursorFailure> {
        crate::native_database_cursor::abstract_cursor::column_index(&self.columns()?, name)
    }
    fn long(&self, column: i32) -> Result<i64, CursorFailure> {
        let (row, window) = self.checked_window()?;
        window.long(row, column)
    }
    fn string(&self, column: i32) -> Result<Option<Vec<u16>>, CursorFailure> {
        let (row, window) = self.checked_window()?;
        window.string(row, column)
    }
    fn double(&self, column: i32) -> Result<f64, CursorFailure> {
        let (row, window) = self.checked_window()?;
        window.double(row, column)
    }
    fn cell(&self, column: i32) -> Result<Cell, CursorFailure> {
        let (row, window) = self.checked_window()?;
        window.cell(row, column)
    }
    fn field_type(&self, column: i32) -> Result<i32, CursorFailure> {
        let (row, window) = self.checked_window()?;
        window.field_type(row, column)
    }
    fn blob(&self, column: i32) -> Result<Option<Vec<u8>>, CursorFailure> {
        let (row, window) = self.checked_window()?;
        window.blob(row, column)
    }
    fn window(&self) -> Result<Option<Arc<dyn CursorWindow>>, CursorFailure> {
        Ok(self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).window.clone())
    }
    fn wants_all_on_move(&self) -> bool { false }
    fn on_move(&self, _old_position: i32, position: i32) -> Result<bool, CursorFailure> {
        let bulk = self.bulk()?;
        let (window, wants_all) = {
            let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (state.window.clone(), state.wants_all)
        };
        let needs = match window.as_ref() {
            None => true,
            Some(window) => position < window.start_position()
                || position >= window.start_position().wrapping_add(window.row_count()?),
        };
        let result = if needs { bulk.get_window(position, self.readers).map(|window| self.set_window(window)) }
            else if wants_all { bulk.on_move(position, self.readers) } else { Ok(()) };
        if let Err(error) = result {
            if !error.is_remote() { return Err(error); }
            crate::native_log_output::error_nullable(crate::native_log_output::MAIN,
                Some(&"BulkCursor".to_utf16_vec()),
                Some(&"Unable to get window because the remote process is dead".to_utf16_vec()))
                .map_err(CursorFailure::original)?;
            return Ok(false);
        }
        Ok(self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).window.is_some())
    }
    fn close(&self) -> Result<(), CursorFailure> {
        self.superclass.close_with_deactivation_tail(|| { self.set_window(None); Ok(()) })?;
        let bulk = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).bulk.clone();
        if let Some(bulk) = bulk {
            let close = bulk.close(self.readers);
            let result = match close {
                Err(error) if error.is_remote() => crate::native_log_output::warning_nullable(crate::native_log_output::MAIN,
                    Some(&"BulkCursor".to_utf16_vec()),
                    Some(&"Remote process exception when closing".to_utf16_vec()))
                    .map(|_| ()).map_err(CursorFailure::original),
                result => result,
            };
            // Original finally executes even if close or the warning output fails.
            let retired = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).bulk.take();
            drop(retired);
            result?;
        }
        Ok(())
    }
    fn register_observer(&self, observer: Arc<dyn CursorObserver>) -> Result<(), CursorFailure> {
        self.superclass.register_observer(observer)
    }
    fn unregister_observer(&self, observer: &Arc<dyn CursorObserver>) -> Result<(), CursorFailure> {
        self.superclass.unregister_observer(observer)
    }
    fn set_notification_uri(&self, resolver: Arc<dyn CursorNotificationResolver>, uri: native_uri_abi::UriReference)
        -> Result<(), CursorFailure> {
        self.superclass.set_notification_uri(resolver, uri)
    }
}
impl Drop for ClientAdaptor {
    fn drop(&mut self) {
        crate::native_database_cursor::abstract_cursor::report_finalizer_failure(self.superclass.finalize(|| self.close()));
    }
}
