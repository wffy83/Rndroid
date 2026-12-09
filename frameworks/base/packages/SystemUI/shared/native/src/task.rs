// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original shared.recents.model.Task.TaskKey constructor used by cache
//! invalidation. This is the original key, not a cache-local ID/DTO substitute.
use native_component_name_sdk::ComponentName;
use native_intent_sdk::Intent;
use std::sync::Arc;
/// Original Task.TaskKey value and cached constructor hash, not a cache-local DTO.
pub struct TaskKey{
    /// Original task ID.
    pub id:i32,
    /// Original windowing mode.
    pub windowing_mode:i32,
    /// Same nullable base Intent object.
    pub base_intent:Option<Intent>,
    /// Same nullable source ComponentName object.
    pub source_component:Option<ComponentName>,
    /// Original owning user ID.
    pub user_id:i32,
    /// Original last-active timestamp.
    pub last_active_time:i64,
    /// Original display ID, zero before a separate assignment.
    pub display_id:i32,hash:i32,
}
impl TaskKey{
    /// Same original six-argument constructor and Objects.hash field order.
    pub fn new(id:i32,windowing_mode:i32,intent:Option<Intent>,source_component:Option<ComponentName>,user_id:i32,last_active_time:i64)->Arc<Self>{
        // Original Objects.hash(id,windowingMode,userId). The three immutable
        // Integer hash projections remove only the VM varargs/boxing shape.
        let hash=31_i32.wrapping_add(id).wrapping_mul(31).wrapping_add(windowing_mode).wrapping_mul(31).wrapping_add(user_id);
        Arc::new(Self{id,windowing_mode,base_intent:intent,source_component,user_id,last_active_time,display_id:0,hash})
    }
    /// Original cached hash of task ID, windowing mode and user ID.
    pub fn hash_code(&self)->i32{self.hash}
}
