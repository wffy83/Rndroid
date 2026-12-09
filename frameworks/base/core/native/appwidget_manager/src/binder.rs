// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! IAppWidgetService's reached owner-specific query/notify Binder contract.
//! The original descriptor, transaction positions, nullable values, identity,
//! local asInterface, Runtime catch and ParceledListSlice are kept together.
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_appwidget_manager_client::{interface::{AppWidgetService, CallFailure}, provider_info::{ProviderInfo, ProviderInfoAllocation, ProviderList},
    provider_info_parcel::{read_component, write_component}};
use binder::{binder_impl::{Binder, BorrowedParcel, FIRST_CALL_TRANSACTION, Proxy, TransactionCode},
    declare_binder_interface, Interface, SpIBinder, StatusCode, Strong};
use native_binder_death::proxy;
use native_binder_failure_sdk as failures;
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_handler_runtime::CallbackFailure;
use crate::native_intent::Utf16ComponentName;
use crate::native_parceled_list_slice::{ParceledListSlice, read_list_from_parcel};
use std::sync::Arc;
use crate::native_appwidget_manager_client::{host_binder::IAppWidgetHost,pending_host_update::{PendingHostUpdate,PendingUpdates}};
type Result<T> = std::result::Result<T, CallbackFailure>;
/// Original private owner-specific descriptor, not a new service authority.
pub const DESCRIPTOR: &str = "com.android.internal.appwidget.IAppWidgetService";
const START:TransactionCode=FIRST_CALL_TRANSACTION;
const STOP:TransactionCode=FIRST_CALL_TRANSACTION+1;
const DELETE_ID:TransactionCode=FIRST_CALL_TRANSACTION+3;
const DELETE_HOST:TransactionCode=FIRST_CALL_TRANSACTION+4;
const HOST_IDS:TransactionCode=FIRST_CALL_TRANSACTION+7;
const HIDDEN:TransactionCode=FIRST_CALL_TRANSACTION+8;
const INSTALLED: TransactionCode = FIRST_CALL_TRANSACTION + 17;
const NOTIFY: TransactionCode = FIRST_CALL_TRANSACTION + 23;
/// The real service's nullable slice. All selected original producer elements
/// are non-null; nullable client values remain represented at the API consumer.
pub type InstalledProviders = Option<Vec<ProviderInfo>>;
/// Original allocating service/Binder interface, not the Framework's state.
pub trait IAppWidgetService: Interface {
    /// Original nullable callback/package/id-array and nullable slice. Authority
    /// performs its real requested-id loop; the client does not invent a list.
    fn start_listening(&self,host:Option<Strong<dyn IAppWidgetHost>>,package:Option<&[u16]>,
        host_id:i32,ids:Option<&[i32]>)->Result<PendingUpdates>;
    /// Original stopListening; authority clears only this host's callback field.
    fn stop_listening(&self,package:Option<&[u16]>,host_id:i32)->Result<()>;
    /// Original deleteAppWidgetId with its nullable calling package and signed id.
    fn delete_app_widget_id(&self,package:Option<&[u16]>,id:i32)->Result<()>;
    /// Existing deleteHost Binder contract; no selected Home caller is added.
    fn delete_host(&self,package:Option<&[u16]>,host_id:i32)->Result<()>;
    /// Original visibility notification, distinct from stopListening.
    fn set_app_widget_hidden(&self,package:Option<&[u16]>,host_id:i32)->Result<()>;
    /// Original nullable int[] result; the Host, not this wire, owns its
    /// actual service-null/feature branch and any later APP dereference.
    fn app_widget_ids_for_host(&self,package:Option<&[u16]>,host_id:i32)->Result<Option<Vec<i32>>>;
    /// Same original category/profile/nullable package entry and service result.
    fn installed_providers(&self, category: i32, profile: i32, package: Option<&[u16]>) -> Result<InstalledProviders>;
    /// Original entire nullable ComponentName array, preserving null elements.
    fn notify_inheritance(&self, components: Option<&[Option<Utf16ComponentName>]>) -> Result<()>;
}
declare_binder_interface! {
    IAppWidgetService[DESCRIPTOR] {
        native: BnAppWidgetService(on_transact), proxy: BpAppWidgetService {},
        stability: binder::binder_impl::Stability::default(),
        framework_binder_dispatch: configure,
    }
}
impl IAppWidgetService for Binder<BnAppWidgetService> {
    fn start_listening(&self,host:Option<Strong<dyn IAppWidgetHost>>,package:Option<&[u16]>,
        host_id:i32,ids:Option<&[i32]>)->Result<PendingUpdates>{self.0.start_listening(host,package,host_id,ids)}
    fn stop_listening(&self,package:Option<&[u16]>,host_id:i32)->Result<()>{self.0.stop_listening(package,host_id)}
    fn delete_app_widget_id(&self,package:Option<&[u16]>,id:i32)->Result<()>{self.0.delete_app_widget_id(package,id)}
    fn delete_host(&self,package:Option<&[u16]>,host_id:i32)->Result<()>{self.0.delete_host(package,host_id)}
    fn set_app_widget_hidden(&self,package:Option<&[u16]>,host_id:i32)->Result<()>{self.0.set_app_widget_hidden(package,host_id)}
    fn app_widget_ids_for_host(&self,package:Option<&[u16]>,host_id:i32)->Result<Option<Vec<i32>>>{
        self.0.app_widget_ids_for_host(package,host_id)
    }
    fn installed_providers(&self, category: i32, profile: i32, package: Option<&[u16]>) -> Result<InstalledProviders> {
        self.0.installed_providers(category, profile, package)
    }
    fn notify_inheritance(&self, components: Option<&[Option<Utf16ComponentName>]>) -> Result<()> {
        self.0.notify_inheritance(components)
    }
}
fn call(target: &SpIBinder, code: u32, write: impl FnOnce(BorrowedParcel<'_>) -> Result<()>)
    -> Result<binder::binder_impl::Parcel> {
    let reply = failures::transact_with_descriptor(target, &DESCRIPTOR.to_utf16_vec(),
        code, 0, true, write).map_err(|original| original.failure)?;
    // Original unversioned proxy ignores transact's boolean. The actual reply
    // remains owned and is recycled after all decode/catch paths.
    let reply = reply.parcel.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    failures::read_exception(reply.borrowed_ref()).map_err(|original| original.failure)?;
    Ok(reply)
}
impl IAppWidgetService for BpAppWidgetService {
    fn start_listening(&self,host:Option<Strong<dyn IAppWidgetHost>>,package:Option<&[u16]>,
        host_id:i32,ids:Option<&[i32]>)->Result<PendingUpdates>{
        let reply=call(&self.binder,START,|mut data|{
            let host=host.as_ref().map(|host|host.as_binder());
            proxy::write_strong_binder(&mut data,host.as_ref()).map_err(failures::status_to_callback_failure)?;
            proxy::write_string16(&mut data,package).map_err(failures::status_to_callback_failure)?;
            proxy::write_int(&mut data,host_id).map_err(failures::status_to_callback_failure)?;
            write_ids(&mut data,ids)
        })?;
        let parcel=reply.borrowed_ref();
        if proxy::read_int(parcel)==0{return Ok(None);}
        read_list_from_parcel::<PendingHostUpdate>(parcel).map(Some)
    }
    fn stop_listening(&self,package:Option<&[u16]>,host_id:i32)->Result<()>{
        let _reply=call(&self.binder,STOP,|mut data|write_host_id(&mut data,package,host_id))?;Ok(())
    }
    fn delete_app_widget_id(&self,package:Option<&[u16]>,id:i32)->Result<()>{
        let _reply=call(&self.binder,DELETE_ID,|mut data|write_host_id(&mut data,package,id))?;Ok(())
    }
    fn delete_host(&self,package:Option<&[u16]>,host_id:i32)->Result<()>{
        let _reply=call(&self.binder,DELETE_HOST,|mut data|write_host_id(&mut data,package,host_id))?;Ok(())
    }
    fn set_app_widget_hidden(&self,package:Option<&[u16]>,host_id:i32)->Result<()>{
        let _reply=call(&self.binder,HIDDEN,|mut data|write_host_id(&mut data,package,host_id))?;Ok(())
    }
    fn app_widget_ids_for_host(&self,package:Option<&[u16]>,host_id:i32)->Result<Option<Vec<i32>>>{
        let reply=call(&self.binder,HOST_IDS,|mut data|write_host_id(&mut data,package,host_id))?;
        read_ids(reply.borrowed_ref())
    }
    fn installed_providers(&self, category: i32, profile: i32, package: Option<&[u16]>) -> Result<InstalledProviders> {
        let reply = call(&self.binder, INSTALLED, |mut data| {
            proxy::write_int(&mut data, category).map_err(failures::status_to_callback_failure)?;
            proxy::write_int(&mut data, profile).map_err(failures::status_to_callback_failure)?;
            proxy::write_string16(&mut data, package).map_err(failures::status_to_callback_failure)
        })?;
        let parcel = reply.borrowed_ref();
        if proxy::read_int(parcel) == 0 { return Ok(None); }
        read_list_from_parcel::<ProviderInfoAllocation>(parcel).map(Some)
    }
    fn notify_inheritance(&self, components: Option<&[Option<Utf16ComponentName>]>) -> Result<()> {
        let _reply = call(&self.binder, NOTIFY, |mut data| {
            let Some(components) = components else {
                return proxy::write_int(&mut data, -1).map_err(failures::status_to_callback_failure);
            };
            proxy::write_int(&mut data, components.len() as i32).map_err(failures::status_to_callback_failure)?;
            for component in components { write_component(&mut data, component.as_ref())?; }
            Ok(())
        })?;
        Ok(())
    }
}
struct CapturedService { service: Strong<dyn IAppWidgetService> }
impl AppWidgetService for CapturedService {
    fn installed_providers_for_profile(&self, category: i32, profile: i32, package: Option<&[u16]>)
        -> std::result::Result<ProviderList, CallFailure> {
        self.service.installed_providers(category, profile, package)
            .map(|slice| slice.map(|list| list.into_iter().map(Some).collect())).map_err(call_failure)
    }
    fn notify_provider_inheritance(&self, components: Option<&[Option<Utf16ComponentName>]>)
        -> std::result::Result<(), CallFailure> {
        self.service.notify_inheritance(components).map_err(call_failure)
    }
}
fn call_failure(original: CallbackFailure) -> CallFailure {
    // Original declared producer readout, not message/class-name/transaction flags.
    let remote_exception = native_binder_death::is_remote_callback_failure(&original);
    CallFailure { original, remote_exception }
}
/// Original Stub.asInterface: actual matching local Stub, otherwise same Binder
/// proxy (including a local different Stub). No descriptor IPC or registry.
pub fn from_binder(target: SpIBinder) -> Result<Arc<dyn AppWidgetService>> {
    Ok(Arc::new(CapturedService { service:typed_from_binder(target)? }))
}
/// The same original interface used by AppWidgetHost; no second service cache
/// or APP-specific transport is introduced by this typed local/proxy projection.
pub fn typed_from_binder(target:SpIBinder)->Result<Strong<dyn IAppWidgetService>>{
    let service: Strong<dyn IAppWidgetService> = if let Ok(local) = Binder::<BnAppWidgetService>::try_from(target.clone()) {
        Strong::<dyn IAppWidgetService>::new(Box::new(local))
    } else { Strong::<dyn IAppWidgetService>::new(Box::new(BpAppWidgetService::from_binder(target)
        .map_err(|status| failures::status_to_callback_failure(status.into()))?)) };
    Ok(service)
}
fn write_host_id(data:&mut BorrowedParcel<'_>,package:Option<&[u16]>,host_id:i32)->Result<()>{
    proxy::write_string16(data,package).map_err(failures::status_to_callback_failure)?;
    proxy::write_int(data,host_id).map_err(failures::status_to_callback_failure)
}
fn write_ids(data:&mut BorrowedParcel<'_>,ids:Option<&[i32]>)->Result<()>{
    proxy::write_int_array(data,ids)
}
fn read_ids(data:&BorrowedParcel<'_>)->Result<Option<Vec<i32>>>{
    proxy::create_int_array_classified(data)
}
fn endpoint(code: u32) -> Option<Endpoint> {
    let (method_name, trace_name) = match code {
        START=>("startListening","AIDL::java::IAppWidgetService::startListening::server"),
        STOP=>("stopListening","AIDL::java::IAppWidgetService::stopListening::server"),
        DELETE_ID=>("deleteAppWidgetId","AIDL::java::IAppWidgetService::deleteAppWidgetId::server"),
        DELETE_HOST=>("deleteHost","AIDL::java::IAppWidgetService::deleteHost::server"),
        HIDDEN=>("setAppWidgetHidden","AIDL::java::IAppWidgetService::setAppWidgetHidden::server"),
        HOST_IDS=>("getAppWidgetIdsForHost","AIDL::java::IAppWidgetService::getAppWidgetIdsForHost::server"),
        INSTALLED => ("getInstalledProvidersForProfile", "AIDL::java::IAppWidgetService::getInstalledProvidersForProfile::server"),
        NOTIFY => ("notifyProviderInheritance", "AIDL::java::IAppWidgetService::notifyProviderInheritance::server"),
        _ => return None,
    };
    Some(Endpoint { binder_class: "com.android.server.appwidget.AppWidgetServiceImpl", method_name,
        transaction_code: code as i32, trace_name: Some(trace_name) })
}
fn on_transact(service: &dyn IAppWidgetService, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> std::result::Result<(), StatusCode> {
    let Some(endpoint) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(endpoint)?;
    let result = (|| {
        if code==START{
            let host=proxy::read_strong_binder(data).map(crate::native_appwidget_manager_client::host_binder::from_binder).transpose()?;
            let package=proxy::read_string16(data);
            let host_id=proxy::read_int(data);
            let ids=read_ids(data)?;
            crate::native_parcel_owner::enforce_no_data_avail(data)?;
            let result=service.start_listening(host,package.as_deref(),host_id,ids.as_deref())?;
            proxy::write_no_exception(reply).map_err(failures::status_to_callback_failure)?;
            proxy::write_int(reply,i32::from(result.is_some())).map_err(failures::status_to_callback_failure)?;
            if let Some(result)=result{ParceledListSlice::new(result).write_to_parcel(reply,1)?;}
        }else if code==HOST_IDS{
            let package=proxy::read_string16(data);let host_id=proxy::read_int(data);
            crate::native_parcel_owner::enforce_no_data_avail(data)?;
            let result=service.app_widget_ids_for_host(package.as_deref(),host_id)?;
            proxy::write_no_exception(reply).map_err(failures::status_to_callback_failure)?;
            write_ids(reply,result.as_deref())?;
        }else if code==STOP||code==DELETE_ID||code==DELETE_HOST||code==HIDDEN{
            let package=proxy::read_string16(data);let host_id=proxy::read_int(data);
            crate::native_parcel_owner::enforce_no_data_avail(data)?;
            if code==STOP{service.stop_listening(package.as_deref(),host_id)?;}
            else if code==DELETE_ID{service.delete_app_widget_id(package.as_deref(),host_id)?;}
            else if code==HIDDEN{service.set_app_widget_hidden(package.as_deref(),host_id)?;}
            else{service.delete_host(package.as_deref(),host_id)?;}
            proxy::write_no_exception(reply).map_err(failures::status_to_callback_failure)?;
        }else if code == INSTALLED {
            let category = proxy::read_int(data);
            let profile = proxy::read_int(data);
            let package = proxy::read_string16(data);
            crate::native_parcel_owner::enforce_no_data_avail(data)?;
            let result = service.installed_providers(category, profile, package.as_deref())?;
            proxy::write_no_exception(reply).map_err(failures::status_to_callback_failure)?;
            proxy::write_int(reply, i32::from(result.is_some())).map_err(failures::status_to_callback_failure)?;
            if let Some(result) = result { ParceledListSlice::new(result).write_to_parcel(reply, 1)?; }
        } else {
            let count = proxy::read_int(data);
            let components = if count < 0 { None } else {
                let mut list = Vec::new();
                list.try_reserve_exact(count as usize).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                for _ in 0..count { list.push(read_component(data)?); }
                Some(list)
            };
            crate::native_parcel_owner::enforce_no_data_avail(data)?;
            service.notify_inheritance(components.as_deref())?;
            proxy::write_no_exception(reply).map_err(failures::status_to_callback_failure)?;
        }
        Ok(())
    })();
    if let Err(original) = result {
        let remote = native_binder_death::is_remote_callback_failure(&original);
        let local = failures::callback_failure_local_exception(original.clone());
        match dispatch.report_original_oneway_exception(&local, remote) {
            Some(true) => { dispatch.finish(data, reply); return Ok(()); },
            Some(false) => return Err(StatusCode::UNKNOWN_TRANSACTION),
            None => {},
        }
        match unsafe { failures::recover_callback_failure(dispatch.platform_session(), original, reply) } {
            Ok(Ok(())) => { dispatch.finish(data, reply); Ok(()) },
            Ok(Err(status)) => Err(status),
            Err(_) => Err(StatusCode::INVALID_OPERATION),
        }
    } else { dispatch.finish(data, reply); Ok(()) }
}
fn configure(class: binder::binder_impl::InterfaceClass) {
    // API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
    extern "C" fn before_header(code: u32, _: *const std::ffi::c_void, _: *mut std::ffi::c_void,
        flags: u32, _: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
        endpoint(code).map_or(std::ptr::null_mut(), |entry| native_framework_binder_dispatch_client::preopen(entry, flags))
    }
    native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
}
