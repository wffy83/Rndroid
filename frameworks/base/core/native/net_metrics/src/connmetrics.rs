// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original generated IIpConnectivityMetrics Stub. It owns no metrics state.
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
use binder::{SpIBinder,binder_impl::BorrowedParcel};
use native_application_abi::Reference;
use native_binder_constructor_abi::{Bytes,Implementation,Method};
use native_binder_death::proxy;
use native_bundle_object_client::Parcelable;
use native_handler_runtime::CallbackFailure;
use native_framework_binder_client::LocalInterface;
use native_network_client::Network;
use native_network_request_client::NetworkCapabilities;
use std::{ffi::c_void,sync::Arc};
type Result<T>=std::result::Result<T,CallbackFailure>;
const DESCRIPTOR:&str="android.net.IIpConnectivityMetrics";
/// Same original default-network callback's arguments. The nullable LP slot
/// must carry its real allocating Parcelable, never synthesized address flags.
pub struct DefaultEvent{
    /// Actual nullable new default Network.
    pub network:Option<Network>,
    /// Original new score.
    pub score:i32,
    /// Original validation result.
    pub validated:bool,
    /// Actual nullable new LinkProperties owner.
    pub properties:Option<Parcelable>,
    /// Actual nullable new NetworkCapabilities owner.
    pub capabilities:Option<NetworkCapabilities>,
    /// Actual nullable previous Network.
    pub previous:Option<Network>,
    /// Original previous score.
    pub previous_score:i32,
    /// Actual nullable old LinkProperties owner.
    pub previous_properties:Option<Parcelable>,
    /// Actual nullable old NetworkCapabilities owner.
    pub previous_capabilities:Option<NetworkCapabilities>,
}
/// Finite same-platform overrides of this original generated Stub.
pub trait Handler:Send+Sync+'static{
    /// Actual enclosing IpConnectivityMetrics allocation through Binder RETURN.
    fn root(&self)->Result<Reference>;
    /// Original logEvent, retaining a null event separately from null event.data.
    fn log(&self,event:Option<Arc<super::ConnectivityMetricsEvent>>)->Result<i32>;
    /// Original validity change.
    fn validity(&self,valid:bool)->Result<()>;
    /// Original default-network transition.
    fn default_event(&self,event:DefaultEvent)->Result<()>;
    /// Original add callback, including a true null replacement.
    fn add_callback(&self,caller:i32,callback:Option<super::netd_callback::Callback>)->Result<bool>;
    /// Original remove callback.
    fn remove_callback(&self,caller:i32)->Result<bool>;
}
/// The two original declaring Parcelable CREATOR functions used by this Stub.
/// The same-platform constructor supplies their real Connectivity owners; this
/// metadata owns no Android state and performs no class-name lookup. Its functions
/// remain loaded with that platform dependency, never an unloadable APP declaration.
pub struct DeclaredCreators {
    /// Original LinkProperties.CREATOR, allocating its same canonical Parcelable.
    pub properties: fn(&BorrowedParcel<'_>)->Result<Parcelable>,
    /// Original NetworkCapabilities.CREATOR and its actual declaring issuer.
    pub capabilities: fn(&BorrowedParcel<'_>)->Result<Parcelable>,
}
struct Original{handler:Arc<dyn Handler>,creators:DeclaredCreators}
/// The Impl field's same logical Binder, constructed before service event buffers.
pub struct Stub{original:Arc<Original>,logical:native_application_abi::SharedReference}
impl Stub{
    /// Same generated Stub constructor. Weak-outer metadata is rooted only on publication/invoke.
    pub fn new(handler:Arc<dyn Handler>,creators:DeclaredCreators)->Self{
        let original=Arc::new(Original{handler,creators});
        let object=unsafe { Reference::from_raw_parts(Arc::into_raw(original.clone()).cast(),retain,release) };
        let implementation=Implementation{context:Box::into_raw(Box::new(original.clone())).cast(),
            release:release_implementation,on_transact:transact};
        let methods=[
            Method{code:1,name:span("logEvent"),trace:span("AIDL::java::IIpConnectivityMetrics::logEvent::server")},
            Method{code:2,name:span("logDefaultNetworkValidity"),trace:span("AIDL::java::IIpConnectivityMetrics::logDefaultNetworkValidity::server")},
            Method{code:3,name:span("logDefaultNetworkEvent"),trace:span("AIDL::java::IIpConnectivityMetrics::logDefaultNetworkEvent::server")},
            Method{code:4,name:span("addNetdEventCallback"),trace:span("AIDL::java::IIpConnectivityMetrics::addNetdEventCallback::server")},
            Method{code:5,name:span("removeNetdEventCallback"),trace:span("AIDL::java::IIpConnectivityMetrics::removeNetdEventCallback::server")},
        ];
        let logical=unsafe{crate::native_framework_binder::new_attached_logical_resident(implementation,&object,root,DESCRIPTOR.as_bytes(),
            b"com.android.server.connectivity.IpConnectivityMetrics$Impl",&methods,false)};
        Self { original, logical: unsafe { native_application_abi::SharedReference::from_owned(logical) } }
    }
    /// Materializes/promotes only the original logical holder's same live peer.
    pub fn as_binder(&self)->Result<SpIBinder>{
        let root=self.original.handler.root()?;
        let binder=crate::native_framework_binder::binder_from_logical(self.logical.as_reference())?;
        if LocalInterface::query(&binder,DESCRIPTOR).is_none(){
            let context=Box::new(LocalContext{original:self.original.clone(),_root:root});
            if !unsafe{native_framework_binder_client::attach_interface(&binder,DESCRIPTOR,
                Box::into_raw(context).cast(),(&LOCAL as *const LocalTable).cast(),release_local)}{
                return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                    "IIpConnectivityMetrics original local attachInterface failed")));
            }
        }
        Ok(binder)
    }
}
struct LocalContext{original:Arc<Original>,_root:Reference}
struct LocalTable{_handler:unsafe fn(*mut c_void)->Arc<dyn Handler>}
static LOCAL:LocalTable=LocalTable{_handler:local_handler};
unsafe fn local_handler(data:*mut c_void)->Arc<dyn Handler>{(&*data.cast::<LocalContext>()).original.handler.clone()}
// API: M:android.os.Binder#attachInterface(android.os.IInterface,String)
unsafe extern "C" fn release_local(data:*mut c_void){drop(Box::from_raw(data.cast::<LocalContext>()));}

