// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Launcher3QuickStep's selected src_shortcuts_overrides LauncherBinder.
use super::{all_apps_list::AllAppsList,base_launcher_binder::BaseLauncherBinder,bg_data_model::BgDataModel};
use crate::{launcher_app_state::LauncherAppState,launcher_model::CallbacksSnapshot};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc,Mutex};

pub struct LauncherBinder{base:Arc<BaseLauncherBinder>}
impl LauncherBinder{
    pub fn new(app:Arc<LauncherAppState>,data:Arc<BgDataModel>,apps:Arc<Mutex<AllAppsList>>,
        callbacks:Arc<CallbacksSnapshot>)->Result<Arc<Self>,CallbackFailure>{
        let executor=app.executors()?.main.clone();
        Ok(Arc::new(Self{base:Arc::new(BaseLauncherBinder::new(app,data,apps,callbacks,executor))}))
    }
    pub fn callbacks(&self)->&Arc<CallbacksSnapshot>{self.base.callbacks()}
    pub fn bind_workspace(&self,increment:bool,synchronous:bool)->Result<(),CallbackFailure>{
        self.base.bind_workspace(increment,synchronous)
    }
    pub fn bind_all_apps(&self)->Result<(),CallbackFailure>{self.base.bind_all_apps()}
    pub fn bind_widgets(&self)->Result<(),CallbackFailure>{self.base.bind_widgets()}
    pub fn bind_deep_shortcuts(&self)->Result<(),CallbackFailure>{self.base.bind_deep_shortcuts()}
    pub fn new_idle_lock(&self,task:Arc<super::loader_task::LoaderTask>)
        ->Result<Arc<crate::util::looper_idle_lock::LooperIdleLock>,CallbackFailure>{self.base.new_idle_lock(task)}
}
