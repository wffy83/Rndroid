// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Finite original StatsCompatLogger path used by AllApps' default ItemInfo.
//! MODEL owns the original log Runnable; COW consumers are read at execution,
//! not when enqueueing. ActivityContext's selected Launcher override is empty.
use super::{Implementation,StatsLogManager};
use crate::{logging::stats_log_compat_manager::StatsLogCompatFields,
    model::data::{item_info::ItemInfo, item_info_ref::ItemInfoRef},util::looper_executor::Runnable};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc,Mutex};
#[derive(Default)]
struct LoggerFields{src_state:i32,dst_state:i32,container:Option<Arc<crate::logger::launcher_atom::ContainerInfo>>}

pub(super) struct StatsCompatLogger {
    manager:Arc<StatsLogManager>,
    fields:Option<Arc<StatsLogCompatFields>>,
    item:Option<Arc<ItemInfo>>,
    instance:Option<Arc<crate::logging::instance_id::InstanceId>>,
    values:Mutex<LoggerFields>,
}
impl StatsCompatLogger {
    pub(super) fn new(manager:&Arc<StatsLogManager>)->Result<Arc<Self>,CallbackFailure>{
        let (fields,item)=if manager.implementation()==Implementation::Compat{
            let fields=crate::image::class_fields()?.stats_log_compat_fields(manager.application_context())?;
            let item=fields.logger_default_item()?;(Some(fields),Some(item))
        }else{(None,None)};
        // logger() reads the manager's mutable override only AFTER the real
        // createLogger/default-class construction has completed.
        let instance=manager.default_instance.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        Ok(Arc::new(Self{manager:manager.clone(),fields,item,instance,values:Mutex::new(LoggerFields::default())}))
    }
    pub(super) fn with_states(&self,src:i32,dst:i32){
        // Base StatsLogger defaults return this without retaining arguments.
        if self.fields.is_none(){return;}
        let mut values=self.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        values.src_state=src;values.dst_state=dst;
    }
    pub(super) fn with_workspace_page(&self,page:i32)->Result<(),CallbackFailure>{
        // Java evaluates/builds this original argument even for Base's no-op.
        let container=crate::logger::launcher_atom::ContainerInfo::workspace_page(page);
        if self.fields.is_some(){let retired=self.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner).container.replace(container);drop(retired);}
        Ok(())
    }
    pub(super) fn log(self:&Arc<Self>,event:i32,cardinality:Option<i32>)->Result<(),CallbackFailure>{
        self.enqueue_log(event, cardinality, None)
    }
    pub(super) fn log_app_launch(self: &Arc<Self>, item: ItemInfoRef,
        instance: Arc<crate::logging::instance_id::InstanceId>) -> Result<(), CallbackFailure> {
        self.enqueue_log(338, None, Some((item, instance)))
    }
    fn enqueue_log(self: &Arc<Self>, event: i32, cardinality: Option<i32>,
        launch: Option<(ItemInfoRef, Arc<crate::logging::instance_id::InstanceId>)>)
        -> Result<(), CallbackFailure> {
        // Base createLogger returns the real no-op StatsLogger defaults.
        let Some(fields)=self.fields.clone() else{return Ok(());};
        if !crate::utilities::Utilities::get()?.atleast_r{return Ok(());}
        let original_app=crate::image::class_fields()?.launcher_app_state_no_create();
        let Some(item)=self.item.clone() else{return Ok(());};
        if item.container>=0{return Err(crate::boundary("StatsLogger folder branch not selected by DEFAULT_ITEM_INFO"));}
        let source=match self.manager.original_activity_field(){
            Some(activity)=>activity.rooted_shared()?,
            None=>self.manager.application_context().rooted()?.shared_application_reference(),
        };
        let same=self.clone();
        let runnable=Runnable::new(move||{
            let (mut atom, instance) = if let Some((bound, instance)) = &launch {
                let container = bound.read(|info| info.container);
                let folder = if container >= 0 {
                    original_app.as_ref().and_then(|app|
                        app.model().data_model().state().folders.get(&container).cloned())
                } else { None };
                (bound.build_proto(folder.as_ref())?, Some(instance.as_ref()))
            } else {
                (item.build_non_actionable_proto()?, same.instance.as_deref())
            };
            // applyOverwrites reads the current same logger container on the
            // actual MODEL runnable, before ActivityContext's inherited no-op.
            let container={same.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner).container.clone()};
            if let Some(container)=container{Arc::make_mut(&mut atom).container_info=Some(container);}
            // mActivityContext is either null or the constructor-proven SAME
            // Launcher declaration. Its inherited applyOverwritesToLogItem is
            // the original empty method; no MAIN payload is borrowed here.
            let (src,dst)={let values=same.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner);(values.src_state,values.dst_state)};
            crate::logging::stats_log_compat_manager::write_logger_event(
                same.manager.application_context(),&fields,event,&atom,cardinality,instance,[src,dst])
        });
        crate::image::class_fields()?.executors(self.manager.application_context())?.model.execute(runnable,&source)
    }
}
