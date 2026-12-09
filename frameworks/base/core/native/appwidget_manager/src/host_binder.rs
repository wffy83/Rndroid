// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original oneway IAppWidgetHost Binder callbacks. The Stub invokes on its
//! real Binder caller; AppWidgetHost alone performs the original Handler hop.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_appwidget_manager_client::{provider_info::ProviderInfo,pending_host_update::{UnpairedRemoteViews,
    read_provider_info,write_provider_info,read_remote_views,write_remote_views}};
use binder::{binder_impl::{Binder,BorrowedParcel,FIRST_CALL_TRANSACTION,FLAG_ONEWAY,
    Proxy,TransactionCode},declare_binder_interface,Interface,SpIBinder,StatusCode,Strong};
use native_binder_death::proxy;
use native_binder_failure_sdk as failures;
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint,Transaction};
use native_handler_runtime::CallbackFailure;
type Result<T>=std::result::Result<T,CallbackFailure>;
/// Original oneway host callback interface descriptor.
pub const DESCRIPTOR:&str="com.android.internal.appwidget.IAppWidgetHost";
const UPDATE:TransactionCode=FIRST_CALL_TRANSACTION;
const PROVIDER:TransactionCode=FIRST_CALL_TRANSACTION+1;
const PROVIDERS:TransactionCode=FIRST_CALL_TRANSACTION+2;
const DATA:TransactionCode=FIRST_CALL_TRANSACTION+3;
const REMOVED:TransactionCode=FIRST_CALL_TRANSACTION+4;
/// Same local host callback allocation, or its original oneway Binder proxy.
pub trait IAppWidgetHost:Interface{
    /// Delivers the original nullable RemoteViews update on the Binder caller.
    fn update_app_widget(&self,id:i32,views:Option<UnpairedRemoteViews>)->Result<()>;
    /// Delivers the same nullable provider-info allocation.
    fn provider_changed(&self,id:i32,info:Option<ProviderInfo>)->Result<()>;
    /// Signals the original installed-provider list change.
    fn providers_changed(&self)->Result<()>;
    /// Delivers the original widget and child-view identifiers.
    fn view_data_changed(&self,id:i32,view_id:i32)->Result<()>;
    /// Delivers removal of this original widget identifier.
    fn app_widget_removed(&self,id:i32)->Result<()>;
}
declare_binder_interface!{
    IAppWidgetHost[DESCRIPTOR]{native:BnAppWidgetHost(on_transact),proxy:BpAppWidgetHost{},
        stability:binder::binder_impl::Stability::default(),framework_binder_dispatch:configure,}
}
impl IAppWidgetHost for Binder<BnAppWidgetHost>{
    fn update_app_widget(&self,id:i32,views:Option<UnpairedRemoteViews>)->Result<()>{self.0.update_app_widget(id,views)}
    fn provider_changed(&self,id:i32,info:Option<ProviderInfo>)->Result<()>{self.0.provider_changed(id,info)}
    fn providers_changed(&self)->Result<()>{self.0.providers_changed()}
    fn view_data_changed(&self,id:i32,view_id:i32)->Result<()>{self.0.view_data_changed(id,view_id)}
    fn app_widget_removed(&self,id:i32)->Result<()>{self.0.app_widget_removed(id)}
}
fn call(target:&SpIBinder,code:TransactionCode,write:impl FnOnce(BorrowedParcel<'_>)->Result<()>)
    ->Result<()>{
    let _=failures::transact_with_descriptor(target,&DESCRIPTOR.to_utf16_vec(),
        code,FLAG_ONEWAY,false,write).map_err(|original|original.failure)?;
    Ok(())
}
impl IAppWidgetHost for BpAppWidgetHost{
    fn update_app_widget(&self,id:i32,views:Option<UnpairedRemoteViews>)->Result<()>{
        call(&self.binder,UPDATE,|mut parcel|{
            proxy::write_int(&mut parcel,id).map_err(failures::status_to_callback_failure)?;
            write_remote_views(&mut parcel,views.as_ref())
        })
    }
    fn provider_changed(&self,id:i32,info:Option<ProviderInfo>)->Result<()>{
        call(&self.binder,PROVIDER,|mut parcel|{
            proxy::write_int(&mut parcel,id).map_err(failures::status_to_callback_failure)?;
            write_provider_info(&mut parcel,info.as_ref(),0)
        })
    }
    fn providers_changed(&self)->Result<()>{call(&self.binder,PROVIDERS,|_|Ok(()))}
    fn view_data_changed(&self,id:i32,view_id:i32)->Result<()>{call(&self.binder,DATA,|mut parcel|{
        proxy::write_int(&mut parcel,id).map_err(failures::status_to_callback_failure)?;
        proxy::write_int(&mut parcel,view_id).map_err(failures::status_to_callback_failure)
    })}
    fn app_widget_removed(&self,id:i32)->Result<()>{call(&self.binder,REMOVED,|mut parcel|
        proxy::write_int(&mut parcel,id).map_err(failures::status_to_callback_failure))}
}
/// Original Stub.asInterface: preserve the actual matching local implementation.
pub fn from_binder(target:SpIBinder)->Result<Strong<dyn IAppWidgetHost>>{
    if let Ok(local)=Binder::<BnAppWidgetHost>::try_from(target.clone()){
        Ok(Strong::new(Box::new(local)))
    }else{Ok(Strong::new(Box::new(BpAppWidgetHost::from_binder(target)
        .map_err(|status|failures::status_to_callback_failure(status.into()))?)))}
}
fn endpoint(code:TransactionCode)->Option<Endpoint>{
    let (method_name,trace_name)=match code{
        UPDATE=>("updateAppWidget","AIDL::java::IAppWidgetHost::updateAppWidget::server"),
        PROVIDER=>("providerChanged","AIDL::java::IAppWidgetHost::providerChanged::server"),
        PROVIDERS=>("providersChanged","AIDL::java::IAppWidgetHost::providersChanged::server"),
        DATA=>("viewDataChanged","AIDL::java::IAppWidgetHost::viewDataChanged::server"),
        REMOVED=>("appWidgetRemoved","AIDL::java::IAppWidgetHost::appWidgetRemoved::server"),
        _=>return None,
    };
    Some(Endpoint{binder_class:"android.appwidget.AppWidgetHost$Callbacks",method_name,
        transaction_code:code as i32,trace_name:Some(trace_name)})
}
fn on_transact(host:&dyn IAppWidgetHost,code:TransactionCode,data:&BorrowedParcel<'_>,
    reply:&mut BorrowedParcel<'_>)->std::result::Result<(),StatusCode>{
    let Some(endpoint)=endpoint(code)else{return Err(StatusCode::UNKNOWN_TRANSACTION);};
    let mut dispatch=Transaction::enter(endpoint)?;
    let result=(||{
        match code{
            UPDATE=>{let id=proxy::read_int(data);let views=read_remote_views(data)?;
                crate::native_parcel_owner::enforce_no_data_avail(data)?;host.update_app_widget(id,views)?;},
            PROVIDER=>{let id=proxy::read_int(data);let info=read_provider_info(data)?;
                crate::native_parcel_owner::enforce_no_data_avail(data)?;host.provider_changed(id,info)?;},
            PROVIDERS=>{crate::native_parcel_owner::enforce_no_data_avail(data)?;host.providers_changed()?;},
            DATA=>{let id=proxy::read_int(data);let view_id=proxy::read_int(data);
                crate::native_parcel_owner::enforce_no_data_avail(data)?;host.view_data_changed(id,view_id)?;},
            REMOVED=>{let id=proxy::read_int(data);crate::native_parcel_owner::enforce_no_data_avail(data)?;
                host.app_widget_removed(id)?;},
            _=>unreachable!("only the original declared transactions have an endpoint"),
        }
        Ok::<_,CallbackFailure>(())
    })();
    if let Err(original)=result{
        let remote=native_binder_death::is_remote_callback_failure(&original);
        let local=failures::callback_failure_local_exception(original.clone());
        match dispatch.report_original_oneway_exception(&local,remote){
            Some(true)=>{dispatch.finish(data,reply);return Ok(());},
            Some(false)=>return Err(StatusCode::UNKNOWN_TRANSACTION),None=>{},
        }
        match unsafe{failures::recover_callback_failure(dispatch.platform_session(),original,reply)}{
            Ok(Ok(()))=>{dispatch.finish(data,reply);Ok(())},
            Ok(Err(status))=>Err(status),Err(_)=>Err(StatusCode::INVALID_OPERATION),
        }
    }else{dispatch.finish(data,reply);Ok(())}
}
fn configure(class:binder::binder_impl::InterfaceClass){
    // API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
    extern "C" fn before_header(code:u32,_:*const std::ffi::c_void,_:*mut std::ffi::c_void,
        flags:u32,_:*mut std::ffi::c_void)->*mut std::ffi::c_void{
        endpoint(code).map_or(std::ptr::null_mut(),|endpoint|
            native_framework_binder_dispatch_client::preopen(endpoint,flags))
    }
    native_framework_binder_dispatch_client::install_header_hooks(class,before_header);
}
