// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original immutable MacAddress mAddr allocation; no byte-array facade or cache.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,sync::Arc};
struct Fields{address:u64}
/// Same original immutable Framework value, retained by the WakeupEvent field.
#[derive(Clone)]
pub struct MacAddress(Arc<Fields>);
impl MacAddress{
    /// Original MacAddress.fromBytes delegates to shared MacAddressUtils before allocating.
    pub fn from_bytes(value:Option<&[u8]>)->Result<Self,CallbackFailure>{
        let address=crate::native_mac_address_utils::long_addr_from_byte_addr(value)?;
        Ok(Self(Arc::new(Fields{address:address&0xffff_ffff_ffff})))
    }
    /// Original broadcast equality, then multicast mask, otherwise unicast.
    pub fn address_type(&self)->i32{
        if self.0.address==0xffff_ffff_ffff{3}else if self.0.address&(1_u64<<40)!=0{2}else{1}
    }
    /// Original MacAddress.toString/stringAddrFromLongAddr: six unsigned
    /// two-digit lowercase hexadecimal octets, in original network byte order.
    pub fn object_text(&self)->Vec<u16>{
        let address=self.0.address;
        format!("{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
            (address>>40)&255,(address>>32)&255,(address>>24)&255,
            (address>>16)&255,(address>>8)&255,address&255).to_utf16_vec()
    }
    /// Retains this same allocation as an original nullable object field.
    pub fn reference(&self)->Reference{
        unsafe { Reference::from_class_parts(Arc::into_raw(self.0.clone()).cast(),retain,release, REFERENCE_CLASS.identity()) }
    }
    /// Reads only this actual owner's constructor-issued immutable fields.
    pub fn from_borrowed_reference(value:&Reference)->Option<Self>{
        if !value.has_class(REFERENCE_CLASS.identity()){return None;}
        unsafe{retain(value.as_ptr());Some(Self(Arc::from_raw(value.as_ptr().cast::<Fields>())))}
    }
}
// API: M:android.net.MacAddress#fromBytes(byte[])
unsafe extern "C" fn retain(data:*const c_void){Arc::increment_strong_count(data.cast::<Fields>());}
// API: M:android.net.MacAddress#fromBytes(byte[])
unsafe extern "C" fn release(data:*const c_void){drop(Arc::from_raw(data.cast::<Fields>()));}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
