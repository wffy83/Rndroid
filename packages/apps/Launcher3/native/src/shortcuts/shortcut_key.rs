// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ShortcutKey's ComponentName(package,id) and user.
use crate::util::component_key::ComponentKey;
use native_context_sdk::ShortcutInfo;
use native_handler_runtime::CallbackFailure;
#[derive(Clone,Eq,PartialEq,Hash)]
pub struct ShortcutKey(pub ComponentKey);
impl ShortcutKey {
    pub fn from_intent(intent:Option<&native_intent_sdk::Intent>,user:i32)->Result<Self,CallbackFailure>{
        let intent=intent.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let id=intent.get_string_extra(Some("shortcut_id"))?;
        let package=intent.get_package()?;
        let component=native_component_name_sdk::ComponentName::new(package.as_deref(),id.as_deref())?;
        ComponentKey::new(Some(component),Some(user)).map(Self)
    }
    pub fn from_info(info:&ShortcutInfo)->Result<Self,CallbackFailure>{
        let package=info.package()?;
        let user=info.user();
        let id=info.id()?;
        let component=native_component_name_sdk::ComponentName::new(Some(&package),Some(&id))?;
        ComponentKey::new(Some(component),Some(user)).map(Self)
    }
}
