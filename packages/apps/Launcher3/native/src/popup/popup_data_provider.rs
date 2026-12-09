// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PopupDataProvider's same original first-bind fields and dot lookup. Empty
//! maps below are constructor state, not a replacement notification query.
use crate::{dot::dot_info::DotInfo,model::{bg_data_model::PackageUserKey,data::item_info_ref::ItemInfoRef},
    notification::notification_key_data::NotificationKeyData};
use crate::util::package_user_key::{KeyFields, PackageUserKey as OriginalPackageUserKey};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{collections::HashMap, sync::{Arc, Mutex}};
#[path="popup_data_provider/notification_refresh.rs"] mod notification_refresh;
/// Same original constructor Consumer, never an empty replacement callback.
/// Queued work roots its enclosing Activity through activity_source.
pub trait NotificationDotsChangeListener:Send+Sync{
    /// Enclosing Activity that queued work must hold strongly, as Java's
    /// captured `this` does.
    fn activity_source(&self)->Option<native_activity_client::ActivitySource>{None}
    fn on_dots_updated(&self,updated:&dyn Fn(&PackageUserKey)->Result<bool,CallbackFailure>)->Result<(),CallbackFailure>;
}
pub struct PopupDataProvider{
    notification_dots_change_listener:Arc<dyn NotificationDotsChangeListener>,
    package_user_to_dot_infos: Mutex<HashMap<KeyFields, Arc<DotInfo>>>,
    deep_shortcut_map:Mutex<crate::model::bg_data_model::DeepShortcutMap>,
    recommended_widgets:Mutex<crate::model::bg_data_model::ItemInfoList>,
    all_widgets:Mutex<crate::model::widgets_model::WidgetsList>,
}
impl PopupDataProvider{
    pub fn new(notification_dots_change_listener: Arc<dyn NotificationDotsChangeListener>) -> Result<Self, CallbackFailure> {
        let shortcuts = crate::model::bg_data_model::DeepShortcutMap::default();
        Ok(Self {
            notification_dots_change_listener,
            package_user_to_dot_infos: Mutex::new(HashMap::new()),
            deep_shortcut_map: Mutex::new(shortcuts),
            recommended_widgets: Mutex::new(Arc::new(Vec::new())),
            all_widgets: Mutex::new(Arc::new(Vec::new())),
        })
    }
    pub fn activity_source(&self)->Option<native_activity_client::ActivitySource>{
        self.notification_dots_change_listener.activity_source()
    }
    pub fn on_notification_posted(&self,key:Arc<OriginalPackageUserKey>,notification:Arc<NotificationKeyData>)
        ->Result<(),CallbackFailure>{
        let dot = {
            let fields = key.key_fields();
            let mut dots = self.package_user_to_dot_infos.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            dots.entry(fields).or_insert_with(|| Arc::new(DotInfo::new())).clone()
        };
        if dot.add_or_update_notification_key(notification){
            self.notification_dots_change_listener.on_dots_updated(&|updated|Ok(key.matches_fields(updated)))?;
            // Original default mChangeListener.onNotificationDotsUpdated is empty.
        }
        Ok(())
    }
    pub fn on_notification_removed(&self,key:&Arc<OriginalPackageUserKey>,notification:&NotificationKeyData)
        ->Result<(),CallbackFailure>{
        let fields = key.key_fields();
        let dot = self.package_user_to_dot_infos.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).get(&fields).cloned();
        if let Some(dot)=dot{
            if dot.remove_notification_key(notification){
                if dot.notification_keys().is_empty(){
                    let retired = self.package_user_to_dot_infos.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner).remove(&fields);
                    drop(retired);
                }
                self.notification_dots_change_listener.on_dots_updated(&|updated|Ok(key.matches_fields(updated)))?;
                // The initial PopupDataChangeListener trim default is also empty.
            }
        }
        Ok(())
    }
    pub fn get_dot_info_for_item(&self,info:&ItemInfoRef)->Result<Option<Arc<DotInfo>>,CallbackFailure>{
        if !supports_shortcuts(info){return Ok(None);}
        // Original PackageUserKey.fromItemInfo calls getTargetComponent twice:
        // first its null test, then the original getPackageName receiver.
        let Some(key) = OriginalPackageUserKey::from_item_info(info)? else { return Ok(None); };
        let fields = key.key_fields();
        let dot = self.package_user_to_dot_infos.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).get(&fields).cloned();
        let Some(dot)=dot else{return Ok(None);};
        let notifications=dot.notification_keys();
        if is_pinned_shortcut(info){
            return Err(super::super::boundary("selected pinned-shortcut notification key filtering is not paired"));
        }
        Ok((!notifications.is_empty()).then_some(dot))
    }
    pub fn set_recommended_widgets(&self,items:&crate::model::bg_data_model::ItemInfoList)->Result<(),CallbackFailure>{
        let previous=std::mem::replace(&mut *self.recommended_widgets.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),items.clone());drop(previous);
        // The original initial PopupDataChangeListener.INSTANCE method is an
        // actual empty default body. Installing a different listener is not
        // selected by the Home first-bind consumer and is not faked here.
        Ok(())
    }
    pub fn set_deep_shortcut_map(&self,shortcuts:&crate::model::bg_data_model::DeepShortcutMap)->Result<(),CallbackFailure>{
        let previous=std::mem::replace(&mut *self.deep_shortcut_map.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),shortcuts.clone());drop(previous);Ok(())
    }
    pub fn set_all_widgets(&self,widgets:&crate::model::widgets_model::WidgetsList)->Result<(),CallbackFailure>{
        // Original List assignment: keep this SAME list allocation, not a
        // reconstructed list or a query inferred empty from workspace rows.
        let previous=std::mem::replace(&mut *self.all_widgets.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),widgets.clone());drop(previous);
        // The actual initial PopupDataChangeListener.INSTANCE.onWidgetsBound
        // is an empty default. No alternate installed listener is fabricated.
        Ok(())
    }
    pub fn all_widgets(&self)->crate::model::widgets_model::WidgetsList{
        self.all_widgets.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
}
fn is_pinned_shortcut(info:&ItemInfoRef)->bool{
    info.read(|info|info.item_type==6&&info.container!=-1)&&matches!(info,ItemInfoRef::Workspace(_))
}
fn supports_shortcuts(info:&ItemInfoRef)->bool{
    let loading=if let ItemInfoRef::Workspace(info)=info{
        let info=info.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        info.status&3!=0&&info.status&8==0
    }else{false};
    let disabled=match info{
        ItemInfoRef::Workspace(info)=>info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).icon_info.is_disabled(),
        ItemInfoRef::App(info)=>info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).icon_info.is_disabled(),
        _=>false,
    };
    !loading&&!disabled&&(info.read(|info|info.item_type)==0||is_pinned_shortcut(info))
}
