// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AllApps AppInfo model object; no Context or Package authority here.
use super::item_info_with_icon::ItemInfoWithIcon;
use crate::icons::bitmap_info::BitmapInfo;
use native_component_name_sdk::ComponentName;
use native_intent_sdk::Intent;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;
enum RuntimeOperation{FlagsOr(i32),Progress(i32,i32)}
fn apply_runtime_operation(item:&mut ItemInfoWithIcon,operation:RuntimeOperation){
    match operation{
        RuntimeOperation::FlagsOr(flags)=>item.runtime_status_flags|=flags,
        RuntimeOperation::Progress(progress,status)=>item.set_progress_level(progress,status),
    }
}
// The one original AppInfo.updateRuntimeFlagsForActivityTarget algorithm. Its
// sinks are either the unescaped constructor or one brief published field store.
fn update_runtime_flags(activity:&native_context_sdk::LauncherActivityInfo,
    mut apply:impl FnMut(RuntimeOperation))->Result<(),CallbackFailure>{
    use super::item_info_with_icon::{FLAG_ADAPTIVE_ICON,FLAG_DISABLED_SUSPENDED,FLAG_SYSTEM_NO,FLAG_SYSTEM_YES};
    let application=activity.application_info();
    if crate::util::package_manager_helper::is_app_suspended(&application){
        apply(RuntimeOperation::FlagsOr(FLAG_DISABLED_SUSPENDED));
    }
    apply(RuntimeOperation::FlagsOr(if application.flags()&1==0{FLAG_SYSTEM_NO}else{FLAG_SYSTEM_YES}));
    if application.target_sdk_version()>=26&&native_process_priority_client::my_user_handle()==activity.user(){
        apply(RuntimeOperation::FlagsOr(FLAG_ADAPTIVE_ICON));
    }
    let progress=crate::util::package_manager_helper::loading_progress(activity)?;
    apply(RuntimeOperation::Progress(progress,2));Ok(())
}

pub struct AppInfo {
    pub icon_info: ItemInfoWithIcon,
    pub intent: Option<Intent>,
    pub component_name: Option<ComponentName>,
    pub section_name: Vec<u16>,
    pub uid: i32,
}
impl AppInfo {
    /// Original LauncherActivityInfo constructor. No Context is retained by
    /// this model value; the Binder result and all Info objects stay in Frame.
    pub fn from_activity(info: &native_context_sdk::LauncherActivityInfo, user: &native_user_handle_sdk::UserHandle,
        quiet_mode_enabled: bool) -> Result<Self, CallbackFailure> {
        super::item_info::ItemInfo::initialize_class()?;
        // ItemInfo's Process user initializer precedes ItemInfoWithIcon's
        // LOW_RES_INFO initializer, before the AppInfo constructor body.
        let process_user = native_process_priority_client::my_user_handle();
        let mut result = Self::new(process_user, BitmapInfo::low_res_info)?;
        result.component_name = Some(info.component_name());
        result.icon_info.info.container = crate::launcher_settings::CONTAINER_ALL_APPS;
        let user = super::item_info::ItemUser::new(user.clone())?;
        let retired = result.icon_info.info.set_user(user);
        drop(retired);
        // makeLaunchIntent(LauncherActivityInfo) reads the component again at
        // its original call point; no flag is hidden in the Intent factory.
        result.intent = Some(Self::make_launch_intent(Some(&info.component_name()))?);
        if quiet_mode_enabled {
            result.icon_info.runtime_status_flags |= super::item_info_with_icon::FLAG_DISABLED_QUIET_USER;
        }
        result.uid = info.application_info().uid();
        Self::update_runtime_flags_for_activity_target(&mut result.icon_info, info)?;
        Ok(result)
    }

    /// Original constructor's still-unpublished mutable ItemInfoWithIcon.
    /// Published workspace objects use the short-field-loan entry below.
    pub fn update_runtime_flags_for_activity_target(item:&mut ItemInfoWithIcon,
        activity:&native_context_sdk::LauncherActivityInfo)->Result<(),CallbackFailure>{
        update_runtime_flags(activity,|operation|apply_runtime_operation(item,operation))
    }
    /// Same original static algorithm on the actual published WorkspaceItemInfo.
    /// Each flag/progress store drops its field lock BEFORE the next API/IPC.
    pub fn update_runtime_flags_for_workspace_item(
        item:&Arc<std::sync::Mutex<super::workspace_item_info::WorkspaceItemInfo>>,
        activity:&native_context_sdk::LauncherActivityInfo)->Result<(),CallbackFailure>{
        update_runtime_flags(activity,|operation|{
            let mut item=item.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            apply_runtime_operation(&mut item.icon_info,operation);
        })
    }
    pub fn make_launch_intent(component: Option<&ComponentName>) -> Result<Intent, CallbackFailure> {
        let intent = Intent::make_main_activity(component)?;
        intent.set_flags(0x1020_0000)?;
        Ok(intent)
    }
    pub fn new(process_user: i32, low_res: impl FnOnce() -> Result<Arc<BitmapInfo>, CallbackFailure>) -> Result<Self, CallbackFailure> {
        let mut icon_info = ItemInfoWithIcon::new(process_user, low_res)?;
        icon_info.info.item_type = crate::launcher_settings::ITEM_TYPE_APPLICATION;
        Ok(Self { icon_info, intent: None, component_name: None, section_name: Vec::new(), uid: -1 })
    }
}
