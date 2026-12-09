// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ProxyInfo Parcelable value used by LinkProperties. PAC execution,
//! validation and proxy service authority are not moved into this value owner.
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
use once_cell::sync::Lazy;
use std::{ffi::c_void,sync::Arc};
type Result<T>=std::result::Result<T,CallbackFailure>;
static LOCAL_HOST:Lazy<SharedUtf16>=Lazy::new(||Arc::new("localhost".to_utf16_vec()));
static LOCAL_EXCL_LIST:Lazy<SharedUtf16>=Lazy::new(||Arc::new(Vec::new()));
type StringArray=Arc<Vec<Option<SharedUtf16>>>;

/// Original immutable ProxyInfo fields, including the actual nullable String[]
/// and canonical Uri.EMPTY, rather than an absent-URL sentinel or a raw blob.
pub struct ProxyInfo{
    host:Option<SharedUtf16>,port:i32,exclusion_list:Option<SharedUtf16>,
    parsed_exclusion_list:Option<StringArray>,pac_url:Uri,
}
fn read_string(input:&BorrowedParcel<'_>)->Result<Option<SharedUtf16>>{
    Ok(proxy::read_string16_original(input)?.map(|units|Arc::new(units)))
}
impl ProxyInfo{
    /// Original private (host,port,exclusion,parsedArray) constructor; fields
    /// are assigned directly and the parsed array is not regenerated/normalized.
    fn direct(host:Option<SharedUtf16>,port:i32,exclusion_list:Option<SharedUtf16>,
        parsed_exclusion_list:Option<StringArray>)->Arc<Self>{
        Arc::new(Self{host,port,exclusion_list,parsed_exclusion_list,pac_url:Uri::empty()})
    }
    /// Original PAC constructor assigns LOCAL fields and parses the empty
    /// exclusion list before its explicit nullable-URI check.
    fn pac(pac_url:Option<Uri>,port:i32)->Result<Arc<Self>>{
        let host=Some(LOCAL_HOST.clone());let exclusion_list=Some(LOCAL_EXCL_LIST.clone());
        let mut parsed=Vec::new();parsed.try_reserve_exact(1).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        // String.split on the unchanged empty String yields the same String
        // in a new one-element array; it does not produce a zero-length array.
        parsed.push(Some(LOCAL_EXCL_LIST.clone()));let parsed_exclusion_list=Some(Arc::new(parsed));
        let pac_url=pac_url.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(Arc::new(Self{host,port,exclusion_list,parsed_exclusion_list,pac_url}))
    }
    /// Original CREATOR's readByte flags use the low signed byte, not a new
    /// nonzero-i32 boolean interpretation. PAC reads its port before null check.
    pub fn create_from_parcel(input:&BorrowedParcel<'_>)->Result<Arc<Self>>{
        if proxy::read_int(input) as i8 !=0{
            let uri=Uri::read_from_parcel(input).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            let port=proxy::read_int(input);return Self::pac(uri,port);
        }
        let(mut host,mut port)=(None,0);
        if proxy::read_int(input) as i8 !=0{host=read_string(input)?;port=proxy::read_int(input);}
        let exclusion=read_string(input)?;
        let parsed=crate::native_parcel_owner::value::create_string16_array_original(input)?.map(|values|
            Arc::new(values.into_iter().map(|units|units.map(|units|Arc::new(units))).collect()));
        Ok(Self::direct(host,port,exclusion,parsed))
    }
    /// Original Parcelable branch/order, including Uri.EMPTY equality and the
    /// nullable direct host/array. The actual Uri owner performs URI equality.
    pub fn write(&self,output:&mut BorrowedParcel<'_>)->Result<()>{
        if !Uri::empty().equals(&self.pac_url){
            native_binder_failure_sdk::write_int(output,1)?;
            self.pac_url.write_to_parcel(output).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            return native_binder_failure_sdk::write_int(output,self.port);
        }
        native_binder_failure_sdk::write_int(output,0)?;
        if let Some(host)=&self.host{
            native_binder_failure_sdk::write_int(output,1)?;
            proxy::write_string16(output,Some(host.as_slice())).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            native_binder_failure_sdk::write_int(output,self.port)?;
        }else{native_binder_failure_sdk::write_int(output,0)?;}
        proxy::write_string16(output,self.exclusion_list.as_ref().map(|value| value.as_slice()))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        match &self.parsed_exclusion_list{
            None=>native_binder_failure_sdk::write_int(output,-1),
            Some(values)=>{
                native_binder_failure_sdk::write_int(output,values.len() as i32)?;
                for value in values.iter(){proxy::write_string16(output,value.as_ref().map(|value| value.as_slice()))
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)?;}
                Ok(())
            },
        }
    }
    /// Same nullable original host String; no proxy lookup or DNS resolution.
    pub fn host(&self)->Option<&SharedUtf16>{self.host.as_ref()}
    /// Original retained port field.
    pub fn port(&self)->i32{self.port}
    /// Same original PAC Uri field, including the shared EMPTY instance.
    pub fn pac_url(&self)->&Uri{&self.pac_url}
    /// Original ProxyInfo.toString on the same fields, preserving every UTF16 unit.
    pub fn object_text(&self)->Vec<u16>{
        let mut text=Vec::new();
        if !Uri::empty().equals(&self.pac_url){text.extend("PAC Script: ".encode_utf16());text.extend(self.pac_url.spelling());}
        if let Some(host)=&self.host{
            text.push(91);text.extend_from_slice(host.as_slice());text.extend(format!("] {}",self.port).encode_utf16());
            if let Some(exclusion)=&self.exclusion_list{text.extend(" xl=".encode_utf16());text.extend_from_slice(exclusion.as_slice());}
        }else{text.extend("[ProxyProperties.mHost == null]".encode_utf16());}text
    }
    /// The same immutable Android allocation, not a newly copied transport value.
    pub fn reference(self:&Arc<Self>)->Reference{unsafe { Reference::from_raw_parts(Arc::into_raw(self.clone()).cast(),retain,release) }}
    /// Same original object's actual Parcelable implementation.
    pub fn parcelable(self:&Arc<Self>)->Parcelable{unsafe{Parcelable::from_owned(ParcelableReference{
        object:Arc::into_raw(self.clone()).cast(),operations:&OPERATIONS})}}
}
// API: M:android.os.Parcelable.Creator#createFromParcel(android.os.Parcel)
unsafe extern "C" fn retain(value:*const c_void){Arc::<ProxyInfo>::increment_strong_count(value.cast());}
// API: M:android.os.Parcelable.Creator#createFromParcel(android.os.Parcel)
unsafe extern "C" fn clone_reference(value:*const c_void)->*const c_void{retain(value);value}
// API: M:android.os.Parcelable.Creator#createFromParcel(android.os.Parcel)
unsafe extern "C" fn release(value:*const c_void){drop(Arc::<ProxyInfo>::from_raw(value.cast()));}
// API: M:android.os.Parcelable#writeToParcel(android.os.Parcel,int)
unsafe extern "C" fn write(value:*const c_void,output:*mut c_void,_flags:i32)->ParcelResult{
    let result=(||{
        let value=&*value.cast::<ProxyInfo>();
        let mut output=BorrowedParcel::from_raw(output.cast()).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        value.write(&mut output)
    })();match result{Ok(())=>ParcelResult::success(),Err(original)=>ParcelResult{status:0,failure:original.into_owned_handle()}}
}
// API: M:android.os.Parcelable#describeContents()
unsafe extern "C" fn contents(_value:*const c_void)->i32{0}
// API: M:android.os.Parcelable#describeContents()
unsafe extern "C" fn class_name(_value:*const c_void)->Text{
    static NAME:&[u8]=b"android.net.ProxyInfo";
    Text{data:NAME.as_ptr(),length:NAME.len()}
}
static OPERATIONS:ParcelableOps=ParcelableOps{clone_reference,release,write,describe_contents:contents,class_name};
