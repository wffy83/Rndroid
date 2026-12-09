// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original immutable CaptivePortalData Parcelable payload; no portal engine.
#[cfg(target_os = "android")]
use crate::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::BorrowedParcel;
use native_application_abi::Reference;
use native_binder_death::proxy;
use native_bundle_object_abi::{ParcelableOps,ParcelableReference,ParcelResult,Text};
use native_bundle_object_client::Parcelable;
use native_core_oj::native_java_lang_string::value::SharedUtf16;
use native_handler_runtime::CallbackFailure;
use crate::native_uri::Uri;
use std::{ffi::c_void,sync::Arc};
type Result<T>=std::result::Result<T,CallbackFailure>;
/// Original fields read by the private Parcel constructor, in their declaring owner.
pub struct CaptivePortalData{
    refresh_time:i64,user_portal_url:Option<Uri>,venue_info_url:Option<Uri>,
    session_extendable:bool,byte_limit:i64,expiry_time:i64,captive:bool,
    venue_friendly_name:Option<SharedUtf16>,venue_info_source:i32,user_portal_source:i32,
}
fn read_uri(input:&BorrowedParcel<'_>)->Result<Option<Uri>>{
    match proxy::read_string16_original(input)?{
        None=>Ok(None),Some(name) if ["android.net.Uri$StringUri","android.net.Uri$HierarchicalUri","android.net.Uri$OpaqueUri"]
            .iter().any(|known|name.iter().copied().eq(known.encode_utf16()))=>
                Uri::read_from_parcel(input).map_err(native_binder_failure_sdk::status_to_callback_failure),
        Some(_)=>Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "CaptivePortalData readParcelable(null) URI declaring CREATOR is not paired"))),
    }
}
fn write_uri(output:&mut BorrowedParcel<'_>,uri:Option<&Uri>)->Result<()>{
    let Some(uri)=uri else{return proxy::write_string16(output,None).map_err(native_binder_failure_sdk::status_to_callback_failure);};
    let name=match uri.parcel_kind(){1=>"android.net.Uri$StringUri",3=>"android.net.Uri$HierarchicalUri",
        _=>return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "CaptivePortalData URI Parcelable writer kind is not paired")))};
    proxy::write_string16(output,Some(&name.to_utf16_vec()))
        .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
    uri.write_to_parcel(output).map_err(native_binder_failure_sdk::status_to_callback_failure)
}
impl CaptivePortalData{
    /// Original argument evaluation reads every field before the constructor
    /// assigns it. readString already returns String, whose toString is itself.
    pub fn create_from_parcel(input:&BorrowedParcel<'_>)->Result<Arc<Self>>{
        let refresh_time=proxy::read_long(input);let user_portal_url=read_uri(input)?;
        let venue_info_url=read_uri(input)?;let session_extendable=proxy::read_int(input)!=0;
        let byte_limit=proxy::read_long(input);let expiry_time=proxy::read_long(input);
        let captive=proxy::read_int(input)!=0;
        let venue_friendly_name=proxy::read_string16_original(input)?
            .map(|units|Arc::new(units));
        let venue_info_source=proxy::read_int(input);let user_portal_source=proxy::read_int(input);
        Ok(Arc::new(Self{refresh_time,user_portal_url,venue_info_url,session_extendable,byte_limit,expiry_time,
            captive,venue_friendly_name,venue_info_source,user_portal_source}))
    }
    /// Original full ten-field payload order; no fields are discarded based
    /// on this value's captive flag or the LP enclosing sensitive-field flag.
    pub fn write(&self,output:&mut BorrowedParcel<'_>)->Result<()>{
        native_binder_failure_sdk::write_long(output,self.refresh_time)?;
        write_uri(output,self.user_portal_url.as_ref())?;write_uri(output,self.venue_info_url.as_ref())?;
        native_binder_failure_sdk::write_int(output,i32::from(self.session_extendable))?;
        native_binder_failure_sdk::write_long(output,self.byte_limit)?;
        native_binder_failure_sdk::write_long(output,self.expiry_time)?;
        native_binder_failure_sdk::write_int(output,i32::from(self.captive))?;
        proxy::write_string16(output,self.venue_friendly_name.as_ref().map(|value| value.as_slice()))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        native_binder_failure_sdk::write_int(output,self.venue_info_source)?;
        native_binder_failure_sdk::write_int(output,self.user_portal_source)
    }
    /// Same original payload object and its real retain/release issuer.
    pub fn reference(self:&Arc<Self>)->Reference{unsafe { Reference::from_raw_parts(Arc::into_raw(self.clone()).cast(),retain,release) }}
    /// Original CaptivePortalData.toString of the same ten stored fields.
    pub fn object_text(&self)->Vec<u16>{
        let mut text=format!("CaptivePortalData {{refreshTime: {}, userPortalUrl: ",self.refresh_time).to_utf16_vec();
        text.extend(self.user_portal_url.as_ref().map_or_else(||"null".to_utf16_vec(),Uri::spelling));
        text.extend(", venueInfoUrl: ".encode_utf16());
        text.extend(self.venue_info_url.as_ref().map_or_else(||"null".to_utf16_vec(),Uri::spelling));
        text.extend(format!(", isSessionExtendable: {}, byteLimit: {}, expiryTime: {}, captive: {}, venueFriendlyName: ",
            self.session_extendable,self.byte_limit,self.expiry_time,self.captive).encode_utf16());
        text.extend_from_slice(self.venue_friendly_name.as_ref().map_or(&[110,117,108,108],|value| value.as_slice()));
        text.extend(format!(", venueInfoUrlSource: {}, userPortalUrlSource: {}}}",self.venue_info_source,self.user_portal_source).encode_utf16());text
    }
    /// Same object's original Parcelable implementation, not a Parcel blob.
    pub fn parcelable(self:&Arc<Self>)->Parcelable{unsafe{Parcelable::from_owned(ParcelableReference{
        object:Arc::into_raw(self.clone()).cast(),operations:&OPERATIONS})}}
}
// API: M:android.os.Parcelable.Creator#createFromParcel(android.os.Parcel)
unsafe extern "C" fn retain(value:*const c_void){Arc::<CaptivePortalData>::increment_strong_count(value.cast());}
// API: M:android.os.Parcelable.Creator#createFromParcel(android.os.Parcel)
unsafe extern "C" fn clone_reference(value:*const c_void)->*const c_void{retain(value);value}
// API: M:android.os.Parcelable.Creator#createFromParcel(android.os.Parcel)
unsafe extern "C" fn release(value:*const c_void){drop(Arc::<CaptivePortalData>::from_raw(value.cast()));}
// API: M:android.os.Parcelable#writeToParcel(android.os.Parcel,int)
unsafe extern "C" fn write(value:*const c_void,output:*mut c_void,_flags:i32)->ParcelResult{
    let result=(||{
        let value=&*value.cast::<CaptivePortalData>();
        let mut output=BorrowedParcel::from_raw(output.cast()).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        value.write(&mut output)
    })();match result{Ok(())=>ParcelResult::success(),Err(original)=>ParcelResult{status:0,failure:original.into_owned_handle()}}
}
// API: M:android.os.Parcelable#describeContents()
unsafe extern "C" fn contents(_value:*const c_void)->i32{0}
// API: M:android.os.Parcelable#describeContents()
unsafe extern "C" fn class_name(_value:*const c_void)->Text{
    static NAME:&[u8]=b"android.net.CaptivePortalData";
    Text{data:NAME.as_ptr(),length:NAME.len()}
}
static OPERATIONS:ParcelableOps=ParcelableOps{clone_reference,release,write,describe_contents:contents,class_name};
