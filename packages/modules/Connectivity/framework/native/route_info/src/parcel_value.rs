// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Same RouteInfo declaring owner: original CREATOR, constructor and value readers.
#[cfg(target_os = "android")]
use crate::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::RouteInfo;
use binder::{binder_impl::BorrowedParcel,unstable_api::AsNative,StatusCode};
use native_application_abi::Reference;
use native_binder_death::proxy;
use native_bundle_object_abi::{ParcelableOps,ParcelableReference,ParcelResult,Text};
use native_bundle_object_client::Parcelable;
use crate::native_connectivity_ip_prefix::IpPrefix;
use native_core_oj::native_java_lang_string::value::SharedUtf16;
use crate::{native_network_stack_constants, AddressFailure, InetAddress};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,sync::Arc};
type Result<T>=std::result::Result<T,CallbackFailure>;
fn illegal(message:&str)->CallbackFailure{
    native_throwable_sdk::illegal_argument_message(Some(&message.to_utf16_vec()))
}
fn unpaired()->CallbackFailure{CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
    "RouteInfo readParcelable(null) CREATOR for this declared class is not paired"))}

impl RouteInfo{
    /// Original constructor: validate type, default destination/gateway, check
    /// family, then publish the same immutable object fields and derived flags.
    pub fn from_fields(destination:Option<Arc<IpPrefix>>,gateway:Option<Arc<InetAddress>>,
        interface:Option<SharedUtf16>,route_type:i32,mtu:i32)->Result<Arc<Self>>{
        if route_type!=1&&route_type!=7&&route_type!=9{return Err(illegal(&format!("Unknown route type {route_type}")));}
        let destination=match destination{
            Some(destination)=>destination,
            None=>{
                let gateway=gateway.as_ref().ok_or_else(||illegal("Invalid arguments passed in: null,null"))?;
                let any=if gateway.is_ipv4(){native_network_stack_constants::ipv4_addr_any()?}
                    else{native_network_stack_constants::ipv6_addr_any()?};
                IpPrefix::from_bytes_original(Some(any.address()),0)?
            },
        };
        let gateway=match gateway{Some(gateway)=>gateway,None=>{
            if destination.address()?.is_ipv4(){native_network_stack_constants::ipv4_addr_any()?}
            else{native_network_stack_constants::ipv6_addr_any()?}
        }};
        let has_gateway=gateway.address().iter().any(|byte|*byte!=0);
        // Keep the original repeated getAddress calls and Java short-circuit order.
        if (destination.address()?.is_ipv4()&&!gateway.is_ipv4())
            ||(!destination.address()?.is_ipv4()&&gateway.is_ipv4()){
            return Err(illegal("address family mismatch in RouteInfo constructor"));
        }
        let is_host=(destination.address()?.is_ipv4()&&destination.prefix_length()==32)
            ||(!destination.address()?.is_ipv4()&&destination.prefix_length()==128);
        Ok(Arc::new(Self{destination,gateway,interface,route_type,mtu,has_gateway,is_host}))
    }
    /// Original ordered untyped readParcelable(null), gateway byte[], String,
    /// type and MTU. Only the actual getByAddress UnknownHost is caught.
    pub fn create_from_parcel(input:&BorrowedParcel<'_>)->Result<Arc<Self>>{
        let destination=match proxy::read_string16_original(input)?{
            None=>None,Some(name) if name.iter().copied().eq("android.net.IpPrefix".encode_utf16())=>
                Some(IpPrefix::create_from_parcel(input)?),Some(_)=>return Err(unpaired()),
        };
        let bytes=proxy::create_byte_array(input)?;
        let gateway=match InetAddress::get_by_address(bytes.as_deref()){
            Ok(gateway)=>Some(gateway),Err(AddressFailure::UnknownHost(_))=>None,
            Err(AddressFailure::Original(original))=>return Err(original),
        };
        let interface=proxy::read_string16_original(input)?.map(|units|Arc::new(units));
        let route_type=proxy::read_int(input);let mtu=proxy::read_int(input);
        Self::from_fields(destination,gateway,interface,route_type,mtu)
    }
    /// Same original immutable destination; no reconstructed prefix object.
    pub fn destination(&self)->&Arc<IpPrefix>{&self.destination}
    /// Same original immutable gateway, including the shared ANY constant.
    pub fn gateway(&self)->&Arc<InetAddress>{&self.gateway}
    /// Same original nullable interface String allocation.
    pub fn interface(&self)->Option<&SharedUtf16>{self.interface.as_ref()}
    /// Original addRoute key ignores only route type and MTU.
    pub fn same_key(&self,other:&Self)->bool{self.destination.equals(&other.destination)
        &&self.gateway.equals(&other.gateway)&&self.interface.as_ref().map(|value| value.as_slice())==other.interface.as_ref().map(|value| value.as_slice())}
    /// Original RouteInfo.equals includes type and MTU in addition to the key.
    pub fn equals(&self,other:&Self)->bool{self.same_key(other)&&self.route_type==other.route_type&&self.mtu==other.mtu}
    /// Original clone-with-interface used by LinkProperties, retaining all
    /// immutable member identities but constructing a new RouteInfo object.
    pub fn with_interface(&self,interface:Option<SharedUtf16>)->Result<Arc<Self>>{
        Self::from_fields(Some(self.destination.clone()),Some(self.gateway.clone()),interface,self.route_type,self.mtu)
    }
    /// Original isDefaultRoute requires prefix0 and RTN_UNICAST.
    pub fn is_default_route(&self)->bool{self.route_type==1&&self.destination.prefix_length()==0}
    /// Original RouteInfo.toString for its same actual destination/gateway/name.
    pub fn object_text(&self)->Result<Vec<u16>>{
        let mut text=self.destination.object_text()?;
        if self.route_type==7{text.extend(" unreachable".encode_utf16());}
        else if self.route_type==9{text.extend(" throw".encode_utf16());}
        else{
            text.extend(" -> ".encode_utf16());text.extend(self.gateway.host_address()?);
            if let Some(interface)=&self.interface{text.push(32);text.extend_from_slice(interface.as_slice());}
            if self.route_type!=1{text.extend(format!(" unknown type {}",self.route_type).encode_utf16());}
        }
        text.extend(format!(" mtu {}",self.mtu).encode_utf16());Ok(text)
    }
    /// Same original allocation exposed to the original Core List field.
    pub fn reference(self:&Arc<Self>)->Reference{unsafe { Reference::from_class_parts(Arc::into_raw(self.clone()).cast(),
        super::native_connectivity_route_info_retain,super::native_connectivity_route_info_release, native_application_abi::ReferenceClass::CONNECTIVITY_ROUTE_INFO) }}
    /// Declaring issuer is checked before borrowing this actual owner allocation.
    pub fn from_borrowed_reference(value:&Reference)->Option<Arc<Self>>{
        if !value.has_class(native_application_abi::ReferenceClass::CONNECTIVITY_ROUTE_INFO){return None;}
        unsafe{super::native_connectivity_route_info_retain(value.as_ptr());Some(Arc::from_raw(value.as_ptr().cast()))}
    }
    /// Same original object's Parcelable operations, never another payload copy.
    pub fn parcelable(self:&Arc<Self>)->Parcelable{unsafe{Parcelable::from_owned(ParcelableReference{
        object:Arc::into_raw(self.clone()).cast(),operations:&OPERATIONS})}}
    /// Original Parcelable body preserving each read/write field and its UTF-16.
    pub fn write(&self,output:&mut BorrowedParcel<'_>)->Result<()>{
        proxy::write_string16(output,Some(&"android.net.IpPrefix".to_utf16_vec()))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        self.destination.write_to_parcel(output).map_err(|status|
            native_binder_failure_sdk::status_to_callback_failure(status.into()))?;
        proxy::write_byte_array(output,Some(self.gateway.address()))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        proxy::write_string16(output,self.interface.as_ref().map(|value| value.as_slice()))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        native_binder_failure_sdk::write_int(output,self.route_type)?;
        native_binder_failure_sdk::write_int(output,self.mtu)
    }
}

