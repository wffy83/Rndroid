/* Copyright (C) 1996-2006, International Business Machines Corporation and others.
 * All Rights Reserved. See original CharsetDecoderICU.java and ICU license. */
//! Original CharsetDecoderICU array-backed REPORT path; separate converter from its encoder.
#![allow(missing_docs)]
use std::ffi::{c_char,c_void};
pub use native_icu_charset_decoder_abi::CoderResult;
#[cfg(native_icu_charset_decoder_core)]
pub use native_icu_charset_encoder_abi::IcuFailure;
extern "C" {
    fn native_charset_converter_open(name:*const c_char,error:*mut i32)->*mut c_void;
    fn native_charset_converter_close(owner:*mut c_void);
    fn native_charset_converter_configure_decode_report(owner:*mut c_void,report:bool)->i32;
    fn native_charset_converter_decode(owner:*mut c_void,input:*const u8,length:i32,
        output:*mut u16,capacity:i32,data:*mut i32,flush:bool)->i32;
    fn native_charset_converter_reset_decode(owner:*mut c_void);
    fn native_charset_converter_average_byte_chars(owner:*mut c_void)->f32;
    #[cfg(native_icu_charset_decoder_core)]
    fn native_charset_converter_encoder_open(name:*const c_char, error:*mut IcuFailure)->*mut c_void;
    #[cfg(native_icu_charset_decoder_core)]
    fn native_charset_converter_configure_decode(owner:*mut c_void, malformed_report:bool,
        unmappable_report:bool, replacement:*const u16, length:usize, failure:*mut IcuFailure);
    #[cfg(native_icu_charset_decoder_core)]
    fn native_charset_converter_decode_failure(status:i32, failure:*mut IcuFailure);
}
struct Decoder { converter:*mut c_void, invalid_count:i32, average:f32 }
impl Drop for Decoder { fn drop(&mut self) {unsafe{native_charset_converter_close(self.converter);}} }
/// Original newInstance open + default REPORT callback, with its actual ICU declaration.
/// # Safety
/// name is the selected canonical NUL-terminated charset name.
#[cfg(native_icu_charset_decoder_core)]
pub unsafe fn create_typed(name:*const c_char)->Result<*mut c_void,IcuFailure> {
    let mut error=IcuFailure::success();
    let converter=native_charset_converter_encoder_open(name,&mut error);
    if converter.is_null(){return Err(error);}
    let average=native_charset_converter_average_byte_chars(converter);
    let owner=Box::new(Decoder{converter,invalid_count:0,average});
    native_charset_converter_configure_decode(converter,true,true,&0xfffd,1,&mut error);
    if error.kind!=0{return Err(error);}
    Ok(Box::into_raw(owner).cast())
}
/// Original setCallbackDecode on the same converter/context; no second decoder or cache.
/// # Safety
/// owner is exclusively borrowed and replacement has already passed CharsetDecoder validation.
#[cfg(native_icu_charset_decoder_core)]
pub unsafe fn configure(owner:*mut c_void, malformed_report:bool, unmappable_report:bool,
    replacement:&[u16])->Result<(),IcuFailure> {
    let owner=&mut *owner.cast::<Decoder>();
    let mut error=IcuFailure::success();
    native_charset_converter_configure_decode(owner.converter,malformed_report,unmappable_report,
        replacement.as_ptr(),replacement.len(),&mut error);
    if error.kind==0{Ok(())}else{Err(error)}
}
/// Same maybeThrowIcuException declaration for the original decodeLoop's thrown completion.
#[cfg(native_icu_charset_decoder_core)]
pub fn decode_failure(status:i32)->IcuFailure {
    let mut error=IcuFailure::success();
    unsafe{native_charset_converter_decode_failure(status,&mut error);}
    error
}
/// # Safety
/// Name is an ICU canonical name, error is writable; result transfers one decoder.
/// report selects the original REPORT or InputStreamReader REPLACE callbacks.
#[cfg_attr(not(native_icu_charset_decoder_core),no_mangle)]
pub unsafe extern "C" fn native_icu_charset_decoder_create(name:*const c_char,report:bool,error:*mut i32)->*mut c_void {
    let converter=native_charset_converter_open(name,error);
    if converter.is_null(){return converter;}
    let average=native_charset_converter_average_byte_chars(converter);
    let owner=Box::new(Decoder{converter,invalid_count:0,average});
    *error=native_charset_converter_configure_decode_report(converter,report);
    if *error>0{return std::ptr::null_mut();} // owner drop closes failed construction
    Box::into_raw(owner).cast()
}
/// # Safety
/// Consumes a unique live decoder, with no operation in flight.
#[cfg_attr(not(native_icu_charset_decoder_core),no_mangle)]
pub unsafe extern "C" fn native_icu_charset_decoder_destroy(owner:*mut c_void){
    drop(Box::from_raw(owner.cast::<Decoder>()));
}
/// # Safety
/// Live decoder, exclusively borrowed.
#[cfg_attr(not(native_icu_charset_decoder_core),no_mangle)]
pub unsafe extern "C" fn native_icu_charset_decoder_average_chars(owner:*mut c_void)->f32 {
    (*owner.cast::<Decoder>()).average
}
/// # Safety
/// Exclusive decoder; valid disjoint array spans and absolute positions.
#[cfg_attr(not(native_icu_charset_decoder_core),no_mangle)]
pub unsafe extern "C" fn native_icu_charset_decoder_decode(owner:*mut c_void,input:*const u8,
    length:i32,position:i32,output:*mut u16,capacity:i32,offset:i32)->CoderResult {
    let owner=&mut *owner.cast::<Decoder>();
    let mut result=CoderResult{kind:0,detail:0,input:position,output:offset};
    if position==length{return result;}
    let mut data=[position,offset,owner.invalid_count];
    let error=native_charset_converter_decode(owner.converter,input,length,output,capacity,data.as_mut_ptr(),false);
    owner.invalid_count=data[2];
    // Original decodeLoop finally updates both positions even when conversion throws.
    result.input=position+data[0]; result.output=offset+data[1];
    match error {
        15=>result.kind=1,
        10=>{result.kind=3;result.detail=data[2];},
        12=>{result.kind=2;result.detail=data[2];},
        n if n>0=>{result.kind=4;result.detail=n;},
        _=>{},
    }
    result
}
/// # Safety
/// Exclusive decoder; output span and position valid. Flush always resets ICU in its finally.
#[cfg_attr(not(native_icu_charset_decoder_core),no_mangle)]
pub unsafe extern "C" fn native_icu_charset_decoder_flush(owner:*mut c_void,output:*mut u16,
    capacity:i32,offset:i32)->CoderResult {
    let owner=&mut *owner.cast::<Decoder>();
    let mut data=[0,offset,0]; let empty=[0u8;0];
    let error=native_charset_converter_decode(owner.converter,empty.as_ptr(),0,output,capacity,data.as_mut_ptr(),true);
    let mut result=CoderResult{kind:0,detail:0,input:0,output:offset+data[1]};
    native_charset_converter_reset_decode(owner.converter); owner.invalid_count=0;
    match error {
        15=>result.kind=1,
        11 if data[2]>0=>{result.kind=2;result.detail=data[2];},
        11=>{},
        n if n>0=>{result.kind=4;result.detail=n;},
        _=>{},
    }
    result
}
/// # Safety
/// Exclusive live decoder.
#[cfg_attr(not(native_icu_charset_decoder_core),no_mangle)]
pub unsafe extern "C" fn native_icu_charset_decoder_reset(owner:*mut c_void){
    let owner=&mut *owner.cast::<Decoder>();
    native_charset_converter_reset_decode(owner.converter);owner.invalid_count=0;
}
