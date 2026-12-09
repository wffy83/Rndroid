// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ModelDelegate override construction and mutable init prefix.
//! LOGS_CONSUMER owns the callback backedge; mApp is inward here, while every
//! escaped list snapshot/message/Stats callback owns its live original field.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{all_apps_list::AllAppsList, app_event_producer::AppEventProducer,
    bg_data_model::BgDataModel};
use crate::{invariant_device_profile::InvariantDeviceProfile,
    launcher_app_state::LauncherAppState,
    logging::stats_log_compat_manager::{ConsumerEntry, ConsumerSource, DelegateAppField}};
use native_application_client::InwardApplicationContext;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, MutexGuard, Weak, atomic::{AtomicBool, Ordering}};
use crate::launcher_model::CallbacksSnapshot;
use super::{bg_data_model::{FixedContainerItems, FixedContainerItemFields},
    user_manager_state::UserManagerState};
use crate::shortcuts::shortcut_key::ShortcutKey;
use std::collections::HashMap;

#[derive(Default)]
struct Initialized {
    app: Weak<LauncherAppState>,
    apps_list: Option<Arc<Mutex<AllAppsList>>>,
    data_model: Option<Arc<BgDataModel>>,
    primary: bool,
}
struct QuickstepFields {
    // Original declaration order, before the Quickstep constructor body.
    all_apps: PredictorState,
    hotseat: PredictorState,
    widgets: PredictorState,
    idp: Option<Weak<InvariantDeviceProfile>>,
    producer: Option<Arc<AppEventProducer>>,
    consumer_entry: Weak<ConsumerEntry>,
    stats_manager: Option<native_context_sdk::StatsManager>,
}
pub struct ModelDelegate {
    context: InwardApplicationContext,
    initialized: Mutex<Initialized>,
    quickstep: Option<Mutex<QuickstepFields>>,
    active: AtomicBool,
    // No strong reverse edge from the original model/delegate into a source
    // that itself roots AppState. The real external owners carry that source.
    app_field: Mutex<Weak<DelegateAppField>>,
}
impl ModelDelegate {
    pub fn new_instance(context: &InwardApplicationContext, app: Weak<LauncherAppState>,
        apps_list: Arc<Mutex<AllAppsList>>, data_model: Arc<BgDataModel>, primary: bool)
        -> Result<Arc<Self>, CallbackFailure> {
        let application = context.rooted()?;
        let sdk = Context::from(&application);
        let name = sdk.context_resources()
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .text(crate::r::MODEL_DELEGATE_CLASS)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
        let delegate = if name.is_empty() { Self::base(context.clone()) }
            else if name == "com.android.launcher3.model.QuickstepModelDelegate"
                .to_utf16_vec() {
                match Self::quickstep(context.clone()) {
                    Ok(delegate) => delegate,
                    Err(original) => {
                        // getDeclaredConstructor(Context).newInstance wraps a
                        // target Throwable. Overrides catches that wrapper and
                        // creates the base; it does NOT undo the constructor's
                        // completed LOGS_CONSUMER registration prefix.
                        let wrapped = native_throwable_sdk::invocation_target_exception_cause(Some(&original));
                        if !native_throwable_sdk::has_catch_membership(&wrapped,
                            native_throwable_sdk::CatchMembership::InvocationTarget) { return Err(wrapped); }
                        let throwable = native_throwable_sdk::failure_throwable(&wrapped)
                            .ok_or_else(|| wrapped.clone())?;
                        native_log_output::write_failure_throwable(native_log_output::MAIN, 6,
                            &"Overrides".to_utf16_vec(), &"Bad overriden class".to_utf16_vec(), &throwable)?;
                        Self::base(context.clone())
                    },
                }
            } else { return Err(CallbackFailure::new(UnpairedModelDelegateOverride)); };
        let app = app.upgrade().ok_or_else(|| CallbackFailure::new(UnpairedAppStateField))?;
        delegate.init(app, apps_list, data_model, primary);
        Ok(delegate)
    }
    fn base(context: InwardApplicationContext) -> Arc<Self> {
        Arc::new(Self { context, initialized: Mutex::new(Initialized::default()), quickstep: None,
            active: AtomicBool::new(false), app_field: Mutex::new(Weak::new()) })
    }
    fn quickstep(context: InwardApplicationContext) -> Result<Arc<Self>, CallbackFailure> {
        let this = Arc::new(Self { context: context.clone(), initialized: Mutex::new(Initialized::default()),
            quickstep: Some(Mutex::new(QuickstepFields {
                all_apps: PredictorState::new(-102, "all_apps_predictions"),
                hotseat: PredictorState::new(-103, "hotseat_predictions"),
                widgets: PredictorState::new(-111, "widgets_prediction"),
                idp: None, producer: None, consumer_entry: Weak::new(), stats_manager: None })),
            active: AtomicBool::new(false), app_field: Mutex::new(Weak::new()) });
        // mContext is already assigned. The callback binding is inward; its
        // actual static-list entry below supplies the strong callback backedge.
        let producer = AppEventProducer::new(context.clone(), Arc::downgrade(&this))?;
        lock(this.quickstep.as_ref().unwrap()).producer = Some(producer.clone());
        let idp = crate::image::class_fields()?.invariant_device_profile(&context)?;
        lock(this.quickstep.as_ref().unwrap()).idp = Some(Arc::downgrade(&idp));
        let app_field = DelegateAppField::new(None);
        *lock(&this.app_field) = Arc::downgrade(&app_field);
        let entry = ConsumerEntry::new(producer, this.clone(), app_field);
        lock(this.quickstep.as_ref().unwrap()).consumer_entry = Arc::downgrade(&entry);
        crate::image::class_fields()?.stats_log_compat_fields(&context)?.add(entry);
        // This real getter occurs AFTER add. If it throws, the original list
        // retains the uninitialized delegate; mApp remains null in its field.
        let application = context.rooted()?;
        let stats_manager = Context::from(&application).stats_manager()
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        lock(this.quickstep.as_ref().unwrap()).stats_manager = Some(stats_manager);
        Ok(this)
    }
    fn init(&self, app: Arc<LauncherAppState>, apps_list: Arc<Mutex<AllAppsList>>,
        data_model: Arc<BgDataModel>, primary: bool) {
        // Original mApp assignment FIRST. Any already-captured array has the
        // same mutable field metadata, rather than a frozen registration value.
        lock(&self.initialized).app = Arc::downgrade(&app);
        let roots = lock(&self.app_field).upgrade();
        if let Some(roots) = roots { roots.assign(app); }
        lock(&self.initialized).apps_list = Some(apps_list);
        lock(&self.initialized).data_model = Some(data_model);
        lock(&self.initialized).primary = primary;
        // The caller's same Context was already installed in the native
        // construction record; no Android Context getter runs for this store.
    }
    fn app(&self) -> Result<Arc<LauncherAppState>, CallbackFailure> {
        lock(&self.initialized).app.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn data_model(&self) -> Result<Arc<BgDataModel>, CallbackFailure> {
        lock(&self.initialized).data_model.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    /// A real public/queued/callback reference, also valid after list removal.
    /// A new outward holder may obtain its own field source after removal;
    /// this does not re-register a consumer or recreate an Android object.
    pub(crate) fn original_source(self: &Arc<Self>, application: native_application_abi::SharedReference)
        -> Result<ConsumerSource, CallbackFailure> {
        let mut binding = lock(&self.app_field);
        let fields = match binding.upgrade() {
            Some(fields) => fields,
            None => {
                let app = lock(&self.initialized).app.upgrade();
                let fields = DelegateAppField::new(app);
                *binding = Arc::downgrade(&fields);
                fields
            },
        };
        drop(binding);
        Ok(ConsumerSource::new(self.clone(), fields, application))
    }
    pub fn validate_data(&self) -> Result<(), CallbackFailure> {
        let app = self.app()?;
        let permission = crate::util::package_manager_helper::has_shortcuts_permission(app.application_context())?;
        let list = lock(&self.initialized).apps_list.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let prior = lock(&list).has_shortcut_host_permission();
        if permission != prior { app.model().force_reload()?; }
        if let Some(quickstep) = &self.quickstep {
            // Original all-apps predictor before widget predictor. Never hold
            // the fields loan across an Android virtual method.
            let predictor = lock(quickstep).all_apps.predictor.clone();
            if predictor.is_some() { return Err(unpaired_predictor()); }
            let predictor = lock(quickstep).widgets.predictor.clone();
            if predictor.is_some() { return Err(unpaired_predictor()); }
        }
        Ok(())
    }
    pub fn mark_active(&self) { if self.quickstep.is_some() { self.active.store(true, Ordering::Relaxed); } }
    pub fn workspace_load_complete(&self)->Result<(),CallbackFailure>{
        if self.quickstep.is_none(){return Ok(());}
        self.destroy_predictors()?;
        if !self.active.load(Ordering::Relaxed){return Ok(());}
        let app=self.app()?;
        let application=app.application_context().rooted()?;
        let manager=Context::from(&application).app_prediction_manager()
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        if manager.is_none(){return Ok(());}
        // A published non-null service must use its actual session authority;
        // never manufacture a successful predictor or clear mActive instead.
        Err(unpaired_predictor())
    }
    pub fn model_load_complete(self:&Arc<Self>)->Result<(),CallbackFailure>{
        if self.quickstep.is_none(){return Ok(());}
        let app=self.app()?;
        let prefs=crate::launcher_prefs::LauncherPrefs::device_prefs(app.application_context())?;
        let last=prefs.get_long("LAST_SNAPSHOT_TIME_MILLIS",0)?;
        let now=native_system_time_client::current_time_millis();
        // Original Java long subtraction wraps; IS_DEBUG is the source's false
        // constant, not the device debuggable flag or a forced skip.
        if now.wrapping_sub(last)>=86_400_000{
            let items=self.snapshot_items()?;
            let instance=crate::logging::instance_id_sequence::InstanceIdSequence::new()?.new_instance_id()?;
            for info in items.values(){
                let parent=snapshot_container(info,&items)?;
                let atom=info.build_proto(parent.as_ref())?;
                crate::logging::stats_log_compat_manager::write_snapshot(&self.context,&atom,&instance)?;
            }
            // additionalSnapshotEvents is the original selected empty hook.
            prefs.edit()?.put_long("LAST_SNAPSHOT_TIME_MILLIS",now)?.apply()?;
        }
        if lock(&self.initialized).primary{self.register_snapshot_logging_callback()?;}
        Ok(())
    }
    fn snapshot_items(&self)->Result<std::collections::BTreeMap<i32,super::data::item_info_ref::ItemInfoRef>,CallbackFailure>{
        let data=self.data_model()?;let _monitor=data.monitor.enter();
        let items=data.state().items_id_map.clone();Ok(items)
    }
    fn register_snapshot_logging_callback(self:&Arc<Self>)->Result<(),CallbackFailure>{
        let manager=self.quickstep.as_ref().and_then(|quickstep|lock(quickstep).stats_manager.clone());
        if manager.is_none(){debug("Failed to get StatsManager")?;}
        let registration=(||{
            let manager=manager.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let application=self.context.rooted()?.shared_application_reference();
            let source=self.original_source(application)?;
            let callback=Arc::new(SnapshotCallback{delegate:Arc::downgrade(self),source:source.clone()});
            let executor=Arc::new(SnapshotExecutor{context:self.context.clone(),source:source.clone()});
            manager.set_pull_atom_callback_queued_with_source(10108,None,executor,callback,source.application())?;
            debug("Successfully registered for launcher snapshot logging!")
        })();
        match registration{
            Err(original)if native_throwable_sdk::borrowed_readout(&original)
                .map_or(false,|readout|readout.operations.runtime_exception)=>{
                error("Failed to register launcher snapshot logging callback with StatsManager",&original)
            },other=>other,
        }
    }
    fn on_pull_snapshot(&self,events:&mut Vec<native_stats_event_sdk::StatsEvent>)->Result<i32,CallbackFailure>{
        let instance=crate::logging::instance_id_sequence::InstanceIdSequence::new()?.new_instance_id()?;
        let items=self.snapshot_items()?;
        for info in items.values(){
            let parent=snapshot_container(info,&items)?;
            let atom=info.build_proto(parent.as_ref())?;
            let text=atom.diagnostic_text()?;
            native_log_output::debug_nullable(native_log_output::MAIN,Some(&"QuickstepModelDelegate".to_utf16_vec()),Some(&text))?;
            events.push(crate::logging::stats_log_compat_manager::build_stats_event(&self.context,&atom,Some(&instance))?);
        }
        debug(&format!("Successfully logged {} workspace items with instanceId={}",items.len(),instance.id()))?;
        // The selected additionalSnapshotEvents override is empty. Actual
        // SettingsChangeLogger callback work remains explicit until paired.
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "Unpaired: SettingsChangeLogger snapshot callback")))
    }
    pub fn load_and_bind_workspace_items(&self, users: &UserManagerState,
        callbacks: &Arc<CallbacksSnapshot>, pinned: &HashMap<ShortcutKey, native_context_sdk::ShortcutInfo>)
        -> Result<(), CallbackFailure> {
        let Some(quickstep) = &self.quickstep else { return Ok(()); };
        let (storage, container, idp) = { let fields = lock(quickstep);
            (fields.hotseat.storage.clone(), fields.hotseat.container_id, fields.idp.clone()) };
        let idp = idp.and_then(|idp| idp.upgrade()).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let maximum = idp.fields().num_database_hotseat_icons;
        self.load_and_bind_items(users, callbacks, pinned, maximum, container, storage)
    }
    pub fn load_and_bind_all_apps_items(&self, users: &UserManagerState,
        callbacks: &Arc<CallbacksSnapshot>, pinned: &HashMap<ShortcutKey, native_context_sdk::ShortcutInfo>)
        -> Result<(), CallbackFailure> {
        let Some(quickstep) = &self.quickstep else { return Ok(()); };
        let (storage, container, idp) = { let fields = lock(quickstep);
            (fields.all_apps.storage.clone(), fields.all_apps.container_id, fields.idp.clone()) };
        let idp = idp.and_then(|idp| idp.upgrade()).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let maximum = idp.fields().num_database_all_apps_columns;
        self.load_and_bind_items(users, callbacks, pinned, maximum, container, storage)
    }
    fn load_and_bind_items(&self, users: &UserManagerState, callbacks: &Arc<CallbacksSnapshot>,
        _pinned: &HashMap<ShortcutKey, native_context_sdk::ShortcutInfo>, maximum: i32, container_id: i32,
        storage: Arc<crate::util::persisted_item_array::PersistedItemArray>) -> Result<(), CallbackFailure> {
        let app = self.app()?;
        // Original WorkspaceItemFactory exists even when openRead later throws
        // FNF. It stores these original references/counts; no eager query runs.
        let read_count = 0;
        let mut factory = |_kind, _user, _intent| {
            if read_count >= maximum { return Ok(None); }
            let _original_app = &app;
            let _original_container = container_id;
            // Not reached through a FNF read; positive Reader/factory is not
            // treated as empty or as successfully restored prediction rows.
            Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "Unpaired: persisted prediction WorkspaceItemFactory positive row")))
        };
        let resolve_user = |serial| {
            let user = users.all_users.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(&serial).cloned();
            user.map(|user| user.identifier()).transpose()
        };
        let items = storage.read(app.application_context(), &mut factory, &resolve_user)?;
        let items = Arc::new(FixedContainerItemFields { container_id, items:Arc::new(items) });
        if crate::config::feature_flags::FeatureFlags::change_model_delegate_loading_order(&self.context)? {
            self.bind_prediction_items(callbacks, items.clone())?;
        }
        let retired = self.data_model()?.state().extra_items.insert(container_id, items);
        drop(retired);
        Ok(())
    }
    pub fn load_and_bind_other_items(&self, callbacks: &Arc<CallbacksSnapshot>) -> Result<(), CallbackFailure> {
        let Some(quickstep) = &self.quickstep else { return Ok(()); };
        let container_id = lock(quickstep).widgets.container_id;
        // This original recommendation list is deliberately NEW and empty:
        // unlike all-apps/hotseat predictions, it is not persisted on disk.
        let items = Arc::new(FixedContainerItemFields { container_id, items: Arc::new(Vec::new()) });
        let retired = self.data_model()?.state().extra_items.insert(container_id, items.clone());
        drop(retired);
        self.bind_prediction_items(callbacks, items)?;
        self.load_string_cache()
    }
    fn bind_prediction_items(&self, callbacks: &Arc<CallbacksSnapshot>, items: FixedContainerItems)
        -> Result<(), CallbackFailure> {
        let application = self.context.rooted()?;
        let source = application.shared_application_reference();
        let callbacks = callbacks.clone();
        crate::image::class_fields()?.executors(&self.context)?.main.execute(
            crate::util::looper_executor::Runnable::new(move || {
                for callback in callbacks.iter() { callback.bind_extra_container_items(&items)?; }
                Ok(())
            }), &source)
    }
    pub fn bind_all_model_extras(&self, callbacks: &Arc<CallbacksSnapshot>) -> Result<(), CallbackFailure> {
        if self.quickstep.is_none() { return Ok(()); }
        let data = self.data_model()?;
        let containers = data.state().extra_items.values().cloned().collect::<Vec<_>>();
        let callbacks = callbacks.clone();
        let application = self.context.rooted()?;
        let source = application.shared_application_reference();
        crate::image::class_fields()?.executors(&self.context)?.main.execute(
            crate::util::looper_executor::Runnable::new(move || {
                for callback in callbacks.iter() {
                    for container in &containers { callback.bind_extra_container_items(container)?; }
                }
                Ok(())
            }), &source)
    }
    pub fn load_string_cache(&self) -> Result<(), CallbackFailure> {
        let data = self.data_model()?;
        super::string_cache::StringCache::load_strings(&self.context, &data)
    }
    pub(crate) fn on_app_target_event(&self, _event: &native_app_prediction_client::AppTargetEvent,
        client: i32) -> Result<(), CallbackFailure> {
        let quickstep = self.quickstep.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let predictor = { let fields = lock(quickstep);
            match client { -102 => fields.all_apps.predictor.clone(), -111 => fields.widgets.predictor.clone(),
                _ => fields.hotseat.predictor.clone() } };
        if predictor.is_some() { return Err(unpaired_predictor()); }
        Ok(())
    }
    pub fn destroy(&self) -> Result<(), CallbackFailure> {
        let Some(quickstep) = &self.quickstep else { return Ok(()); };
        self.active.store(false, Ordering::Relaxed);
        let entry = lock(quickstep).consumer_entry.clone();
        crate::image::class_fields()?.stats_log_compat_fields(&self.context)?.remove(&entry);
        if lock(&self.initialized).primary {
            let manager = lock(quickstep).stats_manager.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            manager.clear_pull_atom_callback(10108)?;
        }
        self.destroy_predictors()
    }
    fn destroy_predictors(&self) -> Result<(), CallbackFailure> {
        let Some(quickstep) = &self.quickstep else { return Ok(()); };
        for slot in 0..3 {
            let predictor = { let fields = lock(quickstep);
                match slot { 0 => fields.all_apps.predictor.clone(), 1 => fields.hotseat.predictor.clone(),
                    _ => fields.widgets.predictor.clone() } };
            if let Some(predictor) = predictor {
                // A non-null AppPredictor requires its actual authority and
                // lifecycle API. The nullable service branch does not fabricate
                // such an object, clear the field or report successful destroy.
                drop(predictor);
                return Err(unpaired_predictor());
            }
        }
        Ok(())
    }
}
struct SnapshotCallback{delegate:Weak<ModelDelegate>,source:ConsumerSource}
impl native_stats_manager_client::StatsPullAtomCallback for SnapshotCallback{
    fn on_pull_atom(&self,_atom:i32,events:&mut Vec<native_stats_event_sdk::StatsEvent>)->binder::Result<i32>{
        let result=self.delegate.upgrade().expect("registered callback source owns same delegate")
            .on_pull_snapshot(events);
        result.map_err(|original|native_binder_failure_sdk::callback_failure_to_status(
            original))
    }
}
struct SnapshotExecutor{context:InwardApplicationContext,source:ConsumerSource}
impl native_stats_manager_client::StatsPullExecutor for SnapshotExecutor{
    fn execute(&self,work:native_stats_manager_client::PullAtomWork)->native_stats_manager_client::ScheduleOutcome{
        let result=(||{
            let executor=crate::image::class_fields()?.executors(&self.context)?.model.clone();
            let work=Arc::new(Mutex::new(Some(work)));
            let source=self.source.clone();
            executor.execute(crate::util::looper_executor::Runnable::new(move||{
                let _source=&source;
                let work=lock(&work).take().expect("one original MODEL pull Runnable invocation");
                let completion=work.run();
                if completion.is_normal(){Ok(())}else{
                    Err(unsafe{CallbackFailure::from_uncaught(completion.clone_failure())})
                }
            }),self.source.shared_application())
        })();
        match result{Ok(())=>native_stats_manager_client::ScheduleOutcome::Accepted,
            Err(original)=>native_stats_manager_client::ScheduleOutcome::Thrown(
                original.into_future_completion().clone_failure())}
    }
}
fn snapshot_container(info:&super::data::item_info_ref::ItemInfoRef,
    items:&std::collections::BTreeMap<i32,super::data::item_info_ref::ItemInfoRef>)
    ->Result<Option<Arc<Mutex<super::data::folder_info::FolderInfo>>>,CallbackFailure>{
    let id=info.read(|info|info.container);
    if id<=0{return Ok(None);}
    let container=items.get(&id);
    if let Some(super::data::item_info_ref::ItemInfoRef::Folder(folder))=container{return Ok(Some(folder.clone()));}
    let mut text="Item info: ".to_utf16_vec();text.extend(info.diagnostic_text()?);
    text.extend(" found with invalid container: ".encode_utf16());
    match container{None=>text.extend("null".encode_utf16()),Some(container)=>text.extend(container.diagnostic_text()?)}
    native_log_output::error_nullable(native_log_output::MAIN,Some(&"QuickstepModelDelegate".to_utf16_vec()),Some(&text))?;
    if let Some(container)=container{
        let class=match container{
            super::data::item_info_ref::ItemInfoRef::Workspace(_)=>"WorkspaceItemInfo",
            super::data::item_info_ref::ItemInfoRef::Folder(_)=>unreachable!("Folder cast succeeded above"),
            super::data::item_info_ref::ItemInfoRef::Widget(_)=>"LauncherAppWidgetInfo",
            super::data::item_info_ref::ItemInfoRef::App(_)=>"AppInfo",
        };
        let message=format!("com.android.launcher3.model.data.{class} cannot be cast to com.android.launcher3.model.data.FolderInfo");
        Err(native_throwable_sdk::class_cast_message(Some(&message.to_utf16_vec())))
    }else{Ok(None)}
}
fn debug(text:&str)->Result<(),CallbackFailure>{native_log_output::debug_nullable(native_log_output::MAIN,
    Some(&"QuickstepModelDelegate".to_utf16_vec()),Some(&text.to_utf16_vec())).map(|_|())}
