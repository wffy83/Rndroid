// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original LauncherWidgetHolder/QuickstepWidgetHolder startup and listening
//! lifecycle. Host authority and callback/Message state stay in Framework.
//! Widget views/RemoteViews application are not synthesized by this component.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::{config::feature_flags::FeatureFlags,util::looper_executor::Runnable,
    widget::launcher_app_widget_provider_info::LauncherAppWidgetProviderInfo};
use native_activity_client::ActivitySource;
use native_application_abi::SharedReference;
use native_application_client::{ApplicationContext,InwardApplicationContext};
use native_appwidget_host_client::{AppWidgetHostCallbacks, AppWidgetHostMember, InteractionHandler};
use native_context_sdk::{AppWidgetProviderInfo,Context};
use native_handler_runtime::CallbackFailure;
use native_sparse_array_client::SparseArray;
use native_view_client::ConstructorContext;
use std::sync::{Arc,Mutex,Weak,atomic::{AtomicI32,Ordering}};
type Result<T>=std::result::Result<T,CallbackFailure>;
const HOST_ID:i32=1024;
const LISTENING:i32=1;
const NORMAL:i32=2;
const STARTED:i32=4;
const RESUMED:i32=8;

pub trait AppWidgetRemovedCallback:Send+Sync{fn removed(&self,id:i32)->Result<()>;}
pub trait ProviderChangedListener:Send+Sync{fn changed(&self)->Result<()>;}
#[derive(Clone)]
enum OriginalContext{Application,Activity(ActivitySource)}
#[derive(Clone)]
struct ContextSource{application:InwardApplicationContext,original:OriginalContext}
impl ContextSource{
    fn rooted_shared(&self) -> Result<SharedReference> {
        match &self.original {
            OriginalContext::Application => Ok(self.application.rooted()?.shared_application_reference()),
            OriginalContext::Activity(source) => source.rooted_shared(),
        }
    }
    fn activity_field(&self)->Option<&ActivitySource>{match &self.original{
        OriginalContext::Application=>None,OriginalContext::Activity(source)=>Some(source)}}
}
enum Incoming<'a>{Application(&'a Context),Activity(&'a ConstructorContext)}
impl Incoming<'_>{
    fn resources(&self)->Result<native_system_resources_client::Resources>{match self{
        Self::Application(context)=>context.context_resources().map_err(|error|error.into_callback_failure())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure),
        Self::Activity(context)=>context.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure),
    }}
    fn application(&self,issuer:&InwardApplicationContext)->Result<InwardApplicationContext>{
        match self{
            Self::Application(context)=>{
                let original=context.application_context()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                original.into_inward(issuer.source_binding())
            },
            Self::Activity(context)=>{
                let issued=context.application_context()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                ApplicationContext::from(issued).into_inward(issuer.source_binding())
            },
        }
    }
    fn host(&self, callbacks: Arc<HookFields>, queue: Option<&native_handler_runtime::MessageQueue>)
        -> Result<AppWidgetHostMember> {
        match self{
            Self::Application(context) => AppWidgetHostMember::new_context(context, HOST_ID, queue, callbacks),
            Self::Activity(context) => AppWidgetHostMember::new(context, HOST_ID, queue, callbacks),
        }
    }
}
/// SAME original holder fields. None of these fields owns an outward
/// Activity/root, and no worker contains or borrows a MAIN Rc<Launcher>.
pub struct LauncherWidgetHolder{
    source:ContextSource,
    host:once_cell::sync::OnceCell<AppWidgetHostMember>,
    // These are actual three superclass SparseArray allocations, not an
    // inferred empty result from the database or service's current records.
    views:SparseArray,pending_views:SparseArray,deferred_views:SparseArray,
    flags:AtomicI32,quickstep:bool,
    quickstep_views:once_cell::sync::OnceCell<SparseArray>,
    pending_updates:once_cell::sync::OnceCell<SparseArray>,
    interaction_handler:Option<InteractionHandler>,
    removed:Option<Arc<dyn AppWidgetRemovedCallback>>,
    provider_listeners:Mutex<Vec<Arc<dyn ProviderChangedListener>>>,
}
impl LauncherWidgetHolder{
    /// Original newInstance(Context) used by DatabaseHelper's ghost sanitizer.
    /// It still selects HolderFactory from real Resources and queries Host IDs.
    pub fn new_instance(application:&InwardApplicationContext)->Result<Arc<Self>>{
        let rooted=application.rooted()?;let context=Context::from(&rooted);
        Self::new_incoming(Incoming::Application(&context),ContextSource{
            application:application.clone(),original:OriginalContext::Application},None,None)
    }
    /// Original QuickstepLauncher.createAppWidgetHolder incoming Activity and
    /// its actual removed callback/interaction handler. No Application receiver
    /// is substituted for its Context resource or Host constructor calls.
    pub fn new_for_activity(context:&ConstructorContext,application:&InwardApplicationContext,
        source:ActivitySource,removed:Option<Arc<dyn AppWidgetRemovedCallback>>,
        interaction:Option<InteractionHandler>)->Result<Arc<Self>>{
        Self::new_incoming(Incoming::Activity(context),ContextSource{application:application.clone(),
            original:OriginalContext::Activity(source)},removed,interaction)
    }
    fn new_incoming(incoming:Incoming<'_>,source:ContextSource,
        removed:Option<Arc<dyn AppWidgetRemovedCallback>>,interaction:Option<InteractionHandler>)->Result<Arc<Self>>{
        // HolderFactory.newFactory calls Overrides on the incoming receiver,
        // before the subclass's FeatureFlag getter or any instance constructor.
        let name=incoming.resources()?.text(crate::r::WIDGET_HOLDER_FACTORY_CLASS)
            .map_err(|error|error.into_callback_failure())?;
        let quickstep_factory=if name.is_empty(){false}else if name==
            "com.android.launcher3.uioverrides.QuickstepWidgetHolder$QuickstepHolderFactory".to_utf16_vec(){true}
            else{return Err(unpaired("unpaired native HolderFactory declaring class"));};
        // The selected QuickstepLauncher override checkcasts the factory
        // BEFORE newInstance/its FeatureFlag getter. DB's base newInstance
        // has no such cast and still admits the ordinary empty-resource class.
        if matches!(&incoming,Incoming::Activity(_))&&!quickstep_factory{
            return Err(native_throwable_sdk::class_cast_message(Some(&
                "LauncherWidgetHolder.HolderFactory cannot be cast to QuickstepHolderFactory".to_utf16_vec())));
        }
        let quickstep=quickstep_factory&&FeatureFlags::enable_widget_host_in_background(&source.application)?;
        // The actual Quickstep class initializes these original static fields
        // only when its constructor is selected, not in the ordinary branch.
        let statics=if quickstep{Some(crate::image::class_fields()?.widget_holder_statics()?)}else{None};
        let views=SparseArray::new()?;let pending_views=SparseArray::new()?;let deferred_views=SparseArray::new()?;
        let holder=Arc::new(Self{source,host:once_cell::sync::OnceCell::new(),views,pending_views,deferred_views,
            flags:AtomicI32::new(NORMAL),quickstep,quickstep_views:once_cell::sync::OnceCell::new(),
            pending_updates:once_cell::sync::OnceCell::new(),
            interaction_handler:interaction.clone(),removed,provider_listeners:Mutex::new(Vec::new())});
        let host=if let Some(statics)=statics.as_ref(){
            statics.create_host(&incoming,&holder.source.application)?
        }else{
            let fields=Arc::new(HookFields::Ordinary{holder:Arc::downgrade(&holder),source:holder.source.clone()});
            let host = incoming.host(fields, None)?;
            // The Quickstep factory's ordinary anonymous subclass calls super
            // first, then this real setter (including a genuine null argument).
            if quickstep_factory{host.rooted()?.set_interaction_handler(interaction.as_ref())?;}
            host
        };
        holder.host.set(host).unwrap_or_else(|_|unreachable!("fresh original holder host"));
        if quickstep{
            // Original subclass initializers follow super/createHost. No UI
            // views are created by these two genuine empty SparseArrays.
            let views=SparseArray::new()?;let pending=SparseArray::new()?;
            // Publish fields on the SAME original allocation. In particular,
            // the superclass's inward enclosing identity is never reallocated.
            holder.quickstep_views.set(views).unwrap_or_else(|_|unreachable!("fresh Quickstep views"));
            holder.pending_updates.set(pending).unwrap_or_else(|_|unreachable!("fresh Quickstep pending updates"));
            let statics=statics.unwrap();let same=holder.clone();
            let source=holder.source.rooted_shared()?;
            crate::image::class_fields()?.executors(&holder.source.application)?.main.execute(
                Runnable::new(move||statics.add_holder(same.clone())),&source)?;
            Ok(holder)
        }else{Ok(holder)}
    }
    fn host(&self)->Result<&AppWidgetHostMember>{self.host.get().ok_or_else(native_throwable_sdk::null_pointer_failure)}
    pub fn get_app_widget_ids(&self)->Result<Option<Vec<i32>>>{self.host()?.rooted()?.app_widget_ids()}
    pub fn delete_app_widget_id(&self,id:i32)->Result<()>{
        self.host()?.rooted()?.delete_app_widget_id(id)?;
        self.views.remove(id)?;
        if FeatureFlags::enable_cached_widget(&self.source.application)?{
            let state=crate::image::class_fields()?.launcher_app_state(&self.source.application)?;
            state.remove_cached_remote_view(id);
        }
        if self.quickstep{
            self.quickstep_views.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?.remove(id)?;
            crate::image::class_fields()?.widget_holder_statics()?._listeners.remove(id)?;
        }
        Ok(())
    }
    /// The actual first bind clears the original holder's view collections.
    /// Shared Quickstep keeps its service callbacks/host and drops no provider
    /// records; ordinary Launcher delegates to its superclass Host first.
    pub fn clear_views(&self)->Result<()>{
        if self.quickstep{
            self.quickstep_views.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?.clear()?;
            let statics=crate::image::class_fields()?.widget_holder_statics()?;
            if statics._listeners.size()?!=0{
                return Err(unpaired("QuickstepWidgetHolder existing HostView listener remove(this)"));
            }
        }else{
            self.host()?.rooted()?.clear_views()?;
            if FeatureFlags::enable_cached_widget(&self.source.application)?{self.deferred_views.clear()?;}
            self.views.clear()?;
        }Ok(())
    }
    pub fn is_listening(&self)->bool{self.flags.load(Ordering::Relaxed)&LISTENING!=0}
    fn set_listening(&self,value:bool){if value{self.flags.fetch_or(LISTENING,Ordering::Relaxed);}
        else{self.flags.fetch_and(!LISTENING,Ordering::Relaxed);}}
    pub fn start_listening(&self)->Result<()>{
        if crate::model::widgets_model::GO_DISABLE_WIDGETS{return Ok(());}
        self.set_listening(true);
        if let Err(original)=self.host()?.rooted()?.start_listening(){
            if !native_throwable_sdk::is_exception(&original){return Err(original);}
            if !crate::utilities::Utilities::is_binder_size_error(&original)?{
                let cause=native_throwable_sdk::retained_cause(&original).ok_or_else(||original.clone())?;
                return Err(native_throwable_sdk::runtime_exception_cause(cause));
            }
        }
        self.update_deferred_views()
    }
    fn update_deferred_views(&self)->Result<()>{
        // Loop uses the real array, not a DB-derived widget count. A restored
        // HostView needs the separately admitted original rendering path.
        if self.views.size()?!=0{return Err(unpaired("LauncherWidgetHolder deferred HostView reinflation"));}
        if let Some(pending)=self.pending_updates.get(){
            if pending.size()?!=0{return Err(unpaired("QuickstepWidgetHolder pending HostView updates"));}
            pending.clear()?;
        }Ok(())
    }
    pub fn stop_listening(&self)->Result<()>{
        if crate::model::widgets_model::GO_DISABLE_WIDGETS{return Ok(());}
        if self.quickstep{self.host()?.rooted()?.set_app_widget_hidden()?;}
        else{
            if FeatureFlags::enable_cached_widget(&self.source.application)?{
                // getInstance is unconditional even when the actual array is
                // empty; never infer a cache/no-call shortcut from DB type4.
                let state=crate::image::class_fields()?.launcher_app_state(&self.source.application)?;
                state.with_cached_remote_views(|| {
                    if self.views.size()?!=0{
                        // No ordinary HostView/RemoteViews producer is connected yet.
                        return Err(unpaired("LauncherWidgetHolder positive cached RemoteViews transfer"));
                    }
                    Ok(())
                })?;
            }
            self.host()?.rooted()?.stop_listening()?;
        }
        self.set_listening(false);Ok(())
    }
    pub fn set_activity_started(&self,on:bool)->Result<()>{self.set_should_listen_flag(STARTED,on)}
    pub fn set_activity_resumed(&self,on:bool)->Result<()>{self.set_should_listen_flag(RESUMED,on)}
    pub fn set_state_is_normal(&self,on:bool)->Result<()>{self.set_should_listen_flag(NORMAL,on)}
    fn set_should_listen_flag(&self,flag:i32,on:bool)->Result<()>{
        if on{self.flags.fetch_or(flag,Ordering::Relaxed);}else{self.flags.fetch_and(!flag,Ordering::Relaxed);}
        let listening=self.is_listening();let flags=self.flags.load(Ordering::Relaxed);
        let needed=if self.quickstep{NORMAL|STARTED}else{NORMAL|STARTED|RESUMED};
        if !listening&&flags&needed==needed{self.start_listening()?;}
        else if listening&&flags&STARTED==0{self.stop_listening()?;}Ok(())
    }
    pub fn destroy(self:&Arc<Self>)->Result<()>{
        if !self.quickstep{return Ok(());} // Original ordinary destroy is NOP.
        let holder=self.clone();let source=self.source.rooted_shared()?;
        let statics=crate::image::class_fields()?.widget_holder_statics()?;
        let future=crate::image::class_fields()?.executors(&self.source.application)?.main.submit(
            Runnable::new(move||statics.remove_holder(&holder)),&source)?;
        match future.get(){
            Ok(value)=>{drop(value);Ok(())},
            Err(error)=>{let original=error.into_callback_failure();
                if !native_throwable_sdk::is_exception(&original){return Err(original);}
                let readout=native_throwable_sdk::failure_throwable(&original).ok_or_else(||original.clone())?;
                native_log_output::write_failure_throwable_nullable(native_log_output::MAIN,6,
                    Some(&"QuickstepWidgetHolder".to_utf16_vec()),
                    Some(&"Failed to remove self from holder list".to_utf16_vec()), &readout)
                    .map(|_|())
            },
        }
    }
    fn notify_providers(&self)->Result<()>{
        // Original per-holder new ArrayList before callbacks (not a weak list).
        let callbacks=self.provider_listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        for callback in callbacks{callback.changed()?;}Ok(())
    }
}
struct HolderArray{values:Vec<Arc<LauncherWidgetHolder>>,revision:u64}
/// Original QuickstepWidgetHolder class statics, once per same Application.
pub struct HolderStatics{
    host:Mutex<Option<AppWidgetHostMember>>,
    holders:Mutex<HolderArray>,
    _listeners:SparseArray,
}
impl HolderStatics{
    pub fn new()->Result<Arc<Self>>{
        Ok(Arc::new(Self{host:Mutex::new(None),holders:Mutex::new(HolderArray{values:Vec::new(),revision:0}),
            _listeners:SparseArray::new()?}))
    }
    fn create_host(&self,incoming:&Incoming<'_>,issuer:&InwardApplicationContext)->Result<AppWidgetHostMember>{
        if self.host.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_none(){
            let application=incoming.application(issuer)?;
            let rooted=application.rooted()?;let context=Context::from(&rooted);
            let callbacks = Arc::new(HookFields::Shared { application: application.clone() });
            let queue=crate::image::class_fields()?.executors(&application)?.ui_helper.queue();
            let host = AppWidgetHostMember::new_context(&context, HOST_ID, Some(&queue), callbacks)?;
            // Original static assignment precedes startListening. No new lock
            // serializes constructors across the original externally calling API.
            let retired=self.host.lock().unwrap_or_else(std::sync::PoisonError::into_inner).replace(host.clone());drop(retired);
            if !crate::model::widgets_model::GO_DISABLE_WIDGETS{host.rooted()?.start_listening()?;}
        }
        self.host.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn add_holder(&self,value:Arc<LauncherWidgetHolder>)->Result<()>{self.edit(Some(value),None)}
    fn remove_holder(&self,value:&Arc<LauncherWidgetHolder>)->Result<()>{self.edit(None,Some(value))}
    fn edit(&self,add:Option<Arc<LauncherWidgetHolder>>,remove:Option<&Arc<LauncherWidgetHolder>>)->Result<()>{
        // The static array owns each holder; the old array releases unlocked.
        let retired={let mut fields=self.holders.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut next=fields.values.clone();
            if let Some(add)=add{next.push(add);}
            if let Some(remove)=remove{let Some(index)=next.iter().position(|value|Arc::ptr_eq(value,remove))else{return Ok(());};next.remove(index);}
            fields.revision=fields.revision.wrapping_add(1);std::mem::replace(&mut fields.values,next)};
        drop(retired);Ok(())
    }
    fn for_each(&self,mut call:impl FnMut(&LauncherWidgetHolder)->Result<()>)->Result<()>{
        let (revision,count)={let fields=self.holders.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.revision,fields.values.len())};
        for index in 0..count{
            let holder={let fields=self.holders.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if fields.revision!=revision{return Err(native_throwable_sdk::concurrent_modification_failure());}
                fields.values[index].clone()};
            call(&holder)?;
        }
        if self.holders.lock().unwrap_or_else(std::sync::PoisonError::into_inner).revision!=revision{
            return Err(native_throwable_sdk::concurrent_modification_failure());
        }Ok(())
    }
}
enum HookFields{
    Ordinary{holder:Weak<LauncherWidgetHolder>,source:ContextSource},
    Shared{application:InwardApplicationContext},
}
struct OperationRoot {
    _holder: Arc<LauncherWidgetHolder>,
    _context: SharedReference,
}

