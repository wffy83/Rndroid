// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original StatsLogCompatManager class fields and LOGS_CONSUMER COW list.
//! The mutable source below is exactly the original delegate.mApp field. It
//! is not a registry: each real list entry owns it and old COW snapshots share
//! the SAME field, including an init assignment made after registration.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::{launcher_app_state::LauncherAppState, logger::launcher_atom::ItemInfo,
    model::model_delegate::ModelDelegate};
use native_application_abi::{Reference, SharedReference};
use native_application_client::InwardApplicationContext;
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

pub trait StatsLogConsumer: Send + Sync {
    fn consume(&self, event: i32, atom: &Arc<ItemInfo>, source: &ConsumerSource)
        -> Result<(), CallbackFailure>;
}

/// Source of the original mutable ModelDelegate.mApp field, not a copy of its
/// value at registration time. Only real external entries/snapshots own this;
/// the delegate keeps its binding inward to avoid AppState→Model→Delegate→App.
pub(crate) struct DelegateAppField(Mutex<Option<Arc<LauncherAppState>>>);
impl DelegateAppField {
    pub(crate) fn new(app: Option<Arc<LauncherAppState>>) -> Arc<Self> { Arc::new(Self(Mutex::new(app))) }
    pub(crate) fn assign(&self, app: Arc<LauncherAppState>) {
        let retired = lock(&self.0).replace(app);
        drop(retired);
    }
    pub(crate) fn app(&self) -> Option<Arc<LauncherAppState>> { lock(&self.0).clone() }
}
/// One actual LOGS_CONSUMER element. The entry retains the producer's original
/// callback→delegate edge; Producer's internal callback binding is inward.
pub(crate) struct ConsumerEntry {
    consumer: Arc<dyn StatsLogConsumer>,
    owner: Arc<ModelDelegate>,
    app_field: Arc<DelegateAppField>,
}
impl ConsumerEntry {
    pub(crate) fn new(consumer: Arc<dyn StatsLogConsumer>, owner: Arc<ModelDelegate>,
        app_field: Arc<DelegateAppField>) -> Arc<Self> { Arc::new(Self { consumer, owner, app_field }) }
}

/// An actual escaped consumer/message/Stats callback reference. Application
/// is separate and retires only AFTER every APP object release has returned.
#[derive(Clone)]
pub struct ConsumerSource {
    _owner: Arc<ModelDelegate>,
    app_field: Arc<DelegateAppField>,
    application: SharedReference,
}
impl ConsumerSource {
    pub(crate) fn new(owner: Arc<ModelDelegate>, app_field: Arc<DelegateAppField>,
        application: SharedReference) -> Self {
        Self { _owner: owner, app_field, application }
    }
    pub fn application(&self) -> &Reference { self.application.as_reference() }
    pub fn shared_application(&self) -> &native_application_abi::SharedReference { &self.application }
    pub(crate) fn app(&self) -> Option<Arc<LauncherAppState>> { self.app_field.app() }
}

