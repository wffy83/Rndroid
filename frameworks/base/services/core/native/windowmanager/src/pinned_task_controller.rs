// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! DisplayContent's per-display PinnedTaskController constructor state.
//! The death/timeout callbacks are retained on this owner; they are not linked
//! or scheduled until the original PiP listener/deferred-rotation paths run.

#[cfg(native_services_image)]
use native_framework::native_floating_decimal as native_float_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::window_manager::{display_content::DisplayContent, wms_instance::WindowManagerService};
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_rect::Rect;
use native_framework::native_intent::ComponentName;
use native_framework::native_throwable_sdk;
use std::{
    error::Error,
    io,
    sync::{Arc, Mutex, Weak},
};

type AnyError = Box<dyn Error + Send + Sync>;

#[derive(Default)]
struct PinnedState {
    dest_rotated_bounds: Option<Rect>,
    freezing_task_config: bool,
    defer_orientation_changing: bool,
    ime_showing: bool,
    ime_height: i32,
    min_aspect_ratio: f32,
    max_aspect_ratio: f32,
}

#[allow(dead_code)]
pub(in crate::window_manager) struct PinnedTaskController {
    listener: Mutex<Option<Arc<dyn PinnedActivityHiddenListener>>>,
    service: Weak<WindowManagerService>,
    display: Weak<DisplayContent>,
    // A separate Java DeathRecipient field object exists before the constructor
    // body. Its Binder link and callback are later PiP-listener operations.
    death_handler: Arc<PinnedTaskListenerDeathHandler>,
    defer_orientation_timeout: Arc<dyn Fn() -> Result<(), CallbackFailure> + Send + Sync>,
    state: Mutex<PinnedState>,
}

pub(in crate::window_manager) trait PinnedActivityHiddenListener: Send + Sync {
    fn as_binder(&self) -> Result<binder::SpIBinder, CallbackFailure>;
    fn on_activity_hidden(&self, component: &ComponentName) -> binder::Result<()>;
    fn on_ime_visibility_changed(&self, visible: bool, height: i32) -> binder::Result<()>;
    fn on_movement_bounds_changed(&self, from_ime_adjustment: bool) -> binder::Result<()>;
}

#[allow(dead_code)]
struct PinnedTaskListenerDeathHandler {
    owner: Weak<PinnedTaskController>,
    recipient: native_framework::native_binder_death::BinderDeathRecipient,
}

struct RegisteredPinnedListener(Arc<native_framework::native_pinned_task_listener::Listener>);
impl PinnedActivityHiddenListener for RegisteredPinnedListener {
    fn as_binder(&self) -> Result<binder::SpIBinder, CallbackFailure> { self.0.as_binder() }
    fn on_activity_hidden(&self, component: &ComponentName) -> binder::Result<()> {
        self.0.on_activity_hidden_value(component)
            .map_err(|failure| native_framework::native_binder_failure_sdk::callback_failure_to_status(failure.original))
    }
    fn on_ime_visibility_changed(&self, visible: bool, height: i32) -> binder::Result<()> {
        self.0.on_ime_visibility_changed(visible, height)
            .map_err(|failure| native_framework::native_binder_failure_sdk::callback_failure_to_status(failure.original))
    }
    fn on_movement_bounds_changed(&self, from_ime: bool) -> binder::Result<()> {
        self.0.on_movement_bounds_changed(from_ime)
            .map_err(|failure| native_framework::native_binder_failure_sdk::callback_failure_to_status(failure.original))
    }
}

