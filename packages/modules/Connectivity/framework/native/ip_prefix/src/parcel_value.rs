// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Same IpPrefix owner and CREATOR; masking delegates to the original shared NetUtils.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::IpPrefix;
use binder::binder_impl::BorrowedParcel;
use native_application_abi::Reference;
use native_binder_death::proxy;
use native_bundle_object_abi::{ParcelableOps,ParcelableReference,ParcelResult,Text};
use native_bundle_object_client::Parcelable;
use crate::{InetAddress,AddressFailure};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,sync::Arc};
type Result<T>=std::result::Result<T,CallbackFailure>;
impl IpPrefix{
    /// Original byte[] constructor clones first, then validates length and masks.
    pub fn from_bytes_original(address:Option<&[u8]>,prefix_length:i32)->Result<Arc<Self>>{
        let bytes=address.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut address=Vec::new();address.try_reserve_exact(bytes.len())
            .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        address.extend_from_slice(bytes);
        if address.len()!=4&&address.len()!=16{
            return Err(native_throwable_sdk::illegal_argument_message(Some(&format!(
                "IpPrefix has {} bytes which is neither 4 nor 16",address.len()).to_utf16_vec())));
        }
        // InvalidPrefixLength is this same NetUtils producer's explicit RTE
        // branch/message, not a guessed category from an opaque CF or text.
        crate::native_net_utils::mask_raw_address(&mut address,prefix_length).map_err(|original|
            native_throwable_sdk::runtime_exception_message(Some(
                &original.to_string().to_utf16_vec())))?;
        Ok(Arc::new(Self{address,prefix_length}))
    }
    /// Original ordered byte[]/int CREATOR constructor invocation.
    pub fn create_from_parcel(input:&BorrowedParcel<'_>)->Result<Arc<Self>>{
        let bytes=proxy::create_byte_array(input)?;let prefix=proxy::read_int(input);
        Self::from_bytes_original(bytes.as_deref(),prefix)
    }
    /// Original getAddress builds its Core InetAddress from the retained masked bytes.
    pub fn address(&self)->Result<Arc<InetAddress>>{
        match InetAddress::get_by_address(Some(&self.address)) {
            Ok(address)=>Ok(address),
            Err(AddressFailure::UnknownHost(_caught))=>Err(native_throwable_sdk::illegal_argument_message(
                Some(&"Address is invalid".to_utf16_vec()))),
            Err(AddressFailure::Original(original))=>Err(original),
        }
    }
    /// Original immutable prefix length.
    pub fn prefix_length(&self)->i32{self.prefix_length}
    /// Original IpPrefix.equals compares raw masked bytes and prefix length.
    pub fn equals(&self,other:&Self)->bool{self.address==other.address&&self.prefix_length==other.prefix_length}
    /// Original numeric IpPrefix.toString from this same validated raw address.
    pub fn object_text(&self)->Result<Vec<u16>>{
        // This is IpPrefix.toString's independent fresh call and different
        // catch, not getAddress's IllegalArgumentException wrapper.
        let address=match InetAddress::get_by_address(Some(&self.address)) {
            Ok(address)=>address,
            Err(AddressFailure::UnknownHost(original))=>return Err(native_throwable_sdk::illegal_state_message_cause(
                Some(&"IpPrefix with invalid address! Shouldn't happen.".to_utf16_vec()),
                original.into_cause())),
            Err(AddressFailure::Original(original))=>return Err(original),
        };
        let mut text=address.host_address()?;text.extend(format!("/{}",self.prefix_length).encode_utf16());Ok(text)
    }
    /// Same original status-returning body used by its existing native writer.
    pub fn write_to_parcel(&self,output:&mut BorrowedParcel<'_>)->std::result::Result<(),binder::StatusCode>{
        output.write(&self.address)?;output.write(&self.prefix_length)
    }
    /// Retains the same original native owner reference issued by its constructor.
    /// # Safety
    /// value is null or a live raw IpPrefix handle from this exact declaring owner.
    pub unsafe fn retain_from_borrowed_native(value:*const c_void)->Option<Arc<Self>>{
        if value.is_null(){return None;}
        super::native_connectivity_ip_prefix_retain(value);Some(Arc::from_raw(value.cast()))
    }
    /// Canonical reference to the same original IpPrefix allocation.
    pub fn reference(self:&Arc<Self>)->Reference{unsafe { Reference::from_class_parts(Arc::into_raw(self.clone()).cast(),
        super::native_connectivity_ip_prefix_retain,super::native_connectivity_ip_prefix_release, native_application_abi::ReferenceClass::CONNECTIVITY_IP_PREFIX) }}
    /// Verifies the declaring issuer before retaining the same typed object.
    pub fn from_borrowed_reference(value:&Reference)->Option<Arc<Self>>{
        if !value.has_class(native_application_abi::ReferenceClass::CONNECTIVITY_IP_PREFIX){return None;}
        unsafe{Self::retain_from_borrowed_native(value.as_ptr())}
    }
    /// Same immutable object and actual Parcelable operations.
    pub fn parcelable(self:&Arc<Self>)->Parcelable{unsafe{Parcelable::from_owned(ParcelableReference{
        object:Arc::into_raw(self.clone()).cast(),operations:&OPERATIONS})}}
}
// API: M:android.os.Parcelable.Creator#createFromParcel(android.os.Parcel)
unsafe extern "C" fn clone_reference(value:*const c_void)->*const c_void{
    super::native_connectivity_ip_prefix_retain(value);value
}
// API: M:android.os.Parcelable#writeToParcel(android.os.Parcel,int)
unsafe extern "C" fn write(value:*const c_void,output:*mut c_void,_flags:i32)->ParcelResult{
    let result=(||{
        let value=&*value.cast::<IpPrefix>();
        let mut output=BorrowedParcel::from_raw(output.cast()).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        proxy::write_byte_array(&mut output,Some(&value.address))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        native_binder_failure_sdk::write_int(&mut output,value.prefix_length)
    })();match result{Ok(())=>ParcelResult::success(),Err(original)=>ParcelResult{status:0,failure:original.into_owned_handle()}}
}
// API: M:java.lang.Object#getClass()
unsafe extern "C" fn class_name(_: *const c_void)->Text{
    const NAME:&[u8]=b"android.net.IpPrefix";Text{data:NAME.as_ptr(),length:NAME.len()}
}
// API: M:android.os.Parcelable#describeContents()
unsafe extern "C" fn describe_contents(_: *const c_void)->i32{0}
static OPERATIONS:ParcelableOps=ParcelableOps{clone_reference,release:super::native_connectivity_ip_prefix_release,
    class_name,write,describe_contents};
