// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! WindowStateAnimator's original WindowSurfaceController. It owns the distinct
//! buffer SurfaceControl, not WindowContainer's parent/container SurfaceControl.
#[cfg(native_services_image)]
use native_framework::native_floating_decimal as native_float_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::window_manager::session::Session;
use crate::window_manager::window_state::{WindowState, WindowStateReference};
use crate::window_manager::window_state_animator::WindowStateAnimator;
use crate::window_manager::wms_instance::WindowManagerService;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_surface_control_client::{SurfaceControl, SurfaceCreateError, Transaction};
use std::sync::{Arc, Mutex, Weak};

struct SurfaceState {
    surface: Option<Arc<SurfaceControl>>,
    shown: bool,
    #[allow(dead_code)] // Original position cache; set_position's consumer remains separate.
    x: f32,
    #[allow(dead_code)] // Paired original position cache, not a synthesized coordinate.
    y: f32,
    #[allow(dead_code)] // Original surface-matrix cache for the unpaired transform consumer.
    last_dsdx: f32,
    #[allow(dead_code)] // Retain all four original matrix elements and their constructor values.
    last_dtdx: f32,
    #[allow(dead_code)] // Retain all four original matrix elements and their constructor values.
    last_dsdy: f32,
    #[allow(dead_code)] // Retain all four original matrix elements and their constructor values.
    last_dtdy: f32,
    alpha: f32,
    #[allow(dead_code)] // Original layer cache; do not replace the buffer-surface layer owner.
    layer: i32,
    #[allow(dead_code)] // Original child-detach state; its positive consumer is still unpaired.
    children_detached: bool,
}

/// Only inward members are weak. A Session surface-set entry is an escaping
/// reference and must use WindowSurfaceReference to retain the original window
/// and ActivityRecord, rather than retaining an orphan controller allocation.
pub(in crate::window_manager) struct WindowSurfaceController {
    animator: Weak<WindowStateAnimator>,
    window: Weak<WindowState>,
    service: Weak<WindowManagerService>,
    window_session: Arc<Session>,
    window_type: i32,
    #[allow(dead_code)] // Original title retained for surface diagnostics, with no fake reader.
    title: Vec<u16>,
    state: Mutex<SurfaceState>,
}

#[derive(Clone)]
pub(in crate::window_manager) struct WindowSurfaceReference {
    #[allow(dead_code)] // Session's escaping surface-set entry roots the actual controller.
    pub(in crate::window_manager) controller: Arc<WindowSurfaceController>,
    #[allow(dead_code)] // Retain the whole WindowState/ActivityRecord/parent envelope in that set.
    pub(in crate::window_manager) window: WindowStateReference,
}