// Existing language-interop symbol, used only by the legacy status-returning
// writer. Avoid converting an original nullable String through lossy UTF-8.
pub(super) fn write_string_status(output:&mut BorrowedParcel<'_>,value:Option<&[u16]>)
    ->std::result::Result<(),StatusCode>{
    extern "C"{fn native_framework_parcel_write_string16(parcel:*mut c_void,value:*const u16,length:usize)->i32;}
    let(value,len)=value.map_or((std::ptr::null(),0),|value|(value.as_ptr(),value.len()));
    binder::binder_impl::status_result(unsafe{native_framework_parcel_write_string16(output.as_native_mut().cast(),value,len)})
}
// API: M:android.os.Parcelable.Creator#createFromParcel(android.os.Parcel)
unsafe extern "C" fn clone_reference(value:*const c_void)->*const c_void{
    super::native_connectivity_route_info_retain(value);value
}
// API: M:android.os.Parcelable#writeToParcel(android.os.Parcel,int)
unsafe extern "C" fn write(value:*const c_void,output:*mut c_void,_flags:i32)->ParcelResult{
    let result=(||{
        let value=&*value.cast::<RouteInfo>();
        let mut output=BorrowedParcel::from_raw(output.cast()).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        value.write(&mut output)
    })();match result{Ok(())=>ParcelResult::success(),Err(original)=>ParcelResult{status:0,failure:original.into_owned_handle()}}
}
// API: M:android.os.Parcelable#describeContents()
unsafe extern "C" fn contents(_value:*const c_void)->i32{0}
// API: M:android.os.Parcelable#describeContents()
unsafe extern "C" fn class_name(_value:*const c_void)->Text{
    static NAME:&[u8]=b"android.net.RouteInfo";
    Text{data:NAME.as_ptr(),length:NAME.len()}
}
static OPERATIONS:ParcelableOps=ParcelableOps{clone_reference,release:super::native_connectivity_route_info_release,
    write,describe_contents:contents,class_name};
