// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original LauncherActivityInterface.INSTANCE, with its original superclass
//! constructor fields. This class is not initialized eagerly by Application.
use super::base_activity_interface::BaseActivityInterface;
use std::sync::{Arc, Mutex};
pub struct LauncherActivityInterface {
    pub base: Arc<BaseActivityInterface>,
    _on_init_background_state_ui: Mutex<Option<native_application_abi::LocalFieldValue>>,
}
pub struct LauncherActivityInterfaceClassFields {
    instance: once_cell::sync::OnceCell<Arc<LauncherActivityInterface>>,
}
impl LauncherActivityInterface{
    /// Original MAIN receiver call. The actual ActivityTracker Weak.get result
    /// holds the SAME complete Launcher through virtual call.
    pub unsafe fn on_assistant_visibility_changed(&self,visibility:f32)->Result<(),native_handler_runtime::CallbackFailure>{
        let Some(activity)=crate::launcher::Launcher::created_activity()?else{return Ok(());};
        unsafe { activity.with_activity(|activity|activity.on_assistant_visibility_changed(visibility)) }
    }
}
impl LauncherActivityInterfaceClassFields {
    pub fn new() -> Self {
        Self {
            instance: once_cell::sync::OnceCell::new(),
        }
    }
    pub fn instance(&self) -> Arc<LauncherActivityInterface> {
        self.instance
            .get_or_init(|| {
                Arc::new(LauncherActivityInterface {
                    base: Arc::new(BaseActivityInterface::launcher()),
                    _on_init_background_state_ui: Mutex::new(None),
                })
            })
            .clone()
    }
}
