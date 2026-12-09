// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original FallbackActivityInterface.INSTANCE and its empty assistant override.
use super::{base_activity_interface::BaseActivityInterface,fallback::recents_state::RecentsState};
use native_handler_runtime::CallbackFailure;
use std::{sync::{Arc,Mutex},};
pub struct FallbackActivityInterface{
    pub base:BaseActivityInterface<Arc<RecentsState>>,
    on_init_background_state_ui:Mutex<Option<native_application_abi::LocalFieldValue>>,
}
pub struct FallbackActivityInterfaceClassFields{instance:once_cell::sync::OnceCell<Arc<FallbackActivityInterface>>}
impl FallbackActivityInterfaceClassFields{
    pub fn new()->Self{Self{instance:once_cell::sync::OnceCell::new()}}
    pub fn instance(&self)->Result<Arc<FallbackActivityInterface>,CallbackFailure>{
        self.instance.get_or_try_init(||{
            let fields=crate::image::class_fields()?;
            let states=fields.recents_state_fields.states();
            Ok(Arc::new(FallbackActivityInterface{base:BaseActivityInterface::with_states(false,states[0].clone(),states[2].clone()),
                on_init_background_state_ui:Mutex::new(None)}))
        }).cloned()
    }
}
impl FallbackActivityInterface{
    pub fn on_assistant_visibility_changed(&self,_visibility:f32)->Result<(),CallbackFailure>{
        // This is the actual original empty override, not a missing provider.
        Ok(())
    }
}
