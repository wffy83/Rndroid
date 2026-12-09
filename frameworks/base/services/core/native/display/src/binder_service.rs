// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DMS's original onStart and selected Framework Binder queries over the same authority.
//! Callback registration, display creation and later power/window lifecycle remain unfinished.
use crate::display_service::service::{DisplayManagerService, DisplayQueryError};
use binder::{BinderFeatures, FromIBinder, Interface, SpIBinder, Status, StatusCode};
use native_framework::native_activity_thread_runtime::NativeSystemActivityThread;
use native_framework::native_display_info::DisplayInfo;
use native_framework::native_display_manager_interface::{BnNativeDisplayManager, NativeDisplayManager,
    NativeDisplayManagerCallback};
use native_framework::OverlayProperties;
use crate::native_system_service::{SystemService, SystemServicePhaseFailure,
    PHASE_WAIT_FOR_DEFAULT_DISPLAY, PHASE_BOOT_COMPLETED};
use native_throwable_print_abi::{leaf, LocalExceptionReadout};
use std::sync::Arc;

/// Thin lifecycle adapter; no second Mapper, persistence store or display authority.
pub struct DisplayLifecycle {
    owner: Arc<DisplayManagerService>,
    system_thread: Arc<NativeSystemActivityThread>,
}
impl DisplayLifecycle {
    /// Retains the already-constructed DMS and original system-thread object.
    pub fn new(owner: Arc<DisplayManagerService>, system_thread: Arc<NativeSystemActivityThread>)
        -> Self { Self { owner, system_thread } }
}
impl SystemService for DisplayLifecycle {
    fn name(&self) -> &'static str { "com.android.server.display.DisplayManagerService" }
    fn on_start(&self) -> Result<(), String> {
        self.owner.load_startup_persistence().map_err(|error| error.to_string())?;
        self.owner.enqueue_default_display_adapters(self.system_thread.clone())
            .map_err(|error| error.to_string())?;
        native_framework::native_display_manager_global::invalidate_display_info_cache()
            .map_err(|error| error.to_string())?;
        let binder = BnNativeDisplayManager::new_binder(DisplayBinder {
            owner: self.owner.clone(),
        }, BinderFeatures::default());
        native_framework::native_framework_service_manager::add_service_with_options("display",
            binder.as_binder(), true,
            native_framework::native_framework_service_manager::DUMP_FLAG_PRIORITY_DEFAULT)
            .map_err(|error| error.to_string())?;
        self.owner.publish_local_service().map_err(|error| error.to_string())
    }
    fn on_boot_phase(&self, phase: i32) -> Result<(), String> {
        match phase {
            PHASE_WAIT_FOR_DEFAULT_DISPLAY => self.owner.wait_for_default_display().map_err(|error| error.to_string()),
            PHASE_BOOT_COMPLETED => self.owner.on_boot_completed().map_err(|error| error.to_string()),
            _ => Ok(()),
        }
    }
    fn on_boot_phase_typed(&self, phase: i32) -> Result<(), SystemServicePhaseFailure> {
        let result = match phase {
            PHASE_WAIT_FOR_DEFAULT_DISPLAY => self.owner.wait_for_default_display(),
            PHASE_BOOT_COMPLETED => self.owner.on_boot_completed(),
            _ => Ok(()),
        };
        result.map_err(|error| SystemServicePhaseFailure::Original(match error.downcast::<native_framework::native_handler_runtime::CallbackFailure>() {
            Ok(original) => *original,
            Err(error) => native_framework::native_handler_runtime::CallbackFailure::from_boxed(error),
        }))
    }
}
struct DisplayBinder { owner: Arc<DisplayManagerService> }
impl Interface for DisplayBinder {}
impl NativeDisplayManager for DisplayBinder {
    fn get_brightness(&self, id: i32) -> binder::Result<f32> { self.owner.get_brightness(id) }
    fn set_brightness(&self, id: i32, value: f32) -> binder::Result<()> { self.owner.set_brightness(id, value) }
    fn get_brightness_info(&self, id: i32) -> binder::Result<Option<
        native_framework::native_display_manager_interface::BrightnessInfo>> {
        self.owner.get_brightness_info(id)
    }
    fn get_display_ids(&self, include_disabled: bool) -> binder::Result<Vec<i32>> {
        self.owner.get_display_ids(include_disabled).map_err(query_status)
    }
    fn register_callback_with_event_mask(&self, callback: Option<SpIBinder>, mask: i64) -> binder::Result<()> {
        let callback = callback.ok_or_else(|| Status::new_exception_str(
            binder::ExceptionCode::ILLEGAL_ARGUMENT, Some("listener must not be null")))?;
        let callback = <dyn NativeDisplayManagerCallback>::try_from(callback)
            .map_err(Status::from)?;
        self.owner.register_callback_with_event_mask(callback, mask)
    }
    fn get_display_info(&self, id: i32) -> binder::Result<Option<DisplayInfo>> {
        self.owner.get_display_info(id)
            .map(|info| info.map(|value| (*value).clone())).map_err(query_status)
    }
    fn get_preferred_wide_gamut_color_space_id(&self) -> binder::Result<i32> {
        Ok(self.owner.preferred_wide_gamut_color_space_id())
    }
    fn get_overlay_support(&self) -> binder::Result<Option<Arc<OverlayProperties>>> {
        Ok(self.owner.overlay_support())
    }
    fn is_uid_present_on_display(&self, uid: i32, id: i32) -> binder::Result<bool> {
        Ok(self.owner.is_uid_present_on_display(uid, id))
    }
}
// Transfer the original producer's owned leaf and capture at the Binder boundary, never
// construct a DMS-local replacement or turn a query failure into a missing display.
unsafe fn leaf_status(object: *mut std::ffi::c_void, readout: &'static LocalExceptionReadout,
    encoding: Option<binder::ExceptionCode>) -> Status {
    let original = binder::LocalException::from_owned(object,
        (readout as *const LocalExceptionReadout).cast(),
        leaf::native_throwable_leaf_retain, leaf::native_throwable_leaf_release);
    let description = &*leaf::native_throwable_leaf_view(object).description;
    let message = description.message().map(String::from_utf16_lossy);
    let status = match encoding {
        Some(code) => Status::new_exception_str(code, message),
        None => Status::from(StatusCode::UNKNOWN_ERROR),
    };
    status.with_local_exception(original)
}
fn query_status(error: DisplayQueryError) -> Status {
    match error {
        DisplayQueryError::FrameRateOverridesNull(error) | DisplayQueryError::Status(error) => error,
        DisplayQueryError::Cache(error) => {
            let invalid_argument = matches!(error.kind(),
                native_framework::native_system_properties::WriteErrorKind::InvalidArgument);
            let failure = error.into_failure();
            let status = if invalid_argument {
                let message = native_framework::native_throwable_sdk::borrowed_readout(&failure)
                    .and_then(|readout| unsafe { readout.root() })
                    .and_then(|view| unsafe { (&*view.description).message() })
                    .map(String::from_utf16_lossy);
                Status::new_exception_str(binder::ExceptionCode::ILLEGAL_ARGUMENT, message)
            } else {
                Status::from(StatusCode::UNKNOWN_ERROR)
            };
            native_framework::native_binder_failure_sdk::callback_failure_with_status(failure, status)
        }
        DisplayQueryError::Access(native_framework::native_display_client::AccessError::ColorSpace(error)) => {
            let readout = error.readout();
            let wire = error.into_wire();
            // NativeAllocation=IllegalArgumentException; InvalidOrdinal=AIOOBE is unencodable.
            unsafe { leaf_status(wire.exception, readout,
                (wire.kind == 2).then_some(binder::ExceptionCode::ILLEGAL_ARGUMENT)) }
        }
        DisplayQueryError::Access(native_framework::native_display_client::AccessError::Query(error)) => match error {
            native_framework::native_display_client::QueryError::Framework(error)
                | native_framework::native_display_client::QueryError::DeadSystem(error)
                | native_framework::native_display_client::QueryError::RemoteFromSystemServer(error) => error,
        },
    }
}