impl AppWidgetHostCallbacks for HookFields {
    const OVERRIDES_PROVIDER_CHANGED: bool = true;

    fn rooted_source(&self) -> Result<SharedReference> {
        match self {
            Self::Shared { application } => Ok(application.rooted()?.shared_application_reference()),
            Self::Ordinary { holder, source } => {
                let holder = holder.upgrade().ok_or_else(|| unpaired("original holder source retired"))?;
                Ok(AppWidgetHostMember::retain_source(Arc::new(OperationRoot {
                    _holder: holder, _context: source.rooted_shared()?,
                })))
            }
        }
    }

    fn on_providers_changed(&self) -> Result<()> {
        match self {
            Self::Ordinary { holder, .. } => holder.upgrade()
                .ok_or_else(|| unpaired("live Host lost original holder"))?.notify_providers(),
            Self::Shared { application } => {
                let application = application.clone();
                let source = application.rooted()?.shared_application_reference();
                crate::image::class_fields()?.executors(&application)?.main.execute(Runnable::new(move || {
                    crate::image::class_fields()?.widget_holder_statics()?.for_each(LauncherWidgetHolder::notify_providers)
                }), &source)
            }
        }
    }

    fn on_app_widget_removed(&self, id: i32) -> Result<()> {
        match self {
            Self::Ordinary { holder, .. } => {
                let holder = holder.upgrade().ok_or_else(|| unpaired("live Host lost original holder"))?;
                if let Some(callback) = holder.removed.as_ref() {
                    callback.removed(id)?;
                }
                Ok(())
            }
            Self::Shared { application } => {
                let source = application.rooted()?.shared_application_reference();
                crate::image::class_fields()?.executors(application)?.main.execute(Runnable::new(move || {
                    crate::image::class_fields()?.widget_holder_statics()?.for_each(|holder| {
                        if let Some(callback) = holder.removed.as_ref() {
                            callback.removed(id)?;
                        }
                        Ok(())
                    })
                }), &source)
            }
        }
    }

    fn on_provider_changed(&self, host: &AppWidgetHostMember, id: i32, info: Option<&AppWidgetProviderInfo>)
        -> Result<()> {
        let application = match self {
            Self::Shared { application } => application,
            Self::Ordinary { source, .. } => &source.application,
        };
        let info = info.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let info = LauncherAppWidgetProviderInfo::from_provider_info(application, info)?;
        host.rooted()?.super_on_provider_changed(id, Some(&info.base))?;
        info.init_spans(crate::image::class_fields()?.invariant_device_profile(application)?.as_ref())?;
        Ok(())
    }
}
fn unpaired(text:&'static str)->CallbackFailure{CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,text))}
