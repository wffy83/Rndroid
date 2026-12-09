// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original INetdEventCallback client. Local calls stay synchronous under the caller's
//! original monitor; only the real remote Proxy uses the AIDL oneway transaction.
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::{SpIBinder,binder_impl::{BorrowedParcel,FLAG_ONEWAY}};
use native_framework_binder_client::LocalInterface;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,sync::Arc};
const DESCRIPTOR:&str="android.net.INetdEventCallback";
type Result<T>=std::result::Result<T,CallbackFailure>;
/// Borrowed original generated arguments, not another callback record or event queue.
pub enum Event<'a>{
    /// Original onDnsEvent arguments, retaining nullable strings/array entries.
    Dns{
        /// Original network identifier.
        net_id:i32,
        /// Original DNS operation type.
        event_type:i32,
        /// Original resolver result code.
        return_code:i32,
        /// Original nullable hostname, borrowed as unchanged UTF-16 units.
        hostname:Option<&'a [u16]>,
        /// Original nullable address array, retaining its nullable String entries.
        addresses:Option<&'a [Option<Vec<u16>>]>,
        /// Original reported address count, independent of the array length.
        address_count:i32,
        /// Original event wall-clock timestamp in milliseconds.
        timestamp:i64,
        /// Original UID attributed to the DNS request.
        uid:i32,
    },
    /// Original NAT64 prefix notification.
    Nat64{
        /// Original network identifier.
        net_id:i32,
        /// Original addition/removal indicator.
        added:bool,
        /// Original nullable prefix String, borrowed as unchanged UTF-16 units.
        prefix:Option<&'a [u16]>,
        /// Original prefix length in bits.
        length:i32,
    },
    /// Original private-DNS validation notification.
    PrivateDns{
        /// Original network identifier.
        net_id:i32,
        /// Original nullable server-address String.
        address:Option<&'a [u16]>,
        /// Original nullable private-DNS hostname String.
        hostname:Option<&'a [u16]>,
        /// Original validation result.
        validated:bool,
    },
    /// Original connect notification after its statistics update.
    Connect{
        /// Original nullable destination-address String.
        address:Option<&'a [u16]>,
        /// Original destination port.
        port:i32,
        /// Original event wall-clock timestamp in milliseconds.
        timestamp:i64,
        /// Original UID attributed to the connection.
        uid:i32,
    },
}
impl Event<'_>{fn code(&self)->u32{match self{Self::Dns{..}=>1,Self::Nat64{..}=>2,Self::PrivateDns{..}=>3,Self::Connect{..}=>4}}}
/// Same-platform original local IInterface projection. Only its declaring Stub
/// may issue this table; APPs do not consume this Rust representation.
#[repr(C)]
pub struct LocalTable{
    /// Original concrete callback body, called with the SAME local receiver/source lease.
    pub dispatch:unsafe fn(*mut c_void,Event<'_>)->Result<()>,
}
/// One original callback IInterface. Retaining it does not clone or replace its Android object.
#[derive(Clone)]
pub struct Callback{binder:SpIBinder,local:Option<Arc<LocalInterface>>}
impl Callback{
    /// Original asInterface: query the same local descriptor, without a descriptor IPC probe.
    pub fn from_binder(binder:SpIBinder)->Self{let local=LocalInterface::query(&binder,DESCRIPTOR).map(Arc::new);Self{binder,local}}
    /// Original local direct call or remote oneway Proxy; preserve the original remote catch kind.
    pub fn dispatch(&self,event:Event<'_>)->Result<()>{
        if let Some(local)=&self.local{return unsafe{(local.table::<LocalTable>().dispatch)(local.context(),event)}
            .map_err(|failure|if native_binder_death::is_remote_callback_failure(&failure){
                native_binder_death::failure::status_to_callback_failure(
                    native_binder_death::remote_exception::rethrow_from_system_server(
                        native_binder_death::failure::callback_failure_to_status(failure)))
            }else{failure});}
        native_binder_failure_sdk::transact_with_descriptor(&self.binder,&DESCRIPTOR.to_utf16_vec(),
            event.code(),FLAG_ONEWAY,false,|mut parcel|write(&mut parcel,event)).map(|_|()).map_err(|error|{
                if error.remote_exception{native_binder_death::failure::status_to_callback_failure(
                    native_binder_death::remote_exception::rethrow_from_system_server(
                        native_binder_death::failure::callback_failure_to_status(error.failure)))}
                else{error.failure}
            })
    }
}
fn integer(parcel:&mut BorrowedParcel<'_>,value:i32)->Result<()>{native_binder_failure_sdk::write_int(parcel,value)}
fn string(parcel:&mut BorrowedParcel<'_>,value:Option<&[u16]>)->Result<()>{native_binder_failure_sdk::write_string(parcel,value)}
fn write(parcel:&mut BorrowedParcel<'_>,event:Event<'_>)->Result<()>{match event{
    Event::Dns{net_id,event_type,return_code,hostname,addresses,address_count,timestamp,uid}=>{
        integer(parcel,net_id)?;integer(parcel,event_type)?;integer(parcel,return_code)?;string(parcel,hostname)?;
        match addresses{None=>integer(parcel,-1)?,Some(values)=>{integer(parcel,values.len() as i32)?;
            for value in values{string(parcel,value.as_deref())?;}}}
        integer(parcel,address_count)?;native_binder_failure_sdk::write_long(parcel,timestamp)?;integer(parcel,uid)
    },
    Event::Nat64{net_id,added,prefix,length}=>{integer(parcel,net_id)?;integer(parcel,i32::from(added))?;string(parcel,prefix)?;integer(parcel,length)},
    Event::PrivateDns{net_id,address,hostname,validated}=>{integer(parcel,net_id)?;string(parcel,address)?;string(parcel,hostname)?;integer(parcel,i32::from(validated))},
    Event::Connect{address,port,timestamp,uid}=>{string(parcel,address)?;integer(parcel,port)?;native_binder_failure_sdk::write_long(parcel,timestamp)?;integer(parcel,uid)},
}}