#[allow(dead_code)]
impl PinnedTaskController {
    /// Original asBinder/link -> field assignment -> IME -> movement order.
    /// Failed link leaves the existing listener untouched. Replacements do not
    /// add an unlink absent from the original implementation.
    pub(in crate::window_manager) fn register_pinned_task_listener(self: &Arc<Self>,
        listener: Option<Arc<native_framework::native_pinned_task_listener::Listener>>)
        -> Result<(), CallbackFailure> {
        let listener = listener.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let listener: Arc<dyn PinnedActivityHiddenListener> = Arc::new(RegisteredPinnedListener(listener));
        let binder = listener.as_binder()?;
        if let Err(original) = self.death_handler.recipient.link_rooted(&binder, self) {
            return self.log_remote_listener_failure(original.original_link_exception_status(),
                "Failed to register pinned task listener", native_framework::native_log_output::MAIN);
        }
        let previous = self.listener.lock().unwrap_or_else(std::sync::PoisonError::into_inner).replace(listener);
        drop(previous);
        let (showing, height) = {
            let fields = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.ime_showing, fields.ime_height)
        };
        self.notify_ime_visibility_changed(showing, height)?;
        self.notify_movement_bounds_changed(false)
    }

    fn listener_died(&self) -> Result<(), CallbackFailure> {
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        service.global_lock_for_animator()?.with_lock(|| {
            let previous = self.listener.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
            drop(previous);
            self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).freezing_task_config = false;
            (self.defer_orientation_timeout)()
        })
    }
    pub(in crate::window_manager) fn should_defer_orientation_change(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).defer_orientation_changing
    }

    pub(in crate::window_manager) fn on_cancel_fixed_rotation(&self) {
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        state.freezing_task_config = false;
        state.defer_orientation_changing = false;
        state.dest_rotated_bounds = None;
    }

    pub(in crate::window_manager) fn is_freezing_task_configuration(&self, task: &crate::window_manager::task::Task)
        -> Result<bool, CallbackFailure> {
        if !self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).freezing_task_config {
            return Ok(false);
        }
        let display = self.display.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        display.default_task_display_area().map_err(crate::window_manager::display_area::ordering_failure)?
            .is_root_pinned_task(task)
    }
    pub(in crate::window_manager) fn set_adjusted_for_ime(&self, adjusted: bool, height: i32)
        -> Result<(), CallbackFailure> {
        let showing = adjusted && height > 0;
        let height = if showing { height } else { 0 };
        {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if showing == state.ime_showing && height == state.ime_height { return Ok(()); }
            state.ime_showing = showing;
            state.ime_height = height;
        }
        self.notify_ime_visibility_changed(showing, height)?;
        self.notify_movement_bounds_changed(true)
    }

    fn notify_ime_visibility_changed(&self, showing: bool, height: i32)
        -> Result<(), CallbackFailure> {
        let listener = self.listener.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(listener) = listener {
            if let Err(status) = listener.on_ime_visibility_changed(showing, height) {
                self.log_remote_listener_failure(status, "Error delivering bounds changed event.",
                    native_framework::native_log_output::SYSTEM)?;
            }
        }
        Ok(())
    }

    fn notify_movement_bounds_changed(&self, from_ime_adjustment: bool)
        -> Result<(), CallbackFailure> {
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        service.global_lock_for_animator()?.with_lock(|| {
            let listener = self.listener.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            if let Some(listener) = listener {
                if let Err(status) = listener.on_movement_bounds_changed(from_ime_adjustment) {
                    self.log_remote_listener_failure(status, "Error delivering actions changed event.",
                        native_framework::native_log_output::SYSTEM)?;
                }
            }
            Ok(())
        })
    }

    fn log_remote_listener_failure(&self, status: binder::Status, message: &str, buffer: i32)
        -> Result<(), CallbackFailure> {
        let remote = native_framework::native_binder_death::is_remote_aidl_exception_status(&status);
        let failure = native_framework::native_binder_death::failure::status_to_callback_failure(status);
        if !remote { return Err(failure); }
        let Some(original) = failure.uncaught() else { return Err(failure); };
        struct Lease<F: FnOnce()>(Option<F>);
        impl<F: FnOnce()> Drop for Lease<F> {
            fn drop(&mut self) { if let Some(release) = self.0.take() { release(); } }
        }
        let payload = original.error.payload;
        let destroy = original.error.destroy;
        let _lease = Lease(Some(move || {
            if !payload.is_null() { unsafe { destroy.expect("original exception lease owner")(payload); } }
        }));
        if original.readout.context.is_null() || original.print_stack.is_none() { return Err(failure); }
        let tag: Vec<u16> = "WindowManager".to_utf16_vec();
        let message: Vec<u16> = message.to_utf16_vec();
        unsafe { native_framework::native_log_output::write_exception_utf16(
            buffer, 6, &tag, &message, original.readout) }
            .map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)
            .map(|_| ())
    }

    pub(in crate::window_manager) fn on_activity_hidden(&self, component: &ComponentName) -> Result<(), CallbackFailure> {
        let listener = self.listener.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let Some(listener) = listener else { return Ok(()); };
        if let Err(status) = listener.on_activity_hidden(component) {
            let caught = native_framework::native_binder_death::is_remote_aidl_exception_status(&status);
            let failure = native_framework::native_binder_death::failure::status_to_callback_failure(status);
            if !caught { return Err(failure); }
            let Some(original) = failure.uncaught() else { return Err(failure); };
            // The original catch logs the retained RemoteException, not its transport
            // diagnostic. An unavailable readout is still an unfinished producer.
            struct Lease<F: FnOnce()>(Option<F>);
            impl<F: FnOnce()> Drop for Lease<F> {
                fn drop(&mut self) {
                    if let Some(release) = self.0.take() { release(); }
                }
            }
            let payload = original.error.payload;
            let destroy = original.error.destroy;
            let _lease = Lease(Some(move || {
                if !payload.is_null() {
                    unsafe { destroy.expect("original exception lease owner")(payload); }
                }
            }));
            if original.readout.context.is_null() || original.print_stack.is_none() {
                return Err(failure);
            }
            let tag: Vec<u16> = "WindowManager".to_utf16_vec();
            let message: Vec<u16> = "Error delivering reset reentry fraction event."
                .to_utf16_vec();
            unsafe { native_framework::native_log_output::write_exception_utf16(
                native_framework::native_log_output::SYSTEM, 6, &tag, &message,
                original.readout) }
                .map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)?;
        }
        Ok(())
    }
    /// The synchronous DisplayContent.onConfigurationChanged suffix reloads both live WMS
    /// Context Resources before clearing mFreezingTaskConfig, even with no pinned Task.
    pub(in crate::window_manager) fn on_post_display_configuration_changed(&self) -> Result<(), CallbackFailure> {
        let service = self.service.upgrade().ok_or_else(|| CallbackFailure::new(io::Error::new(
            io::ErrorKind::Other, "WMS released during PiP configuration reload")))?;
        let context = service.context_for_display_content().map_err(CallbackFailure::new)?;
        let resources = context.context_resources().map_err(
            native_framework::native_system_resources_client::ResourceReadError::into_callback_failure)?;
        let resources = resources.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let min = resources.float(
            crate::window_manager::wms_instance::resources::CONFIG_PICTUREINPICTUREMINASPECTRATIO).map_err(
                native_framework::native_system_resources_client::ResourceReadError::into_callback_failure)?;
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .min_aspect_ratio = min;
        let max = resources.float(
            crate::window_manager::wms_instance::resources::CONFIG_PICTUREINPICTUREMAXASPECTRATIO).map_err(
                native_framework::native_system_resources_client::ResourceReadError::into_callback_failure)?;
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        state.max_aspect_ratio = max;
        state.freezing_task_config = false;
        Ok(())
    }

    pub(in crate::window_manager) fn new(
        service: &Arc<WindowManagerService>,
        display: &Arc<DisplayContent>,
        min_ratio_id: u32,
        max_ratio_id: u32,
    ) -> Result<Arc<Self>, AnyError> {
        let owner =
            Arc::new_cyclic(|weak| Self {
                listener: Mutex::new(None),
                service: Arc::downgrade(service),
                display: Arc::downgrade(display),
                death_handler: Arc::new_cyclic(|death: &Weak<PinnedTaskListenerDeathHandler>| PinnedTaskListenerDeathHandler {
                    owner: weak.clone(),
                    recipient: {
                        let death = death.clone();
                        native_framework::native_binder_death::BinderDeathRecipient::new_fallible(move |_| {
                            let death = death.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                            death.owner.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.listener_died()
                        })
                    },
                }),
                defer_orientation_timeout: {
                    let weak = weak.clone();
                    Arc::new(move || {
                        let owner = weak.upgrade().ok_or_else(|| {
                            CallbackFailure::new(io::Error::new(
                                io::ErrorKind::Other,
                                "PiP orientation timeout after DisplayContent release",
                            ))
                        })?;
                        if owner
                            .state
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .defer_orientation_changing
                        {
                            return Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Other,
                            "PiP continueOrientationChange/requestTraversal consumer unfinished")));
                        }
                        Ok(())
                    })
                },
                state: Mutex::new(PinnedState::default()),
            });
        // The timeout Runnable is not submitted to mH in this constructor.
        // reloadResources performs these two live Context Resources reads.
        let context = service.context_for_display_content()?;
        let min = context.context_float(min_ratio_id)?;
        owner
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .min_aspect_ratio = min;
        let max = context.context_float(max_ratio_id)?;
        owner
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .max_aspect_ratio = max;
        Ok(owner)
    }
}