fn error(text: &str, original: &CallbackFailure) -> Result<(), CallbackFailure> {
    let throwable = native_throwable_sdk::failure_throwable(original).ok_or_else(|| original.clone())?;
    native_log_output::write_failure_throwable(native_log_output::MAIN, 6,
        &"QuickstepModelDelegate".to_utf16_vec(), &text.to_utf16_vec(), &throwable).map(|_| ())
}
struct PredictorState {
    container_id: i32,
    storage: Arc<crate::util::persisted_item_array::PersistedItemArray>,
    predictor: Option<native_application_abi::SharedReference>,
}
impl PredictorState {
    fn new(container_id: i32, name: &str) -> Self {
        Self { container_id, storage: Arc::new(crate::util::persisted_item_array::PersistedItemArray::new(name)),
            predictor: None }
    }
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> { value.lock().unwrap_or_else(std::sync::PoisonError::into_inner) }
#[derive(Debug)]
struct UnpairedModelDelegateOverride;
impl std::fmt::Display for UnpairedModelDelegateOverride {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("Unpaired: resource-selected ModelDelegate declaration")
    }
}
impl std::error::Error for UnpairedModelDelegateOverride {}
#[derive(Debug)]
struct UnpairedAppStateField;
impl std::fmt::Display for UnpairedAppStateField {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("NativeBoundary: original AppState constructor mApp field was retired")
    }
}
impl std::error::Error for UnpairedAppStateField {}
fn unpaired_predictor() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
        "Unpaired: non-null AppPredictor lifecycle"))
}
