// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original mutable LinkProperties fields and its actually reached mutators.
#[cfg(target_os = "android")]
use crate::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::Reference;
use native_array_list_client::ResidentArrayList;
use crate::native_connectivity_link_address::LinkAddress;
use crate::native_connectivity_ip_prefix::IpPrefix;
use crate::native_connectivity_route_info::RouteInfo;
use crate::native_connectivity_proxy_info::ProxyInfo;
use crate::native_connectivity_captive_portal_data::CaptivePortalData;
use native_core_oj::{native_array_list::{ArrayList,Element},native_java_lang_string::value::SharedUtf16};
use native_handler_runtime::CallbackFailure;
use crate::{native_uri::Uri, InetAddress, StringObjectTable};
use std::sync::{Arc,Mutex,MutexGuard};
type Result<T>=std::result::Result<T,CallbackFailure>;
mod parcel_value;
mod object_text;

struct Fields{
    iface:Option<SharedUtf16>,use_private_dns:bool,private_dns_name:Option<SharedUtf16>,domains:Option<SharedUtf16>,
    routes:ResidentArrayList,dhcp:Option<Arc<InetAddress>>,http_proxy:Option<Arc<ProxyInfo>>,mtu:i32,
    tcp_buffer_sizes:Option<SharedUtf16>,nat64:Option<Arc<IpPrefix>>,wake_on_lan:bool,
    captive_portal_url:Option<Uri>,captive_portal_data:Option<Arc<CaptivePortalData>>,
}
/// Same original LinkProperties allocation. Lists remain original Core ArrayLists
/// and stacked links the original Core Hashtable, not Frame Vec/map substitutes.
pub struct LinkProperties{
    link_addresses:ResidentArrayList,dnses:ResidentArrayList,pcscfs:ResidentArrayList,validated_dnses:ResidentArrayList,
    fields:Mutex<Fields>,stacked_links:Arc<StringObjectTable>,pub(super) parcel_sensitive_fields:bool,
}
fn core(list:&ResidentArrayList)->Result<Arc<ArrayList>>{unsafe{
    native_core_oj::native_array_list::acquire_resident_reference(list.as_reference())
}}
fn element(reference:Reference,identity:usize)->Arc<Element>{unsafe{
    Element::new_with_original_identity(reference,identity as u64)
}}
fn invalid_member()->CallbackFailure{CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
    "LinkProperties Core list contains an unpaired original declaring value"))}
