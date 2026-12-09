// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ShortcutCachingLogic, retaining the actual ShortcutInfo allocation.
use super::{base_icon_factory::IconOptions, bitmap_info::BitmapInfo,
    caching_logic::CachingLogic, launcher_icons::LauncherIcons};
use native_application_client::InwardApplicationContext;
use native_context_sdk::{Context,PackageInfoObject,ShortcutInfo};
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

pub struct ShortcutCachingLogic;
impl CachingLogic<ShortcutInfo> for ShortcutCachingLogic{
    fn component(&self,info:&ShortcutInfo)->Result<native_component_name_sdk::ComponentName,CallbackFailure>{
        Ok(crate::shortcuts::shortcut_key::ShortcutKey::from_info(info)?.0.component_name)
    }
    fn user(&self,info:&ShortcutInfo)->Result<i32,CallbackFailure>{Ok(info.user())}
    fn label(&self,info:&ShortcutInfo)->Result<Option<Vec<u16>>,CallbackFailure>{info.short_label()}
    fn description(&self,info:&ShortcutInfo,fallback:Option<&[u16]>)->Result<Option<Vec<u16>>,CallbackFailure>{
        let label=info.long_label()?;
        Ok(if label.as_ref().map_or(true,Vec::is_empty){fallback.map(<[u16]>::to_vec)}else{label})
    }
    fn load_icon(&self,context:&InwardApplicationContext,info:&ShortcutInfo)->Result<Arc<BitmapInfo>,CallbackFailure>{
        let factory=LauncherIcons::obtain(context)?;
        let body=(||{
            let dpi=crate::image::class_fields()?.invariant_device_profile(context)?.fields().fill_res_icon_dpi;
            let Some(drawable)=Self::icon(context,info,dpi)? else{return BitmapInfo::low_res_info();};
            let options=IconOptions::default().with_extracted_color(crate::util::themes::color_accent(context)?);
            unsafe{factory.create_badged_icon_bitmap(Some(&drawable),Some(&options))}
        })();
        factory.close();
        body
    }
    fn last_updated(&self,info:Option<&ShortcutInfo>,package:&PackageInfoObject)->i64{
        match info{Some(info)=>native_java_math_sdk::max_long(info.last_changed_timestamp(),package.last_update_time()),
            None=>package.last_update_time()}
    }
    fn add_to_memory_cache(&self)->bool{false}
    fn class_name(&self)->&'static str{"com.android.launcher3.icons.ShortcutCachingLogic"}
}
impl ShortcutCachingLogic{
    pub fn icon(context:&InwardApplicationContext,info:&ShortcutInfo,density:i32)
        ->Result<Option<native_drawable_client::Drawable>,CallbackFailure>{
        let application=context.rooted()?;
        let result=Context::from(&application).launcher_apps()
            .and_then(|apps|apps.shortcut_icon_drawable(Some(info),density));
        match result{
            Err(original) if crate::util::package_manager_helper::is_shortcut_query_failure(&original)=>{
                crate::util::package_manager_helper::log_shortcut_failure("ShortcutCachingLogic",
                    "Failed to get shortcut icon",&original)?;Ok(None)
            },
            result=>result,
        }
    }
}
