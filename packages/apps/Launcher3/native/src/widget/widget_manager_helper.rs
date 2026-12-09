// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original WidgetManagerHelper retains the Context and its cached manager.
//! A legitimate nullable Context service is stored, not dereferenced early.
use native_application_client::InwardApplicationContext;
use native_context_sdk::{AppWidgetManager,AppWidgetProviderInfo,Context};
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;
use std::rc::Rc;
use native_activity_client::ActivitySource;
/// Original base/subclass distinction; a custom provider is not parcel-copied
/// into a fresh Framework provider or projected into an APP DTO.
pub enum ProviderInfo {
    Framework(AppWidgetProviderInfo),
    Launcher(Arc<super::launcher_app_widget_provider_info::LauncherAppWidgetProviderInfo>),
}
impl ProviderInfo {
    pub fn launcher_info(&self,context:&InwardApplicationContext)
        ->Result<Arc<super::launcher_app_widget_provider_info::LauncherAppWidgetProviderInfo>,CallbackFailure>{
        use super::launcher_app_widget_provider_info::LauncherAppWidgetProviderInfo;
        match self {
            Self::Framework(info)=>LauncherAppWidgetProviderInfo::from_provider_info(context,info),
            Self::Launcher(info)=>LauncherAppWidgetProviderInfo::from_launcher_info(info,
                crate::image::class_fields()?.invariant_device_profile(context)?.as_ref()),
        }
    }
}
pub struct WidgetManagerHelper {
    context:InwardApplicationContext,
    activity:Option<ActivitySource>,
    manager:Option<AppWidgetManager>,
}
impl WidgetManagerHelper {
    pub fn new(context:&InwardApplicationContext)->Result<Self,CallbackFailure>{
        let application=context.rooted()?;
        let manager=Context::from(&application).app_widget_manager()?;
        Ok(Self{context:context.clone(),activity:None,manager})
    }
    /// Launcher passes its SAME Activity Context, not getApplicationContext.
    /// Only its inward field metadata is stored; Launcher publishes that edge.
    pub fn new_for_activity(activity:&Rc<crate::launcher::Launcher>)->Result<Self,CallbackFailure>{
        let source=activity.activity_source()?;
        let manager = source.with_app_widget_manager(Ok)?;
        Ok(Self{context:activity.application_context().clone(),activity:Some(source),manager})
    }
    /// Same original mContext Activity edge for the enclosing field graph.
    pub fn original_activity_field(&self)->Option<&ActivitySource>{self.activity.as_ref()}
    fn with_original_manager<T>(&self,body:impl FnOnce(Option<AppWidgetManager>)->Result<T,CallbackFailure>)
        ->Result<T,CallbackFailure>{
        match &self.activity{
            Some(source) => source.with_app_widget_manager(body),
            None=>{
                let application=self.context.rooted()?;
                let result=body(Context::from(&application).app_widget_manager()?);
                drop(application);result
            },
        }
    }
    pub fn get_all_providers(&self,package:Option<&crate::model::bg_data_model::PackageUserKey>)
        ->Result<Vec<ProviderInfo>,CallbackFailure>{
        if let Some(package)=package {
            let result=self.manager.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .installed_providers_for_package(Some(&package.package_name),Some(package.user));
            return match result {
                Err(original) if native_throwable_sdk::has_catch_membership(&original,
                    native_throwable_sdk::CatchMembership::IllegalState)=>Ok(Vec::new()),
                result=>result.map(|providers|providers.into_iter().map(ProviderInfo::Framework).collect()),
            };
        }
        // Original static allWidgetsStream performs a second same-Context
        // service getter. Stream construction gets profiles/custom manager
        // before its lazy flatMap issues the installed-provider calls.
        self.with_original_manager(|manager|{
        let profiles=crate::image::class_fields()?.user_cache(&self.context)?.user_profiles()?;
        let custom=super::custom::custom_widget_manager::CustomWidgetManager::get(&self.context)?;
        let mut providers=Vec::new();
        for profile in profiles {
            providers.extend(manager.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .installed_providers_for_profile(Some(profile))?.into_iter().map(ProviderInfo::Framework));
        }
        providers.extend(custom.collect_stream()?.into_iter().map(ProviderInfo::Launcher));
        Ok(providers)
        })
    }
}
