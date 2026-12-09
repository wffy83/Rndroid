// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! java.text.Collator's actual GENERAL Locale factory/monitor and selected methods.
//! The ICU collator/data remain with the paired ICU owner, not in APP code.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::Reference;
use native_core_icu4j::native_icu_collator;
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use once_cell::sync::Lazy;
use std::{ffi::c_void,sync::{Arc,Mutex}};

static CLASS:Lazy<Monitor>=Lazy::new(Monitor::new);
struct Collator{monitor:Monitor,icu:Mutex<native_icu_collator::Collator>}
fn default_failure(mut error:native_locale_client::DefaultError)->CallbackFailure{
    if let Some(readout)=error.exception_readout(){if let Some(original)=error.take_original_failure(){
        return unsafe{CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure{
            error:native_thread_abi::Failure{payload:original.payload,destroy:original.destroy,describe:original.describe},
            thread_death:readout.operations.thread_death,print_stack:readout.operations.print_stack,readout})};
    }}
    CallbackFailure::new(error)
}
// API: M:java.text.Collator#getInstance()
unsafe extern "C" fn retain(data:*const c_void){Arc::increment_strong_count(data.cast::<Collator>());}
// API: M:java.text.Collator#getInstance()
unsafe extern "C" fn release(data:*const c_void){drop(Arc::from_raw(data.cast::<Collator>()));}
unsafe fn receiver(source:*const Reference)->Result<Arc<Collator>,CallbackFailure>{
    let source=source.as_ref().filter(|source|source.has_class(REFERENCE_CLASS.identity()))
        .ok_or_else(||CallbackFailure::new(InvalidReceiver))?;
    Arc::increment_strong_count(source.as_ptr().cast::<Collator>());Ok(Arc::from_raw(source.as_ptr().cast::<Collator>()))
}
fn completion(result:Result<(),CallbackFailure>)->*mut c_void{
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Same class monitor includes the real Locale.getDefault read. No DISPLAY,
/// FORMAT, current APP configuration or ICU4C process-global default replaces it.
/// # Safety
/// Original caller and writable uninitialized output storage.
// API: M:java.text.Collator#getInstance()
#[no_mangle]
pub unsafe extern "C" fn native_collator_sdk_get_instance(output:*mut Reference)->*mut c_void{
    completion((||{
        let _class=CLASS.enter();
        let locale=native_locale_client::LocaleValue::default_value().map_err(default_failure)?;
        let icu=native_icu_collator::Collator::get_instance(&locale)?;
        let owner=Arc::new(Collator{monitor:Monitor::new(),icu:Mutex::new(icu)});
        output.write(unsafe { Reference::from_class_parts(Arc::into_raw(owner).cast(),retain,release, REFERENCE_CLASS.identity()) });Ok(())
    })())
}
/// Original java.text strength mapping, followed by the same ICU object setter.
/// # Safety
/// Same real Collator getter-issued reference through return.
// API: M:java.text.Collator#setStrength(int)
#[no_mangle]
pub unsafe extern "C" fn native_collator_sdk_set_strength(source:*const Reference,value:i32)->*mut c_void{
    completion((||{
        let owner=receiver(source)?;let _monitor=owner.monitor.enter();
        let result=owner.icu.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .set_strength(if value==3{15}else{value});result
    })())
}
/// Original Java decomposition domain; FULL/invalid fail before entering ICU.
/// # Safety
/// Same real original Collator and serialized owning monitor.
// API: M:java.text.Collator#setDecomposition(int)
#[no_mangle]
pub unsafe extern "C" fn native_collator_sdk_set_decomposition(source:*const Reference,value:i32)->*mut c_void{
    completion((||{
        let owner=receiver(source)?;let _monitor=owner.monitor.enter();
        let value=match value{0=>16,1=>17,_=>return Err(native_throwable_sdk::illegal_argument_message(Some(
            &format!("Bad mode: {value}").to_utf16_vec()))) };
        let result=owner.icu.lock().unwrap_or_else(std::sync::PoisonError::into_inner).set_decomposition(value);result
    })())
}
/// Original RuleBasedCollator.compare(String,String), on this object's monitor.
/// Null checks precede the ICU call, including when both strings are null.
/// # Safety
/// Same original receiver and synchronous UTF-16 String loans; output is
/// exclusive uninitialized storage and is written only on success.
// API: M:java.text.Collator#compare(String,String)
#[no_mangle]
pub unsafe extern "C" fn native_collator_sdk_compare(source:*const Reference,
    left:*const u16,left_length:usize,left_present:bool,
    right:*const u16,right_length:usize,right_present:bool,output:*mut i32)->*mut c_void{
    completion((||{
        let owner=receiver(source)?;let _monitor=owner.monitor.enter();
        if !left_present||!right_present{return Err(native_throwable_sdk::null_pointer_failure());}
        let left=if left_length==0{&[]}else{std::slice::from_raw_parts(left,left_length)};
        let right=if right_length==0{&[]}else{std::slice::from_raw_parts(right,right_length)};
        let result=owner.icu.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .compare(left,right)?;
        output.write(result);Ok(())
    })())
}
#[derive(Debug)]struct InvalidReceiver;
impl std::fmt::Display for InvalidReceiver{fn fmt(&self,out:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
    out.write_str("Collator API receiver has no original CoreOj issuer")}}
impl std::error::Error for InvalidReceiver{}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
