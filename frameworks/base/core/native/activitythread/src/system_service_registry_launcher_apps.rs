// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original LauncherApps mCallbacks/mAppsChangedListener and same-Looper async
//! CallbackMessageHandler. This child accesses its declaring manager's fields.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{NativeContextLauncherApps, NativeApplicationContext};
use binder::{BinderFeatures, Interface, Strong, WpIBinder};
use native_application_abi::{Reference, SourceBinding};
use native_context_sdk::{LauncherCallbackLoan, LauncherPackageEventLoan, LauncherText};
use native_handler_runtime::{CallbackFailure, Handler, HandlerError, MessageOptions,
    MessageQueue, TypedEventDispatcher};
use native_launcher_apps_aidl::aidl::com::android::server::pm::nativelauncherapps::{
    INativeAppsChangedListener::{BnNativeAppsChangedListener, INativeAppsChangedListener},
    NativePackageEvent::NativePackageEvent};
use native_monitor_client::Monitor;
use std::{ffi::c_void, mem::MaybeUninit, sync::{atomic::{AtomicI32, Ordering}, Arc, Mutex, MutexGuard, Weak}};

#[path = "launcher_activity_info.rs"]
pub(in super::super) mod activity_info;
#[path = "system_service_registry_launcher_apps_read.rs"]
mod read;
#[path = "system_service_registry_installer_callback.rs"]
mod installer_callback;

