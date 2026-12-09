// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Launcher and QuickstepLauncher state on their original Activity/Window and MAIN.
use super::Launcher;
use crate::abstract_floating_view::{TYPE_ALL, TYPE_REBIND_SAFE, TYPE_WIDGETS_FULL_SHEET};
use crate::launcher_state::LauncherState;
use crate::util::int_set::IntSet;
use native_application_abi::Reference;
use native_bundle_object_client::Bundle;
use native_configuration_client::Configuration;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, rc::Rc};

type Result<T = ()> = std::result::Result<T, CallbackFailure>;

const RUNTIME_STATE: &str = "launcher.state";
const PENDING_REQUEST_ARGS: &str = "launcher.request_args";
const PENDING_REQUEST_CODE: &str = "launcher.request_code";
const PENDING_ACTIVITY_RESULT: &str = "launcher.activity_result";
const WIDGET_PANEL: &str = "launcher.widget_panel";
const CURRENT_SCREEN_IDS: &str = "launcher.current_screen_ids";
const PENDING_SPLIT_SELECT_INFO: &str = "launcher.pending_split_select_info";
const CONFIG_UI_MODE: u32 = 0x0200;

struct NonConfigInstance {
    configuration: Configuration,
}

// API: M:android.app.Activity#onRetainNonConfigurationInstance()
unsafe extern "C" fn retain_non_config(data: *const c_void) {
    unsafe { Rc::increment_strong_count(data.cast::<NonConfigInstance>()) };
}

// API: M:android.app.Activity#onRetainNonConfigurationInstance()
unsafe extern "C" fn release_non_config(data: *const c_void) {
    unsafe { Rc::decrement_strong_count(data.cast::<NonConfigInstance>()) };
}

fn borrowed_bundle(state: &native_application_abi::ActivitySavedState) -> Result<Bundle> {
    Bundle::from_activity_state(state)
        .ok_or_else(|| crate::boundary("Launcher instance state did not come from the Activity Bundle owner"))
}

impl Launcher {
    pub(crate) fn retain_non_configuration_instance(&self) -> Result<Reference> {
        let configuration = self.old_configuration.borrow().clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.copy_of()?;
        Ok(unsafe { Reference::from_class_parts(
            Rc::into_raw(Rc::new(NonConfigInstance { configuration })).cast(),
            retain_non_config,
            release_non_config, native_application_abi::ReferenceClass::LAUNCHER_NON_CONFIG) })
    }

    fn restore_state_after_ui_mode_change(&self) -> Result<bool> {
        let Some(retained) = self.base.last_non_configuration_instance()? else { return Ok(false); };
        if !retained.has_class(native_application_abi::ReferenceClass::LAUNCHER_NON_CONFIG) {
            return Err(native_throwable_sdk::class_cast_message(None));
        }
        let retained = unsafe { &*retained.as_ptr().cast::<NonConfigInstance>() };
        let now = self.old_configuration.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(retained.configuration.diff(&now)? & CONFIG_UI_MODE != 0)
    }

    pub(crate) fn save_instance_state_reference(&self, state: Option<&native_application_abi::ActivitySavedState>) -> Result {
        let workspace = self.workspace()?;
        let screens =
            workspace.acquire_on_owner()?.fields().screen_order()?.current_page_screen_ids()?
;
        let state = state.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let bundle = borrowed_bundle(state)?;
        bundle.put_int_array(Some(CURRENT_SCREEN_IDS), Some(screens.values()))?;
        self.save_launcher_state(&bundle, state)
    }

    pub(super) fn save_instance_state(&self, bundle: &Bundle) -> Result {
        let state = bundle.activity_saved_state();
        self.save_instance_state_reference(Some(&state))
    }

