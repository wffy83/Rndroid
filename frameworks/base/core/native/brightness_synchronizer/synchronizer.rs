// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/display/BrightnessSynchronizer.java
// Copyright (C) 2019 The Android Open Source Project

//! Original main-Looper BrightnessSynchronizer. DMS and Settings remain the authorities;
//! this original object only synchronizes their two representations and confirmations.
#[cfg(native_framework_libcore)]
use crate::native_floating_decimal as native_float_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_context_impl::{NativeApplicationContext, NativeContextDisplayManager};
use crate::native_content_runtime::{ContentObserverChange, ContentUri, NativeContentObserverTransport,
    allocate_content_observer_id};
use crate::native_content_settings_client::{NativeDisplaySettingsClient, NativeSettingsIntClient};
use crate::native_display_manager_client::DisplayListener;
use crate::native_display_manager_global::GlobalReference;
use native_handler_runtime::{CallbackFailure, Handler, HandlerExecutor, Looper};
use std::sync::{Arc, Weak, Mutex, atomic::{AtomicI32, Ordering}};
const TAG: &str = "BrightnessSynchronizer";
const NAME: &str = "screen_brightness";
const URI: &str = "content://settings/system/screen_brightness";
static NEXT_UPDATE: AtomicI32 = AtomicI32::new(1);
fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
fn diagnostic(original: String) -> CallbackFailure { CallbackFailure::from_boxed(original.into()) }
fn float_text(value: f32) -> String { native_float_client::to_string(value) }
fn label(kind: i32, value: f32) -> String {
    match kind { 1 => format!("{}(i)", value as i32), 2 => format!("{}(f)", float_text(value)),
        _ => String::new() }
}
struct Update { id: i32, kind: i32, brightness: f32, time: i64, state: i32, updated: i32, confirmed: i32 }
impl Update {
    fn new(kind: i32, brightness: f32) -> Arc<Mutex<Self>> {
        Arc::new(Mutex::new(Self { id: NEXT_UPDATE.fetch_add(1, Ordering::Relaxed), kind,
            brightness, time: 0, state: 1, updated: 0, confirmed: 0 }))
    }
    fn integer(&self) -> i32 { if self.kind == 1 { self.brightness as i32 }
        else { super::native_brightness_float_to_int(self.brightness) } }
    fn fractional(&self) -> f32 { if self.kind == 2 { self.brightness }
        else { super::native_brightness_int_to_float(self.brightness as i32) } }
    fn text(&self) -> String {
        format!("{{[{}] {}, mUpdatedTypes={}, mConfirmedTypes={}, mTimeUpdated={}}}",
            self.id, label(self.kind, self.brightness), self.updated, self.confirmed, self.time)
    }
}
struct State {
    manager: Option<NativeContextDisplayManager>, global: Option<GlobalReference>, observing: bool,
    latest_int: i32, latest_float: f32, current: Option<Arc<Mutex<Update>>>,
    pending: Option<Arc<Mutex<Update>>>, observer: Option<Arc<NativeContentObserverTransport>>,
}
struct Inner {
    weak: Weak<Self>, context: NativeApplicationContext, settings: NativeDisplaySettingsClient,
    default_resource: u32, handler: Handler,
    listener: Arc<Listener>, state: Mutex<State>,
}
struct Dispatch(Weak<Inner>);
impl crate::native_handler_runtime_owner::RustMessageDispatcher for Dispatch {
    fn class_name(&self) -> &'static str {
        "com.android.internal.display.BrightnessSynchronizer$BrightnessSynchronizerHandler"
    }
    unsafe fn handle_message(&self, message: *const std::ffi::c_void)
        -> Result<(), crate::native_handler_runtime_owner::CallbackFailure> {
        if crate::native_message::native_message_scalars(message).what != 1 { return Ok(()); }
        self.0.upgrade().expect("same escaped Handler source or DMS process root")
            .run_update().map_err(|original|
                crate::native_handler_runtime_owner::CallbackFailure::from_owned_runtime_handle(original.into_owned_handle()))
    }
}
struct Listener(Weak<Inner>);
impl DisplayListener for Listener {
    fn on_display_added(&self, _id: i32) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_display_removed(&self, _id: i32) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_display_changed(&self, _id: i32) -> Result<(), CallbackFailure> {
        let owner = self.0.upgrade().expect("DMS LocalService retains its synchronizer");
        let value = owner.global()?.get_brightness(0)?;
        lock(&owner.state).latest_float = value;
        owner.changed(2, value)
    }
}
/// Same original DMS-owned object and main-Looper state machine, not a service or cache.
pub struct BrightnessSynchronizer { inner: Arc<Inner> }
impl BrightnessSynchronizer {
    /// Constructor only. The resource argument is the caller's generated Framework ID,
    /// read through this same Context only if both actual brightness values are invalid.
    pub fn new(context: NativeApplicationContext, settings: NativeDisplaySettingsClient,
        default_resource: u32) -> Result<Self, CallbackFailure> {
        let queue = Looper::main_queue().ok_or_else(|| native_throwable_sdk::null_pointer_message(
            Some(&"Looper must not be null".to_utf16_vec())))?;
        Ok(Self { inner: Arc::new_cyclic(|weak| Inner { weak: weak.clone(), context, settings,
            default_resource, handler: unsafe { Handler::from_owned_native_handle(
                crate::native_handler_runtime_owner::new_rust_message_handler_on_owned_queue(
                    queue.into_owned_native_handle(), false, Arc::new(Dispatch(weak.clone())))) },
            listener: Arc::new(Listener(weak.clone())),
            state: Mutex::new(State { manager: None, global: None, observing: false,
                latest_int: 0, latest_float: 0.0, current: None, pending: None, observer: None }) }) })
    }
    /// Original startSynchronizing. Partial field/registration effects survive a later throw.
    pub fn start_synchronizing(&self) -> Result<(), CallbackFailure> { self.inner.start() }
}
impl Inner {
    fn log(&self, message: &str) { crate::native_log_output::info(crate::native_log_output::SYSTEM, TAG, message); }
    fn global(&self) -> Result<GlobalReference, CallbackFailure> {
        lock(&self.state).global.clone().ok_or_else(|| native_throwable_sdk::null_pointer_message(
            Some(&"DisplayManager.mGlobal is null".to_utf16_vec())))
    }
    fn integer(&self) -> Result<i32, CallbackFailure> {
        let resolver = self.context.content_resolver().map_err(diagnostic)?;
        NativeSettingsIntClient::from_resolver(resolver).system_for_user(NAME, -1, -2)
    }
    fn post(self: &Arc<Self>, when: i64) -> Result<(), CallbackFailure> {
        // The resident inward Handler never roots its enclosing object. Only this same-ID
        // escaping target owns its original source through queue dispatch/recycle/failure.
        let target = unsafe { crate::native_handler_runtime_owner::handler_with_source_lease(
            self.handler.clone().into_owned_native_handle(),
            native_application_abi::SourceLease::Rust(self.clone())) };
        let _ = unsafe { crate::native_handler_post_sdk_owner::send_empty_message_at_time(target, 1, when as u64) }?;
        Ok(()) // Original Handler Boolean is deliberately ignored.
    }
    fn start(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        if lock(&self.state).manager.is_none() {
            let manager = self.context.display_manager().map_err(crate::native_display_manager_global::creation_failure)?;
            let global = manager.retained_global();
            let mut state = lock(&self.state); state.manager = Some(manager); state.global = global;
        }
        if lock(&self.state).observing {
            crate::native_log_wtf::wtf_message(crate::native_log_output::SYSTEM, TAG,
                "Brightness sync observer requesting synchronization a second time.")
                .map_err(crate::native_log_wtf::LogPrintFailure::into_callback_failure)?;
            return Ok(());
        }
        let fractional = self.global()?.get_brightness(0)?;
        lock(&self.state).latest_float = fractional;
        let integer = self.integer()?;
        lock(&self.state).latest_int = integer;
        self.log(&format!("Initial brightness readings: {integer}(int), {}(float)", float_text(fractional)));
        if !fractional.is_nan() { lock(&self.state).pending = Some(Update::new(2, fractional)); }
        else if integer != -1 { lock(&self.state).pending = Some(Update::new(1, integer as f32)); }
        else {
            let value = self.context.context_float(self.default_resource)
                .map_err(|original| original.into_callback_failure())?;
            lock(&self.state).pending = Some(Update::new(2, value));
            self.log(&format!("Setting initial brightness to default value of: {}", float_text(value)));
        }
        let resolver = self.context.content_resolver().map_err(diagnostic)?;
        let service = crate::native_content_adapter::framework_content_service()
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        let weak = self.weak.clone();
        let factory = Arc::new(move || {
            let owner = weak.upgrade().expect("DMS process root retains its synchronizer");
            Ok(Arc::new(move |change| owner.content_changed(change))
                as Arc<crate::native_content_runtime::FallibleContentObserverCallback>)
        });
        let observer = NativeContentObserverTransport::new_fallible_handler_rooted(
            allocate_content_observer_id(), HandlerExecutor::new(&self.handler), factory)
            .map_err(|original| original.into_callback_failure())?;
        lock(&self.state).observer = Some(observer.clone());
        let uri = ContentUri::parse(URI).map_err(|original| original.into_callback_failure())?;
        let sdk = self.context.application_target_sdk().map_err(diagnostic)?;
        let _ = resolver.register_retained_content_observer(&service, &uri, false, observer, -1, sdk)
            .map_err(|original| original.into_callback_failure())?;
        self.global()?.register_display_listener(self.listener.clone(), Some(&self.handler), 8)?;
        lock(&self.state).observing = true;
        self.post(native_handler_runtime::uptime_millis() as i64)
    }
    fn content_changed(self: &Arc<Self>, change: ContentObserverChange) -> Result<(), CallbackFailure> {
        if change.self_change { return Ok(()); }
        let uri = ContentUri::parse(URI).map_err(|original| original.into_callback_failure())?;
        for changed in change.uris { if changed == uri {
            let value = self.integer()?;
            lock(&self.state).latest_int = value;
            self.changed(1, value as f32)?;
        } }
        Ok(())
    }
    fn changed(self: &Arc<Self>, kind: i32, brightness: f32) -> Result<(), CallbackFailure> {
        let current = lock(&self.state).current.clone();
        let mut swallowed = false;
        if let Some(current) = &current {
            let text = { let mut update = lock(current);
                if update.updated & kind == kind && update.confirmed & kind == 0
                    && ((kind == 2 && super::native_brightness_float_equals(update.fractional(), brightness))
                        || (kind == 1 && update.integer() == brightness as i32)) {
                    update.confirmed |= kind; swallowed = true; Some(update.text())
                } else { None } };
            if let Some(text) = text { self.log(&format!("Swallowing update of {} by update: {text}", label(kind, brightness))); }
        }
        let previous = if swallowed { None }
            else { lock(&self.state).pending.replace(Update::new(kind, brightness)) };
        self.run_update()?;
        let pending = lock(&self.state).pending.clone();
        if !swallowed { if let Some(pending) = pending {
            let pending = lock(&pending).text();
            let previous = previous.map(|value| lock(&value).text()).unwrap_or_else(|| "null".to_owned());
            self.log(&format!("New PendingUpdate: {pending}, prev={previous}"));
        } }
        Ok(())
    }
    fn run_update(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        loop {
            let current = lock(&self.state).current.clone();
            if let Some(current) = current {
                self.update(&current)?;
                let (running, completed, updated, text) = { let value = lock(&current);
                    (value.state == 2, value.state == 3, value.updated != 0, value.text()) };
                if running { break; }
                if completed {
                    if updated { self.log(&format!("Completed Update: {text}")); }
                    lock(&self.state).current = None;
                }
            }
            let mut state = lock(&self.state);
            if state.current.is_none() && state.pending.is_some() { state.current = state.pending.take(); }
            if state.current.is_none() { break; }
        }
        Ok(())
    }
    fn update(self: &Arc<Self>, update: &Arc<Mutex<Update>>) -> Result<(), CallbackFailure> {
        let start = { let mut value = lock(update);
            if value.state == 1 { value.state = 2; true } else { false } };
        if start {
            let integer = lock(update).integer();
            if lock(&self.state).latest_int != integer {
                let _ = self.settings.put_system_int_for_user(NAME, integer, -2)?;
                lock(&self.state).latest_int = integer; lock(update).updated |= 1;
            }
            let fractional = lock(update).fractional();
            if !super::native_brightness_float_equals(lock(&self.state).latest_float, fractional) {
                self.global()?.set_brightness(0, fractional)?;
                lock(&self.state).latest_float = fractional; lock(update).updated |= 2;
            }
            let text = { let value = lock(update);
                (value.updated != 0).then(|| format!("[{}] New Update {} set brightness values: {} {}",
                    value.id, label(value.kind, value.brightness), label(value.updated & 2, fractional),
                    label(value.updated & 1, integer as f32))) };
            if let Some(text) = text {
                self.log(&text);
                self.post((native_handler_runtime::uptime_millis() as i64).wrapping_add(200))?;
            }
            lock(update).time = native_handler_runtime::uptime_millis() as i64;
        }
        let now = native_handler_runtime::uptime_millis() as i64;
        let mut value = lock(update);
        if value.state == 2 && (value.confirmed == value.updated || value.time.wrapping_add(200) < now) { value.state = 3; }
        Ok(())
    }
}
