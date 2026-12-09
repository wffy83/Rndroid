// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/policy/PhoneWindow.java
//   Copyright (C) 2006 The Android Open Source Project

//! PhoneWindow's process-wide IRotationWatcher and weak windows for compact panels.
use super::{lock, Fields, PhoneWindow, Result, Window};
use crate::{
    native_binder_failure_sdk::is_remote_callback_failure,
    native_message::{ObtainedMessage, RustMessageCallback},
    native_view::ViewLayoutParamsReference,
    native_window::WindowContext,
    native_window_manager_global::{preferred_options_panel_gravity, watch_rotation},
};
use binder::{Interface, SpIBinder, StatusCode};
use binder::binder_impl::{Binder, BorrowedParcel, FIRST_CALL_TRANSACTION, InterfaceClass, Remotable};
use native_handler_runtime::{CallbackFailure, CallbackToken, Handler};
use native_monitor_client::Monitor;
use once_cell::sync::Lazy;
use std::sync::{Arc, Mutex, Once, OnceLock, Weak, atomic::Ordering::Relaxed};

pub(super) const CENTER_BOTTOM: i32 = 0x51;

struct RotationWatcher {
    monitor: Monitor,
    windows: Mutex<Vec<WatchedWindow>>,
    binder: SpIBinder,
    handler: OnceLock<Handler>,
    rotation_changed: Arc<RotationChanged>,
}

static WATCHER: Lazy<RotationWatcher> = Lazy::new(|| RotationWatcher {
    monitor: Monitor::new(),
    windows: Mutex::new(Vec::new()),
    binder: Binder::new(RotationStub).as_binder(),
    handler: OnceLock::new(),
    rotation_changed: Arc::new(RotationChanged(CallbackToken::new())),
});

#[derive(Clone)]
struct WatchedWindow {
    fields: Weak<Mutex<Fields>>,
    window: Weak<Window>,
    context: Weak<dyn WindowContext>,
}

fn display_id(context: &dyn WindowContext) -> Result<i32> {
    Ok(WindowContext::display_no_verify(context)?.map_or(0, |display| display.id()))
}

pub(super) fn options_panel_gravity(context: &dyn WindowContext) -> Result<i32> {
    match preferred_options_panel_gravity(display_id(context)?) {
        Err(failure) if is_remote_callback_failure(&failure) => {
            log_failure("Couldn't getOptionsPanelGravity; using default", &failure);
            Ok(CENTER_BOTTOM)
        }
        result => result,
    }
}

fn log_failure(message: &str, failure: &CallbackFailure) {
    crate::native_log_output::error(crate::native_log_output::MAIN, "PhoneWindow",
        &format!("{message}: {failure}"));
}

pub(super) fn add_window(phone: &PhoneWindow, context: &dyn WindowContext) -> Result<()> {
    let _monitor = WATCHER.monitor.enter();
    if WATCHER.handler.get().is_none() {
        match watch_rotation(&WATCHER.binder, display_id(context)?) {
            Ok(()) => {
                let handler = Handler::new_current()?;
                assert!(WATCHER.handler.set(handler).is_ok(), "one rotation watcher Handler");
            }
            Err(failure) if is_remote_callback_failure(&failure) => {
                log_failure("Couldn't start watching for device rotation", &failure);
            }
            Err(failure) => return Err(failure),
        }
    }
    lock(&WATCHER.windows).push(WatchedWindow {
        fields: Arc::downgrade(&phone.fields),
        window: Arc::downgrade(&phone.window),
        context: phone.context.clone(),
    });
    Ok(())
}

pub(super) fn remove_window(phone: &PhoneWindow) {
    let _monitor = WATCHER.monitor.enter();
    let fields = Arc::downgrade(&phone.fields);
    lock(&WATCHER.windows).retain(|target| target.fields.strong_count() != 0 && !target.fields.ptr_eq(&fields));
}

struct RotationStub;
impl Interface for RotationStub {}
impl Remotable for RotationStub {
    fn get_descriptor() -> &'static str { "android.view.IRotationWatcher" }

    fn get_class() -> InterfaceClass {
        static INITIALIZE: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INITIALIZE.call_once(|| unsafe { CLASS = Some(InterfaceClass::new::<Binder<Self>>()); });
        unsafe { CLASS.expect("PhoneWindow rotation watcher Stub") }
    }

    fn on_transact(&self, code: u32, data: &BorrowedParcel<'_>,
        _reply: &mut BorrowedParcel<'_>) -> std::result::Result<(), StatusCode> {
        if code != FIRST_CALL_TRANSACTION {
            return Err(StatusCode::UNKNOWN_TRANSACTION);
        }
        let _rotation = crate::native_binder_death::proxy::read_int(data);
        crate::native_parcel_owner::enforce_no_data_avail(data).map_err(|_| StatusCode::BAD_VALUE)?;
        let handler = WATCHER.handler.get().ok_or(StatusCode::UNEXPECTED_NULL)?;
        let message = ObtainedMessage::obtain_with_callback(Some(handler), Some(WATCHER.rotation_changed.clone()));
        message.send_to_target().map_err(|failure| {
            log_failure("Couldn't post options panel rotation", &failure);
            StatusCode::FAILED_TRANSACTION
        })
    }

    fn on_dump(&self, output: &std::fs::File, args: &[&std::ffi::CStr])
        -> std::result::Result<(), StatusCode> {
        Interface::dump(self, output, args)
    }
}

struct RotationChanged(CallbackToken);
impl RustMessageCallback for RotationChanged {
    fn identity(&self) -> CallbackToken { self.0 }

    fn class_name_utf16(&self) -> Option<Vec<u16>> {
        Some("com.android.internal.policy.PhoneWindow$RotationWatcher$1".encode_utf16().collect())
    }

    unsafe fn run(&self) -> Result<()> {
        let _monitor = WATCHER.monitor.enter();
        let mut index = 0;
        loop {
            let target = lock(&WATCHER.windows).get(index).cloned();
            let Some(target) = target else { return Ok(()); };
            if let Some(fields) = target.fields.upgrade() {
                target.update_options_panel(&fields)?;
                index += 1;
            } else {
                lock(&WATCHER.windows).remove(index);
            }
        }
    }
}

impl WatchedWindow {
    fn update_options_panel(&self, fields: &Mutex<Fields>) -> Result<()> {
        let panel = lock(fields).panels.as_ref().and_then(|panels| panels.first()).and_then(Clone::clone);
        let Some(panel) = panel else { return Ok(()); };
        let decor = lock(&panel.0).attached_decor.upgrade();
        let Some(decor) = decor else { return Ok(()); };
        let Some(ViewLayoutParamsReference::Window(params)) = decor.view().layout_params() else { return Ok(()); };
        let context = self.context.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        params.attributes().gravity.store(options_panel_gravity(context.as_ref())?, Relaxed);
        if let Some(manager) = self.window.upgrade().and_then(|window| window.window_manager_owner()) {
            crate::native_view::object_owner::check_ui_owner(decor.view())?;
            let source = decor.view().reference()?;
            unsafe { manager.reference(None)?.update_view_layout(&source, Some(&params))? };
        }
        Ok(())
    }
}
