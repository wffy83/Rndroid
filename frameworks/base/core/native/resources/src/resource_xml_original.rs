// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original named XmlBlock.Parser attribute getters on its same cursor/StringBlock.
#[cfg(native_framework_libcore)]
use crate::native_spannable;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::Cursor;
use native_framework_resources::PackageResourcesError;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
extern "C"{
    fn native_compiled_xml_attribute_index(parser:*const c_void,namespace:*const u16,namespace_length:usize,
        name:*const u16,name_length:usize)->i32;
    fn native_compiled_xml_attribute_string_value(parser:*const c_void,index:i32)->i32;
    fn native_compiled_xml_attribute_data_type(parser:*const c_void,index:i32)->i32;
    fn native_compiled_xml_attribute_data(parser:*const c_void,index:i32)->i32;
}
unsafe fn read<T>(handle:*const c_void,body:impl FnOnce(*mut c_void)->T)->Result<T,CallbackFailure>{
    if handle.is_null(){return Err(native_throwable_sdk::null_pointer_failure());}
    let cursor=&*(*handle.cast::<Cursor>()).0.get();
    let parser=cursor.parser.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    // No cursor borrow or mutable source loan survives a StringBlock callback.
    parser.with_native_parser_read(|parser|Ok(body(parser))).map_err(|error|match error{
        PackageResourcesError::Original{failure,..}=>failure,error=>CallbackFailure::new(error),
    })
}
unsafe fn index(handle:*const c_void,namespace:*const u16,namespace_length:usize,name:*const u16,name_length:usize)
    ->Result<i32,CallbackFailure>{
    if name.is_null(){return Err(native_throwable_sdk::null_pointer_failure());}
    read(handle,|parser|native_compiled_xml_attribute_index(parser,namespace,namespace_length,name,name_length))
}
unsafe fn scalar(handle:*const c_void,body:impl FnOnce(*mut c_void)->i32)->Result<i32,CallbackFailure>{
    // Unlike nativeGetAttributeIndex's message-less NPE, every scalar JNI
    // accessor returns ERROR_NULL_DOCUMENT and the Java getter supplies this text.
    if handle.is_null() || (*(*handle.cast::<Cursor>()).0.get()).parser.is_none(){
        return Err(native_throwable_sdk::null_pointer_message(Some(&"Null document".to_utf16_vec())));
    }
    let value=read(handle,body)?;
    if value==i32::MIN+8{return Err(native_throwable_sdk::null_pointer_message(Some(
        &"Null document".to_utf16_vec())));}
    Ok(value)
}
fn units(text:native_spannable::TextLease)->Result<std::sync::Arc<Vec<u16>>,CallbackFailure>{
    text.text().string_value()
}
pub(super) unsafe fn attribute_value(handle:*const c_void,index:i32)->Result<Option<std::sync::Arc<Vec<u16>>>,CallbackFailure>{
    let string=scalar(handle,|parser|native_compiled_xml_attribute_string_value(parser,index))?;
    if string>=0{
        let text=super::pooled_text(handle,string as u32)?.ok_or_else(||
            native_throwable_sdk::illegal_state_message(Some(
                &"Retrieving a string from the StringPool of an XmlBlock should never fail".to_utf16_vec())))?;
        return units(text).map(Some);
    }
    let kind=scalar(handle,|parser|native_compiled_xml_attribute_data_type(parser,index))?;
    if kind==0{return Err(native_throwable_sdk::index_out_of_bounds_message(Some(
        &index.to_string().to_utf16_vec())));}
    let value=scalar(handle,|parser|native_compiled_xml_attribute_data(parser,index))?;
    super::super::resource_theme::coerced_text(kind as u32,value as u32)?.map(units).transpose()
}
/// Original getAttributeValue(namespace,name): index first, then original StringBlock
/// sequence/toString or TypedValue coercion, never a lossy attributes() snapshot.
/// # Safety
/// Handle is the retained same serialized parser; spans/callback/context stay
/// live synchronously. Null namespace differs from a present empty namespace.
// API: M:org.xmlpull.v1.XmlPullParser#getAttributeValue(String,String)
#[no_mangle]
pub unsafe extern "C" fn native_resources_xml_attribute_value_original(handle:*const c_void,
    namespace:*const u16,namespace_length:usize,name:*const u16,name_length:usize,context:*mut c_void,
    receive:unsafe extern "C" fn(*mut c_void,bool,*const u16,usize)->*mut c_void)->*mut c_void{
    let result=(||{
        let index=index(handle,namespace,namespace_length,name,name_length)?;
        let value=if index<0{None}else{attribute_value(handle,index)?};
        let failure=receive(context,value.is_some(),value.as_ref().map_or(std::ptr::null(),|value|value.as_ptr()),
            value.as_ref().map_or(0,|value|value.len()));
        if failure.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(failure))}
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original getAttributeResourceValue: only TYPE_REFERENCE reads the data; a
/// missing name or another type returns this actual supplied default.
/// # Safety
/// Same retained serialized parser, synchronous spans and writable scalar output.
// API: M:android.util.AttributeSet#getAttributeResourceValue(String,String,int)
#[no_mangle]
pub unsafe extern "C" fn native_resources_xml_attribute_resource_value_original(handle:*const c_void,
    namespace:*const u16,namespace_length:usize,name:*const u16,name_length:usize,default_value:i32,
    output:*mut i32)->*mut c_void{
    let result=(||{
        let index=index(handle,namespace,namespace_length,name,name_length)?;
        let value=if index>=0&&scalar(handle,|parser|native_compiled_xml_attribute_data_type(parser,index))?==1{
            scalar(handle,|parser|native_compiled_xml_attribute_data(parser,index))?
        }else{default_value};
        output.write(value);Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
