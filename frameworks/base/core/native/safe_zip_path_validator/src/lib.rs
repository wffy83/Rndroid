// Copyright (C) 2022 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original SafeZipPathValidatorCallback. Compat queries remain in ActivityThread, not here.
#![allow(missing_docs)]
use native_file_path_client::FilePath;
use crate::native_zip_path_validator_abi as validator;
use std::ffi::c_void;
// This selected callback feeds ZipFile's original catch-and-clear boundary. Preserve original
// path diagnostic until that consumer releases it; full shared Throwable production is pending.
enum Rejected { ZipPath(Vec<u16>), Allocation, NullPath }
unsafe extern "C" fn destroy(error:*mut c_void){drop(Box::from_raw(error.cast::<Rejected>()));}
unsafe extern "C" fn message(error:*const c_void,output:*mut u16,capacity:usize)->usize{
    let units=match &*error.cast::<Rejected>(){Rejected::ZipPath(units)=>units,_=>return 0};
    if !output.is_null(){std::ptr::copy_nonoverlapping(units.as_ptr(),output,capacity.min(units.len()));}
    units.len()
}
fn allocation_failure()->validator::Failure{
    validator::Failure{payload:Box::into_raw(Box::new(Rejected::Allocation)).cast(),
        destroy:Some(destroy),message:None}
}
fn rejected(path:&[u16])->validator::Failure{
    let prefix=b"Invalid zip entry path: ";let mut units=Vec::new();
    if units.try_reserve_exact(prefix.len()+path.len()).is_err(){return allocation_failure();}
    units.extend(prefix.iter().map(|&b|b as u16));units.extend_from_slice(path);
    validator::Failure{payload:Box::into_raw(Box::new(Rejected::ZipPath(units))).cast(),
        destroy:Some(destroy),message:Some(message)}
}
unsafe extern "C" fn validate(_: *mut c_void,path:*const u16,length:usize)->validator::Failure{
    // Original String.startsWith null failure has no path diagnostic. Current ZIP caller
    // only invokes this after successful ZipCoder decoding, which always produces a String.
    if path.is_null(){return validator::Failure{
        payload:Box::into_raw(Box::new(Rejected::NullPath)).cast(),destroy:Some(destroy),message:None};}
    let path=std::slice::from_raw_parts(path,length);
    if path.first()==Some(&47){return rejected(path);}
    if path.windows(2).any(|pair|pair==[46,46]){
        let mut file=match FilePath::new(Some(path)){
            Ok(f)=>Some(f),Err(_)=>return allocation_failure(),
        };
        while let Some(current)=file{
            if current.name()==[46,46]{return rejected(path);}
            file=match current.parent_file(){Ok(f)=>f,Err(_)=>return allocation_failure()};
        }
    }
    validator::Failure::success()
}
unsafe extern "C" fn release(_: *mut c_void){}
/// Install only at ActivityThread's original position after Compat/AppSpecializationHooks.
/// No targetSdk test or alternate Compat state is created inside the callback owner.
#[no_mangle]
pub extern "C" fn native_safe_zip_path_validator_install(){unsafe{
    let callback = validator::Callback { context: std::ptr::null_mut(), invoke: validate, release };
    #[cfg(native_framework_libcore)]
    crate::native_zip_path_validator::set(callback);
    #[cfg(not(native_framework_libcore))]
    validator::native_zip_path_validator_set(&callback);
}}
