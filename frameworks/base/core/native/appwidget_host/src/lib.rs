// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/appwidget/AppWidgetHost.java
// Copyright (C) 2009 The Android Open Source Project

//! Original AppWidgetHost. The service remains AppWidgetServiceImpl, the
//! callback Binder remains IAppWidgetHost, and updates use public Message's
//! actual pool/target/obj/recycle path on the constructor-selected Looper.
#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_appwidget_manager_client::{binder::{self as service_binder,IAppWidgetService},
    host_binder::{BnAppWidgetHost,IAppWidgetHost},
    pending_host_update::{UnpairedRemoteViews,Update},
    provider_info::{DisplayMetrics,ProviderInfo}};
use native_application_abi::Reference;
use native_handler_runtime::{CallbackFailure,Handler,MessageQueue,ObjectToken};
use crate::native_message::RustMessageObject;
use crate::native_sparse_array::SparseArray;
use parking_lot::ReentrantMutex;
use std::{any::Any,ffi::c_void,sync::{Arc,Mutex,Weak}};
use binder::Strong;

type Result<T> = std::result::Result<T,CallbackFailure>;
const HANDLE_UPDATE:i32=1;
const HANDLE_PROVIDER_CHANGED:i32=2;
const HANDLE_PROVIDERS_CHANGED:i32=3;
const HANDLE_VIEW_DATA_CHANGED:i32=4;
const HANDLE_APP_WIDGET_REMOVED:i32=5;

/// Original synchronous Context calls. This facet is not stored by AppWidgetHost;
/// op-package and the SAME mutable metrics object are its actual retained fields.
pub trait HostContext {
    /// Original Context.getOpPackageName, including a real nullable result.
    fn op_package_name(&self)->Result<Option<Vec<u16>>>;
    /// Original Resources.getDisplayMetrics, retaining its same mutable object.
    fn display_metrics(&self)->Result<Arc<dyn DisplayMetrics>>;
    /// Original PackageManager feature query during service binding.
    fn has_app_widgets_feature(&self)->Result<bool>;
    /// Original config_enableAppWidgetService resource, read on its real branch.
    fn enable_app_widget_service(&self)->Result<bool>;
}
/// Original subclass virtual methods. Implementations retain independent code,
/// use only inward enclosing fields, and return a complete source before any
/// queued/escaping use. No APP Rust object or vtable crosses the public SDK.
pub trait HostHooks:Send+Sync {
    /// Roots this same enclosing component before an escaping Host use.
    fn rooted_source(&self)->Result<Reference>;
    /// Original subclass notification that the provider list changed.
    fn on_providers_changed(&self)->Result<()>{Ok(())}
    /// Original subclass notification after removing this widget's listener.
    fn on_app_widget_removed(&self,_id:i32)->Result<()>{Ok(())}
    /// Original virtual provider change, with the inherited implementation by default.
    fn on_provider_changed(&self,host:&AppWidgetHost,id:i32,info:Option<ProviderInfo>)->Result<()>{
        host.on_provider_changed_base(id,info)
    }
}
/// The original AppWidgetHostListener, not a HostView substitute. HostView/
/// RemoteViews application is outside this selected startup/listening closure.
pub trait HostListener:Send+Sync {
    /// Applies the same nullable update through the original host listener.
    fn update_app_widget(&self,views:Option<&UnpairedRemoteViews>)->Result<()>;
    /// Updates the same nullable provider-info object after dimension conversion.
    fn on_update_provider_info(&self,info:Option<&ProviderInfo>)->Result<()>;
    /// Original notification for this child view's data change.
    fn on_view_data_changed(&self,view_id:i32)->Result<()>;
}

struct ServiceFields{initialized:bool,service:Option<Strong<dyn IAppWidgetService>>}
static SERVICE_LOCK:ReentrantMutex<()>=ReentrantMutex::new(());
static SERVICE:Mutex<ServiceFields>=Mutex::new(ServiceFields{initialized:false,service:None});
fn service()->Option<Strong<dyn IAppWidgetService>>{
    SERVICE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).service.clone()
}
fn bind_service(context:&dyn HostContext)->Result<()>{
    let _monitor=SERVICE_LOCK.lock();
    {let mut fields=SERVICE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if fields.initialized{return Ok(());}
        // Original flag is written BEFORE the PackageManager/Resources/SM calls.
        // A thrown constructor does not silently retry that static initialization.
        fields.initialized=true;
    }
    if !context.has_app_widgets_feature()?&&!context.enable_app_widget_service()?{return Ok(());}
    let binder=native_framework_service_manager::get_service_original("appwidget")?;
    let value=binder.map(service_binder::typed_from_binder).transpose()?;
    let retired=std::mem::replace(&mut SERVICE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).service,value);
    drop(retired);Ok(())
}
fn remote_failure(original:CallbackFailure,capital:bool)->CallbackFailure{
    if !native_binder_death::is_remote_callback_failure(&original){return original;}
    let Some(cause)=native_throwable_sdk::retained_cause(&original)else{return original;};
    if cause.readout.context.is_null(){
        if let Some(release)=cause.release{unsafe{release(cause.context);}}
        return original;
    }
    native_throwable_sdk::runtime_exception_message_cause(Some(&if capital{
        "System server dead?"}else{"system server dead?"}.to_utf16_vec()),cause)
}

