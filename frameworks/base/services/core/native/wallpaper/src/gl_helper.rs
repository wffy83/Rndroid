// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/wallpaper/GLHelper.java
// Copyright (C) 2019 The Android Open Source Project

//! Original GLHelper's single max-texture field and selected EGL query.
//! Uses the same process libEGL/GLES entry points, not HWUI's different cache.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use once_cell::sync::OnceCell;
use std::ffi::c_void;

static MAX_TEXTURE_SIZE:OnceCell<i32>=OnceCell::new();
extern "C"{
    fn eglGetDisplay(display:*mut c_void)->*mut c_void;
    fn eglInitialize(display:*mut c_void,major:*mut i32,minor:*mut i32)->u32;
    fn eglChooseConfig(display:*mut c_void,attributes:*const i32,configs:*mut *mut c_void,
        config_size:i32,count:*mut i32)->u32;
    fn eglCreateContext(display:*mut c_void,config:*mut c_void,share:*mut c_void,attributes:*const i32)->*mut c_void;
    fn eglCreatePbufferSurface(display:*mut c_void,config:*mut c_void,attributes:*const i32)->*mut c_void;
    fn eglMakeCurrent(display:*mut c_void,draw:*mut c_void,read:*mut c_void,context:*mut c_void)->u32;
    fn eglDestroySurface(display:*mut c_void,surface:*mut c_void)->u32;
    fn eglDestroyContext(display:*mut c_void,context:*mut c_void)->u32;
    fn eglTerminate(display:*mut c_void)->u32;
    fn eglGetError()->i32;
    fn glGetIntegerv(name:u32,values:*mut i32);
}
fn runtime(message:String)->CallbackFailure{
    native_throwable_sdk::runtime_exception_message(Some(&message.to_utf16_vec()))
}
unsafe fn egl_failure(stage:&str)->CallbackFailure{
    runtime(format!("{stage} failed: {}",native_framework::native_gl_utils::egl_error_string(eglGetError())))
}
unsafe fn retrieve()->Result<i32,CallbackFailure>{
    let display=eglGetDisplay(std::ptr::null_mut());
    if display.is_null(){return Err(egl_failure("eglGetDisplay"));}
    if eglInitialize(display,std::ptr::null_mut(),std::ptr::null_mut())==0{
        return Err(egl_failure("eglInitialize"));
    }
    let spec=[0x3040,4,0x3024,8,0x3023,8,0x3022,8,0x3021,0,0x3025,0,0x3026,0,0x3027,0x3038,0x3038];
    let mut config=std::ptr::null_mut();let mut count=0;
    if eglChooseConfig(display,spec.as_ptr(),&mut config,1,&mut count)==0{
        return Err(egl_failure("eglChooseConfig"));
    }
    if count<=0{config=std::ptr::null_mut();}
    if config.is_null(){return Err(runtime("eglConfig not initialized!".to_owned()));}
    let context=eglCreateContext(display,config,std::ptr::null_mut(),[0x3098,2,0x3038].as_ptr());
    if context.is_null(){return Err(egl_failure("eglCreateContext"));}
    let surface=eglCreatePbufferSurface(display,config,[0x3057,1,0x3056,1,0x3038].as_ptr());
    // Original ignores these return values and adds no finally cleanup. Keep
    // its actual partial EGL prefix on failure rather than adding new RAII.
    eglMakeCurrent(display,surface,surface,context);
    let mut size=0;glGetIntegerv(0x0d33,&mut size);
    eglMakeCurrent(display,std::ptr::null_mut(),std::ptr::null_mut(),std::ptr::null_mut());
    eglDestroySurface(display,surface);eglDestroyContext(display,context);eglTerminate(display);
    Ok(size)
}
pub(super) fn max_texture_size()->Result<i32,CallbackFailure>{
    MAX_TEXTURE_SIZE.get_or_try_init(||{
        let size=native_framework::native_system_properties::get_int("sys.max_texture_size",0)
            .map_err(CallbackFailure::new)?;
        if size>0{return Ok(size);}
        match unsafe{retrieve()}{
            Ok(size)=>Ok(size),
            Err(original) if native_throwable_sdk::borrowed_readout(&original)
                .map_or(false,|readout|!readout.context.is_null()&&readout.operations.runtime_exception)=>{
                let readout=native_throwable_sdk::borrowed_readout(&original).ok_or_else(||original.clone())?;
                unsafe{native_framework::native_log_output::write_exception_utf16(
                    native_framework::native_log_output::SYSTEM,5,&"GLHelper".to_utf16_vec(),
                    &"Retrieve from GL failed".to_utf16_vec(),readout)}
                    .map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)?;
                Ok(i32::MAX)
            },Err(original)=>Err(original),
        }
    }).copied()
}
