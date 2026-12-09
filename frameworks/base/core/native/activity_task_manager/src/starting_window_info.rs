// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original android.window.StartingWindowInfo Binder value. WMS's Task.getStartingWindowInfo
//! produces it under the global lock and ITaskOrganizer.addStartingWindow carries it to
//! Shell. Window insets/layout params, TaskSnapshot and the windowless root/callback are
//! produced only by snapshot, windowless or created-activity paths that are not paired;
//! the producer fails there, so this codec writes them null and rejects nonnull reads.
#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
use crate::native_activity_task_manager_framework::task_organizer::RunningTaskInfo;
use binder::SpIBinder;
use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy;
use native_binder_failure_sdk::status_to_callback_failure;
use native_handler_runtime::CallbackFailure;
use crate::native_package_manager_internal_client::ResolvedActivity;
use std::sync::{Arc, Mutex};

/// Original STARTING_WINDOW_TYPE_NONE.
pub const STARTING_WINDOW_TYPE_NONE: i32 = 0;
/// Original STARTING_WINDOW_TYPE_SPLASH_SCREEN.
pub const STARTING_WINDOW_TYPE_SPLASH_SCREEN: i32 = 1;
/// Original STARTING_WINDOW_TYPE_SNAPSHOT.
pub const STARTING_WINDOW_TYPE_SNAPSHOT: i32 = 2;
/// Original STARTING_WINDOW_TYPE_SOLID_COLOR_SPLASH_SCREEN.
pub const STARTING_WINDOW_TYPE_SOLID_COLOR_SPLASH_SCREEN: i32 = 3;
/// Original STARTING_WINDOW_TYPE_LEGACY_SPLASH_SCREEN.
pub const STARTING_WINDOW_TYPE_LEGACY_SPLASH_SCREEN: i32 = 4;
/// Original STARTING_WINDOW_TYPE_WINDOWLESS.
pub const STARTING_WINDOW_TYPE_WINDOWLESS: i32 = 5;

/// Original TYPE_PARAMETER_NEW_TASK.
pub const TYPE_PARAMETER_NEW_TASK: i32 = 0x0000_0001;
/// Original TYPE_PARAMETER_TASK_SWITCH.
pub const TYPE_PARAMETER_TASK_SWITCH: i32 = 0x0000_0002;
/// Original TYPE_PARAMETER_PROCESS_RUNNING.
pub const TYPE_PARAMETER_PROCESS_RUNNING: i32 = 0x0000_0004;
/// Original TYPE_PARAMETER_ALLOW_TASK_SNAPSHOT.
pub const TYPE_PARAMETER_ALLOW_TASK_SNAPSHOT: i32 = 0x0000_0008;
/// Original TYPE_PARAMETER_ACTIVITY_CREATED.
pub const TYPE_PARAMETER_ACTIVITY_CREATED: i32 = 0x0000_0010;
/// Original TYPE_PARAMETER_USE_SOLID_COLOR_SPLASH_SCREEN.
pub const TYPE_PARAMETER_USE_SOLID_COLOR_SPLASH_SCREEN: i32 = 0x0000_0020;
/// Original TYPE_PARAMETER_ACTIVITY_DRAWN.
pub const TYPE_PARAMETER_ACTIVITY_DRAWN: i32 = 0x0000_0040;
/// Original TYPE_PARAMETER_ALLOW_HANDLE_SOLID_COLOR_SCREEN.
pub const TYPE_PARAMETER_ALLOW_HANDLE_SOLID_COLOR_SCREEN: i32 = 0x0000_0080;
/// Original TYPE_PARAMETER_WINDOWLESS.
pub const TYPE_PARAMETER_WINDOWLESS: i32 = 0x0000_0100;
/// Original TYPE_PARAMETER_LEGACY_SPLASH_SCREEN.
pub const TYPE_PARAMETER_LEGACY_SPLASH_SCREEN: i32 = 0x8000_0000_u32 as i32;

/// Original WindowInsets.Type.defaultVisible(): every type except IME.
pub const DEFAULT_VISIBLE_TYPES: i32 = !8;

