// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Thin original View/VTO API transport. Listener arrays and dispatch remain
//! in ViewTreeObserver; original View field ancestry supplies callback roots.
use crate::native_view::{observer_listener_abi as abi,ViewObject};
use native_application_abi::{Reference,SourceLease};
use native_application_abi::fields::CallbackSource;
use native_handler_runtime::CallbackFailure;
use crate::native_handler_runtime_owner::OwnerLocalValue;
use crate::native_view_tree_observer::{OnDrawListener,OnPreDrawListener,ViewTreeObserverLease};
use std::{ffi::c_void,sync::Arc};
mod window_events;

struct LocalListener {
    instance:Reference,
    invoke:unsafe extern "C" fn(*const c_void,*mut bool)->*mut c_void,
    
}
struct Listener {
    identity:usize,
    class_name:Vec<u16>,
    local:OwnerLocalValue<LocalListener>,
    // Inward edge only: an observer (including a detached View's own floating
    // observer) never holds the View that registered it. Dispatch holds it.
    enclosing:Option<std::sync::Weak<crate::native_view::View>>,
}
impl Listener {
    unsafe fn new(input:&abi::Listener)->Result<Arc<Self>,CallbackFailure>{
        let enclosing=input.enclosing.as_ref()
            .map(|enclosing|crate::native_view::object_owner::weak_view(enclosing.object.as_reference())).transpose()?;
        if input.instance.as_ptr().is_null() || (input.class_name.is_null()&&input.class_name_length!=0){
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidInput,
                "NativeBoundary: malformed ViewTreeObserver listener argument")));
        }
        let mut class_name=Vec::new();
        class_name.try_reserve_exact(input.class_name_length)
            .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        if input.class_name_length!=0{
            class_name.extend_from_slice(std::slice::from_raw_parts(input.class_name,input.class_name_length));
        }
        let local = OwnerLocalValue::bind(LocalListener {
            instance: input.instance.clone(),
            invoke: input.invoke,
        }, None).map_err(|_| CallbackFailure::new(native_handler_runtime::LooperError::WrongThread))?;
        Ok(Arc::new(Self { identity: input.instance.as_ptr() as usize, class_name, local, enclosing }))
    }
    // One dispatch's explicit hold of the enclosing View, paired so that the
    // owner-local listener data retires before it, also after a worker-side release.
    fn capture(&self) -> Result<Option<CallbackSource>, CallbackFailure> {
        let Some(enclosing) = &self.enclosing else { return Ok(None); };
        let guard = |error: CallbackFailure| error;
        let view = enclosing.upgrade().ok_or_else(|| guard(CallbackFailure::new(crate::native_view::ReleasedViewAllocation)))?;
        let view = view.reference().map_err(guard)?;
        let source = unsafe { SourceLease::from_reference(view.as_reference()) };
        let local = self.local.release_fence(source).map_err(CallbackFailure::new)?;
        Ok(Some(unsafe { CallbackSource::new(SourceLease::Rust(Arc::new(local)), Vec::new()) }))
    }
    unsafe fn call(&self)->Result<bool,CallbackFailure>{
        let mut accepted = false;
        let failure = self.local.with(|local| (local.invoke)(local.instance.as_ptr(), &mut accepted))
            .map_err(CallbackFailure::new)?;
        if failure.is_null(){Ok(accepted)}else{
            Err(CallbackFailure::from_owned_handle(failure))
        }
    }
}
impl OnPreDrawListener for Listener {
    fn external_identity(&self)->Option<usize>{Some(self.identity)}
    fn class_name(&self)->&[u16]{&self.class_name}
    fn capture_callback(&self) -> Result<Option<CallbackSource>, CallbackFailure> { self.capture() }
    unsafe fn on_pre_draw(&self)->Result<bool,CallbackFailure>{self.call()}
}
impl OnDrawListener for Listener {
    fn external_identity(&self)->Option<usize>{Some(self.identity)}
    fn capture_callback(&self) -> Result<Option<CallbackSource>, CallbackFailure> { self.capture() }
    unsafe fn on_draw(&self)->Result<(),CallbackFailure>{self.call().map(|_|())}
}

