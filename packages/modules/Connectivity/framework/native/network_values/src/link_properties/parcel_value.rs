// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original LinkProperties CREATOR and canonical Parcelable allocation.
#[cfg(target_os = "android")]
use crate::native_log_wtf;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy;
use native_bundle_object_abi::{ParcelableOps,ParcelableReference,ParcelResult,Text};
use native_bundle_object_client::Parcelable;
use crate::AddressFailure;
use std::ffi::c_void;

fn unpaired(message:&'static str)->CallbackFailure{
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,message))
}
fn string(input:&BorrowedParcel<'_>)->Result<Option<SharedUtf16>>{
    Ok(proxy::read_string16_original(input)?.map(|units|Arc::new(units)))
}
fn declared<T>(input:&BorrowedParcel<'_>,name:&str,
    create:fn(&BorrowedParcel<'_>)->Result<T>)->Result<Option<T>>{
    match proxy::read_string16_original(input)?{
        None=>Ok(None),Some(actual) if actual.iter().copied().eq(name.encode_utf16())=>create(input).map(Some),
        Some(_)=>Err(unpaired("LinkProperties readParcelable(null) CREATOR for this declaring class is not paired")),
    }
}
fn uri(input:&BorrowedParcel<'_>)->Result<Option<Uri>>{
    match proxy::read_string16_original(input)?{
        None=>Ok(None),Some(name) if ["android.net.Uri$StringUri","android.net.Uri$HierarchicalUri","android.net.Uri$OpaqueUri"]
            .iter().any(|known|name.iter().copied().eq(known.encode_utf16()))=>
                Uri::read_from_parcel(input).map_err(native_binder_failure_sdk::status_to_callback_failure),
        Some(_)=>Err(unpaired("LinkProperties URI declaring CREATOR is not paired")),
    }
}
fn read_address(input:&BorrowedParcel<'_>)->std::result::Result<Option<Arc<InetAddress>>,AddressFailure>{
    let bytes=proxy::create_byte_array(input).map_err(AddressFailure::Original)?;
    let Some(bytes)=bytes else{return Ok(None);};
    if bytes.len()==16{
        let has_scope=proxy::read_int(input)!=0;let scope=if has_scope{proxy::read_int(input)}else{0};
        InetAddress::ipv6_by_address(Some(&bytes),scope).map(Some)
    }else{InetAddress::get_by_address(Some(&bytes)).map(Some)}
}
fn read_address_catching_unknown(input:&BorrowedParcel<'_>)->Result<Option<Arc<InetAddress>>>{
    match read_address(input){Ok(address)=>Ok(address),Err(AddressFailure::UnknownHost(_))=>Ok(None),
        Err(AddressFailure::Original(original))=>Err(original)}
}

impl LinkProperties{
    /// Original complete ordered CREATOR for the actual declared LP producers.
    /// Null, allocation failures and actual UnknownHost catches stay at each
    /// original read/add position, not behind a payload preflight or opaque blob.
    pub fn create_from_parcel(input:&BorrowedParcel<'_>)->Result<Arc<Self>>{
        let value=Self::new()?;
        if let Some(iface)=string(input)?{value.set_interface_name(Some(iface))?;}
        let count=proxy::read_int(input);
        for _ in 0..count{value.add_link_address(declared(input,"android.net.LinkAddress",LinkAddress::create_from_parcel)?)?;}
        let count=proxy::read_int(input);
        for _ in 0..count{value.add_dns_server(read_address_catching_unknown(input)?)?;}
        let count=proxy::read_int(input);
        for _ in 0..count{value.add_validated_dns_server(read_address_catching_unknown(input)?)?;}
        value.fields().use_private_dns=proxy::read_int(input)!=0;
        let name=string(input)?;value.fields().private_dns_name=name;
        let count=proxy::read_int(input);
        for _ in 0..count{value.add_pcscf_server(read_address_catching_unknown(input)?)?;}
        let domains=string(input)?;value.fields().domains=domains;
        let bytes=proxy::create_byte_array(input)?;
        match InetAddress::get_by_address(bytes.as_deref()){
            Ok(address)=>{
                if !address.is_ipv4(){return Err(native_throwable_sdk::class_cast_message(Some(
                    &"java.net.Inet6Address cannot be cast to java.net.Inet4Address".to_utf16_vec())));}
                value.fields().dhcp=Some(address);
            },
            Err(AddressFailure::UnknownHost(_))=>{},Err(AddressFailure::Original(original))=>return Err(original),
        }
        value.fields().mtu=proxy::read_int(input);
        let tcp=string(input)?;value.fields().tcp_buffer_sizes=tcp;
        let count=proxy::read_int(input);
        for _ in 0..count{value.add_route(declared(input,"android.net.RouteInfo",RouteInfo::create_from_parcel)?)?;}
        if proxy::read_int(input) as i8==1{
            let proxy=declared(input,"android.net.ProxyInfo",ProxyInfo::create_from_parcel)?;value.fields().http_proxy=proxy;
        }
        let nat64=declared(input,"android.net.IpPrefix",IpPrefix::create_from_parcel)?;
        if let Some(prefix)=&nat64{if prefix.prefix_length()!=96{
            let mut text="Only 96-bit prefixes are supported: ".to_utf16_vec();
            text.extend(prefix.object_text()?);return Err(native_throwable_sdk::illegal_argument_message(Some(&text)));
        }}
        value.fields().nat64=nat64;
        // Original readList fills the separate Core ArrayList before the
        // enhanced-for loop casts entries/adds any child to mStackedLinks.
        let stacked=ResidentArrayList::new()?;let count=proxy::read_int(input);
        for _ in 0..count{
            let child=read_stacked_value(input)?;
            core(&stacked)?.add(child.as_ref().map(|child|element(child.reference(),Arc::as_ptr(child) as usize)))?;
        }
        let iterator=stacked.iterator()?;
        while iterator.has_next()?{
            let child=unsafe{iterator.next_resident()?}.map(|loan|
                Self::from_borrowed_reference(loan.as_reference()).ok_or_else(invalid_member)).transpose()?;
            value.add_stacked_link(child)?;
        }
        value.fields().wake_on_lan=proxy::read_int(input)!=0;
        let captive_uri=uri(input)?;value.fields().captive_portal_url=captive_uri;
        let captive=declared(input,"android.net.CaptivePortalData",CaptivePortalData::create_from_parcel)?;
        value.fields().captive_portal_data=captive;
        Ok(value)
    }
    /// Declaring issuer check before retaining the same original LP allocation.
    pub fn from_borrowed_reference(value:&Reference)->Option<Arc<Self>>{
        if !value.has_class(native_application_abi::ReferenceClass::CONNECTIVITY_LINK_PROPERTIES){return None;}
        unsafe{super::super::native_connectivity_link_properties_retain(value.as_ptr());Some(Arc::from_raw(value.as_ptr().cast()))}
    }
    /// Actual same-owner Parcelable lookup; names alone never authorize a cast.
    pub fn from_parcelable(value:&Parcelable)->Option<Arc<Self>>{
        let value=value.as_borrowed();
        if value.object.is_null()||!std::ptr::eq(value.operations,&OPERATIONS){return None;}
        unsafe{super::super::native_connectivity_link_properties_retain(value.object);Some(Arc::from_raw(value.object.cast()))}
    }
    /// Same actual allocation and original Parcelable operations.
    pub fn parcelable(self:&Arc<Self>)->Parcelable{unsafe{Parcelable::from_owned(ParcelableReference{
        object:Arc::into_raw(self.clone()).cast(),operations:&OPERATIONS})}}
    /// Original complete Parcelable field order, retaining the actual Core
    /// iterator/snapshot semantics rather than flattening lists into Frame Vecs.
    pub fn write(&self,output:&mut BorrowedParcel<'_>,flags:i32)->Result<()>{
        let iface=self.interface_name();write_string(output,iface.as_ref())?;
        native_binder_failure_sdk::write_int(output,self.link_addresses.size()?)?;
        let iterator=self.link_addresses.iterator()?;
        while iterator.has_next()?{
            let loan=unsafe{iterator.next_resident()?};
            let address=loan.as_ref().map(|loan|LinkAddress::from_borrowed_reference(loan.as_reference())
                .ok_or_else(invalid_member)).transpose()?;
            let parcelable=address.as_ref().map(|address|address.parcelable());
            write_parcelable(output,parcelable.as_ref(),flags)?;
        }
        write_addresses(output,&self.dnses)?;write_addresses(output,&self.validated_dnses)?;
        let use_private=self.fields().use_private_dns;
        native_binder_failure_sdk::write_int(output,i32::from(use_private))?;
        let name=self.fields().private_dns_name.clone();write_string(output,name.as_ref())?;
        write_addresses(output,&self.pcscfs)?;
        let domains=self.fields().domains.clone();write_string(output,domains.as_ref())?;
        let dhcp=self.fields().dhcp.clone();write_address(output,dhcp.as_deref())?;
        let mtu=self.fields().mtu;native_binder_failure_sdk::write_int(output,mtu)?;
        let tcp=self.fields().tcp_buffer_sizes.clone();write_string(output,tcp.as_ref())?;
        let routes=self.fields().routes.clone();native_binder_failure_sdk::write_int(output,routes.size()?)?;
        let routes=self.fields().routes.clone();let iterator=routes.iterator()?;
        while iterator.has_next()?{
            let loan=unsafe{iterator.next_resident()?};
            let route=loan.as_ref().map(|loan|RouteInfo::from_borrowed_reference(loan.as_reference())
                .ok_or_else(invalid_member)).transpose()?;
            let parcelable=route.as_ref().map(|route|route.parcelable());
            write_parcelable(output,parcelable.as_ref(),flags)?;
        }
        let has_proxy=self.fields().http_proxy.is_some();
        native_binder_failure_sdk::write_int(output,i32::from(has_proxy))?;
        if has_proxy{
            let proxy=self.fields().http_proxy.clone();let parcelable=proxy.as_ref().map(|proxy|proxy.parcelable());
            write_parcelable(output,parcelable.as_ref(),flags)?;
        }
        let nat64=self.fields().nat64.clone();let parcelable=nat64.as_ref().map(|prefix|prefix.parcelable());
        write_parcelable(output,parcelable.as_ref(),0)?;
        // Same original Hashtable.values().toArray order and the actual Core
        // ArrayList(Collection) constructor, not another persistent LP table.
        let values=self.stacked_links.values_array()?;
        let mut descriptors=Vec::new();descriptors.try_reserve_exact(values.len())
            .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        for original in &values{
            let child=Self::from_borrowed_reference(original).ok_or_else(invalid_member)?;
            descriptors.push(native_array_list_client::CollectionElement{object:original,
                identity:Arc::as_ptr(&child) as usize as u64});
        }
        let stacked=unsafe{ResidentArrayList::from_collection_array(&descriptors)?};
        let count=stacked.size()?;native_binder_failure_sdk::write_int(output,count)?;
        for index in 0..count{
            let loan=unsafe{stacked.get_resident(index)?};
            let child=loan.as_ref().map(|loan|Self::from_borrowed_reference(loan.as_reference()).ok_or_else(invalid_member)).transpose()?;
            crate::native_parcel_owner::value::write_typed_parcelable_value(output,child.as_ref(),
                "android.net.LinkProperties",|child,output|child.write(output,0))?;
        }
        let wake=self.fields().wake_on_lan;native_binder_failure_sdk::write_int(output,i32::from(wake))?;
        let url=if self.parcel_sensitive_fields{self.fields().captive_portal_url.clone()}else{None};
        write_uri(output,url.as_ref())?;
        let captive=if self.parcel_sensitive_fields{self.fields().captive_portal_data.clone()}else{None};
        let parcelable=captive.as_ref().map(|value|value.parcelable());write_parcelable(output,parcelable.as_ref(),0)
    }
}

fn write_string(output:&mut BorrowedParcel<'_>,value:Option<&SharedUtf16>)->Result<()>{
    proxy::write_string16(output,value.map(|value| value.as_slice())).map_err(native_binder_failure_sdk::status_to_callback_failure)
}
fn write_address(output:&mut BorrowedParcel<'_>,address:Option<&InetAddress>)->Result<()>{
    proxy::write_byte_array(output,address.map(InetAddress::address)).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
    if let Some(address)=address.filter(|address|!address.is_ipv4()){
        let scope=address.scope_id();native_binder_failure_sdk::write_int(output,i32::from(scope!=0))?;
        if scope!=0{native_binder_failure_sdk::write_int(output,scope)?;}
    }
    Ok(())
}
fn write_addresses(output:&mut BorrowedParcel<'_>,list:&ResidentArrayList)->Result<()>{
    native_binder_failure_sdk::write_int(output,list.size()?)?;let iterator=list.iterator()?;
    while iterator.has_next()?{
        let loan=unsafe{iterator.next_resident()?};
        let address=loan.as_ref().map(|loan|InetAddress::from_borrowed_reference(loan.as_reference()).ok_or_else(invalid_member)).transpose()?;
        write_address(output,address.as_deref())?;
    }
    Ok(())
}
fn write_parcelable(output:&mut BorrowedParcel<'_>,value:Option<&Parcelable>,flags:i32)->Result<()>{
    let Some(value)=value else{return proxy::write_string16(output,None).map_err(native_binder_failure_sdk::status_to_callback_failure);};
    let name=value.class_name().to_utf16_vec();
    proxy::write_string16(output,Some(&name)).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
    let result=value.write(output,flags);
    if !result.failure.is_null(){return Err(unsafe{CallbackFailure::from_owned_handle(result.failure)});}
    if result.status!=0{return Err(native_binder_failure_sdk::status_to_callback_failure(binder::Status::from(result.status)));}
    Ok(())
}
fn write_uri(output:&mut BorrowedParcel<'_>,uri:Option<&Uri>)->Result<()>{
    let Some(uri)=uri else{return proxy::write_string16(output,None).map_err(native_binder_failure_sdk::status_to_callback_failure);};
    let name=match uri.parcel_kind(){1=>"android.net.Uri$StringUri",3=>"android.net.Uri$HierarchicalUri",
        _=>return Err(unpaired("LinkProperties Uri Parcelable writer kind is not paired"))};
    proxy::write_string16(output,Some(&name.to_utf16_vec()))
        .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
    uri.write_to_parcel(output).map_err(native_binder_failure_sdk::status_to_callback_failure)
}

fn read_stacked_value(input:&BorrowedParcel<'_>)->Result<Option<Arc<LinkProperties>>>{
    let kind=proxy::read_int(input);
    if kind==-1{return Ok(None);}
    if kind!=4{return Err(unpaired("LinkProperties untyped stacked readList value kind is not paired"));}
    let length=proxy::read_int(input);let start=input.get_data_position();
    let value=declared(input,"android.net.LinkProperties",LinkProperties::create_from_parcel)?;
    if input.get_data_position().wrapping_sub(start)!=length{
        let actual=input.get_data_position().wrapping_sub(start);
        let mut message="Unparcelling of ".to_utf16_vec();
        match &value{Some(value)=>message.extend_from_slice(&value.object_text()?),None=>message.extend("null".encode_utf16())}
        message.extend(format!(" of type VAL_PARCELABLE  consumed {actual} bytes, but {length} expected.").encode_utf16());
        native_log_wtf::wtf_stack_units(native_log_wtf::SYSTEM,"Parcel",&message)
            .map_err(native_log_wtf::LogPrintFailure::into_callback_failure)?;
    }
    Ok(value)
}

// API: M:android.os.Parcelable.Creator#createFromParcel(android.os.Parcel)
unsafe extern "C" fn clone_reference(value:*const c_void)->*const c_void{
    super::super::native_connectivity_link_properties_retain(value);value
}
// API: M:android.os.Parcelable#writeToParcel(android.os.Parcel,int)
unsafe extern "C" fn write(value:*const c_void,output:*mut c_void,flags:i32)->ParcelResult{
    let result=(||{
        let value=&*value.cast::<LinkProperties>();
        let mut output=BorrowedParcel::from_raw(output.cast()).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        value.write(&mut output,flags)
    })();match result{Ok(())=>ParcelResult::success(),Err(original)=>ParcelResult{status:0,failure:original.into_owned_handle()}}
}
// API: M:android.os.Parcelable#describeContents()
unsafe extern "C" fn contents(_value:*const c_void)->i32{0}
// API: M:android.os.Parcelable#describeContents()
unsafe extern "C" fn class_name(_value:*const c_void)->Text{
    static NAME:&[u8]=b"android.net.LinkProperties";
    Text{data:NAME.as_ptr(),length:NAME.len()}
}
static OPERATIONS:ParcelableOps=ParcelableOps{clone_reference,release:super::super::native_connectivity_link_properties_release,
    write,describe_contents:contents,class_name};