/// Same original instance. The handler dispatcher and Binder callback carry
/// inward links; all queued Messages get a separate resident full Host source.
pub struct AppWidgetHost {
    package:Option<Vec<u16>>,host_id:i32,
    handler:once_cell::sync::OnceCell<Handler>,
    callbacks:once_cell::sync::OnceCell<Strong<dyn IAppWidgetHost>>,
    metrics:Mutex<Option<Arc<dyn DisplayMetrics>>>,
    listeners:Mutex<SparseArray<Arc<dyn HostListener>>>,
    interaction_handler:Mutex<Option<InteractionHandler>>,
    hooks:Arc<dyn HostHooks>,same:Weak<Self>,
}
impl AppWidgetHost {
    /// Same allocation, for this allocating owner's constructor/API fragment.
    pub fn same_allocation(&self)->Result<Arc<Self>>{
        self.same.upgrade().ok_or_else(||unpaired("AppWidgetHost allocation retired during original API call"))
    }
    /// Constructor-selected Looper is passed unchanged. The public two-argument
    /// constructor obtains Context.getMainLooper before entering this body.
    pub fn new(context:&dyn HostContext,host_id:i32,queue:&MessageQueue,hooks:Arc<dyn HostHooks>)
        ->Result<Arc<Self>>{
        let package=context.op_package_name()?;
        let host=Arc::new_cyclic(|same|Self{package,host_id,handler:once_cell::sync::OnceCell::new(),
            callbacks:once_cell::sync::OnceCell::new(),metrics:Mutex::new(None),
            listeners:Mutex::new(SparseArray::new()),interaction_handler:Mutex::new(None),hooks,same:same.clone()});
        // Exactly one original UpdateHandler identity, not typed transport and
        // not a temporary base Handler followed by a second derived Handler.
        let dispatch=Arc::new(UpdateHandler{host:Arc::downgrade(&host)});
        let raw=unsafe{crate::native_handler_runtime_owner::new_rust_message_handler_on_owned_queue(
            queue.clone().into_owned_native_handle(),false,dispatch)};
        let handler=unsafe{Handler::from_owned_native_handle(raw)};
        host.handler.set(handler).unwrap_or_else(|_|unreachable!("fresh Host handler"));
        let callbacks=BnAppWidgetHost::new_binder(Callbacks{host:Arc::downgrade(&host)},Default::default());
        host.callbacks.set(callbacks).unwrap_or_else(|_|unreachable!("fresh Host callbacks"));
        let metrics=context.display_metrics()?;
        *host.metrics.lock().unwrap_or_else(std::sync::PoisonError::into_inner)=Some(metrics);
        bind_service(context)?;Ok(host)
    }
    /// Complete independent source for a real callback/send/escaping Host API
    /// reference. The inward mWidgetHost member itself must not hold this root.
    pub fn rooted(self:&Arc<Self>)->Result<Reference>{
        let source=self.hooks.rooted_source()?;
        let root=Arc::new(HostRoot{_host:self.clone(),_source:source});
        Ok(unsafe { Reference::from_raw_parts(Arc::into_raw(root).cast(),retain_root,release_root) })
    }
    /// Original requested-id snapshot, service call and ordered pending updates.
    pub fn start_listening(&self)->Result<()>{
        let Some(service)=service()else{return Ok(());};
        let ids={let mut listeners=self.listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let n=listeners.size_compacted();let mut ids=Vec::new();
            ids.try_reserve_exact(n).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
            for i in 0..n{ids.push(listeners.key_at(i as i32)?);}ids};
        let updates=service.start_listening(self.callbacks.get().cloned(),self.package.as_deref(),self.host_id,Some(&ids))
            .map_err(|error|remote_failure(error,false))?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        for update in &updates{match &update.update{
            Update::Views(views)=>self.update_app_widget_view(update.app_widget_id,views.as_ref())?,
            Update::ProviderChanged(info)=>self.hooks.on_provider_changed(self,update.app_widget_id,info.clone())?,
            Update::ViewDataChanged(view_id)=>self.view_data_changed(update.app_widget_id,*view_id)?,
            Update::Removed=>self.dispatch_removed(update.app_widget_id)?,
            Update::Unknown(_)=>{},
        }}Ok(())
    }
    /// Original service stop, distinct from the visibility-only hidden request.
    pub fn stop_listening(&self)->Result<()>{
        let Some(service)=service()else{return Ok(());};
        service.stop_listening(self.package.as_deref(),self.host_id).map_err(|error|remote_failure(error,false))
    }
    /// Original field setter; the same interface object retires before its
    /// independently retained declaring code, outside the short field borrow.
    pub fn set_interaction_handler(&self,value:Option<InteractionHandler>){
        let retired=std::mem::replace(&mut *self.interaction_handler.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),value);drop(retired);
    }
    /// Quickstep's stop calls this real API; it neither clears callbacks nor
    /// prunes the service Host and must not be replaced by stopListening.
    pub fn set_app_widget_hidden(&self)->Result<()>{
        let Some(service)=service()else{return Ok(());};
        service.set_app_widget_hidden(self.package.as_deref(),self.host_id).map_err(|error|remote_failure(error,true))
    }
    /// Original host-id query, including service-null empty array and wire null.
    pub fn app_widget_ids(&self)->Result<Option<Vec<i32>>>{
        let Some(service)=service()else{return Ok(Some(Vec::new()));};
        service.app_widget_ids_for_host(self.package.as_deref(),self.host_id).map_err(|error|remote_failure(error,false))
    }
    fn listener(&self,id:i32)->Option<Arc<dyn HostListener>>{
        self.listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(id)
    }
    /// Removes this widget's original listener, retiring it outside the borrow.
    pub fn remove_listener(&self,id:i32){
        let retired=self.listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner).delete(id);drop(retired);
    }
    /// Clears the original listener array and retires old listeners outside its lock.
    pub fn clear_views(&self){
        SparseArray::clear_shared(&self.listeners).expect("valid private SparseArray Object[] prefix");
    }
    /// Original dimension conversion followed by the same listener's provider update.
    pub fn on_provider_changed_base(&self,id:i32,info:Option<ProviderInfo>)->Result<()>{
        let listener=self.listener(id);
        let info=info.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let metrics=self.metrics.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        info.update_dimensions(metrics.as_ref())?;
        if let Some(listener)=listener{listener.on_update_provider_info(Some(&info))?;}Ok(())
    }
    fn update_app_widget_view(&self,id:i32,views:Option<&UnpairedRemoteViews>)->Result<()>{
        if let Some(listener)=self.listener(id){listener.update_app_widget(views)?;}Ok(())
    }
    fn view_data_changed(&self,id:i32,view_id:i32)->Result<()>{
        if let Some(listener)=self.listener(id){listener.on_view_data_changed(view_id)?;}Ok(())
    }
    /// Original deleteAppWidgetId: a missing service leaves the listener alone;
    /// otherwise removal is committed before the synchronous service call.
    pub fn delete_app_widget_id(&self,id:i32)->Result<()>{
        let Some(service)=service()else{return Ok(());};
        self.remove_listener(id);
        service.delete_app_widget_id(self.package.as_deref(),id)
            .map_err(|original|remote_failure(original,false))
    }
    fn dispatch_removed(&self,id:i32)->Result<()>{self.remove_listener(id);self.hooks.on_app_widget_removed(id)}

    fn enqueue(&self,what:i32,arg1:i32,arg2:i32,info:Option<ProviderInfo>)->Result<()>{
        let same=self.same.upgrade().ok_or_else(||unpaired("AppWidgetHost Handler source retired"))?;
        let source=same.rooted()?;
        let handler=self.handler.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let handler = unsafe {
            Handler::from_owned_native_handle(crate::native_handler_runtime_owner::handler_with_source(
                handler.clone().into_owned_native_handle(), source.clone()))
        };
        let message = crate::native_message::ObtainedMessage::obtain();
        message.set_owned_target(Some(handler));
        message.set_what(what).set_arg1(arg1).set_arg2(arg2);
        message.set_rust_object(info.map(|info| Arc::new(ProviderMessageObject(info)) as Arc<dyn RustMessageObject>));
        message.send_to_target()
    }
}
/// Same original interaction interface and its independent declaring-code lease.
pub struct InteractionHandler{
    /// Strong original interface object, not a recreated interaction callback.
    pub object: native_application_abi::SharedReference,
}
// Keep the same actual host alive; release it before the independent source.
struct HostRoot{_host:Arc<AppWidgetHost>,_source:Reference}
// API: C:android.appwidget.AppWidgetHost#<init>(android.content.Context,int)
unsafe extern "C" fn retain_root(data:*const c_void){Arc::increment_strong_count(data.cast::<HostRoot>());}
// API: C:android.appwidget.AppWidgetHost#<init>(android.content.Context,int)
unsafe extern "C" fn release_root(data:*const c_void){drop(Arc::from_raw(data.cast::<HostRoot>()));}
struct UpdateHandler{host:Weak<AppWidgetHost>}
impl crate::native_handler_runtime_owner::RustMessageDispatcher for UpdateHandler{
    fn class_name(&self)->&'static str{"android.appwidget.AppWidgetHost$UpdateHandler"}
    unsafe fn handle_message(&self,message:*const c_void)
        ->std::result::Result<(),crate::native_handler_runtime_owner::CallbackFailure>{
        let result=(||->Result<()>{
        let host=self.host.upgrade().ok_or_else(||unpaired("live AppWidgetHost UpdateHandler lost its enclosing source"))?;
        let fields=crate::native_message::native_message_scalars(message);
        match fields.what{
            HANDLE_UPDATE=>{if crate::native_message::rust_object(message).is_some(){return Err(unpaired("nonnull RemoteViews Message payload"));}
                host.update_app_widget_view(fields.arg1,None)},
            HANDLE_PROVIDER_CHANGED=>{let object=crate::native_message::rust_object(message);
                let info=object.as_ref().map(|value|value.as_any().downcast_ref::<ProviderMessageObject>()
                    .map(|value|value.0.clone()).ok_or_else(||unpaired("AppWidgetProviderInfo Message.obj cast"))).transpose()?;
                host.hooks.on_provider_changed(&host,fields.arg1,info)},
            HANDLE_PROVIDERS_CHANGED=>host.hooks.on_providers_changed(),
            HANDLE_VIEW_DATA_CHANGED=>host.view_data_changed(fields.arg1,fields.arg2),
            HANDLE_APP_WIDGET_REMOVED=>host.dispatch_removed(fields.arg1),
            _=>Ok(()),
        }
        })();
        result.map_err(|original|crate::native_handler_runtime_owner::CallbackFailure::from_owned_runtime_handle(
            original.into_owned_handle()))
    }
}
struct ProviderMessageObject(ProviderInfo);
impl RustMessageObject for ProviderMessageObject{
    fn as_any(&self)->&dyn Any{self}
    fn identity(&self)->ObjectToken{self.0.object_token()}
    unsafe fn to_string_utf16(&self)->Result<Option<Vec<u16>>>{
        self.0.diagnostic_text().map(Some)
    }
    fn original_parcelable(&self)->Result<Option<native_bundle_object_client::Parcelable>>{
        // The selected Host never sends its local UpdateHandler Message over
        // Messenger. Do not call this original Parcelable non-Parcelable while
        // the existing Message Parcel object's capability remains unpaired.
        Err(unpaired("AppWidgetProviderInfo Message.obj Parcelable capability"))
    }
}
/// The Handler is the original private field, with no independently published
/// public Handler in this selected owner. A live Message's separate HostRoot
/// pins that same enclosing object; these weak links never become an outer root.
struct Callbacks{host:Weak<AppWidgetHost>}
impl binder::Interface for Callbacks{}
impl IAppWidgetHost for Callbacks{
    fn update_app_widget(&self,id:i32,views:Option<UnpairedRemoteViews>)->Result<()>{
        if let Some(views)=views{match views{}}
        let Some(host)=self.host.upgrade()else{return Ok(());};host.enqueue(HANDLE_UPDATE,id,0,None)
    }
    fn provider_changed(&self,id:i32,info:Option<ProviderInfo>)->Result<()>{
        // Original clone-if-local occurs BEFORE WeakReference.get, including
        // the thrown clone's prefix when the weak Handler is already gone.
        let local=binder::ThreadState::get_calling_pid()==std::process::id() as i32;
        let info=if local{info.map(|info|info.clone_original())}else{info};
        let Some(host)=self.host.upgrade()else{return Ok(());};host.enqueue(HANDLE_PROVIDER_CHANGED,id,0,info)
    }
    fn providers_changed(&self)->Result<()>{let Some(host)=self.host.upgrade()else{return Ok(());};
        host.enqueue(HANDLE_PROVIDERS_CHANGED,0,0,None)}
    fn view_data_changed(&self,id:i32,view_id:i32)->Result<()>{let Some(host)=self.host.upgrade()else{return Ok(());};
        host.enqueue(HANDLE_VIEW_DATA_CHANGED,id,view_id,None)}
    fn app_widget_removed(&self,id:i32)->Result<()>{let Some(host)=self.host.upgrade()else{return Ok(());};
        host.enqueue(HANDLE_APP_WIDGET_REMOVED,id,0,None)}
}
fn unpaired(message:&'static str)->CallbackFailure{CallbackFailure::new(std::io::Error::new(
    std::io::ErrorKind::Unsupported,message))}
