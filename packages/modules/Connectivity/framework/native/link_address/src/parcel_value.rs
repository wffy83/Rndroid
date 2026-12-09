// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original LinkAddress CREATOR and the same immutable declaring object.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::LinkAddress;
use binder::binder_impl::BorrowedParcel;
use native_application_abi::Reference;
use native_binder_death::proxy;
use native_bundle_object_abi::{ParcelableOps,ParcelableReference,ParcelResult,Text};
use native_bundle_object_client::Parcelable;
use crate::{InetAddress,AddressFailure};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,sync::Arc};
type Result<T>=std::result::Result<T,CallbackFailure>;
fn illegal(message:&str)->CallbackFailure{
    native_throwable_sdk::illegal_argument_message(Some(&message.to_utf16_vec()))
}
impl LinkAddress{
    /// Original init validation, in the same order, followed by the six field assignments.
    pub fn from_fields(address:Option<Arc<InetAddress>>,prefix:i32,flags:i32,scope:i32,
        deprecation:i64,expiration:i64)->Result<Arc<Self>>{
        if address.as_ref().map_or(true,|address|address.is_multicast())||prefix<0
            ||(address.as_ref().map_or(false,|address|address.is_ipv4())&&prefix>32)||prefix>128{
            let mut message="Bad LinkAddress params ".to_utf16_vec();
            match address{Some(address)=>message.extend(address.object_text()?),None=>message.extend("null".encode_utf16())}
            message.extend(format!("/{prefix}").encode_utf16());
            return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));
        }
        if(deprecation==-1)!=(expiration==-1){return Err(illegal("Must not specify only one of deprecation time and expiration time"));}
        if deprecation != -1&&deprecation<0{return Err(illegal(&format!("invalid deprecation time {deprecation}")));}
        if expiration != -1&&expiration<0{return Err(illegal(&format!("invalid expiration time {expiration}")));}
        if deprecation != -1&&expiration != -1&&expiration<deprecation{
            return Err(illegal(&format!("expiration earlier than deprecation ({deprecation}, {expiration})")));
        }
        Ok(Arc::new(Self{address:address.expect("validated original nonnull address"),prefix,flags,scope,deprecation,expiration}))
    }
    /// Original CREATOR catches only getByAddress's real UnknownHostException,
    /// then reads all remaining fields before the original constructor validates null.
    pub fn create_from_parcel(input:&BorrowedParcel<'_>)->Result<Arc<Self>>{
        let bytes=proxy::create_byte_array(input)?;
        let address=match InetAddress::get_by_address(bytes.as_deref()){
            Ok(address)=>Some(address),Err(AddressFailure::UnknownHost(_))=>None,
            Err(AddressFailure::Original(original))=>return Err(original),
        };
        let prefix=proxy::read_int(input);let flags=proxy::read_int(input);let scope=proxy::read_int(input);
        let deprecation=proxy::read_long(input);let expiration=proxy::read_long(input);
        Self::from_fields(address,prefix,flags,scope,deprecation,expiration)
    }
    /// The same actual Core InetAddress field, not an address-family flag copy.
    pub fn address(&self)->&Arc<InetAddress>{&self.address}
    /// Original LinkAddress.toString, using the same address owner's formatter.
    pub fn object_text(&self)->Result<Vec<u16>>{
        let mut text=self.address.host_address()?;text.extend(format!("/{}",self.prefix).encode_utf16());Ok(text)
    }
    /// Original isSameAddressAs ignores only flags, scope and lifetime metadata.
    pub fn same_address(&self,other:&Self)->bool{self.address.equals(&other.address)&&self.prefix==other.prefix}
    /// Original equals compares all six immutable fields.
    pub fn equals(&self,other:&Self)->bool{self.same_address(other)&&self.flags==other.flags&&self.scope==other.scope
        &&self.deprecation==other.deprecation&&self.expiration==other.expiration}
    /// Original derived getFlags; it never mutates the stored flags.
    pub fn flags(&self)->i32{
        let mut flags=self.flags;
        if self.deprecation != -1{
            if crate::native_system_clock_client::elapsed_realtime()>=self.deprecation{flags|=0x20;}else{flags&=!0x20;}
        }
        if self.expiration==i64::MAX{flags|=0x80;}else if self.expiration != -1{flags&=!0x80;}
        flags
    }
    /// Original global/preferred IPv6 test uses scope, ULA and time-adjusted flags.
    pub fn is_global_preferred(&self)->bool{
        self.scope==0&&!self.address.is_ipv6_ula()&&{
            let flags=self.flags();(flags&(0x08|0x20))==0&&((flags&0x40)==0||(flags&0x04)!=0)
        }
    }
    /// Same original immutable owner allocation used by a Core collection element.
    pub fn reference(self:&Arc<Self>)->Reference{unsafe { Reference::from_class_parts(Arc::into_raw(self.clone()).cast(),
        super::native_connectivity_link_address_retain,super::native_connectivity_link_address_release, native_application_abi::ReferenceClass::CONNECTIVITY_LINK_ADDRESS) }}
    /// Typed owner authorization before borrowing the same allocation.
    pub fn from_borrowed_reference(value:&Reference)->Option<Arc<Self>>{
        if !value.has_class(native_application_abi::ReferenceClass::CONNECTIVITY_LINK_ADDRESS){return None;}
        unsafe{super::native_connectivity_link_address_retain(value.as_ptr());Some(Arc::from_raw(value.as_ptr().cast()))}
    }
    /// Same object's actual Parcelable implementation; no second value or payload cache.
    pub fn parcelable(self:&Arc<Self>)->Parcelable{unsafe{Parcelable::from_owned(ParcelableReference{
        object:Arc::into_raw(self.clone()).cast(),operations:&OPERATIONS})}}
}
// API: M:android.os.Parcelable.Creator#createFromParcel(android.os.Parcel)
unsafe extern "C" fn clone_reference(value:*const c_void)->*const c_void{
    super::native_connectivity_link_address_retain(value);value
}
// API: M:android.os.Parcelable#writeToParcel(android.os.Parcel,int)
unsafe extern "C" fn write(value:*const c_void,output:*mut c_void,_flags:i32)->ParcelResult{
    let result=(||{
        let value=&*value.cast::<LinkAddress>();
        let mut output=BorrowedParcel::from_raw(output.cast()).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        proxy::write_byte_array(&mut output,Some(value.address.address()))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        native_binder_failure_sdk::write_int(&mut output,value.prefix)?;
        native_binder_failure_sdk::write_int(&mut output,value.flags)?;
        native_binder_failure_sdk::write_int(&mut output,value.scope)?;
        native_binder_failure_sdk::write_long(&mut output,value.deprecation)?;
        native_binder_failure_sdk::write_long(&mut output,value.expiration)
    })();match result{Ok(())=>ParcelResult::success(),Err(original)=>ParcelResult{status:0,failure:original.into_owned_handle()}}
}
// API: M:java.lang.Object#getClass()
unsafe extern "C" fn class_name(_: *const c_void)->Text{
    const NAME:&[u8]=b"android.net.LinkAddress";Text{data:NAME.as_ptr(),length:NAME.len()}
}
// API: M:android.os.Parcelable#describeContents()
unsafe extern "C" fn describe_contents(_: *const c_void)->i32{0}
static OPERATIONS:ParcelableOps=ParcelableOps{clone_reference,release:super::native_connectivity_link_address_release,
    class_name,write,describe_contents};
