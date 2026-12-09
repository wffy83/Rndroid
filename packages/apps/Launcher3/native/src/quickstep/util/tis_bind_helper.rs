// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original TISBindHelper's actual Context binding, retry and explicit destroy.
//! A true flags=0 bind is not a connected/created TouchInteractionService.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::launcher::Launcher;
use crate::util::runnable_list::Runnable as PendingCallback;
use native_context_sdk::{ContextServiceCalls, ServiceConnection, ServiceConnectionCallbacks, ServiceConnectionEvent};
use native_handler_runtime::{CallbackFailure, CallbackToken, Handler, RunnableAction};
use std::{cell::{Cell, RefCell}, rc::{Rc, Weak}};
const CLASS: &str = "com.android.quickstep.util.TISBindHelper";
const SERVICE: &str = "com.android.quickstep.TouchInteractionService";

#[repr(C)]
pub struct TISBindHelper {
    handler: Handler,
    connection_runnable: Rc<ConnectionRunnable>,
    context: RefCell<Option<Weak<Launcher>>>,
    pending_connected_callbacks: RefCell<Option<Vec<PendingCallback>>>,
    connection_attempts: Cell<i16>,
    service_bound: Cell<bool>,
    is_connected: Cell<bool>,
    same: Weak<TISBindHelper>,
}
struct ConnectionRunnable { helper: Weak<TISBindHelper>, token: CallbackToken }
impl TISBindHelper {
    pub fn new(launcher: &Rc<Launcher>) -> Result<Rc<Self>, CallbackFailure> {
        // Original field initializer order: Handler -> separate method-reference
        // object -> ArrayList, then constructor's Context/callback assignments.
        let handler = Handler::new_current()?;
        let token = CallbackToken::new();
        let value = Rc::new_cyclic(|same| Self { handler,
            connection_runnable: Rc::new(ConnectionRunnable { helper: same.clone(), token }),
            context: RefCell::new(None), pending_connected_callbacks: RefCell::new(None),
            connection_attempts: Cell::new(0), service_bound: Cell::new(false), is_connected: Cell::new(false),
            same: same.clone() });
        value.pending_connected_callbacks.replace(Some(Vec::new()));
        let old = value.context.replace(Some(Rc::downgrade(launcher))); drop(old);
        value.internal_bind()?;
        Ok(value)
    }
    fn launcher(&self) -> Result<Rc<Launcher>, CallbackFailure> {
        self.context.borrow().as_ref().and_then(Weak::upgrade)
            .ok_or_else(|| crate::boundary("TISBindHelper lost the same rooted Context"))
    }
    fn same(&self) -> Result<Rc<Self>, CallbackFailure> {
        self.same.upgrade().ok_or_else(|| crate::boundary("TISBindHelper original object was retired"))
    }
    fn declaration(&self) -> Result<ServiceConnection, CallbackFailure> {
        ServiceConnection::new(crate::image::class_fields()?.main_value_factory(), self.same()?)
    }
    fn internal_bind(&self) -> Result<(), CallbackFailure> {
        let result = (|| {
            let context = self.launcher()?;
            let class = SERVICE.to_utf16_vec();
            let intent = native_intent_sdk::Intent::new_context_class(Some(&class), ||
                context.base.package_name().map(|package| Some(package.to_utf16_vec())))?;
            let declaration = self.declaration()?;
            let bound = context.base.constructor_context()?.bind_original_service(Some(&intent), Some(&declaration), 0)?;
            self.service_bound.set(bound);
            if bound { self.reset_retry(); return Ok(()); }
            let message = format!("Retrying TIS Binder connection attempt: {}", self.connection_attempts.get());
            log_warning(&message)?;
            let timeout = native_java_math_sdk::min_float(native_java_math_sdk::scalb_float(
                1000.0, i32::from(self.connection_attempts.get())), 600000.0) as i64;
            self.post_connection(timeout)?;
            self.connection_attempts.set(self.connection_attempts.get().wrapping_add(1));
            Ok(())
        })(); result
    }
    fn internal_unbind(&self) -> Result<(), CallbackFailure> {
        if self.service_bound.get() {
            let launcher = self.launcher()?;
            let declaration = self.declaration()?;
            launcher.base.constructor_context()?.unbind_original_service(Some(&declaration))?;
            self.service_bound.set(false);
        }
        Ok(())
    }
    fn reset_retry(&self) {
        if self.handler.has_callback(self.connection_runnable.token, None) {
            let _ = self.handler.remove_callbacks(self.connection_runnable.token, None);
        }
        self.connection_attempts.set(0);
    }
    fn post_connection(&self, delay: i64) -> Result<(), CallbackFailure> {
        let root = self.declaration()?.rooted_source()?;
        let original = &self.connection_runnable;
        let _accepted = self.handler.post_delayed_local(original.clone(), original.token, delay, &root)?;
        Ok(())
    }
    /// Explicit original onDestroy, not Rc::drop cleanup or constructor rollback.
    pub fn on_destroy(&self) -> Result<(), CallbackFailure> {
        let result = (|| {
            self.internal_unbind()?;
            self.reset_retry();
            self.is_connected.set(false);
            let pending = {
                let mut callbacks = self.pending_connected_callbacks.borrow_mut();
                let callbacks = callbacks.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                std::mem::take(callbacks)
            };
            drop(pending);
            Ok(())
        })(); result
    }
    fn on_connected(&self, endpoint: Option<binder::SpIBinder>) -> Result<(), CallbackFailure> {
        use super::super::touch_interaction_service::TouchInteractionService;
        let service = endpoint.as_ref().and_then(TouchInteractionService::from_local_binder);
        let Some(service) = service else {
            // Original instanceof check covers a dead/replaced process or a different class.
            self.internal_unbind()?;
            return self.post_connection(1000);
        };
        native_log_output::debug(native_log_output::MAIN, "TISBindHelper", "TIS service connected");
        self.is_connected.set(true);
        let launcher = self.launcher()?;
        let retired = launcher.overview_commands.replace(service.overview_command_helper());
        drop(retired);
        let pending = self.pending_connected_callbacks.borrow();
        let pending = pending.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !pending.is_empty() {
            return Err(crate::boundary("TISBindHelper queued APP Runnable invocation"));
        }
        self.reset_retry();
        Ok(())
    }
}
impl ServiceConnectionCallbacks for TISBindHelper {
    const CLASS_NAME: &'static str = CLASS;

    fn on_connection_event(&self, event: ServiceConnectionEvent) -> Result<(), CallbackFailure> {
        match event {
            ServiceConnectionEvent::Connected(_, endpoint) => self.on_connected(endpoint),
            ServiceConnectionEvent::Disconnected(_) | ServiceConnectionEvent::NullBinding(_) => Ok(()),
            ServiceConnectionEvent::BindingDied(_) => {
                log_warning("TIS binding died")?;
                self.internal_bind()
            }
        }
    }
}
impl RunnableAction for ConnectionRunnable {
    fn run(&self) -> Result<(), CallbackFailure> {
        let helper = self.helper.upgrade().ok_or_else(|| crate::boundary("queued original method reference lost its helper source"))?;
        helper.internal_bind()
    }
}
fn log_warning(message: &str) -> Result<(), CallbackFailure> {
    let _ = native_log_output::warning_nullable(native_log_output::MAIN,
        Some(&"TISBindHelper".to_utf16_vec()), Some(&message.to_utf16_vec()))?;
    Ok(())
}
