// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original StatefulActivity/BaseDraggingActivity virtual contract used by
//! LauncherRootView. The real Activity implements these methods on its SAME
//! fields; there is no replacement Activity, process lookup or ready state.
use crate::{device_profile::DeviceProfile,util::system_ui_controller::SystemUiControllerOwner};
use native_application_client::InwardApplicationContext;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

pub trait StatefulActivity:SystemUiControllerOwner{
    /// Same image's finite original Activity class projection. No foreign
    /// layout, class-name registry or main-local object crosses the API boundary.
    fn as_any(&self)->&dyn std::any::Any;
    fn application_context(&self)->&InwardApplicationContext;
    fn activity(&self)->&native_activity_client::Activity;
    fn device_profile(&self)->Result<Arc<DeviceProfile>,CallbackFailure>;
    fn resources(&self)->Result<native_system_resources_client::Resources,CallbackFailure>;
    fn handle_configuration_changed(&self,configuration:&native_configuration_client::Configuration)
        ->Result<(),CallbackFailure>;
    /// Original StateManager.reapplyState(cancelCurrentAnimation).
    fn reapply_state(&self,cancel_current_animation:bool)->Result<(),CallbackFailure>;
}
