// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/wm/WallpaperVisibilityListeners.java
// Copyright (C) 2017 The Android Open Source Project

//! Original WallpaperVisibilityListeners per-display membership, owned only by WMS.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::window_manager::{display_content::DisplayContent, wms_instance::WindowManagerService};
use native_framework::{native_handler_runtime::CallbackFailure,
    native_remote_callback_list::RemoteCallbackList};
use binder::SpIBinder;
use std::sync::{Arc, Mutex};

pub(super) struct WallpaperVisibilityListeners {
    // Original SparseArray<RemoteCallbackList<IWallpaperVisibilityListener>>.
    display_listeners: Mutex<Vec<(i32, Arc<RemoteCallbackList>)>>,
}
impl WallpaperVisibilityListeners {
    pub(super) fn new() -> Self { Self { display_listeners: Mutex::new(Vec::new()) } }
    pub(super) fn register(&self, id: i32, listener: Option<SpIBinder>)
        -> Result<(), CallbackFailure> {
        let list = {
            let mut displays = self.display_listeners.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some((_, list)) = displays.iter().find(|(display, _)| *display == id) {
                list.clone()
            } else {
                let list = RemoteCallbackList::new();
                displays.push((id, list.clone()));
                list
            }
        };
        let listener = listener.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        list.register(listener).map_err(
            native_framework::native_binder_failure_sdk::status_to_callback_failure)?;
        Ok(())
    }

    pub(super) fn unregister(&self, id: i32, listener: Option<&SpIBinder>)
        -> Result<(), CallbackFailure> {
        if let Some(list) = self.listeners(id) {
            let listener = listener.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            list.unregister(listener).map_err(
                native_framework::native_binder_failure_sdk::status_to_callback_failure)?;
        }
        Ok(())
    }

    fn listeners(&self, id: i32) -> Option<Arc<RemoteCallbackList>> {
        self.display_listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter().find(|(display, _)| *display == id).map(|(_, list)| list.clone())
    }

    fn notify_changed(&self, display: &DisplayContent) -> Result<(), CallbackFailure> {
        let id = display.display_id_for_root();
        let visible = display.wallpaper_controller_for_window()?.is_wallpaper_visible_for_placement()
            .map_err(crate::window_manager::display_area::ordering_failure)?;
        let Some(listeners) = self.listeners(id) else { return Ok(()); };
        let snapshot = listeners.begin_broadcast_explicit_typed()
            .map_err(WindowManagerService::broadcast_failure)?;
        // Original reverse broadcast; finishBroadcast is not a finally on unchecked failures.
        for listener in snapshot.callbacks().iter().rev() {
            if !listener.is_remote() {
                return Err(crate::window_manager::display_area::ordering_failure(
                    "WallpaperVisibilityListener local direct interface is not paired"));
            }
            let result = native_framework::native_binder_failure_sdk::transact_with_descriptor(listener,
                &"android.view.IWallpaperVisibilityListener".to_utf16_vec(),
                binder::binder_impl::FIRST_CALL_TRANSACTION, binder::binder_impl::FLAG_ONEWAY,
                false, |mut parcel| {
                    native_framework::native_binder_failure_sdk::write_int(&mut parcel, i32::from(visible))?;
                    native_framework::native_binder_failure_sdk::write_int(&mut parcel, id)
                });
            if let Err(failure) = result {
                if !failure.remote_exception { return Err(failure.failure); }
            }
        }
        snapshot.finish_typed().map_err(WindowManagerService::broadcast_failure)
    }
}
impl WindowManagerService {
    // All callers are the original DisplayContent traversal under mGlobalLock.
    pub(in crate::window_manager) fn notify_wallpaper_visibility_changed(&self, display: &DisplayContent)
        -> Result<(), CallbackFailure> {
        self.wallpaper_visibility_listeners.notify_changed(display)
    }
}
