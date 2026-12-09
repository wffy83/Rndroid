// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original LauncherActivityCachingLogic, using the same LAI and AppState.
use super::{base_icon_factory::IconOptions, bitmap_info::BitmapInfo, launcher_icons::LauncherIcons};
use native_application_client::InwardApplicationContext;
use native_context_sdk::{Context, LauncherActivityInfo};
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

pub struct LauncherActivityCachingLogic;
impl super::caching_logic::CachingLogic<LauncherActivityInfo> for LauncherActivityCachingLogic {
    fn component(&self,object:&LauncherActivityInfo)->Result<native_component_name_sdk::ComponentName,CallbackFailure>{Ok(object.component_name())}
    fn user(&self,object:&LauncherActivityInfo)->Result<i32,CallbackFailure>{Ok(object.user())}
    fn label(&self,object:&LauncherActivityInfo)->Result<Option<Vec<u16>>,CallbackFailure>{self.label(object)}
    fn load_icon(&self,context:&InwardApplicationContext,object:&LauncherActivityInfo)->Result<Arc<BitmapInfo>,CallbackFailure>{self.load_icon(context,object)}
    fn class_name(&self)->&'static str{"com.android.launcher3.icons.LauncherActivityCachingLogic"}
}
impl LauncherActivityCachingLogic {
    pub fn new_instance(context: &InwardApplicationContext) -> Result<Self, CallbackFailure> {
        let application = context.rooted()?;
        let class = Context::from(&application).context_resources()
            .map_err(|error| error.into_callback_failure())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .text(crate::r::LAUNCHER_ACTIVITY_LOGIC_CLASS)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
        if !class.is_empty() {
            return Err(CallbackFailure::new(UnpairedCachingLogicOverride));
        }
        Ok(Self)
    }
    pub fn label(&self, activity: &LauncherActivityInfo) -> Result<Option<Vec<u16>>, CallbackFailure> {
        activity.label()
    }
    pub fn load_icon(&self, context: &InwardApplicationContext, activity: &LauncherActivityInfo)
        -> Result<Arc<BitmapInfo>, CallbackFailure> {
        let factory = LauncherIcons::obtain(context)?;
        let result = (|| {
            // Keep the original getInstance/context access here, rather than
            // substituting this cache's icon-provider field or a new provider.
            let state = crate::image::class_fields()?.launcher_app_state(context)?;
            let drawable = state.icon_provider().icon(activity, factory.icon_dpi())?;
            let options = IconOptions::default().with_user(Some(activity.user()));
            unsafe { factory.create_badged_icon_bitmap(drawable.as_ref(), Some(&options)) }
        })();
        factory.close();
        result
    }
}
#[derive(Debug)]
struct UnpairedCachingLogicOverride;
impl std::fmt::Display for UnpairedCachingLogicOverride {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("NativeBoundary: selected LauncherActivityCachingLogic override constructor is unpaired")
    }
}
impl std::error::Error for UnpairedCachingLogicOverride {}
