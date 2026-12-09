// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AllAppsStore's real first-load data and original deferred-update/listener fields.
//! Neither a missing model result nor a deferred update is replaced by an empty bind.
use crate::model::{bg_data_model::{AppInfoArray,PackageUserKey,PackageUserToUidMap},data::app_info::AppInfo};
use native_handler_runtime::CallbackFailure;
use std::{cell::{Cell,RefCell},rc::Rc,sync::Arc};
mod icon_containers;
mod update_listeners;

pub const DEFER_UPDATES_NEXT_DRAW:i32=1;
pub const DEFER_UPDATES_TEST:i32=2;
pub trait OnUpdateListener {
    fn on_apps_updated(&self)->Result<(),CallbackFailure>;
}
pub struct AllAppsStore {
    temp_key:Arc<crate::util::package_user_key::PackageUserKey>,
    temp_info:RefCell<AppInfo>,
    apps:RefCell<AppInfoArray>,
    update_listeners: RefCell<Rc<Vec<Option<Rc<dyn OnUpdateListener>>>>>,
    package_user_to_uid:RefCell<PackageUserToUidMap>,
    model_flags:Cell<i32>,
    defer_updates_flags:Cell<i32>,
    update_pending:Cell<bool>,
    icon_containers: RefCell<Vec<(u64, native_view_client::ViewMember)>>,
    
}
impl AllAppsStore {
    /// Original instance fields are initialized after the real container's View
    /// superconstructor. The lists directly own their original data.
    pub fn new()->Result<Rc<Self>,CallbackFailure>{
        let temp_key=crate::util::package_user_key::PackageUserKey::new_nullable(None,None);
        let temp_info=AppInfo::new(native_process_priority_client::my_user_handle(),
            crate::icons::bitmap_info::BitmapInfo::low_res_info)?;
        let update_listeners = RefCell::new(Rc::new(Vec::new()));
        let icon_containers = RefCell::new(Vec::new());
        let store=Rc::new(Self{temp_key,temp_info:RefCell::new(temp_info),apps:RefCell::new(Arc::from(Vec::new())),
            update_listeners,package_user_to_uid:RefCell::new(Arc::default()),
            model_flags:Cell::new(0),defer_updates_flags:Cell::new(0),update_pending:Cell::new(false),
            icon_containers});
        Ok(store)
    }
    pub fn apps(&self)->AppInfoArray{self.apps.borrow().clone()}
    pub fn set_apps(&self,apps:&AppInfoArray,flags:i32,map:&PackageUserToUidMap)
        ->Result<(),CallbackFailure>{
        let old=self.apps.replace(apps.clone());drop(old);
        self.model_flags.set(flags);
        // Original map assignment occurs AFTER notifyUpdate. A thrown listener
        // keeps the newly published apps/flags but the previous uid mapping.
        self.notify_update()?;
        let old=self.package_user_to_uid.replace(map.clone());drop(old);Ok(())
    }
    pub fn look_up_for_uid(&self,package_name:&[u16],user:i32)->Result<i32,CallbackFailure>{
        let key = PackageUserKey { package_name: package_name.to_vec(), user };
        Ok(self.package_user_to_uid.borrow().get(&key).copied().unwrap_or(-1))
    }
    pub fn has_model_flag(&self,mask:i32)->bool{self.model_flags.get()&mask!=0}
    pub fn enable_defer_updates(&self,flag:i32){self.defer_updates_flags.set(self.defer_updates_flags.get()|flag);}
    pub fn disable_defer_updates(&self,flag:i32)->Result<(),CallbackFailure>{
        self.defer_updates_flags.set(self.defer_updates_flags.get()&!flag);
        if self.defer_updates_flags.get()==0&&self.update_pending.get(){
            self.notify_update()?;
            self.update_pending.set(false);
        }
        Ok(())
    }
    pub fn disable_defer_updates_silently(&self,flag:i32){
        self.defer_updates_flags.set(self.defer_updates_flags.get()&!flag);
    }
    pub fn defer_updates_flags(&self)->i32{self.defer_updates_flags.get()}
    fn notify_update(&self)->Result<(),CallbackFailure>{
        if self.defer_updates_flags.get()!=0{self.update_pending.set(true);return Ok(());}
        self.notify_listeners()
    }
}