impl WindowSurfaceController {
    pub(in crate::window_manager) fn new(name: &[u16], format: i32, flags: i32,
        animator: &Arc<WindowStateAnimator>, window_type: i32)
        -> Result<Arc<Self>, CallbackFailure> {
        let service = animator.service_for_surface()?;
        let window = animator.window_for_surface()?;
        let controller = Arc::new(Self { animator: Arc::downgrade(animator),
            window: Arc::downgrade(&window.window), service: Arc::downgrade(&service),
            window_session: Arc::clone(&window.session), window_type, title: name.to_vec(),
            state: Mutex::new(SurfaceState { surface: None, shown: false, x: 0.0, y: 0.0,
                last_dsdx: 1.0, last_dtdx: 0.0, last_dsdy: 0.0, last_dtdy: 1.0,
                alpha: 0.0, layer: 0, children_detached: false }) });
        native_framework::native_trace_client::trace_begin(1 << 5, Some("new SurfaceControl"));
        let mut builder = window.make_surface()?;
        builder.set_parent_nullable(window.surface_control()).set_name_utf16(name)
            .set_format(format).set_flags(flags).set_metadata(2, window_type)
            .set_metadata(1, window.session.uid).set_metadata(6, window.session.pid)
            .set_callsite("WindowSurfaceController");
        if service.use_blast().map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?
            && window.attributes.private_flags.load(std::sync::atomic::Ordering::Relaxed) & (1 << 25) != 0 {
            builder.set_blast_layer();
        }
        let surface = builder.build().map_err(SurfaceCreateError::into_callback_failure)?;
        controller.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).surface = Some(surface);
        // The Java constructor's traceEnd is normal-only, not an exception finally.
        native_framework::native_trace_client::trace_end(1 << 5);
        Ok(controller)
    }

    pub(in crate::window_manager) fn reference(self: &Arc<Self>) -> Result<WindowSurfaceReference, CallbackFailure> {
        let window = self.window.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(WindowSurfaceReference { controller: Arc::clone(self), window: window.reference() })
    }

    pub(in crate::window_manager) fn surface_control(&self) -> Option<Arc<SurfaceControl>> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).surface.clone()
    }
    pub(in crate::window_manager) fn has_surface(&self) -> bool { self.surface_control().is_some() }
    pub(in crate::window_manager) fn copy_surface_control_into(&self, output: &SurfaceControl)
        -> Result<(), CallbackFailure> {
        output.copy_from(self.surface_control().ok_or_else(native_throwable_sdk::null_pointer_failure)?.as_ref(),
            "WindowSurfaceController.getSurfaceControl")
    }
    pub(in crate::window_manager) fn get_shown(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).shown
    }

    fn surface_for_transaction(&self) -> Result<Arc<SurfaceControl>, CallbackFailure> {
        self.surface_control().ok_or_else(|| native_throwable_sdk::null_pointer_message(Some(&
            "Attempt to invoke direct method 'void android.view.SurfaceControl.checkNotReleased()' on a null object reference"
                .to_utf16_vec())))
    }

    #[allow(dead_code)] // Original buffer-surface position entry; preserve its cache/transaction order.
    pub(in crate::window_manager) fn set_position(&self, transaction: &mut Transaction, x: f32, y: f32)
        -> Result<(), CallbackFailure> {
        {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.x == x && state.y == y { return Ok(()); }
            state.x = x;
            state.y = y;
        }
        transaction.set_position(self.surface_for_transaction()?.as_ref(), x, y)?;
        Ok(())
    }

    pub(in crate::window_manager) fn set_color_space_agnostic(&self, transaction: &mut Transaction, agnostic: bool)
        -> Result<(), CallbackFailure> {
        // Original nullable buffer surface guard, not the WindowContainer surface.
        if self.surface_control().is_none() { return Ok(()); }
        transaction.set_color_space_agnostic(self.surface_for_transaction()?.as_ref(), agnostic)?;
        Ok(())
    }

    pub(in crate::window_manager) fn prepare_to_show_in_transaction(&self, transaction: &mut Transaction, alpha: f32)
        -> Result<bool, CallbackFailure> {
        if self.surface_control().is_none() { return Ok(false); }
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).alpha = alpha;
        transaction.set_alpha(self.surface_for_transaction()?.as_ref(), alpha)?;
        Ok(true)
    }

    pub(in crate::window_manager) fn set_opaque(&self, opaque: bool) -> Result<(), CallbackFailure> {
        if self.surface_control().is_none() { return Ok(()); }
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        service.open_surface_transaction();
        let outcome = (|| {
            let transaction = native_framework::native_surface_control_globals::native_transaction_handle()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            unsafe { native_framework::native_surface_control_client::set_opaque_borrowed_transaction(
                transaction, self.surface_for_transaction()?.as_ref(), opaque) }
        })();
        service.close_surface_transaction("setOpaqueLocked")?;
        outcome
    }

    pub(in crate::window_manager) fn set_secure(&self, secure: bool) -> Result<(), CallbackFailure> {
        if self.surface_control().is_none() { return Ok(()); }
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        service.open_surface_transaction();
        let outcome = (|| {
            let transaction = native_framework::native_surface_control_globals::native_transaction_handle()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            unsafe { native_framework::native_surface_control_client::set_secure_borrowed_transaction(
                transaction, self.surface_for_transaction()?.as_ref(), secure)?; }
            let animator = self.animator.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let window = animator.window_for_surface()?;
            if let Some(display) = window.cached_display()? {
                // Re-read the same global transaction at the original second getter.
                let transaction = native_framework::native_surface_control_globals::native_transaction_handle()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                unsafe { display.refresh_ime_secure_flag_native(transaction)?; }
            }
            Ok(())
        })();
        // closeSurfaceTransaction is a finally: its failure replaces the prior
        // failure, while ordinary completion returns the original owned outcome.
        service.close_surface_transaction("setSecure")?;
        outcome
    }

    pub(in crate::window_manager) fn hide(self: &Arc<Self>, transaction: &mut Transaction)
        -> Result<(), CallbackFailure> {
        self.hide_with(|surface| transaction.hide(surface).map(|_| ()))
    }
    pub(in crate::window_manager) fn hide_global(self: &Arc<Self>, transaction: Option<std::ptr::NonNull<std::ffi::c_void>>)
        -> Result<(), CallbackFailure> {
        // getGlobalTransaction may be null; the original null dereference is
        // reached only if hide really submits an operation, not on its early exits.
        self.hide_with(|surface| {
            let transaction = transaction.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            unsafe { native_framework::native_surface_control_client::hide_borrowed_transaction(transaction, surface) }
        })
    }
    fn hide_with(self: &Arc<Self>, mut hide: impl FnMut(&SurfaceControl) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        if !self.get_shown() { return Ok(()); }
        if self.surface_control().is_none() { return Ok(()); }
        // setShown is outside the original RuntimeException catch. Its failure
        // cannot be swallowed as a transaction.hide failure.
        self.set_shown(false)?;
        let outcome = (|| {
            hide(self.surface_for_transaction()?.as_ref())?;
            let animator = self.animator.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if animator.is_wallpaper() { self.log_wallpaper_surface(false)?; }
            Ok(())
        })();
        match outcome {
            Err(failure) if is_runtime_exception(&failure) => {
                let mut message: Vec<u16> = "Exception hiding surface in ".to_utf16_vec();
                message.extend(self.description_utf16()?);
                native_framework::native_log_output::record_utf16(
                    native_framework::native_log_output::SYSTEM, 5,
                    crate::window_manager::WINDOW_MANAGER_LOG_TAG, &message);
                Ok(())
            }
            other => other,
        }
    }

    pub(in crate::window_manager) fn show_robustly(self: &Arc<Self>, transaction: &mut Transaction)
        -> Result<(), CallbackFailure> {
        if self.get_shown() { return Ok(()); }
        self.set_shown(true)?;
        transaction.show(self.surface_for_transaction()?.as_ref())?;
        let animator = self.animator.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if animator.is_wallpaper() { self.log_wallpaper_surface(true)?; }
        Ok(())
    }

    fn log_wallpaper_surface(&self, shown: bool) -> Result<(), CallbackFailure> {
        use native_framework::native_event_log_client::{write_event_array, EventItem};
        let animator = self.animator.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let window = animator.window_for_surface()?;
        let display = window.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let target = display.wallpaper_controller_for_window()?.wallpaper_target_for_surface();
        let description = target.as_ref().map_or_else(|| "null".to_utf16_vec(),
            |target| target.diagnostic_string());
        let _ = write_event_array(33001, Some(&[EventItem::Int32(display.display_id_for_root()),
            EventItem::Int32(if shown { 1 } else { 0 }), EventItem::StringUtf16(&description)]));
        Ok(())
    }

    pub(in crate::window_manager) fn set_shown(self: &Arc<Self>, shown: bool) -> Result<(), CallbackFailure> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).shown = shown;
        let window = self.window.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .reference();
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        service.update_non_system_overlay_windows_visibility_if_needed(&window, shown)?;
        window.on_surface_shown_changed(shown)?;
        // Java reads the field again after the two preceding callbacks.
        self.window_session.on_window_surface_visibility_changed(&self.reference()?,
            self.get_shown(), self.window_type)
    }

    pub(in crate::window_manager) fn destroy(self: &Arc<Self>, transaction: &mut Transaction)
        -> Result<(), CallbackFailure> {
        let outcome = (|| {
            if let Some(surface) = self.surface_control() {
                let animator = self.animator.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if animator.is_wallpaper() {
                    let window = self.window.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                        .reference();
                    if !window.removal_allowed() && !window.remove_on_exit() {
                        window.log_unexpected_wallpaper_surface_removal()?;
                    }
                }
                transaction.remove(&surface)?;
            }
            Ok(())
        })();
        let outcome = match outcome {
            Err(failure) if is_runtime_exception(&failure) => (|| {
                let mut message: Vec<u16> = "Error destroying surface in: ".to_utf16_vec();
                message.extend(self.description_utf16()?);
                warn_with_cause(&message, &failure)
            })(),
            other => other,
        };
        // All try/catch outcomes, including Error/opaque failure, execute finally.
        // A failing setShown prevents the subsequent null assignment, as in Java.
        self.set_shown(false)?;
        let previous = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).surface.take();
        drop(previous);
        outcome
    }

    pub(in crate::window_manager) fn description_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        let surface = self.surface_control().ok_or_else(|| native_throwable_sdk::null_pointer_message(
            Some(&"Attempt to invoke virtual method 'java.lang.String android.view.SurfaceControl.toString()' on a null object reference"
                .to_utf16_vec())))?;
        Ok(surface.description_utf16())
    }
}

