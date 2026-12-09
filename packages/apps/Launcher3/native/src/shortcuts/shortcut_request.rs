// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original initial ShortcutRequest with no package/ids/activity constraint.
use native_application_client::InwardApplicationContext;
use native_context_sdk::{Context,ShortcutInfo};
use native_handler_runtime::CallbackFailure;

pub const ALL:i32=11;
pub const PINNED:i32=2;
pub struct QueryResult { pub shortcuts:Vec<ShortcutInfo>,pub was_success:bool }
pub struct ShortcutRequest { context:InwardApplicationContext,user:i32 }
impl ShortcutRequest {
    pub fn new(context:&InwardApplicationContext,user:i32)->Self{Self{context:context.clone(),user}}
    pub fn query(&self,flags:i32)->Result<QueryResult,CallbackFailure>{
        // GO_DISABLE_WIDGETS is the original selected false. The default
        // ShortcutQuery's only changed field here is its actual queryFlags.
        let application=self.context.rooted()?;
        let result=Context::from(&application).launcher_apps()
            .and_then(|apps|apps.shortcuts(flags,Some(self.user)));
        match result {
            Ok(shortcuts)=>Ok(QueryResult{shortcuts,was_success:true}),
            Err(original) if super::super::util::package_manager_helper::is_shortcut_query_failure(&original)=>{
                crate::util::package_manager_helper::log_shortcut_failure("ShortcutRequest",
                    "Failed to query for shortcuts",&original)?;
                Ok(QueryResult{shortcuts:Vec::new(),was_success:false})
            },
            Err(original)=>Err(original),
        }
    }
}
