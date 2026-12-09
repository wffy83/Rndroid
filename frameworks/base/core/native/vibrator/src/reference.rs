// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless SDK view of the original Context-cached SystemVibrator.
#![deny(missing_docs)]
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;

/// Same original vibrator allocation and its retained outward Context root.
#[repr(C)]
#[derive(Clone)]
pub struct VibratorReference {
    /// The allocating Framework vibrator; no APP contains its private state.
    pub object: SharedReference,
    /// Its original Context, retained by this escaping SDK reference.
    pub context: SharedReference,
    /// Public hasVibrator API, returning the real manager result/owned exception.
    pub has_vibrator: unsafe extern "C" fn(*const c_void, *mut bool) -> *mut c_void,
}
impl VibratorReference {
    /// Original areAllPrimitivesSupported on the same SystemVibrator/getInfo.
    /// Null is kept distinct from a zero-length primitive array.
    pub fn are_all_primitives_supported(&self,ids:Option<&[i32]>)->Result<bool,CallbackFailure>{
        extern "C"{fn native_vibrator_sdk_all_primitives(value:*const Reference,ids:*const i32,
            length:usize,present:bool,output:*mut bool)->*mut c_void;}
        let mut output=false;
        let error=unsafe{native_vibrator_sdk_all_primitives(self.object.as_reference(),
            ids.map_or(std::ptr::null(),|ids|ids.as_ptr()),ids.map_or(0,|ids|ids.len()),ids.is_some(),&mut output)};
        if error.is_null(){Ok(output)}else{Err(unsafe{CallbackFailure::from_owned_handle(error)})}
    }
    /// Original getPrimitiveDurations returns one new int[]; capability and
    /// duration state remain on the same cached immutable VibratorInfo.
    pub fn primitive_durations(&self,ids:Option<&[i32]>)->Result<Vec<i32>,CallbackFailure>{
        type Receive=unsafe extern "C" fn(*mut c_void,*const i32,usize)->*mut c_void;
        extern "C"{fn native_vibrator_sdk_primitive_durations(value:*const Reference,ids:*const i32,
            length:usize,present:bool,context:*mut c_void,receive:Receive)->*mut c_void;}
        // API: M:android.os.Vibrator#getPrimitiveDurations(int...)
        unsafe extern "C" fn receive(context:*mut c_void,values:*const i32,length:usize)->*mut c_void{
            let mut copy=Vec::new();if copy.try_reserve_exact(length).is_err(){
                return native_throwable_sdk::out_of_memory_failure().into_owned_handle();
            }
            if length!=0{copy.extend_from_slice(std::slice::from_raw_parts(values,length));}
            *context.cast::<Option<Vec<i32>>>()=Some(copy);std::ptr::null_mut()
        }
        let mut output:Option<Vec<i32>>=None;
        let error=unsafe{native_vibrator_sdk_primitive_durations(self.object.as_reference(),
            ids.map_or(std::ptr::null(),|ids|ids.as_ptr()),ids.map_or(0,|ids|ids.len()),ids.is_some(),
            (&mut output as *mut Option<Vec<i32>>).cast(),receive)};
        if !error.is_null(){return Err(unsafe{CallbackFailure::from_owned_handle(error)});}
        output.ok_or_else(||CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
            "original Vibrator duration array collector was not called")))
    }
    /// Original SystemVibrator.hasVibrator, not cached device capability.
    pub fn has_vibrator(&self) -> Result<bool, CallbackFailure> {
        let mut value = false;
        let error = unsafe { (self.has_vibrator)(self.object.as_ptr(), &mut value) };
        if error.is_null() { Ok(value) } else {
            Err(unsafe { CallbackFailure::from_owned_handle(error) })
        }
    }
}