/// Original public fields reached by the splash-screen producer and Shell.
pub struct StartingWindowInfo {
    /// Original @NonNull taskInfo, written with writeTypedObject.
    pub task_info: Option<Arc<RunningTaskInfo>>,
    /// Original nullable targetActivityInfo; same ActivityRecord.info locally.
    pub target_activity_info: Option<Arc<Mutex<ResolvedActivity>>>,
    /// Original startingWindowTypeParameter.
    pub starting_window_type_parameter: i32,
    /// Original splashScreenThemeResId.
    pub splash_screen_theme_res_id: i32,
    /// Original isKeyguardOccluded.
    pub is_keyguard_occluded: bool,
    /// Original requestedVisibleTypes.
    pub requested_visible_types: i32,
    /// Original appToken, the ActivityRecord token.
    pub app_token: Option<SpIBinder>,
}

fn unpaired(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message))
}
fn write_int(parcel: &mut BorrowedParcel<'_>, value: i32) -> Result<(), CallbackFailure> {
    proxy::write_int(parcel, value).map_err(status_to_callback_failure)
}

impl StartingWindowInfo {
    /// Original no-argument constructor followed by Task.getStartingWindowInfo's writes.
    pub fn new(task_info: Arc<RunningTaskInfo>) -> Self {
        Self { task_info: Some(task_info), target_activity_info: None,
            starting_window_type_parameter: 0, splash_screen_theme_res_id: 0,
            is_keyguard_occluded: false, requested_visible_types: DEFAULT_VISIBLE_TYPES, app_token: None }
    }

    /// Original allowHandleSolidColorSplashScreen.
    pub fn allow_handle_solid_color_splash_screen(&self) -> bool {
        self.starting_window_type_parameter & TYPE_PARAMETER_ALLOW_HANDLE_SOLID_COLOR_SCREEN != 0
    }

    /// Original writeToParcel field order.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>, flags: i32) -> Result<(), CallbackFailure> {
        match &self.task_info {
            Some(info) => { write_int(parcel, 1)?; crate::native_activity_task_manager_framework::task_info_parcel::write(info, parcel, flags)?; }
            None => write_int(parcel, 0)?,
        }
        crate::native_activity_task_manager_framework::task_info_parcel::write_activity_info_typed(parcel, self.target_activity_info.as_ref())?;
        write_int(parcel, self.starting_window_type_parameter)?;
        write_int(parcel, 0)?; // topOpaqueWindowInsetsState
        write_int(parcel, 0)?; // topOpaqueWindowLayoutParams
        write_int(parcel, 0)?; // mainWindowLayoutParams
        write_int(parcel, self.splash_screen_theme_res_id)?;
        write_int(parcel, i32::from(self.is_keyguard_occluded))?;
        write_int(parcel, 0)?; // taskSnapshot
        write_int(parcel, self.requested_visible_types)?;
        native_binder_failure_sdk::write_strong_binder(parcel, self.app_token.as_ref())?;
        native_binder_failure_sdk::write_strong_binder(parcel, None)?; // windowlessStartingSurfaceCallback
        write_int(parcel, 0) // rootSurface
    }

    /// Original readFromParcel through CREATOR in the receiving organizer process.
    pub fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Self, CallbackFailure> {
        let task_info = crate::native_activity_task_manager_framework::task_info_parcel::read_typed(parcel)?;
        let target_activity_info = crate::native_activity_task_manager_framework::task_info_parcel::read_activity_info_typed(parcel)?;
        let starting_window_type_parameter = proxy::read_int(parcel);
        if proxy::read_int(parcel) != 0 || proxy::read_int(parcel) != 0 || proxy::read_int(parcel) != 0 {
            return Err(unpaired("StartingWindowInfo nonnull InsetsState/LayoutParams reader is not paired"));
        }
        let splash_screen_theme_res_id = proxy::read_int(parcel);
        let is_keyguard_occluded = proxy::read_int(parcel) != 0;
        if proxy::read_int(parcel) != 0 {
            return Err(unpaired("StartingWindowInfo nonnull TaskSnapshot reader is not paired"));
        }
        let requested_visible_types = proxy::read_int(parcel);
        let app_token = proxy::read_strong_binder(parcel);
        if proxy::read_strong_binder(parcel).is_some() || proxy::read_int(parcel) != 0 {
            return Err(unpaired("StartingWindowInfo windowless callback/rootSurface reader is not paired"));
        }
        Ok(Self { task_info, target_activity_info, starting_window_type_parameter,
            splash_screen_theme_res_id, is_keyguard_occluded, requested_visible_types, app_token })
    }
}
