// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/appwidget/AppWidgetHost.java
// Copyright (C) 2009 The Android Open Source Project

//! AppWidgetHost Android API fragment, folded into the SAME Frame. Keeping
//! constructor Context projection here avoids Host owner→ActivityThread rings.
mod abi;
use abi::{Member,Operations};
use crate::native_appwidget_host::{AppWidgetHost,HostContext,HostHooks};
use crate::native_appwidget_manager_client::{provider_info::{DisplayMetrics,ProviderInfo},
    display_metrics::AppWidgetDisplayMetrics};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use crate::native_view::{ViewContext,object_abi::ConstructorContext};
use std::{ffi::c_void,mem::{size_of,MaybeUninit},sync::Arc};
type Result<T>=std::result::Result<T,CallbackFailure>;
mod r{include!(concat!(env!("OUT_DIR"),"/appwidget_host_resource_ids.rs"));}
struct ContextArgument{context:Arc<dyn ViewContext>,_active:Reference}
impl ContextArgument{
    unsafe fn resources(&self)->Result<native_system_resources_client::Resources>{
        self.context.view_resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
}
impl HostContext for ContextArgument{
    fn op_package_name(&self)->Result<Option<Vec<u16>>>{self.context.op_package_name()}
    fn display_metrics(&self)->Result<Arc<dyn DisplayMetrics>>{
        let resources = unsafe { self.resources()? };
        let metrics = crate::native_system_resources::display_metrics_for_resources(&resources)
            .map_err(native_resources_read_abi::ResourceReadError::into_callback_failure)?;
        Ok(Arc::new(AppWidgetDisplayMetrics::new(metrics)))
    }
    fn has_app_widgets_feature(&self)->Result<bool>{
        let manager=self.context.package_manager()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        crate::native_package_manager_context::has_system_feature_from_reference(&manager,
            Some("android.software.app_widgets"),0).map_err(|error|{
            let error=if native_binder_death::is_remote_aidl_exception_status(&error){
                native_binder_death::remote_exception::rethrow_from_system_server(error)}else{error};
            native_binder_failure_sdk::status_to_callback_failure(error)
        })
    }
    fn enable_app_widget_service(&self)->Result<bool>{
        unsafe{self.resources()?}.boolean(r::CONFIG_ENABLEAPPWIDGETSERVICE).map_err(|error|error.into_callback_failure())
    }
}
struct ForeignHooks{ops:Operations}
impl ForeignHooks{
    fn callback(&self,call:impl FnOnce(&Operations)->*mut c_void)->Result<()>{
        let failure=call(&self.ops);
        if failure.is_null(){Ok(())}else{Err(unsafe{CallbackFailure::from_owned_handle(failure)}
            )}
    }
}
impl HostHooks for ForeignHooks{
    fn rooted_source(&self)->Result<Reference>{
        let mut output=MaybeUninit::uninit();
        let failure=unsafe{(self.ops.root_source)(self.ops.instance.as_ptr(),output.as_mut_ptr())};
        if failure.is_null(){Ok(unsafe{output.assume_init()})}else{
            Err(unsafe{CallbackFailure::from_owned_handle(failure)})
        }
    }
    fn on_providers_changed(&self)->Result<()>{self.callback(|ops|unsafe{(ops.providers_changed)(ops.instance.as_ptr())})}
    fn on_app_widget_removed(&self,id:i32)->Result<()>{self.callback(|ops|unsafe{(ops.app_widget_removed)(ops.instance.as_ptr(),id)})}
    fn on_provider_changed(&self,host:&AppWidgetHost,id:i32,info:Option<ProviderInfo>)->Result<()>{
        let Some(callback)=self.ops.provider_changed else{return host.on_provider_changed_base(id,info);};
        let member=member(host.same_allocation()?);
        let info=info.map(crate::native_appwidget_manager_client::sdk::reference);
        self.callback(|ops|unsafe{callback(ops.instance.as_ptr(),&member,id,info.as_ref().map_or(std::ptr::null(),|value|value))})
    }
}
// API: C:android.appwidget.AppWidgetHost#<init>(android.content.Context,int)
unsafe extern "C" fn retain_member(data:*const c_void){Arc::increment_strong_count(data.cast::<AppWidgetHost>());}
// API: C:android.appwidget.AppWidgetHost#<init>(android.content.Context,int)
unsafe extern "C" fn release_member(data:*const c_void){drop(Arc::from_raw(data.cast::<AppWidgetHost>()));}
fn member(host:Arc<AppWidgetHost>)->Member{
    Member {
        object: unsafe {
            native_application_abi::SharedReference::from_owned(Reference::from_class_parts(
                Arc::into_raw(host).cast(), retain_member, release_member, MEMBER_REFERENCE_CLASS.identity()))
        },
        root,
    }
}
unsafe fn original(value:&Reference)->Result<&AppWidgetHost>{
    if value.as_ptr().is_null(){return Err(native_throwable_sdk::null_pointer_failure());}
    if !value.has_class(MEMBER_REFERENCE_CLASS.identity()){
        return Err(unpaired("AppWidgetHost API receiver has another allocating issuer"));
    }Ok(&*value.as_ptr().cast::<AppWidgetHost>())
}
// Same original constructor's metadata tail; not a standalone getter/symbol.
// API: C:android.appwidget.AppWidgetHost#<init>(android.content.Context,int)
unsafe extern "C" fn root(input:*const Reference,output:*mut Reference)->*mut c_void{
    finish((||{let host=original(input.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        output.write(host.same_allocation()?.rooted()?);Ok(())})())
}
fn finish(result:Result<()>)->*mut c_void{result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)}
/// # Safety
/// Exactly one Context representation is supplied by its actual constructor.
/// The selected subtype has resident Send+Sync fields, truthful callbacks and
/// independent code. Queue null selects the original public Context.mainLooper;
/// nonnull selects the original hidden four-argument constructor with null
/// interaction handler. All inputs remain live until output/failure transfer.
// API: C:android.appwidget.AppWidgetHost#<init>(android.content.Context,int), C:android.appwidget.AppWidgetHost#<init>(android.content.Context,int,android.widget.RemoteViews.InteractionHandler,android.os.Looper)
#[no_mangle]
pub unsafe extern "C" fn native_appwidget_host_sdk_new(view:*const ConstructorContext,plain:*const Reference,
    host_id:i32,queue:*const c_void,operations:*const Operations,output:*mut Member)->*mut c_void{
    finish((||{
        // Transferred queue is adopted before every potentially failing read.
        let supplied_queue=if queue.is_null(){None}else{Some(native_handler_runtime::MessageQueue::from_owned_native_handle(queue))};
        let ops=operations.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if ops.struct_size!=size_of::<Operations>()as u32||ops.revision!=2{
            return Err(unpaired("AppWidgetHost constructor declaration cohort"));
        }
        let context=match(view.as_ref(),plain.as_ref()){
            (Some(view),None)=>{let value=crate::native_view::constructor_context::arguments(view)?;
                ContextArgument{context:value.context,_active:value.active_owner}},
            (None,Some(reference))=>{
                let context=crate::native_activity_thread_runtime::NativeApplicationContext::retain_api_reference(reference)?;
                let facet=context.inflation_context();
                ContextArgument{context:facet,_active:reference.clone()}
            },
            _=>return Err(unpaired("exactly one original Host Context argument is required")),
        };
        let queue=match supplied_queue{Some(queue)=>queue,None=>context.context.main_thread_handler()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.queue()};
        let host=AppWidgetHost::new(&context,host_id,&queue,Arc::new(ForeignHooks{ops:ops.clone()}))?;
        output.write(member(host));Ok(())
    })())
}
/// # Safety
/// Same rooted receiver and synchronous owner through release return.
// API: M:android.appwidget.AppWidgetHost#startListening()
#[no_mangle]
pub unsafe extern "C" fn native_appwidget_host_sdk_start_listening(value:*const Reference)->*mut c_void{
    finish((||{original(value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?.start_listening()})())
}
/// # Safety
/// Same rooted receiver and synchronous owner through release return.
// API: M:android.appwidget.AppWidgetHost#stopListening()
#[no_mangle]
pub unsafe extern "C" fn native_appwidget_host_sdk_stop_listening(value:*const Reference)->*mut c_void{
    finish((||{original(value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?.stop_listening()})())
}
/// Original deleteAppWidgetId, preserving this receiver and its listener/RPC order.
/// # Safety
/// Same canonical Host and complete outer source remain rooted
/// and the final foreign release RETURN; id is the original signed Java int.
// API: M:android.appwidget.AppWidgetHost#deleteAppWidgetId(int)
#[no_mangle]
pub unsafe extern "C" fn native_appwidget_host_sdk_delete_app_widget_id(value:*const Reference,id:i32)->*mut c_void{
    finish((||{original(value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?
        .delete_app_widget_id(id)})())
}
/// Original protected clearViews on this same Host and its original listeners.
/// # Safety
/// Same canonical Host member and complete source remain rooted to release RETURN.
// API: M:android.appwidget.AppWidgetHost#clearViews()
#[no_mangle]
pub unsafe extern "C" fn native_appwidget_host_sdk_clear_views(value:*const Reference)->*mut c_void{
    finish((||{
        original(value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?.clear_views();
        Ok(())
    })())
}
/// # Safety
/// Same rooted receiver and synchronous owner through release return.
// API: M:android.appwidget.AppWidgetHost#setAppWidgetHidden()
#[no_mangle]
pub unsafe extern "C" fn native_appwidget_host_sdk_set_hidden(value:*const Reference)->*mut c_void{
    finish((||{original(value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?.set_app_widget_hidden()})())
}
/// # Safety
/// Rooted Host and borrowed same interface object/independent code through return.
// API: M:android.appwidget.AppWidgetHost#setInteractionHandler(android.widget.RemoteViews.InteractionHandler)
#[no_mangle]
pub unsafe extern "C" fn native_appwidget_host_sdk_set_interaction_handler(value:*const Reference,
    handler:*const abi::InteractionHandler)->*mut c_void{
    finish((||{let host=original(value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let handler=handler.as_ref().map(|value|crate::native_appwidget_host::InteractionHandler{
            object:value.object.clone()});
        host.set_interaction_handler(handler);Ok(())})())
}
/// # Safety
/// Same rooted receiver; nullable int[] is borrowed synchronously by receive.
// API: M:android.appwidget.AppWidgetHost#getAppWidgetIds()
#[no_mangle]
pub unsafe extern "C" fn native_appwidget_host_sdk_ids(value:*const Reference,context:*mut c_void,
    receive:unsafe extern "C" fn(*mut c_void,bool,*const i32,usize)->*mut c_void)->*mut c_void{
    finish((||{let ids=original(value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?.app_widget_ids()?;
        let failure=receive(context,ids.is_some(),ids.as_ref().map_or(std::ptr::null(),|ids|ids.as_ptr()),
            ids.as_ref().map_or(0,|ids|ids.len()));
        if failure.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(failure))}})())
}
/// Original superclass call of the declared subclass override.
/// # Safety
/// Same Host/ProviderInfo issuers on the constructor-selected callback Looper.
// API: M:android.appwidget.AppWidgetHost#onProviderChanged(int,android.appwidget.AppWidgetProviderInfo)
#[no_mangle]
pub unsafe extern "C" fn native_appwidget_host_sdk_super_provider_changed(value:*const Reference,id:i32,
    info:*const Reference)->*mut c_void{
    finish((||{let host=original(value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let info=info.as_ref().map(|info|crate::native_appwidget_manager_client::sdk::original_arc(info)).transpose()?;
        host.on_provider_changed_base(id,info)})())
}
fn unpaired(text:&'static str)->CallbackFailure{CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,text))}

static MEMBER_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