pub(in crate::window_manager) fn is_runtime_exception(failure: &CallbackFailure) -> bool {
    native_throwable_sdk::borrowed_readout(failure).map_or(false,|readout|
        readout.operations.runtime_exception && !readout.operations.java_error)
}

pub(in crate::window_manager) fn warn_with_cause(message: &[u16], failure: &CallbackFailure)
    -> Result<(), CallbackFailure> {
    let Some(readout) = native_throwable_sdk::borrowed_readout(failure) else { return Err(failure.clone()); };
    // The source failure roots both the readout and printer throughout synchronous Slog.
    unsafe { native_framework::native_log_output::write_exception_utf16(
        native_framework::native_log_output::SYSTEM, 5,
        crate::window_manager::WINDOW_MANAGER_LOG_TAG, message, readout) }
        .map(|_| ()).map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)
}

impl WindowSurfaceController {
    pub(in crate::window_manager) fn dump_anr(&self,writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>,
        prefix:&[u16],dump_all:bool)->Result<(),CallbackFailure>{
        use crate::window_manager::wms_instance::anr_diagnostics::{print,line,print_str,line_str};
        if dump_all{
        print(writer,prefix)?;print_str(writer,"mSurface=")?;
        let surface=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).surface.clone();
        let text=match surface{Some(surface)=>surface.description_utf16(),None=>"null".to_utf16_vec()};
        line(writer,&text)?;
        }
        print(writer,prefix)?;print_str(writer,"Surface: shown=")?;
        let shown=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).shown;
        print_str(writer,if shown{"true"}else{"false"})?;print_str(writer," layer=")?;
        let layer=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).layer;
        print_str(writer,&layer.to_string())?;print_str(writer," alpha=")?;
        let alpha=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).alpha;
        print_str(writer,&native_float_client::to_string(alpha))?;print_str(writer," rect=(")?;
        let x=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).x;
        print_str(writer,&native_float_client::to_string(x))?;print_str(writer,",")?;
        let y=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).y;
        print_str(writer,&native_float_client::to_string(y))?;print_str(writer,") ")?;
        print_str(writer," transform=(")?;
        let dsdx=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_dsdx;
        print_str(writer,&native_float_client::to_string(dsdx))?;print_str(writer,", ")?;
        let dtdx=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_dtdx;
        print_str(writer,&native_float_client::to_string(dtdx))?;print_str(writer,", ")?;
        let dsdy=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_dsdy;
        print_str(writer,&native_float_client::to_string(dsdy))?;print_str(writer,", ")?;
        let dtdy=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_dtdy;
        print_str(writer,&native_float_client::to_string(dtdy))?;line_str(writer,")")
    }
}