    fn save_launcher_state(&self, bundle: &Bundle, saved_state: &native_application_abi::ActivitySavedState) -> Result {
        let state = self.state_manager()?.state();
        bundle.put_int(Some(RUNTIME_STATE), state.saved_ordinal())?;
        if self.top_open_floating_view(TYPE_WIDGETS_FULL_SHEET)?.is_some() {
            return Err(crate::boundary("Launcher WidgetsFullSheet hierarchy snapshot is unavailable"));
        }
        bundle.remove(Some(WIDGET_PANEL))?;
        self.close_open_floating_views(self.is_started() && self.force_invisible.get() == 0,
            TYPE_ALL & !TYPE_REBIND_SAFE)?;
        self.finish_auto_cancel_action_mode()?;
        if self.pending_request_args.borrow().is_some() {
            return Err(crate::boundary("Launcher pending request Parcelable write is unavailable"));
        }
        bundle.put_int(Some(PENDING_REQUEST_CODE), self.pending_activity_request_code.get())?;
        if self.pending_activity_result.borrow().is_some() {
            return Err(crate::boundary("Launcher pending activity result Parcelable write is unavailable"));
        }
        self.base.on_save_instance_state(Some(saved_state))?;
        let overlay = self.overlay_manager.borrow().clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        overlay.on_activity_save_instance_state(self, bundle);
        if self.state_manager()?.state() == LauncherState::OverviewSplitSelect {
            return Err(crate::boundary("Quickstep split selection state producer is unavailable"));
        }
        Ok(())
    }

    pub(super) unsafe fn restore_launcher_state(&self, saved: Option<&native_application_abi::ActivitySavedState>, handled: bool) -> Result {
        let Some(saved) = saved else { return Ok(()); };
        let bundle = borrowed_bundle(saved)?;
        if handled {
            bundle.remove(Some(RUNTIME_STATE))?;
        }
        let ordinal = bundle.get_int(RUNTIME_STATE, LauncherState::Normal.saved_ordinal())?;
        let state = LauncherState::from_saved_ordinal(ordinal)?;
        if self.restore_state_after_ui_mode_change()? || !state.should_disable_restore()? {
            unsafe { self.state_manager()?.go_to_state(state) }?;
        }
        if bundle.contains_key(Some(PENDING_REQUEST_ARGS))? {
            return Err(crate::boundary("Launcher pending request Parcelable restore is unavailable"));
        }
        self.pending_activity_request_code.set(bundle.get_int(PENDING_REQUEST_CODE, 0)?);
        if bundle.contains_key(Some(PENDING_ACTIVITY_RESULT))? {
            return Err(crate::boundary("Launcher pending activity result Parcelable restore is unavailable"));
        }
        if bundle.contains_key(Some(WIDGET_PANEL))? {
            return Err(crate::boundary("Launcher WidgetsFullSheet hierarchy restoration is unavailable"));
        }
        Ok(())
    }

    pub(super) fn restore_synchronously_bound_pages(&self, saved: Option<&native_application_abi::ActivitySavedState>) -> Result {
        let Some(saved) = saved else { return Ok(()); };
        let bundle = borrowed_bundle(saved)?;
        if let Some(ids) = bundle.get_int_array(Some(CURRENT_SCREEN_IDS))? {
            *self.binding_fields.pages_to_bind_synchronously.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = IntSet::wrap_values(ids);
        }
        Ok(())
    }

    pub(super) fn check_pending_split_state(&self, saved: Option<&native_application_abi::ActivitySavedState>) -> Result {
        if let Some(saved) = saved {
            if borrowed_bundle(saved)?.get_binder(Some(PENDING_SPLIT_SELECT_INFO))?.is_some() {
                return Err(crate::boundary("Quickstep split selection state receiver is unavailable"));
            }
        }
        Ok(())
    }

    pub(crate) fn restore_instance_state_reference(&self, state: Option<&native_application_abi::ActivitySavedState>) -> Result {
        self.base.on_restore_instance_state(state)?;
        let bound_pages = self.binding_fields.synchronously_bound_pages.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let workspace = self.workspace()?.acquire_on_owner()?;
        let order = workspace.fields().screen_order()?;
        for &id in bound_pages.values() {
            let index = order.index_of(id)?;
            if index >= 0 {
                workspace.fields().restore_instance_state_for_child(workspace.view(), index)?;
            }
        }
        Ok(())
    }
}
