// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original generated INetdEventListener Stub. Parcel dispatch and logical/native
//! peer ownership stay in Framework; the real Netd authority remains in system_server.
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::{SpIBinder,binder_impl::BorrowedParcel};
use native_application_abi::Reference;
use native_binder_constructor_abi::{Bytes,Implementation,Method};
use native_binder_death::proxy;
use native_handler_runtime::CallbackFailure;
use native_framework_binder_client::LocalInterface;
use std::{ffi::c_void,sync::Arc};
type Result<T>=std::result::Result<T,CallbackFailure>;
const DESCRIPTOR:&str="android.net.metrics.INetdEventListener";
/// Borrowed ordered arguments of the generated onDnsEvent invocation.
/// This aggregate owns no event state, callback, queue or enclosing service.
pub struct DnsEventArgs<'a>{
    /// Original Network id.
    pub net_id:i32,
    /// Original narrowed-at-statistics DNS event type, still an int on the wire.
    pub event_type:i32,
    /// Original DNS result code.
    pub return_code:i32,
    /// Original DNS latency in milliseconds.
    pub latency:i32,
    /// Original nullable hostname String.
    pub hostname:Option<&'a [u16]>,
    /// Original nullable array of nullable address Strings.
    pub addresses:Option<&'a [Option<Vec<u16>>]>,
    /// Original reported address count, distinct from the array length.
    pub address_count:i32,
    /// Original attributed application uid.
    pub uid:i32,
}
/// Borrowed ordered arguments of the generated onWakeupEvent invocation.
/// The actual WakeupEvent allocation remains at its original SS constructor point.
pub struct WakeupEventArgs<'a>{
    /// Original nullable network-handle/interface prefix.
    pub prefix:Option<&'a [u16]>,
    /// Original attributed uid, including its negative sentinel.
    pub uid:i32,
    /// Original Ethernet protocol.
    pub ethertype:i32,
    /// Original IP next-header protocol.
    pub next:i32,
    /// Original nullable destination hardware-address array.
    pub mac:Option<&'a [u8]>,
    /// Original nullable source-address String.
    pub src:Option<&'a [u16]>,
    /// Original nullable destination-address String.
    pub dst:Option<&'a [u16]>,
    /// Original source port.
    pub src_port:i32,
    /// Original destination port.
    pub dst_port:i32,
    /// Original kernel timestamp in nanoseconds.
    pub time_ns:i64,
}
/// Same-platform finite overrides of this one original Stub, not an APP ABI or event manager.
pub trait Handler:Send+Sync+'static{
    /// Actual enclosing service root, acquired before publishing the original native peer.
    fn root(&self)->Result<Reference>;
    /// Original onDnsEvent override, with nullable original UTF-16 values.
    fn dns(&self,event:DnsEventArgs<'_>)->Result<()>;
    /// Original private-DNS validation callback.
    fn private_dns(&self,id:i32,address:Option<&[u16]>,hostname:Option<&[u16]>,validated:bool)->Result<()>;
    /// Original connect callback.
    fn connect(&self,id:i32,error:i32,latency:i32,address:Option<&[u16]>,port:i32,uid:i32)->Result<()>;
    /// Original packet-wakeup callback.
    fn wakeup(&self,event:WakeupEventArgs<'_>)->Result<()>;
    /// Original nullable five-array TCP poll callback.
    fn tcp(&self,ids:Option<&[i32]>,sent:Option<&[i32]>,lost:Option<&[i32]>,rtt:Option<&[i32]>,ack:Option<&[i32]>)->Result<()>;
    /// Original NAT64 prefix callback.
    fn nat64(&self,id:i32,added:bool,prefix:Option<&[u16]>,length:i32)->Result<()>;
}
struct Original{handler:Arc<dyn Handler>}
/// One original logical Stub. It does not eagerly allocate or permanently root a native peer.
pub struct Stub{original:Arc<Original>,logical:native_application_abi::SharedReference}
impl Stub{
    /// Constructs the same generated Stub over its actual weak-outer override metadata.
    pub fn new(handler:Arc<dyn Handler>)->Self{
        let original=Arc::new(Original{handler});
        let object=unsafe { Reference::from_raw_parts(Arc::into_raw(original.clone()).cast(),retain,release) };
        let implementation=Implementation{context:Box::into_raw(Box::new(original.clone())).cast(),release:release_implementation,on_transact:transact};
        let names=["onDnsEvent","onPrivateDnsValidationEvent","onConnectEvent","onWakeupEvent","onTcpSocketStatsEvent","onNat64PrefixEvent"];
        let mut methods=names.iter().enumerate().map(|(index,name)|Method{code:index as u32+1,
            name:span(name),trace:span(match index{
                0=>"AIDL::java::INetdEventListener::onDnsEvent::server",
                1=>"AIDL::java::INetdEventListener::onPrivateDnsValidationEvent::server",
                2=>"AIDL::java::INetdEventListener::onConnectEvent::server",
                3=>"AIDL::java::INetdEventListener::onWakeupEvent::server",
                4=>"AIDL::java::INetdEventListener::onTcpSocketStatsEvent::server",
                _=>"AIDL::java::INetdEventListener::onNat64PrefixEvent::server"})}).collect::<Vec<_>>();
        methods.push(Method{code:16777214,name:span("getInterfaceHash"),trace:span("AIDL::java::INetdEventListener::getInterfaceHash::server")});
        methods.push(Method{code:16777215,name:span("getInterfaceVersion"),trace:span("AIDL::java::INetdEventListener::getInterfaceVersion::server")});
        let logical=unsafe{crate::native_framework_binder::new_attached_logical_resident(implementation,&object,root,DESCRIPTOR.as_bytes(),
            b"com.android.server.connectivity.NetdEventListenerService",&methods,false)};
        Self { original, logical: unsafe { native_application_abi::SharedReference::from_owned(logical) } }
    }
    /// Publishes/promotes the same logical Binder's Frame-owned weak native-peer cache.
    pub fn as_binder(&self)->Result<SpIBinder>{
        let root=self.original.handler.root()?;
        let binder=crate::native_framework_binder::binder_from_logical(self.logical.as_reference())?;
        if LocalInterface::query(&binder,DESCRIPTOR).is_none(){
            let context=Box::new(LocalContext{original:self.original.clone(),_root:root});
            if !unsafe{native_framework_binder_client::attach_interface(&binder,DESCRIPTOR,
                Box::into_raw(context).cast(),(&LOCAL as *const LocalTable).cast(),release_local)}{
                return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                    "INetdEventListener original local attachInterface failed")));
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
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn retain(data:*const c_void){Arc::increment_strong_count(data.cast::<Original>());}
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn release(data:*const c_void){drop(Arc::from_raw(data.cast::<Original>()));}
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn release_implementation(data:*mut c_void){drop(Box::from_raw(data.cast::<Arc<Original>>()));}
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn root(data:*const c_void,out:*mut Reference)->*mut c_void{
    let original=&*data.cast::<Original>();finish(original.handler.root().map(|root|out.write(root)))
}
fn finish(value:Result<()>)->*mut c_void{value.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)}
// API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
unsafe extern "C" fn transact(data:*mut c_void,what:u32,input:*const c_void,reply:*mut c_void,status:*mut i32)->*mut c_void{
    let original=&**data.cast::<Arc<Original>>();
    let result=(||{
        let input=BorrowedParcel::from_raw(input.cast_mut().cast()).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let complete=||crate::native_parcel_owner::enforce_no_data_avail(&input);
        match what{
            1=>{let id=proxy::read_int(&input);let kind=proxy::read_int(&input);let result=proxy::read_int(&input);let latency=proxy::read_int(&input);
                let host=proxy::read_string16_original(&input)?;let addresses=crate::native_parcel_owner::value::create_string16_array_original(&input)?;
                let count=proxy::read_int(&input);let uid=proxy::read_int(&input);complete()?;
                original.handler.dns(DnsEventArgs{net_id:id,event_type:kind,return_code:result,latency,
                    hostname:host.as_deref(),addresses:addresses.as_deref(),address_count:count,uid})},
            2=>{let id=proxy::read_int(&input);let address=proxy::read_string16_original(&input)?;let host=proxy::read_string16_original(&input)?;
                let valid=proxy::read_int(&input)!=0;complete()?;original.handler.private_dns(id,address.as_deref(),host.as_deref(),valid)},
            3=>{let id=proxy::read_int(&input);let error=proxy::read_int(&input);let latency=proxy::read_int(&input);let address=proxy::read_string16_original(&input)?;
                let port=proxy::read_int(&input);let uid=proxy::read_int(&input);complete()?;original.handler.connect(id,error,latency,address.as_deref(),port,uid)},
            4=>{let prefix=proxy::read_string16_original(&input)?;let uid=proxy::read_int(&input);let ethertype=proxy::read_int(&input);let next=proxy::read_int(&input);
                let mac=proxy::create_byte_array(&input)?;let src=proxy::read_string16_original(&input)?;let dst=proxy::read_string16_original(&input)?;
                let src_port=proxy::read_int(&input);let dst_port=proxy::read_int(&input);let time=proxy::read_long(&input);complete()?;
                original.handler.wakeup(WakeupEventArgs{prefix:prefix.as_deref(),uid,ethertype,next,
                    mac:mac.as_deref(),src:src.as_deref(),dst:dst.as_deref(),src_port,dst_port,time_ns:time})},
            5=>{use crate::native_parcel_owner::value::create_int_array_original as read;
                let ids=read(&input)?;let sent=read(&input)?;let lost=read(&input)?;let rtt=read(&input)?;let ack=read(&input)?;
                complete()?;original.handler.tcp(ids.as_deref(),sent.as_deref(),lost.as_deref(),rtt.as_deref(),ack.as_deref())},
            6=>{let id=proxy::read_int(&input);let added=proxy::read_int(&input)!=0;let prefix=proxy::read_string16_original(&input)?;
                let length=proxy::read_int(&input);complete()?;original.handler.nat64(id,added,prefix.as_deref(),length)},
            16777214|16777215=>{
                let mut reply=BorrowedParcel::from_raw(reply.cast()).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                native_binder_failure_sdk::write_no_exception_status(&mut reply).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                if what==16777215{native_binder_failure_sdk::write_int(&mut reply,2)}else{
                    // Exact frozen v2 AIDL protocol constant, not an artifact/freezing hash.
                    native_binder_failure_sdk::write_string(&mut reply,Some(&"1b765b02815e970a124de92e793e42e0ceff5384".to_utf16_vec()))
                }
            },
            _=>{status.write(binder::StatusCode::UNKNOWN_TRANSACTION as i32);Ok(())},
        }
    })();
    finish(result)
}