fn units(value:Option<&SharedUtf16>)->Option<&[u16]>{value.map(|value| value.as_slice())}
impl LinkProperties{
    /// Original field initializer order, including all five ArrayLists and
    /// Hashtable before the no-arg constructor sets parcelSensitiveFields=false.
    pub fn new()->Result<Arc<Self>>{
        let link_addresses=ResidentArrayList::new()?;let dnses=ResidentArrayList::new()?;
        let pcscfs=ResidentArrayList::new()?;let validated_dnses=ResidentArrayList::new()?;
        let routes=ResidentArrayList::new()?;let stacked_links=StringObjectTable::new()?;
        Ok(Arc::new(Self{link_addresses,dnses,pcscfs,validated_dnses,stacked_links,
            fields:Mutex::new(Fields{iface:None,use_private_dns:false,private_dns_name:None,domains:None,
                routes,dhcp:None,http_proxy:None,mtu:0,tcp_buffer_sizes:None,nat64:None,wake_on_lan:false,
                captive_portal_url:None,captive_portal_data:None}),parcel_sensitive_fields:false}))
    }
    fn fields(&self)->MutexGuard<'_,Fields>{self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)}
    /// Same nullable original interface String allocation.
    pub fn interface_name(&self)->Option<SharedUtf16>{self.fields().iface.clone()}
    /// Original partial commit: publish interface before allocating a new route
    /// list; use the original iterator and commit the replacement list last.
    pub fn set_interface_name(&self,iface:Option<SharedUtf16>)->Result<()>{
        let retired=std::mem::replace(&mut self.fields().iface,iface);drop(retired);
        let routes=self.fields().routes.clone();let new_routes=ResidentArrayList::new_with_capacity(routes.size()?)?;
        let iterator=routes.iterator()?;
        while iterator.has_next()?{
            let loan=unsafe{iterator.next_resident()?}.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let route=RouteInfo::from_borrowed_reference(loan.as_reference()).ok_or_else(invalid_member)?;
            let route=route.with_interface(self.interface_name())?;
            core(&new_routes)?.add(Some(element(route.reference(),Arc::as_ptr(&route) as usize)))?;
        }
        let retired=std::mem::replace(&mut self.fields().routes,new_routes);drop(retired);Ok(())
    }
    /// Original findLinkAddressIndex live size/get loop followed by add, equals
    /// or set. Old references retire outside Core and declaring storage locks.
    pub fn add_link_address(&self,address:Option<Arc<LinkAddress>>)->Result<bool>{
        let Some(address)=address else{return Ok(false);};let list=core(&self.link_addresses)?;
        let mut index=0;let mut found=None;
        while index<list.size(){
            let old=list.get(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let old=LinkAddress::from_borrowed_reference(old.as_reference()).ok_or_else(invalid_member)?;
            if old.same_address(&address){found=Some(index);break;}index+=1;
        }
        let new=||Some(element(address.reference(),Arc::as_ptr(&address) as usize));
        match found{
            None=>{list.add(new())?;Ok(true)},Some(index)=>{
                let old=list.get(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let old=LinkAddress::from_borrowed_reference(old.as_reference()).ok_or_else(invalid_member)?;
                if old.equals(&address){Ok(false)}else{let retired=list.set(index,new())?;drop(retired);Ok(true)}
            },
        }
    }
    fn add_address(list:&ResidentArrayList,address:Option<Arc<InetAddress>>)->Result<bool>{
        let Some(address)=address else{return Ok(false);};let list=core(list)?;
        // Core executes its original captured backing/size search; the Frame
        // callback is only the actual incoming InetAddress.equals invocation.
        let found=list.index_of(&mut |candidate|{match candidate{
            None=>Ok(false),Some(candidate)=>{
                let old=InetAddress::from_borrowed_reference(candidate.as_reference()).ok_or_else(invalid_member)?;
                Ok(address.equals(&old))
            },
        }})?;
        if found>=0{return Ok(false);}
        list.add(Some(element(address.reference(),Arc::as_ptr(&address) as usize)))?;Ok(true)
    }
    /// Original DNS list contains/add, including null skip and value equality.
    pub fn add_dns_server(&self,address:Option<Arc<InetAddress>>)->Result<bool>{Self::add_address(&self.dnses,address)}
    /// Original validated-private-DNS list contains/add on the same Core owner.
    pub fn add_validated_dns_server(&self,address:Option<Arc<InetAddress>>)->Result<bool>{Self::add_address(&self.validated_dnses,address)}
    /// Original PCSCF list contains/add on the same Core owner.
    pub fn add_pcscf_server(&self,address:Option<Arc<InetAddress>>)->Result<bool>{Self::add_address(&self.pcscfs,address)}
    /// Original nullable route dereference, interface check, new routeWithInterface,
    /// live RouteKey loop and same-slot replacement. No route-table management.
    pub fn add_route(&self,route:Option<Arc<RouteInfo>>)->Result<bool>{
        let route=route.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if let Some(iface)=route.interface(){
            let own=self.interface_name();if units(Some(iface))!=units(own.as_ref()){
                let mut text="Route added with non-matching interface: ".to_utf16_vec();
                text.extend_from_slice(iface.as_slice());text.extend(" vs. ".encode_utf16());
                match own{Some(own)=>text.extend_from_slice(own.as_slice()),None=>text.extend("null".encode_utf16())}
                return Err(native_throwable_sdk::illegal_argument_message(Some(&text)));
            }
        }
        let route=route.with_interface(self.interface_name())?;
        let mut index=0;let mut found=None;
        loop{
            let routes=self.fields().routes.clone();
            if index>=routes.size()?{break;}
            let routes=self.fields().routes.clone();
            let old=unsafe{routes.get_resident(index)?}.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let old=RouteInfo::from_borrowed_reference(old.as_reference()).ok_or_else(invalid_member)?;
            if old.same_key(&route){found=Some(index);break;}index+=1;
        }
        let routes=self.fields().routes.clone();let list=core(&routes)?;
        let new=||Some(element(route.reference(),Arc::as_ptr(&route) as usize));
        match found{
            None=>{list.add(new())?;Ok(true)},Some(index)=>{
                let old=list.get(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let old=RouteInfo::from_borrowed_reference(old.as_reference()).ok_or_else(invalid_member)?;
                if old.equals(&route){Ok(false)}else{let retired=list.set(index,new())?;drop(retired);Ok(true)}
            },
        }
    }
    /// Same original Hashtable.put key/value. Null link still dereferences,
    /// null interface skips put, replacement is not an add-only snapshot.
    pub fn add_stacked_link(&self,link:Option<Arc<Self>>)->Result<bool>{
        let link=link.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if link.interface_name().is_none(){return Ok(false);}
        let name=link.interface_name().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let retired=unsafe{self.stacked_links.put_resident(name,link.reference())?};drop(retired);Ok(true)
    }
    /// Same original Android allocation, issued by the existing owner retain/release.
    pub fn reference(self:&Arc<Self>)->Reference{unsafe { Reference::from_class_parts(Arc::into_raw(self.clone()).cast(),
        super::native_connectivity_link_properties_retain,super::native_connectivity_link_properties_release, native_application_abi::ReferenceClass::CONNECTIVITY_LINK_PROPERTIES) }}
}
