// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original WorkspaceItemInfo fields. Intent stays a real shared API value.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::item_info_with_icon::ItemInfoWithIcon;
use crate::icons::bitmap_info::BitmapInfo;
use native_intent_sdk::Intent;
use std::sync::Arc;

pub const FLAG_RESTORED_ICON: i32 = 1;
pub const FLAG_AUTOINSTALL_ICON: i32 = 1 << 1;
pub const FLAG_RESTORE_STARTED: i32 = 1 << 2;
pub const FLAG_SUPPORTS_WEB_UI: i32 = 1 << 3;
pub const FLAG_START_FOR_RESULT: i32 = 1 << 4;
pub struct WorkspaceItemInfo {
    pub icon_info: ItemInfoWithIcon,
    pub intent: Option<Intent>,
    pub disabled_message: Option<Vec<u16>>,
    pub status: i32,
    pub options: i32,
    pub person_keys: Vec<Vec<u16>>,
}
impl WorkspaceItemInfo {
    pub(crate) fn from_app(app: &super::app_info::AppInfo)
        -> Result<Self, native_handler_runtime::CallbackFailure> {
        let intent = super::app_info::AppInfo::make_launch_intent(app.component_name.as_ref())?;
        Ok(Self {
            icon_info: app.icon_info.clone(), intent: Some(intent), disabled_message: None,
            status: 0, options: 0, person_keys: Vec::new(),
        })
    }

    pub fn new(process_user: i32, low_res: Arc<BitmapInfo>) -> Result<Self, native_handler_runtime::CallbackFailure> {
        Self::new_deferred(process_user,||Ok(low_res))
    }
    /// Original no-arg constructor sequence: ItemInfo (including its Process
    /// UserHandle field) completes before ItemInfoWithIcon's LOW_RES_INFO field.
    /// Passing a field initializer does not evaluate it at the caller's site.
    pub fn new_deferred(process_user:i32,low_res:impl FnOnce()->Result<Arc<BitmapInfo>,native_handler_runtime::CallbackFailure>)
        ->Result<Self,native_handler_runtime::CallbackFailure>{
        let mut icon_info = ItemInfoWithIcon::new(process_user,low_res)?;
        icon_info.info.item_type = crate::launcher_settings::ITEM_TYPE_SHORTCUT;
        Ok(Self { icon_info, intent: None, disabled_message: None, status: 0,
            options: 0, person_keys: Vec::new() })
    }
    pub fn has_status_flag(&self, flag: i32) -> bool { self.status & flag != 0 }
    pub fn target_component(&self) -> Result<Option<native_component_name_sdk::ComponentName>,
        native_handler_runtime::CallbackFailure> {
        let component = self.icon_info.info.target_component(self.intent.as_ref())?;
        if component.is_none() && (self.icon_info.info.item_type == crate::launcher_settings::ITEM_TYPE_SHORTCUT
            || self.has_status_flag(FLAG_SUPPORTS_WEB_UI | FLAG_AUTOINSTALL_ICON | FLAG_RESTORED_ICON)) {
            let intent = self.intent.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            return match intent.get_package()? {
                None => Ok(None),
                Some(package) => native_component_name_sdk::ComponentName::new(Some(&package),
                    Some(&crate::icons::base_icon_cache::EMPTY_CLASS_NAME.to_utf16_vec()))
                    .map(Some),
            };
        }
        Ok(component)
    }
}
