// Copyright (C) 2023 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Selected original WallpaperDisplayHelper operations. Display objects and
//! refreshes remain in the same Context DisplayManager/Global authority.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::wallpaper::data::DisplayData;
use native_framework::native_context_impl::NativeContextDisplayManager;
use native_framework::native_display_info::DisplayInfo;
use native_framework::native_display_manager_global::{display_query_failure, get_display_info};
use native_handler_runtime::CallbackFailure;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

pub(super) struct WallpaperDisplayHelper {
    manager: NativeContextDisplayManager,
    window: Option<Arc<crate::window_manager::window_manager_local_service::WindowManagerInternal>>,
    data: Mutex<BTreeMap<i32, Arc<Mutex<DisplayData>>>>,
}
fn get_failure(error: native_framework::native_display_manager_client::GetDisplayError<String>)
    -> CallbackFailure {
    use native_framework::native_display_manager_client::GetDisplayError;
    match error {
        GetDisplayError::Query(error) => display_query_failure(error),
        GetDisplayError::Context(error) | GetDisplayError::Resources(error) =>
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,error)),
    }
}
pub(super) fn null_pointer() -> CallbackFailure {
    native_throwable_sdk::null_pointer_message(None)
}
impl WallpaperDisplayHelper {
    pub fn new(manager: NativeContextDisplayManager,
        window:Option<Arc<crate::window_manager::window_manager_local_service::WindowManagerInternal>>) -> Self {
        // Original constructor receives the already acquired same manager,
        // after the service registered its nullable-Handler display listener.
        Self { manager, window, data: Mutex::new(BTreeMap::new()) }
    }
    pub fn displays(&self)->Result<Vec<native_framework::native_display_client::Display>,CallbackFailure> {
        use native_framework::native_display_manager_client::GetDisplaysError;
        self.manager.get_displays().map_err(|error| match error {
            GetDisplaysError::Query(error)=>native_framework::native_display_manager_global::display_query_failure(error),
            GetDisplaysError::Display(error)=>get_failure(error),
        })
    }
    pub fn is_valid_display(&self,id:i32)->Result<bool,CallbackFailure>{
        Ok(self.manager.get_display(id).map_err(get_failure)?.is_some())
    }
    pub fn is_usable(&self,id:i32,uid:i32)->Result<bool,CallbackFailure> {
        let display=self.manager.get_display(id).map_err(get_failure)?;
        self.is_usable_display(display.as_ref(),uid)
    }
    pub fn is_usable_display(&self,display:Option<&native_framework::native_display_client::Display>,uid:i32)
        ->Result<bool,CallbackFailure> {
        let Some(display)=display else { return Ok(false); };
        // Service and Frame are the same platform build. This original Global
        // producer projects its own retained Display; no TestApi C entry point
        // or refreshed DisplayInfo stands in for mFlags/mOwnerUid.
        if !native_framework::native_display_manager_global::display_has_access(display,uid)
            .map_err(|error| match error {
                native_framework::native_display_client::AccessError::Query(error) =>
                    native_framework::native_display_manager_global::display_query_failure(error),
                native_framework::native_display_client::AccessError::ColorSpace(error) =>
                    error.into_callback_failure(),
            })? { return Ok(false); }
        let id=display.id();
        if id==0 { return Ok(true); }
        let _identity=native_framework::native_binder_process::BinderCallingIdentity::clear();
        self.window.as_ref().ok_or_else(null_pointer)?.should_show_system_decor_on_display(id)
    }
    // Original caller holds WallpaperManagerService.mLock. The small representation
    // mutexes below do not extend that lock into Display/Throwable foreign calls.
    pub fn get_or_create(&self,id: i32) -> Result<Arc<Mutex<DisplayData>>,CallbackFailure> {
        if let Some(data) = self.data.lock().unwrap().get(&id).cloned() { return Ok(data); }
        let data=Arc::new(Mutex::new(DisplayData::new()));
        self.ensure_sane(&data,id)?;
        self.data.lock().unwrap().insert(id,data.clone());
        Ok(data)
    }
    pub fn ensure_sane(&self,data:&Mutex<DisplayData>,id:i32)->Result<(),CallbackFailure> {
        let base=self.maximum_size_dimension(id)?;
        let mut data=data.lock().unwrap();
        if data.width<base { data.width=base; }
        if data.height<base { data.height=base; }
        Ok(())
    }
    pub fn maximum_size_dimension(&self,id:i32)->Result<i32,CallbackFailure> {
        let mut display=self.manager.get_display(id).map_err(get_failure)?;
        if display.is_none() {
            let callers=native_framework::native_debug_callers::get_callers(4)?;
            let mut message=format!("Invalid displayId={id} ").to_utf16_vec();
            message.extend_from_slice(&callers);
            native_framework::native_log_output::warning_nullable(
                native_framework::native_log_output::SYSTEM,
                Some(&"WallpaperDisplayHelper".to_utf16_vec()),Some(&message))?;
            display=self.manager.get_display(0).map_err(get_failure)?;
        }
        let display = display.ok_or_else(null_pointer)?;
        let mut info = DisplayInfo::default();
        get_display_info(&display, &mut info).map_err(display_query_failure)?;
        Ok(info.logical_width.max(info.logical_height))
    }
    pub fn display_info(&self, id: i32) -> Result<DisplayInfo, CallbackFailure> {
        let display = self.manager.get_display(id).map_err(get_failure)?.ok_or_else(null_pointer)?;
        let mut info = DisplayInfo::default();
        let valid = get_display_info(&display, &mut info).map_err(display_query_failure)?;
        // The wallpaper helper only commits the refreshed value from a valid display.
        Ok(if valid { info } else { DisplayInfo::default() })
    }
    pub fn remove(&self,id:i32) { let removed=self.data.lock().unwrap().remove(&id);drop(removed); }
}
