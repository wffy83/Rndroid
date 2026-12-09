// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Public AppWidgetHost API client. Its private inward member is not an outer
//! Activity/Application root. Every API invocation first promotes the same
//! constructor-issued source; no APP interprets the Frame allocation.
mod abi;
pub use abi::InteractionHandler;
use abi::{Member, Operations};
use native_application_abi::{Reference, SharedReference};
use native_context_sdk::AppWidgetProviderInfo;
use native_handler_runtime::{CallbackFailure,MessageQueue};
use native_view_client::ConstructorContext;
use std::{ffi::c_void, mem::MaybeUninit, panic::{catch_unwind, AssertUnwindSafe}, sync::Arc};
extern "C"{
    fn native_appwidget_host_sdk_new(view:*const ConstructorContext,plain:*const Reference,host_id:i32,
        queue:*const c_void,ops:*const Operations,output:*mut Member)->*mut c_void;
    fn native_appwidget_host_sdk_start_listening(value:*const Reference)->*mut c_void;
    fn native_appwidget_host_sdk_stop_listening(value:*const Reference)->*mut c_void;
    fn native_appwidget_host_sdk_clear_views(value:*const Reference)->*mut c_void;
    fn native_appwidget_host_sdk_delete_app_widget_id(value:*const Reference,id:i32)->*mut c_void;
    fn native_appwidget_host_sdk_set_hidden(value:*const Reference)->*mut c_void;
    fn native_appwidget_host_sdk_set_interaction_handler(value:*const Reference,handler:*const InteractionHandler)->*mut c_void;
    fn native_appwidget_host_sdk_ids(value:*const Reference,context:*mut c_void,
        receive:unsafe extern "C" fn(*mut c_void,bool,*const i32,usize)->*mut c_void)->*mut c_void;
    fn native_appwidget_host_sdk_super_provider_changed(value:*const Reference,id:i32,info:*const Reference)->*mut c_void;
}
type Result<T>=std::result::Result<T,CallbackFailure>;

/// AppWidgetHost overrides and the original enclosing source of queued callbacks.
pub trait AppWidgetHostCallbacks: Send + Sync + 'static {
    /// Retain the actual enclosing owner through callback and retirement.
    fn rooted_source(&self) -> Result<SharedReference>;

    /// Original notification that providers changed.
    fn on_providers_changed(&self) -> Result<()> { Ok(()) }

    /// Original notification that a widget was removed.
    fn on_app_widget_removed(&self, _id: i32) -> Result<()> { Ok(()) }

    /// Selects the original superclass dispatch when this hook is inherited.
    const OVERRIDES_PROVIDER_CHANGED: bool = false;

    /// Receives the actual Host, widget id and provider info.
    fn on_provider_changed(&self, host: &AppWidgetHostMember, id: i32, info: Option<&AppWidgetProviderInfo>)
        -> Result<()> {
        host.rooted()?.super_on_provider_changed(id, info)
    }
}

fn retain_arc<T: Send + Sync + 'static>(value: Arc<T>) -> SharedReference {
    // API: C:android.appwidget.AppWidgetHost#<init>(android.content.Context,int)
    unsafe extern "C" fn retain<T: Send + Sync>(data: *const c_void) {
        unsafe { Arc::increment_strong_count(data.cast::<T>()) };
    }
    // API: C:android.appwidget.AppWidgetHost#<init>(android.content.Context,int)
    unsafe extern "C" fn release<T: Send + Sync>(data: *const c_void) {
        drop(unsafe { Arc::from_raw(data.cast::<T>()) });
    }
    unsafe {
        SharedReference::from_owned(Reference::from_raw_parts(Arc::into_raw(value).cast(), retain::<T>, release::<T>))
    }
}

impl InteractionHandler {
    /// Retains the original interaction handler supplied to the Host.
    pub fn from_arc<T: Send + Sync + 'static>(handler: Arc<T>) -> Self {
        Self { object: retain_arc(handler) }
    }
}