fn span(value:&str)->Bytes{Bytes{data:value.as_ptr(),length:value.len()}}
fn finish(value:Result<()>)->*mut c_void{value.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)}
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn retain(data:*const c_void){Arc::increment_strong_count(data.cast::<Original>());}
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn release(data:*const c_void){drop(Arc::from_raw(data.cast::<Original>()));}
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn release_implementation(data:*mut c_void){drop(Box::from_raw(data.cast::<Arc<Original>>()));}
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn root(data:*const c_void,out:*mut Reference)->*mut c_void{
    finish((*data.cast::<Original>()).handler.root().map(|source|out.write(source)))
}
fn read_network(input:&BorrowedParcel<'_>)->Result<Option<Network>>{
    if proxy::read_int(input)==0{return Ok(None);}
    Network::read_from_parcel(input).map(Some).map_err(|status|
        native_binder_failure_sdk::status_to_callback_failure(binder::Status::from(status)))
}
fn read_capabilities(input:&BorrowedParcel<'_>,creators:&DeclaredCreators)->Result<Option<NetworkCapabilities>>{
    if proxy::read_int(input)==0{return Ok(None);}
    // The declaring CREATOR retains its real parcel/constructor Throwable,
    // rather than wrapping the SDK's diagnostic Error as an opaque CF.
    let value=(creators.capabilities)(input)?;
    NetworkCapabilities::from_parcelable(&value).map(Some).ok_or_else(||
        CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
            "NetworkCapabilities CREATOR returned a different declaring issuer")))
}
fn read_properties(input:&BorrowedParcel<'_>,creators:&DeclaredCreators)->Result<Option<Parcelable>>{
    if proxy::read_int(input)==0{return Ok(None);}
    (creators.properties)(input).map(Some)
}
// API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
unsafe extern "C" fn transact(data:*mut c_void,what:u32,input:*const c_void,reply:*mut c_void,status:*mut i32)->*mut c_void{
    let original=&**data.cast::<Arc<Original>>();
    let result=(||{
        let input=BorrowedParcel::from_raw(input.cast_mut().cast()).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut reply=BorrowedParcel::from_raw(reply.cast()).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        match what{
            1=>{let event=if proxy::read_int(&input)==0{None}else{Some(super::ConnectivityMetricsEvent::create_from_parcel(&input)?)};
                crate::native_parcel_owner::enforce_no_data_avail(&input)?;
                let out=original.handler.log(event)?;
                native_binder_failure_sdk::write_no_exception_status(&mut reply).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                native_binder_failure_sdk::write_int(&mut reply,out)},
            2=>{let valid=proxy::read_int(&input)!=0;crate::native_parcel_owner::enforce_no_data_avail(&input)?;
                original.handler.validity(valid)?;
                native_binder_failure_sdk::write_no_exception_status(&mut reply).map_err(native_binder_failure_sdk::status_to_callback_failure)},
            3=>{let network=read_network(&input)?;let score=proxy::read_int(&input);let validated=proxy::read_int(&input)!=0;
                let properties=read_properties(&input,&original.creators)?;let capabilities=read_capabilities(&input,&original.creators)?;
                let previous=read_network(&input)?;let previous_score=proxy::read_int(&input);
                let previous_properties=read_properties(&input,&original.creators)?;let previous_capabilities=read_capabilities(&input,&original.creators)?;
                crate::native_parcel_owner::enforce_no_data_avail(&input)?;
                original.handler.default_event(DefaultEvent{network,score,validated,properties,capabilities,
                    previous,previous_score,previous_properties,previous_capabilities})?;
                native_binder_failure_sdk::write_no_exception_status(&mut reply).map_err(native_binder_failure_sdk::status_to_callback_failure)},
            4=>{let caller=proxy::read_int(&input);let callback=proxy::read_strong_binder(&input).map(super::netd_callback::Callback::from_binder);
                crate::native_parcel_owner::enforce_no_data_avail(&input)?;let added=original.handler.add_callback(caller,callback)?;
                native_binder_failure_sdk::write_no_exception_status(&mut reply).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                native_binder_failure_sdk::write_int(&mut reply,i32::from(added))},
            5=>{let caller=proxy::read_int(&input);crate::native_parcel_owner::enforce_no_data_avail(&input)?;
                let removed=original.handler.remove_callback(caller)?;
                native_binder_failure_sdk::write_no_exception_status(&mut reply).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                native_binder_failure_sdk::write_int(&mut reply,i32::from(removed))},
            _=>{status.write(binder::StatusCode::UNKNOWN_TRANSACTION as i32);Ok(())},
        }
    })();finish(result)
}
