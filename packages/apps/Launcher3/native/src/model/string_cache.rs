// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original StringCache fields copied by BaseLauncherBinder, with null distinct
//! from a resource's legitimate empty text. Loading stays at the model's real caller.
#[derive(Clone, Default)]
pub struct StringCache {
    pub work_profile_edu: Option<Vec<u16>>,
    pub work_profile_edu_accept: Option<Vec<u16>>,
    pub work_profile_paused_title: Option<Vec<u16>>,
    pub work_profile_paused_description: Option<Vec<u16>>,
    pub work_profile_pause_button: Option<Vec<u16>>,
    pub work_profile_enable_button: Option<Vec<u16>>,
    pub all_apps_work_tab: Option<Vec<u16>>,
    pub all_apps_personal_tab: Option<Vec<u16>>,
    pub all_apps_work_tab_accessibility: Option<Vec<u16>>,
    pub all_apps_personal_tab_accessibility: Option<Vec<u16>>,
    pub work_folder_name: Option<Vec<u16>>,
    pub widgets_work_tab: Option<Vec<u16>>,
    pub widgets_personal_tab: Option<Vec<u16>>,
    pub disabled_by_admin_message: Option<Vec<u16>>,
}

impl StringCache {
    /// Original loadStrings on BgDataModel's SAME StringCache object. Each
    /// field is assigned after its own Android call, preserving a failed load's
    /// committed prefix without holding native model storage over a Supplier.
    pub(crate) fn load_strings(context:&native_application_client::InwardApplicationContext,
        data:&super::bg_data_model::BgDataModel)->Result<(),native_handler_runtime::CallbackFailure>{
        let application=context.rooted()?;
        let sdk=native_context_sdk::Context::from(&application);
        macro_rules! set {
            ($field:ident,$key:literal,$resource:ident)=>{{
                let value=enterprise_string(&sdk,$key,||string(&sdk,crate::r::$resource))?;
                let retired=std::mem::replace(&mut data.state().string_cache.$field,value);
                drop(retired);
            }};
        }
        set!(work_profile_edu,"Launcher.WORK_PROFILE_EDU",WORK_PROFILE_EDU_WORK_APPS);
        set!(work_profile_edu_accept,"Launcher.WORK_PROFILE_EDU_ACCEPT",WORK_PROFILE_EDU_ACCEPT);
        set!(work_profile_paused_title,"Launcher.WORK_PROFILE_PAUSED_TITLE",WORK_APPS_PAUSED_TITLE);
        let description=enterprise_string(&sdk,"Launcher.WORK_PROFILE_PAUSED_DESCRIPTION",||{
            if crate::utilities::Utilities::get()?.atleast_u{
                let manager=sdk.device_policy_manager().map_err(native_context_sdk::Error::into_callback_failure)?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let unavailable=manager.managed_subscriptions_policy_type()?==1;
                string(&sdk,if unavailable{crate::r::WORK_APPS_PAUSED_TELEPHONY_UNAVAILABLE_BODY}
                    else{crate::r::WORK_APPS_PAUSED_INFO_BODY})
            }else{string(&sdk,crate::r::WORK_APPS_PAUSED_BODY)}
        })?;
        let retired=std::mem::replace(&mut data.state().string_cache.work_profile_paused_description,description);
        drop(retired);
        set!(work_profile_pause_button,"Launcher.WORK_PROFILE_PAUSE_BUTTON",WORK_APPS_PAUSE_BTN_TEXT);
        set!(work_profile_enable_button,"Launcher.WORK_PROFILE_ENABLE_BUTTON",WORK_APPS_ENABLE_BTN_TEXT);
        set!(all_apps_work_tab,"Launcher.ALL_APPS_WORK_TAB",ALL_APPS_WORK_TAB);
        set!(all_apps_personal_tab,"Launcher.ALL_APPS_PERSONAL_TAB",ALL_APPS_PERSONAL_TAB);
        set!(all_apps_work_tab_accessibility,"Launcher.ALL_APPS_WORK_TAB_ACCESSIBILITY",ALL_APPS_BUTTON_WORK_LABEL);
        set!(all_apps_personal_tab_accessibility,"Launcher.ALL_APPS_PERSONAL_TAB_ACCESSIBILITY",ALL_APPS_BUTTON_PERSONAL_LABEL);
        set!(work_folder_name,"Launcher.WORK_FOLDER_NAME",WORK_FOLDER_NAME);
        set!(widgets_work_tab,"Launcher.WIDGETS_WORK_TAB",WIDGETS_FULL_SHEET_WORK_TAB);
        set!(widgets_personal_tab,"Launcher.WIDGETS_PERSONAL_TAB",WIDGETS_FULL_SHEET_PERSONAL_TAB);
        set!(disabled_by_admin_message,"Launcher.DISABLED_BY_ADMIN_MESSAGE",MSG_DISABLED_BY_ADMIN);
        Ok(())
    }
}
fn enterprise_string(context:&native_context_sdk::Context,
    id:&str,mut default:impl FnMut()->Result<Option<Vec<u16>>,native_handler_runtime::CallbackFailure>)
    ->Result<Option<Vec<u16>>,native_handler_runtime::CallbackFailure>{
    if !crate::utilities::Utilities::get()?.atleast_t{return default();}
    let manager=context.device_policy_manager().map_err(native_context_sdk::Error::into_callback_failure)?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    manager.resource_string(Some(id),default)
}
fn string(context:&native_context_sdk::Context,id:u32)->Result<Option<Vec<u16>>,native_handler_runtime::CallbackFailure>{
    context.context_resources().map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?.text(id).map(Some)
        .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)
}
