// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original PackageUserKey allocation for Popup's package/user constructor.
//! The BGM value remains only a predicate/UID-map projection, not this object.
use crate::model::{bg_data_model::PackageUserKey as Fields,data::item_info_ref::ItemInfoRef};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};

pub struct PackageUserKey {
    fields: Mutex<KeyFields>,
}

#[derive(Clone, Eq, Hash, PartialEq)]
pub(crate) struct KeyFields {
    package_name: Option<Vec<u16>>,
    user: Option<i32>,
    widget_category: i32,
}

impl From<&Fields> for KeyFields {
    fn from(fields: &Fields) -> Self {
        Self { package_name: Some(fields.package_name.clone()), user: Some(fields.user), widget_category: -1 }
    }
}

impl PackageUserKey{
    /// Original new PackageUserKey(packageName,user), NO_CATEGORY=-1.
    pub fn new(package_name:Vec<u16>,user:i32)->Arc<Self>{
        Self::from_original_fields(Some(package_name),Some(user))
    }
    /// Original nullable constructor, including AllAppsStore's (null,null)
    /// temporary key. Neither null is replaced with an empty String/UserHandle.
    pub fn new_nullable(package_name:Option<&[u16]>,user:Option<i32>)->Arc<Self>{
        Self::from_original_fields(package_name.map(<[u16]>::to_vec),user)
    }
    fn from_original_fields(package_name:Option<Vec<u16>>,user:Option<i32>)->Arc<Self>{
        Arc::new(Self { fields: Mutex::new(KeyFields { package_name, user, widget_category: -1 }) })
    }
    /// Same original nullable temporary object is reused; failed component or
    /// supportsShortcuts checks leave ALL old fields intact.
    pub fn update_from_item_info(&self,info:&ItemInfoRef)->Result<bool,CallbackFailure>{
        if info.target_component()?.is_none(){return Ok(false);}
        if crate::shortcuts::shortcut_util::supports_shortcuts(info){
            let package=info.target_component()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?.package_name()?;
            self.update(package,info.read(|info|info.user));return Ok(true);
        }Ok(false)
    }
    pub fn update(&self,package:Vec<u16>,user:i32){
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        *fields = KeyFields { package_name: Some(package), user: Some(user), widget_category: -1 };
    }
    /// Finite fields loan to the existing APP predicate. Called only after a
    /// true original update; nullable constructor fields are never faked empty.
    pub fn predicate_fields(&self)->Result<Fields,CallbackFailure>{
        let fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(Fields{package_name:fields.package_name.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?,
            user:fields.user.ok_or_else(native_throwable_sdk::null_pointer_failure)?})
    }
    /// Original null test then second getTargetComponent call. No component,
    /// String or UserHandle is rebuilt from an Intent parser/projection.
    pub fn from_item_info(info:&ItemInfoRef)->Result<Option<Arc<Self>>,CallbackFailure>{
        if info.target_component()?.is_none(){return Ok(None);}
        let package=info.target_component()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?.package_name()?;
        Ok(Some(Self::new(package,info.read(|info|info.user))))
    }
    pub fn matches_fields(&self,other:&Fields)->bool{
        let fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.widget_category==-1&&fields.package_name.as_ref()==Some(&other.package_name)&&fields.user==Some(other.user)
    }
    /// Immutable key stored in an owning map, including nullable values.
    pub(crate) fn key_fields(&self) -> KeyFields {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
}
