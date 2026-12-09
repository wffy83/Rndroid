// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless SDK view of the SAME resident ViewTreeObserver capability.
use native_application_abi::Reference;
mod window_events;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, marker::PhantomData, mem::MaybeUninit, rc::Rc};
use super::{View,observer_listener_abi::Listener};
extern "C" {
    fn native_view_sdk_tree_observer(view:*const Reference,output:*mut Reference)->*mut c_void;
    fn native_view_tree_observer_sdk_add_pre_draw(observer:*const Reference,listener:*const Listener)->*mut c_void;
    fn native_view_tree_observer_sdk_remove_pre_draw(observer:*const Reference,listener:*const Reference)->*mut c_void;
    fn native_view_tree_observer_sdk_add_draw(observer:*const Reference,listener:*const Listener)->*mut c_void;
    fn native_view_tree_observer_sdk_remove_draw(observer:*const Reference,listener:*const Reference)->*mut c_void;
}
unsafe fn checked(failure:*mut c_void)->Result<(),CallbackFailure>{
    if failure.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(failure))}
}
/// Retaining this API view roots this actual observer's live listener fields.
#[derive(Clone)]
pub struct ViewTreeObserver(Reference, PhantomData<Rc<()>>);
impl View<'_> {
    /// Retains this View's original current ViewTreeObserver.
    pub fn view_tree_observer(&self)->Result<ViewTreeObserver,CallbackFailure>{
        unsafe {
            let mut output=MaybeUninit::uninit();
            checked(native_view_sdk_tree_observer(&self.0,output.as_mut_ptr()))?;
            Ok(ViewTreeObserver(output.assume_init(), PhantomData))
        }
    }
}
impl ViewTreeObserver {
    /// # Safety
    /// Descriptor carries the actual nullable listener and live code on its main owner.
    pub(super) unsafe fn add_on_pre_draw_listener(&self,listener:Option<&Listener>)->Result<(),CallbackFailure>{
        checked(native_view_tree_observer_sdk_add_pre_draw(&self.0,listener.map_or(std::ptr::null(),|value|value)))
    }
    /// # Safety
    /// Same original listener identity and serialized hierarchy owner.
    pub(super) unsafe fn remove_on_pre_draw_listener(&self,listener:Option<&Reference>)->Result<(),CallbackFailure>{
        checked(native_view_tree_observer_sdk_remove_pre_draw(&self.0,listener.map_or(std::ptr::null(),|value|value)))
    }
    /// # Safety
    /// Same original callback/source and main owner, not a cross-thread Rc transport.
    pub(super) unsafe fn add_on_draw_listener(&self,listener:Option<&Listener>)->Result<(),CallbackFailure>{
        checked(native_view_tree_observer_sdk_add_draw(&self.0,listener.map_or(std::ptr::null(),|value|value)))
    }
    /// # Safety
    /// Same callback identity; removing during original onDraw preserves its error.
    pub(super) unsafe fn remove_on_draw_listener(&self,listener:Option<&Reference>)->Result<(),CallbackFailure>{
        checked(native_view_tree_observer_sdk_remove_draw(&self.0,listener.map_or(std::ptr::null(),|value|value)))
    }
}