struct CallbackRecord {
    callback: LauncherCallbackLoan,
    handler: Handler,
    // This resident Frame field drops the foreign callback BEFORE independent
    // code release returns. The inward callback/root issuer holds no APP root.
    source: SourceBinding,
}
struct RootedRecord {
    record: Arc<CallbackRecord>,
    owner: native_application_abi::SharedReference,
    code: SourceBinding,
}
impl CallbackRecord {
    fn root(self: &Arc<Self>) -> Result<Arc<RootedRecord>, CallbackFailure> {
        let mut owner = MaybeUninit::uninit();
        let failure = unsafe { (self.callback.root)(self.callback.object.as_ptr(), owner.as_mut_ptr()) };
        if !failure.is_null() {
            return Err(unsafe { CallbackFailure::from_owned_handle(failure) });
        }
        Ok(Arc::new(RootedRecord { record: self.clone(), owner: unsafe { native_application_abi::SharedReference::from_owned(owner.assume_init()) },
            code: self.source.clone() }))
    }
}
// Native Binder publication is the external JavaBBinder/GlobalRef root. The
// cached original logical Stub holds only Weak/Wp roots, avoiding a permanent
// Context -> callbacks -> enclosing APP -> Context cycle after GC removal.
struct Published { callbacks: Mutex<Vec<Arc<RootedRecord>>> }
pub(super) struct LauncherCallbacks {
    monitor: Monitor,
    callbacks: Mutex<Vec<Arc<CallbackRecord>>>,
    mod_count: AtomicI32,
    native_binder: Mutex<Option<WpIBinder>>,
    published: Mutex<Weak<Published>>,
}
impl LauncherCallbacks {
    pub(super) fn new() -> Arc<Self> {
        Arc::new(Self { monitor: Monitor::new(), callbacks: Mutex::new(Vec::new()), mod_count: AtomicI32::new(0),
            native_binder: Mutex::new(None), published: Mutex::new(Weak::new()) })
    }
    fn binder(self: &Arc<Self>, context: &NativeApplicationContext)
        -> Result<Strong<dyn INativeAppsChangedListener>, CallbackFailure> {
        if let Some(binder) = lock(&self.native_binder).as_ref().and_then(WpIBinder::promote) {
            return binder.into_interface::<dyn INativeAppsChangedListener>()
                .map_err(|status| native_binder_failure_sdk::status_to_callback_failure(status.into()));
        }
        let records = lock(&self.callbacks).clone();
        let mut roots = Vec::with_capacity(records.len());
        for record in records { roots.push(record.root()?); }
        let published = Arc::new(Published { callbacks: Mutex::new(roots) });
        let listener = BnNativeAppsChangedListener::new_binder(AppsChangedListener {
            fields: self.clone(), published: published.clone(), _context: context.clone(),
        }, BinderFeatures::default());
        *lock(&self.native_binder) = Some(listener.as_binder().downgrade());
        *lock(&self.published) = Arc::downgrade(&published);
        Ok(listener)
    }
    fn add_published_root(&self, record: &Arc<CallbackRecord>) -> Result<(), CallbackFailure> {
        let published = { lock(&self.published).upgrade() };
        if let Some(published) = published {
            let root = record.root()?;
            lock(&published.callbacks).push(root);
        }
        Ok(())
    }
    fn remove_published_root(&self, identity: *const c_void) {
        let published = { lock(&self.published).upgrade() };
        let retired = published.and_then(|published| {
            let mut roots = lock(&published.callbacks);
            roots.iter().position(|root| root.record.callback.object.as_ptr() == identity)
                .map(|index| roots.remove(index))
        });
        drop(retired);
    }
}
impl NativeContextLauncherApps {
    pub(crate) fn register_original_callback(&self, callback: Option<LauncherCallbackLoan>,
        queue: Option<MessageQueue>, source: &SourceBinding) -> Result<(), CallbackFailure> {
        let fields = &self._fields.callbacks;
        let _monitor = fields.monitor.enter();
        let Some(callback) = callback else { return Ok(()); };
        if lock(&fields.callbacks).iter().any(|record| record.callback.object.as_ptr() == callback.object.as_ptr()) {
            return Ok(());
        }
        let first = lock(&fields.callbacks).is_empty();
        // Original addCallbackLocked removes any identical callback before
        // constructing Handler(default if null), then async Handler(same Looper).
        let handler = match queue {
            Some(queue) => queue.create_handler(true, false),
            None => Handler::new_current()?.create_handler(true, false),
        };
        let record = Arc::new(CallbackRecord { callback, handler, source: source.clone() });
        lock(&fields.callbacks).push(record.clone());
        fields.mod_count.fetch_add(1, Ordering::Relaxed);
        fields.add_published_root(&record)?;
        if first {
            let client = self._fields._client.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let package = self._context.package_name();
            let listener = fields.binder(&self._context)?;
            client.add_apps_changed_listener_original(&package, &listener)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)
                .map_err(native_binder_death::remote_exception::rethrow_callback_failure_from_system_server)?;
        }
        Ok(())
    }
    pub(crate) fn unregister_original_callback(&self, callback: Option<&LauncherCallbackLoan>)
        -> Result<(), CallbackFailure> {
        let fields = &self._fields.callbacks;
        let _monitor = fields.monitor.enter();
        let callback = callback.ok_or_else(|| native_throwable_sdk::illegal_argument_message(
            Some(&"Callback cannot be null".to_utf16_vec())))?;
        let retired = {
            let mut callbacks = lock(&fields.callbacks);
            callbacks.iter().position(|record| record.callback.object.as_ptr() == callback.object.as_ptr())
                .map(|index| callbacks.remove(index))
        };
        if retired.is_some() { fields.mod_count.fetch_add(1, Ordering::Relaxed); }
        fields.remove_published_root(callback.object.as_ptr());
        drop(retired);
        if lock(&fields.callbacks).is_empty() {
            let client = self._fields._client.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let listener = fields.binder(&self._context)?;
            client.remove_apps_changed_listener_original(&listener)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)
                .map_err(native_binder_death::remote_exception::rethrow_callback_failure_from_system_server)?;
        }
        Ok(())
    }
}
struct AppsChangedListener {
    fields: Arc<LauncherCallbacks>,
    published: Arc<Published>,
    _context: NativeApplicationContext,
}
// The same decoded ShortcutInfo list is shared by every CallbackInfo posted
// for one onShortcutChanged delivery. Per-Handler dispatch must not reconstruct
// minimum DTOs or allocate another set of ShortcutInfo objects for each client.
struct CallbackInfo {
    event: NativePackageEvent,
    shortcuts: Vec<native_application_abi::SharedReference>,
}
impl CallbackInfo {
    fn from_event(mut event: NativePackageEvent) -> Self {
        let shortcuts = std::mem::take(&mut event.shortcuts).into_iter()
            .map(crate::native_shortcut_info::received::ReceivedShortcutInfo::from_parcel)
            .map(|shortcut| unsafe { native_application_abi::SharedReference::from_owned(
                crate::native_shortcut_info::received::reference(shortcut),
            ) }).collect();
        Self { event, shortcuts }
    }
}
impl Interface for AppsChangedListener {}
impl INativeAppsChangedListener for AppsChangedListener {
    fn r#onPackageEvent(&self, event: &NativePackageEvent) -> binder::Result<()> {
        // Original onShortcutChanged takes shortcuts.getList() before entering
        // LauncherApps.this; the received same objects then survive all posts.
        let event = Arc::new(CallbackInfo::from_event(event.clone()));
        let _monitor = self.fields.monitor.enter();
        // Original synchronized callback list traversal. Handler posts are
        // asynchronous on each recorded original queue, never direct callbacks.
        let expected = self.fields.mod_count.load(Ordering::Relaxed);
        let mut cursor = 0;
        // Same ArrayList iterator: hasNext uses current size; next checks the
        // original modCount before reading the live element, not a snapshot.
        while cursor != lock(&self.fields.callbacks).len() {
            if expected != self.fields.mod_count.load(Ordering::Relaxed) {
                return Err(native_binder_failure_sdk::callback_failure_to_status(
                    native_throwable_sdk::concurrent_modification_failure()));
            }
            let record = lock(&self.fields.callbacks)[cursor].clone();
            cursor += 1;
            let published_root = { lock(&self.published.callbacks).iter()
                .find(|root| Arc::ptr_eq(&root.record, &record)).cloned() };
            let root = published_root.map(Ok).unwrap_or_else(|| record.root())
                .map_err(native_binder_failure_sdk::callback_failure_to_status)?;
            let source = rooted_reference(root.clone());
            let dispatcher = Arc::new(CallbackMessageHandler { root });
            let message = record.handler.typed(dispatcher);
            // This is original Message.obj/CallbackInfo, not a typed task whose
            // sole argument may retire as soon as handleMessage returns. Keep
            // the SAME event allocation through Looper cleanup/recycling;
            // source/dispatcher roots separately protect callback/code release.
            match message.send_message_with_source(event.clone(),
                MessageOptions { what: event.event.kind, ..Default::default() }, &source) {
                Ok(()) | Err(HandlerError::QueueClosed) => (),
                Err(HandlerError::CallbackFailed(original)) => {
                    return Err(native_binder_failure_sdk::callback_failure_to_status(original));
                }
                Err(original) => return Err(native_binder_failure_sdk::callback_failure_to_status(
                    CallbackFailure::new(original))),
            }
        }
        Ok(())
    }
}
struct CallbackMessageHandler { root: Arc<RootedRecord> }
impl TypedEventDispatcher<Arc<CallbackInfo>> for CallbackMessageHandler {
    fn dispatch(&self, event: Arc<CallbackInfo>) {
        if let Err(original) = self.try_dispatch(event) { std::panic::panic_any(original); }
    }
    fn try_dispatch(&self, event: Arc<CallbackInfo>) -> Result<(), CallbackFailure> {
        invoke(&self.root, &event)
    }
}
fn invoke(root: &RootedRecord, info: &CallbackInfo) -> Result<(), CallbackFailure> {
    let event = &info.event;
    let package = event.packageName.as_ref().map(|name| name.to_utf16_vec());
    let names = event.packageNames.iter().map(|name| name.to_utf16_vec()).collect::<Vec<_>>();
    let name_loans = names.iter().map(|name| text(Some(name))).collect::<Vec<_>>();
    let loan = LauncherPackageEventLoan { kind: event.kind, user_id: event.userId,
        package_name: text(package.as_deref()), package_names: name_loans.as_ptr(),
        package_names_length: name_loans.len(), replacing: event.replacing,
        shortcuts: info.shortcuts.as_ptr().cast(), shortcuts_length: info.shortcuts.len(), loading_progress: event.loadingProgress };
    let original = unsafe { (root.record.callback.event)(root.record.callback.object.as_ptr(), &loan) };
    if original.is_null() { Ok(()) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(original) }) }
}
fn text(units: Option<&[u16]>) -> LauncherText {
    LauncherText { units: units.map_or(std::ptr::null(), <[u16]>::as_ptr),
        length: units.map_or(0, <[u16]>::len), present: units.is_some() }
}
fn rooted_reference(root: Arc<RootedRecord>) -> Reference {
    // API: M:android.content.pm.LauncherApps#registerCallback(android.content.pm.LauncherApps.Callback,android.os.Handler)
    unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<RootedRecord>()); }
    // API: M:android.content.pm.LauncherApps#registerCallback(android.content.pm.LauncherApps.Callback,android.os.Handler)
    unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<RootedRecord>())); }
    unsafe { Reference::from_raw_parts(Arc::into_raw(root).cast(), retain, release) }
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
