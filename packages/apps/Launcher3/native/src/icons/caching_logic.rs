// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original iconloaderlib CachingLogic<T>, used by the same IconCache update
//! transaction. It carries no service-ready projection or duplicate cache.
use super::bitmap_info::BitmapInfo;
use native_application_client::InwardApplicationContext;
use native_component_name_sdk::ComponentName;
use native_context_sdk::PackageInfoObject;
use native_handler_runtime::CallbackFailure;
use native_locale_list_client::LocaleList;
use std::sync::Arc;

pub trait CachingLogic<T>:Send+Sync {
    fn component(&self,object:&T)->Result<ComponentName,CallbackFailure>;
    fn user(&self,object:&T)->Result<i32,CallbackFailure>;
    fn label(&self,object:&T)->Result<Option<Vec<u16>>,CallbackFailure>;
    fn description(&self,_object:&T,fallback:Option<&[u16]>)->Result<Option<Vec<u16>>,CallbackFailure>{Ok(fallback.map(<[u16]>::to_vec))}
    fn load_icon(&self,context:&InwardApplicationContext,object:&T)->Result<Arc<BitmapInfo>,CallbackFailure>;
    fn keywords(&self,_object:&T,_locales:&LocaleList)->Result<Option<Vec<u16>>,CallbackFailure>{Ok(None)}
    fn last_updated(&self,_object:Option<&T>,package:&PackageInfoObject)->i64{package.last_update_time()}
    fn add_to_memory_cache(&self)->bool{true}
    fn class_name(&self)->&'static str;
    fn diagnostic_text(&self)->Result<String,CallbackFailure>{
        let value=native_object_sdk::default_to_string(self.class_name(),
            (self as *const Self as *const () as usize) as u32 as i32)?;
        Ok(String::from_utf16(&value).expect("original binary class name and hex hash are scalar"))
    }
}
