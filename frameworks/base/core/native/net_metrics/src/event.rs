// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ConnectivityMetricsEvent, including typed data/class facts and Parcelable order.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(native_framework_libcore)]
use crate::native_array_map;
use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy;
use native_bundle_object_client::Parcelable;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,sync::Arc};

/// Finite encoding of the ONLY original class key consumed by IpConnectivityMetrics.
/// Its internal tag hash is not Java Class.hashCode or an SDK ObjectKey hash.
#[derive(Clone,Copy,PartialEq,Eq)]
pub enum RateLimitKey{
    /// Same actual final Framework APF declaration, from its own typed producer.
    FrameworkApfProgramEvent,
}
impl native_array_map::KeyHash for RateLimitKey{
    fn original_hash(&self)->i32{match self{Self::FrameworkApfProgramEvent=>1}}
}
/// One original ConnectivityMetricsEvent; null data is distinct from a known declaration miss.
pub struct ConnectivityMetricsEvent{
    /// Original collection wall time.
    pub timestamp:i64,
    /// Original transport bitmap.
    pub transports:i64,
    /// Original network id, including the default zero.
    pub net_id:i32,
    /// Same immutable nullable UTF-16 interface-name value.
    pub ifname:Option<Vec<u16>>,
    /// Same actual Parcelable, retaining its own original mutable/immutable owner.
    pub data:Option<Parcelable>,
}
impl Default for ConnectivityMetricsEvent{fn default()->Self{Self::new()}}
impl ConnectivityMetricsEvent{
    /// Original zero/null constructor, not an event-data substitute.
    pub fn new()->Self{Self{timestamp:0,transports:0,net_id:0,ifname:None,data:None}}
    /// Original data.getClass at its caller's inspection point. NoBucket is an
    /// equivalence to this one immutable map's proven miss, not an Other Class.
    pub fn rate_limit_key(&self)->Result<Option<RateLimitKey>,CallbackFailure>{
        let data=self.data.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(super::apf::is_declared_apf(data).then_some(RateLimitKey::FrameworkApfProgramEvent))
    }
    /// Original CREATOR: scalar fields/name, then readParcelable(null)'s declared CREATOR.
    pub fn create_from_parcel(parcel:&BorrowedParcel<'_>)->Result<Arc<Self>,CallbackFailure>{
        let timestamp=proxy::read_long(parcel);let transports=proxy::read_long(parcel);
        let net_id=proxy::read_int(parcel);let ifname=proxy::read_string16_original(parcel)?;
        let name=proxy::read_string16_original(parcel)?;
        let data=match name{None=>None,Some(name)=>{
            // This is a declared CREATOR lookup at the original wire class-name
            // point, not authorization to cast an incoming local Parcelable.
            if name.iter().copied().eq("android.net.metrics.ApfProgramEvent".encode_utf16()){
                Some(super::apf::ApfProgramEvent::create_from_parcel(parcel).parcelable())
            }else{return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "Unpaired original readParcelable(null) metrics-data CREATOR declaration")));}
        }};
        Ok(Arc::new(Self{timestamp,transports,net_id,ifname,data}))
    }
    /// Original write order, including the nullable data class name and field-only Parcelable body.
    pub fn write(&self,parcel:&mut BorrowedParcel<'_>)->Result<(),CallbackFailure>{
        use native_binder_failure_sdk::{write_long,write_int,write_string};
        write_long(parcel,self.timestamp)?;write_long(parcel,self.transports)?;write_int(parcel,self.net_id)?;
        write_string(parcel,self.ifname.as_deref())?;
        match &self.data{None=>write_string(parcel,None),Some(value)=>{
            write_string(parcel,Some(&value.class_name().to_utf16_vec()))?;
            let result=value.write(parcel,0);
            if !result.failure.is_null(){return Err(unsafe{CallbackFailure::from_owned_handle(result.failure)});}
            if result.status!=0{return Err(native_binder_failure_sdk::status_to_callback_failure(
                proxy::parcel_write_failure(result.status)));}
            Ok(())
        }}
    }
}
/// Same original event allocation used by both service buffer and rolling log.
pub fn event_reference(value:&Arc<ConnectivityMetricsEvent>)->native_application_abi::Reference{
    unsafe { native_application_abi::Reference::from_raw_parts(Arc::into_raw(value.clone()).cast(),retain_event,release_event) }
}
// API: M:android.os.Parcelable.Creator#createFromParcel(android.os.Parcel)
unsafe extern "C" fn retain_event(data:*const c_void){Arc::increment_strong_count(data.cast::<ConnectivityMetricsEvent>());}
// API: M:android.os.Parcelable.Creator#createFromParcel(android.os.Parcel)
unsafe extern "C" fn release_event(data:*const c_void){drop(Arc::from_raw(data.cast::<ConnectivityMetricsEvent>()));}
