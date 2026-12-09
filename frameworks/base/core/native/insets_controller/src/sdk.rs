// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original WindowInsetsController public hide on its SAME active Root object.
use crate::native_insets_controller::{ControllerReference,InsetsController};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,sync::Arc};
type PendingHide=unsafe fn(&crate::native_pending_insets_controller_reference::PendingInsetsControllerReference,i32)->Result<(),CallbackFailure>;
type PendingAppearance=unsafe fn(&crate::native_pending_insets_controller_reference::PendingInsetsControllerReference,i32,i32)->Result<(),CallbackFailure>;
struct Object{original:ControllerReference,pending_hide:Option<PendingHide>,pending_appearance:Option<PendingAppearance>}
/// The actual Controller reference already carries its complete Root source.
pub fn reference(controller:&Arc<InsetsController>)->Result<Reference,CallbackFailure>{
    let original=ControllerReference::from_active(controller.clone())?;
    Ok(unsafe { Reference::from_class_parts(Arc::into_raw(Arc::new(Object{original,pending_hide:None,pending_appearance:None})).cast(),retain,release, REFERENCE_CLASS.identity()) })
}
/// Original PendingInsetsController implements this same public interface.
/// Its owner supplies only its real hide/appearance methods, avoiding a reverse dependency
/// from InsetsController to PendingInsetsController's full owner.
/// # Safety
/// The same full Decor/Context source covers operation and final release RETURN.
pub unsafe fn pending_reference(controller:crate::native_pending_insets_controller_reference::PendingInsetsControllerReference,
    source:Reference,hide:PendingHide,appearance:PendingAppearance)->Reference{
    let original=ControllerReference::from_pending(controller,source);
    unsafe { Reference::from_class_parts(Arc::into_raw(Arc::new(Object{original,pending_hide:Some(hide),pending_appearance:Some(appearance)})).cast(),retain,release, REFERENCE_CLASS.identity()) }
}
// API: M:android.view.View#getWindowInsetsController()
unsafe extern "C" fn retain(value:*const c_void){Arc::increment_strong_count(value.cast::<Object>());}
// API: M:android.view.View#getWindowInsetsController()
unsafe extern "C" fn release(value:*const c_void){drop(Arc::from_raw(value.cast::<Object>()));}
/// # Safety
/// Same original active-controller issuer and complete Root source on its UI owner.
// API: M:android.view.WindowInsetsController#hide(int)
#[no_mangle]
pub unsafe extern "C" fn native_window_insets_controller_sdk_hide(input:*const Reference,types:i32)->*mut c_void{
    let result=(||{
        let input=input.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !input.has_class(REFERENCE_CLASS.identity()){
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,"same original active WindowInsetsController required")));
        }
        let object=&*input.as_ptr().cast::<Object>();
        let result=match object.original.pending_controller(){
            Some(pending)=>(object.pending_hide.ok_or_else(||CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,"original pending controller method missing")))?)(pending,types),
            None=>object.original.controller().hide_from_api(types),
        };
        result
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original WindowInsetsController.setSystemBarsAppearance(int, int).
/// # Safety
/// Same original active/pending-controller issuer and complete Root source on its UI owner.
// API: M:android.view.WindowInsetsController#setSystemBarsAppearance(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_window_insets_controller_sdk_set_system_bars_appearance(
    input:*const Reference,appearance:i32,mask:i32)->*mut c_void{
    let result=(||{
        let input=input.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !input.has_class(REFERENCE_CLASS.identity()){
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,"same original active WindowInsetsController required")));
        }
        let object=&*input.as_ptr().cast::<Object>();
        match object.original.pending_controller(){
            Some(pending)=>(object.pending_appearance.ok_or_else(||CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,"original pending controller method missing")))?)(pending,appearance,mask),
            None=>object.original.controller().set_system_bars_appearance(appearance,mask),
        }
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