impl PinnedTaskController {
    pub(in crate::window_manager) fn dump_anr(&self,writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>,
        prefix:&[u16])->Result<(),CallbackFailure>{
        use crate::window_manager::wms_instance::anr_diagnostics::line_prefix_str;
        line_prefix_str(writer,prefix,"PinnedTaskController")?;
        let deferred=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).defer_orientation_changing;
        if deferred{line_prefix_str(writer,prefix,"  mDeferOrientationChanging=true")?;}
        let freezing=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).freezing_task_config;
        if freezing{line_prefix_str(writer,prefix,"  mFreezingTaskConfig=true")?;}
        let bounds=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).dest_rotated_bounds;
        if let Some(bounds)=bounds{line_prefix_str(writer,prefix,
            &format!("  mPendingBounds={}",bounds.to_string_native()))?;}
        // Positive setEnterPipBounds/SurfaceTransaction is not represented by
        // this owner. Its original nullable mPipTransaction has no issuer on
        // the selected constructor/listener path; no positive value is faked.
        let ime=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ime_showing;
        line_prefix_str(writer,prefix,&format!("  mIsImeShowing={ime}"))?;
        let height=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ime_height;
        line_prefix_str(writer,prefix,&format!("  mImeHeight={height}"))?;
        let min=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).min_aspect_ratio;
        line_prefix_str(writer,prefix,&format!("  mMinAspectRatio={}",native_float_client::to_string(min)))?;
        let max=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).max_aspect_ratio;
        line_prefix_str(writer,prefix,&format!("  mMaxAspectRatio={}",native_float_client::to_string(max)))
    }
}