pub struct StatsLogCompatFields {
    pub(crate) verbose: bool,
    pub(crate) default_instance_id:Arc<crate::logging::instance_id::InstanceId>,
    // Original CopyOnWriteArrayList writer lock. Its storage loan does not
    // span callbacks, final APP release or Application promotion.
    monitor: Monitor,
    consumers: Mutex<Arc<Vec<Arc<ConsumerEntry>>>>,
    // StatsCompatLogger's own static initializer is lazy, not part of its
    // enclosing manager's initialization. This is the SAME immutable ItemInfo.
    logger_initialization: Monitor,
    logger_default_item: Mutex<Option<Arc<crate::model::data::item_info::ItemInfo>>>,
}
impl StatsLogCompatFields {
    pub fn new() -> Result<Self, CallbackFailure> {
        // Original first static initializer calls Utilities.isPropertyEnabled,
        // which initializes Utilities before Log.isLoggable(StatsLog, VERBOSE).
        crate::utilities::Utilities::get()?;
        let verbose = native_log_output::is_loggable("StatsLog", 2);
        let default_instance_id=crate::logging::instance_id::InstanceId::fake_instance_id(0);
        Ok(Self { verbose,default_instance_id, monitor: Monitor::new(), consumers: Mutex::new(Arc::new(Vec::new())),
            logger_initialization:Monitor::new(),logger_default_item:Mutex::new(None) })
    }
    pub(crate) fn logger_default_item(&self)->Result<Arc<crate::model::data::item_info::ItemInfo>,CallbackFailure>{
        let _original_initializer=self.logger_initialization.enter();
        if let Some(item)=lock(&self.logger_default_item).clone(){return Ok(item);}
        let mut item=crate::model::data::item_info::ItemInfo::new(native_process_priority_client::my_user_handle())?;
        item.item_type = -1;
        let item=Arc::new(item);let old=lock(&self.logger_default_item).replace(item.clone());drop(old);Ok(item)
    }
    pub(crate) fn add(&self, entry: Arc<ConsumerEntry>) {
        let _monitor = self.monitor.enter();
        let old = lock(&self.consumers).clone();
        let mut next = old.as_ref().clone();
        next.push(entry);
        let retired = std::mem::replace(&mut *lock(&self.consumers), Arc::new(next));
        drop(retired);
        drop(old);
    }
    pub(crate) fn remove(&self, expected: &Weak<ConsumerEntry>) -> bool {
        let _monitor = self.monitor.enter();
        let old = lock(&self.consumers).clone();
        let Some(index) = old.iter().position(|entry| Weak::ptr_eq(&Arc::downgrade(entry), expected))
            else { return false; };
        let mut next = old.as_ref().clone();
        next.remove(index);
        let retired = std::mem::replace(&mut *lock(&self.consumers), Arc::new(next));
        drop(retired);
        // A previously obtained array/ConsumerSource still owns the removed
        // element AND its live mApp field. Removal never clears that field.
        drop(old);
        true
    }
    pub(crate) fn snapshot(&self, context: &InwardApplicationContext)
        -> Result<ConsumersSnapshot, CallbackFailure> {
        // Full outward Application first; neither it nor its releases runs
        // while the original COW array's short native storage loan is held.
        let application = context.rooted()?.shared_application_reference();
        let consumers = lock(&self.consumers).clone();
        Ok(ConsumersSnapshot { consumers, application })
    }
}
/// Same original selected writeSnapshot method, including the verbose text
/// BEFORE the actual Utilities test-harness guard and all original getter order.
pub fn write_snapshot(context:&InwardApplicationContext,info:&Arc<ItemInfo>,
    instance:&crate::logging::instance_id::InstanceId)->Result<(),CallbackFailure>{
    let fields=crate::image::class_fields()?.stats_log_compat_fields(context)?;
    if fields.verbose{
        let mut text=format!("\nwriteSnapshot({}):\n",instance.id()).to_utf16_vec();
        text.extend(info.diagnostic_text()?);
        native_log_output::debug_nullable(native_log_output::MAIN,Some(&"StatsLog".to_utf16_vec()),Some(&text))?;
    }
    if crate::utilities::Utilities::is_running_in_test_harness()?{return Ok(());}
    let child=info.container_info.as_ref().map_or([-1,-1],|container|container.grid(false));
    let parent=info.container_info.as_ref().map_or([-1,-1],|container|container.grid(true));
    let hierarchy=hierarchy(info)?;
    let cardinality=cardinality(info)?;
    let spans=info.widget_spans();
    native_systemui_shared::sys_ui_stats_log::write_launcher_snapshot(579,info.item_case(),instance.id(),0,
        info.package_name(),info.component_name(),child[0],child[1],info.page_id(),parent[0],parent[1],
        info.container_info.as_ref().map_or(-2,|container|container.parent_page_id()),hierarchy,
        info.is_work.unwrap_or(false),0,cardinality,spans[0],spans[1],info.features(),&info.attributes_bytes())
}
/// Same original pulled snapshot builder, retaining its independent StatsEvent.
pub fn build_stats_event(context:&InwardApplicationContext,info:&Arc<ItemInfo>,
    instance:Option<&crate::logging::instance_id::InstanceId>)->Result<native_stats_event_sdk::StatsEvent,CallbackFailure>{
    crate::image::class_fields()?.stats_log_compat_fields(context)?;
    let child=info.container_info.as_ref().map_or([-1,-1],|container|container.grid(false));
    let parent=info.container_info.as_ref().map_or([-1,-1],|container|container.grid(true));
    let hierarchy=hierarchy(info)?;
    let cardinality=cardinality(info)?;
    let spans=info.widget_spans();
    native_systemui_shared::sys_ui_stats_log::build_launcher_layout_snapshot(579,info.item_case(),instance.map_or(0,|instance|instance.id()),0,
        info.package_name(),info.component_name(),child[0],child[1],info.page_id(),parent[0],parent[1],
        info.container_info.as_ref().map_or(-2,|container|container.parent_page_id()),hierarchy,
        info.is_work.unwrap_or(false),0,cardinality,spans[0],spans[1],&info.attributes_bytes(),info.is_kids_mode.unwrap_or(false))
}
fn hierarchy(info:&ItemInfo)->Result<i32,CallbackFailure>{
    if crate::utilities::Utilities::is_running_in_test_harness()?{return Ok(0);}
    Ok(info.container_info.as_ref().map_or(0,|container|container.hierarchy()))
}
/// Original default StatsCompatLogger.write: verbose text, live COW consumers,
/// test-harness guard, optional cardinality, then generated atom 19. The selected
/// default item has no folder/container overwrites or search attributes.
pub(crate) fn write_logger_event(context:&InwardApplicationContext,fields:&StatsLogCompatFields,
    event:i32,info:&Arc<ItemInfo>,count:Option<i32>,override_instance:Option<&crate::logging::instance_id::InstanceId>,states:[i32;2])->Result<(),CallbackFailure>{
    let [src,dst]=states;
    let default=fields.default_instance_id.clone();let instance=override_instance.unwrap_or(&default);
    if fields.verbose{
        let fallback;
        let name=match event{
            1225=>"LAUNCHER_ALLAPPS_COUNT",
            694=>"LAUNCHER_ALLAPPS_KEYBOARD_CLOSED",
            562=>"LAUNCHER_ONSTOP",
            563=>"LAUNCHER_ONRESUME",
            338=>"LAUNCHER_APP_LAUNCH_TAP",
            _=>{ fallback = event.to_string(); fallback.as_str() }
        };
        let mut text="\n".to_utf16_vec();
        if override_instance.map_or(false,|instance|!std::ptr::eq(instance,default.as_ref())){
            text.extend(format!("InstanceId:{} ",instance.id()).encode_utf16());
        }
        text.extend(name.encode_utf16());
        if src!=0||dst!=0{text.extend(format!("(State:{}->{})",state_string(src),state_string(dst)).encode_utf16());}
        if info.container_info.is_some(){text.push(10);text.extend(info.diagnostic_text()?);}
        native_log_output::debug_nullable(native_log_output::MAIN,
            Some(&"StatsLog".to_utf16_vec()),Some(&text))?;
    }
    fields.snapshot(context)?.consume(event,info)?;
    if crate::utilities::Utilities::is_running_in_test_harness()?{return Ok(());}
    let cardinality=match count{Some(count)=>count,None=>cardinality(info)?};
    let child=info.container_info.as_ref().map_or([-1,-1],|container|container.grid(false));
    let parent=info.container_info.as_ref().map_or([-1,-1],|container|container.grid(true));
    let page=info.page_id();let parent_page=info.container_info.as_ref().map_or(-2,|container|container.parent_page_id());
    let hierarchy=hierarchy(info)?;
    // getSearchAttributes performs its original test-harness read even for a
    // CONTAINER_NOT_SET default message, then returns its real zero value.
    let _test=crate::utilities::Utilities::is_running_in_test_harness()?;
    let edittext: &[u16] = match &info.item {
        Some(crate::logger::launcher_atom::Item::FolderIcon { label, .. }) => label.as_deref().unwrap_or(&[]),
        _ => &[],
    };
    native_systemui_shared::sys_ui_stats_log::write_launcher_event(0,src,dst,&[],false,event,
        info.item_case(),instance.id(),0,info.package_name(),info.component_name(),child[0],child[1],page,
        parent[0],parent[1],parent_page,hierarchy,info.is_work.unwrap_or(false),info.rank.unwrap_or(0),
        0,0,Some(edittext),cardinality,info.features(),0,&info.attributes_bytes(),0)
}
fn state_string(state:i32)->&'static str{match state{1=>"BACKGROUND",2=>"HOME",3=>"OVERVIEW",4=>"ALLAPPS",_=>"INVALID"}}
fn cardinality(info:&ItemInfo)->Result<i32,CallbackFailure>{
    if crate::utilities::Utilities::is_running_in_test_harness()?{return Ok(0);}
    // Container selection (including PredictedHotseat's own default) precedes
    // the original default FolderIcon cardinality lookup.
    Ok(info.cardinality())
}
pub(crate) struct ConsumersSnapshot {
    consumers: Arc<Vec<Arc<ConsumerEntry>>>,
    application: SharedReference,
}
impl ConsumersSnapshot {
    pub(crate) fn consume(&self, event: i32, atom: &Arc<ItemInfo>) -> Result<(), CallbackFailure> {
        for entry in self.consumers.iter() {
            let source = ConsumerSource::new(entry.owner.clone(), entry.app_field.clone(),
                self.application.clone());
            entry.consumer.consume(event, atom, &source)?;
        }
        Ok(())
    }
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