// API: M:android.view.View#getViewTreeObserver()
unsafe extern "C" fn retain(data:*const c_void){Arc::increment_strong_count(data.cast::<ViewTreeObserverLease>());}
// API: M:android.view.View#getViewTreeObserver()
unsafe extern "C" fn release(data:*const c_void){drop(Arc::from_raw(data.cast::<ViewTreeObserverLease>()));}
unsafe fn observer<'a>(input:*const Reference)->Result<&'a ViewTreeObserverLease,CallbackFailure>{
    let input=input.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !input.has_class(native_application_abi::ReferenceClass::VIEW_TREE_OBSERVER){
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidInput,
            "NativeBoundary: ViewTreeObserver has another API issuer")));
    }
    Ok(&*input.as_ptr().cast::<ViewTreeObserverLease>())
}
/// # Safety
/// Borrowed same View and writable owned observer result on the View's Looper.
// API: M:android.view.View#getViewTreeObserver()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_tree_observer(view:*const Reference,output:*mut Reference)->*mut c_void{
    let result=(||{
        let view=crate::native_view::sdk::receiver(view)?;
        crate::native_view::object_owner::check_ui_owner(view.view())?;
        let observer=view.view().get_view_tree_observer(&view)?;
        output.write(unsafe { Reference::from_class_parts(Arc::into_raw(Arc::new(observer)).cast(),retain,release, native_application_abi::ReferenceClass::VIEW_TREE_OBSERVER) });
        Ok::<_,CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same observer, borrowed callback descriptor and serialized caller. Null is retained.
// API: M:android.view.ViewTreeObserver#addOnPreDrawListener(android.view.ViewTreeObserver.OnPreDrawListener)
#[no_mangle]
pub unsafe extern "C" fn native_view_tree_observer_sdk_add_pre_draw(input:*const Reference,listener:*const abi::Listener)->*mut c_void{
    let result=(||{
        let observer=observer(input)?;
        observer.add_on_pre_draw_listener_with(||listener.as_ref().map(|input|Listener::new(input)).transpose()
            .map(|listener|listener.map(|listener|listener as Arc<dyn OnPreDrawListener>)))
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same observer and actual nullable listener identity, on the serialized caller.
// API: M:android.view.ViewTreeObserver#removeOnPreDrawListener(android.view.ViewTreeObserver.OnPreDrawListener)
#[no_mangle]
pub unsafe extern "C" fn native_view_tree_observer_sdk_remove_pre_draw(input:*const Reference,listener:*const Reference)->*mut c_void{
    let result=(||{
        let observer=observer(input)?;
        observer.remove_on_pre_draw_listener_identity(listener.as_ref().map(|value|value.as_ptr() as usize))
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same original observer and borrowed nullable descriptor; listener callbacks stay on the View's Looper.
// API: M:android.view.ViewTreeObserver#addOnDrawListener(android.view.ViewTreeObserver.OnDrawListener)
#[no_mangle]
pub unsafe extern "C" fn native_view_tree_observer_sdk_add_draw(input:*const Reference,listener:*const abi::Listener)->*mut c_void{
    let result=(||{
        let observer=observer(input)?;
        observer.add_on_draw_listener_with(||listener.as_ref().map(|input|Listener::new(input)).transpose()
            .map(|listener|listener.map(|listener|listener as Arc<dyn OnDrawListener>)))
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same original observer/listener on its Looper. Original in-draw mutation errors are preserved.
// API: M:android.view.ViewTreeObserver#removeOnDrawListener(android.view.ViewTreeObserver.OnDrawListener)
#[no_mangle]
pub unsafe extern "C" fn native_view_tree_observer_sdk_remove_draw(input:*const Reference,listener:*const Reference)->*mut c_void{
    let result=(||{
        let observer=observer(input)?;
        observer.remove_on_draw_listener_identity(listener.as_ref().map(|value|value.as_ptr() as usize))
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