fn operations<T: AppWidgetHostCallbacks>(callbacks: Arc<T>) -> Operations {
    Operations {
        struct_size: std::mem::size_of::<Operations>() as u32,
        revision: 2,
        instance: retain_arc(callbacks),
        root_source: root_source::<T>,
        providers_changed: providers_changed::<T>,
        app_widget_removed: app_widget_removed::<T>,
        provider_changed: T::OVERRIDES_PROVIDER_CHANGED.then_some(provider_changed::<T>),
    }
}

fn invoke(callback: impl FnOnce() -> Result<()>) -> *mut c_void {
    catch_unwind(AssertUnwindSafe(callback))
        .unwrap_or_else(|_| Err(CallbackFailure::new(std::io::Error::other("AppWidgetHost callback panicked"))))
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

// API: C:android.appwidget.AppWidgetHost#<init>(android.content.Context,int)
unsafe extern "C" fn root_source<T: AppWidgetHostCallbacks>(data: *const c_void, out: *mut Reference) -> *mut c_void {
    invoke(|| {
        let source = unsafe { &*data.cast::<T>() }.rooted_source()?;
        unsafe { out.write(source.into_reference()) };
        Ok(())
    })
}

// API: M:android.appwidget.AppWidgetHost#onProvidersChanged()
unsafe extern "C" fn providers_changed<T: AppWidgetHostCallbacks>(data: *const c_void) -> *mut c_void {
    invoke(|| unsafe { &*data.cast::<T>() }.on_providers_changed())
}

// API: M:android.appwidget.AppWidgetHost#onAppWidgetRemoved(int)
unsafe extern "C" fn app_widget_removed<T: AppWidgetHostCallbacks>(data: *const c_void, id: i32) -> *mut c_void {
    invoke(|| unsafe { &*data.cast::<T>() }.on_app_widget_removed(id))
}

// API: M:android.appwidget.AppWidgetHost#onProviderChanged(int,android.appwidget.AppWidgetProviderInfo)
unsafe extern "C" fn provider_changed<T: AppWidgetHostCallbacks>(
    data: *const c_void, host: *const Member, id: i32, info: *const Reference,
) -> *mut c_void {
    invoke(|| {
        let info = unsafe { info.as_ref().map(|info| AppWidgetProviderInfo::from_callback_reference(info)) };
        let host = AppWidgetHostMember(unsafe { &*host }.clone());
        unsafe { &*data.cast::<T>() }.on_provider_changed(&host, id, info.as_ref())
    })
}

#[derive(Clone)]
/// Inward same-Host member; each outward call separately roots its original enclosing source.
pub struct AppWidgetHostMember(Member);
/// Original Host API loan retaining its same member and complete outward source.
pub struct AppWidgetHost{member:AppWidgetHostMember,_source:Reference}
impl AppWidgetHostMember{
    /// Retains the supplied complete enclosing owner for an accepted Host callback.
    pub fn retain_source<T: Send + Sync + 'static>(source: Arc<T>) -> SharedReference {
        retain_arc(source)
    }

    /// Construct the original Host against this same View/XML constructor Context.
    pub fn new<T: AppWidgetHostCallbacks>(
        context: &ConstructorContext, host_id: i32, queue: Option<&MessageQueue>, callbacks: Arc<T>,
    ) -> Result<Self> {
        Self::construct(context, std::ptr::null(), host_id, queue, &operations(callbacks))
    }
    /// Same ContextImpl API object for the original Application/DB helper caller.
    pub fn new_context<T: AppWidgetHostCallbacks>(
        context: &native_context_sdk::Context, host_id: i32, queue: Option<&MessageQueue>, callbacks: Arc<T>,
    ) -> Result<Self> {
        Self::construct(std::ptr::null(), context.as_abi().object.as_reference(), host_id, queue, &operations(callbacks))
    }
    fn construct(view:*const ConstructorContext,plain:*const Reference,host_id:i32,
        queue:Option<&MessageQueue>,ops:&Operations)->Result<Self>{
        let mut output=MaybeUninit::uninit();let queue=queue.map_or(std::ptr::null(),|queue|queue.clone().into_owned_native_handle());
        unsafe {
            checked(native_appwidget_host_sdk_new(view,plain,host_id,queue,ops,output.as_mut_ptr()))?;
            Ok(Self(output.assume_init()))
        }
    }
    /// Promote this same Host's constructor-issued source for one outward API loan.
    pub fn rooted(&self)->Result<AppWidgetHost>{
        let mut output=MaybeUninit::uninit();
        unsafe{checked((self.0.root)(self.0.object.as_reference(),output.as_mut_ptr()))?;
            Ok(AppWidgetHost{member:self.clone(),_source:output.assume_init()})}
    }
}
impl AppWidgetHost{
    fn call(&self,method:unsafe extern "C" fn(*const Reference)->*mut c_void)->Result<()>{
        unsafe{checked(method(self.member.0.object.as_reference()))}
    }
    /// Original startListening and initial update delivery on this same Host.
    pub fn start_listening(&self)->Result<()>{self.call(native_appwidget_host_sdk_start_listening)}
    /// Original explicit stopListening; it does not retire previously accepted callbacks.
    pub fn stop_listening(&self)->Result<()>{self.call(native_appwidget_host_sdk_stop_listening)}
    /// Delete this widget through the same rooted Host and original service.
    pub fn delete_app_widget_id(&self,id:i32)->Result<()>{
        unsafe{checked(native_appwidget_host_sdk_delete_app_widget_id(self.member.0.object.as_reference(),id))}
    }
    /// Original protected clearViews, clearing only this same Host's listener array.
    pub fn clear_views(&self)->Result<()>{self.call(native_appwidget_host_sdk_clear_views)}
    /// Original setAppWidgetHidden on the same service/host-id registration.
    pub fn set_app_widget_hidden(&self)->Result<()>{self.call(native_appwidget_host_sdk_set_hidden)}
    /// Store the same nullable original interaction-handler object.
    pub fn set_interaction_handler(&self,handler:Option<&InteractionHandler>)->Result<()>{
        unsafe{checked(native_appwidget_host_sdk_set_interaction_handler(self.member.0.object.as_reference(),
            handler.map_or(std::ptr::null(),|value|value)))}
    }
    /// Original nullable widget-id result, copied from the owner's synchronous API loan.
    pub fn app_widget_ids(&self)->Result<Option<Vec<i32>>>{
        // API: M:android.appwidget.AppWidgetHost#getAppWidgetIds()
        unsafe extern "C" fn receive(context:*mut c_void,present:bool,data:*const i32,length:usize)->*mut c_void{
            let value=context.cast::<Option<Vec<i32>>>();
            if !present{value.write(None);return std::ptr::null_mut();}
            let mut copied=Vec::new();
            if copied.try_reserve_exact(length).is_err(){return native_throwable_sdk::out_of_memory_failure().into_owned_handle();}
            if length!=0{copied.extend_from_slice(std::slice::from_raw_parts(data,length));}
            value.write(Some(copied));std::ptr::null_mut()
        }
        let mut result=None;unsafe{checked(native_appwidget_host_sdk_ids(self.member.0.object.as_reference(),
            (&mut result as *mut Option<Vec<i32>>).cast(),receive))}?;Ok(result)
    }
    /// Invoke the original AppWidgetHost base provider-changed body, not its subclass override.
    pub fn super_on_provider_changed(&self, id: i32, info: Option<&AppWidgetProviderInfo>) -> Result<()> {
        unsafe { checked(native_appwidget_host_sdk_super_provider_changed(self.member.0.object.as_reference(), id,
            info.map_or(std::ptr::null(), |info| info.as_reference()))) }
    }
}
unsafe fn checked(failure:*mut c_void)->Result<()>{
    if failure.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(failure))}
}
