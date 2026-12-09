// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure SDK of the original ViewRoot API and its inward field member.
use super::root_abi;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,mem::MaybeUninit};
/// The same Root's inward weak metadata. The outward ViewRoot remains owner-local.
#[derive(Clone)]
pub struct ViewRootMember(root_abi::Member);
impl ViewRootMember{
    /// Borrows the metadata published by the original owner's RootBackedge field.
    pub fn field_source(&self)->&Reference{self.0.object.as_reference()}
    /// Returns the actual Root allocation identity, not a wrapper address.
    pub fn identity(&self)->usize{self.0.identity}
    /// Acquires a complete outward lease of this same Root and live sources.
    pub fn rooted(&self)->Result<ViewRoot,CallbackFailure>{
        let mut output=MaybeUninit::uninit();
        let failure=unsafe{(self.0.root)(self.0.object.as_ptr(),output.as_mut_ptr())};
        if failure.is_null(){Ok(ViewRoot{member:self.clone(),object:unsafe{output.assume_init()}})}
        else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
    }
}
/// Complete outward API lease of the SAME Root, Context and dynamic fields.
#[derive(Clone)]
pub struct ViewRoot{member:ViewRootMember,object:Reference}
impl ViewRoot{
    /// Posts touch mode on the same ViewRootImpl Handler used by window input.
    /// # Safety
    /// Call with the actual Root acquired from the serialized View hierarchy.
    pub unsafe fn touch_mode_changed(&self, in_touch_mode: bool) -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_view_root_impl_sdk_touch_mode_changed(root: *const Reference,
                in_touch_mode: bool) -> *mut c_void;
        }
        let failure = native_view_root_impl_sdk_touch_mode_changed(&self.object, in_touch_mode);
        if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
    }
    /// Original AttachedSurfaceControl method on this same Root allocation.
    /// # Safety
    /// Same actual Root/Transaction on the window's original UI thread.
    pub unsafe fn apply_transaction_on_draw(&self,transaction:&native_surface_control_sdk::Transaction)
        ->Result<bool,CallbackFailure>{
        extern "C"{fn native_attached_surface_control_sdk_apply_transaction_on_draw(input:*const Reference,
            transaction:*const Reference,applied:*mut bool)->*mut c_void;}
        let mut applied=false;
        let failure=native_attached_surface_control_sdk_apply_transaction_on_draw(
            &self.object,transaction.as_reference(),&mut applied);
        if failure.is_null(){Ok(applied)}else{Err(CallbackFailure::from_owned_handle(failure))}
    }
    /// # Safety
    /// The actual View.getViewRootImpl producer issued this complete result.
    pub unsafe fn from_owned(result:root_abi::Object)->Self{
        Self{member:ViewRootMember(result.member),object:result.object}
    }
    /// # Safety
    /// Publish member.field_source() in the actual owner's RootBackedge fields
    /// before retiring this full result, or keep another complete Root source
    /// through admission/CF/release RETURN. The member alone is an inward edge.
    pub unsafe fn into_member(self)->ViewRootMember{self.member}
    /// Borrows this result's same-allocation inward member metadata.
    pub fn member(&self)->&ViewRootMember{&self.member}
    /// Reads this actual Root's original SurfaceControl without rebuilding it.
    pub fn surface_control(&self)->Result<native_surface_control_sdk::SurfaceControl,CallbackFailure>{
        extern "C"{fn native_view_root_impl_sdk_surface_control(input:*const Reference,output:*mut Reference)->*mut c_void;}
        const _: native_surface_control_sdk::SurfaceControlGetter = native_view_root_impl_sdk_surface_control;
        let mut output=MaybeUninit::uninit();
        let failure=unsafe{native_view_root_impl_sdk_surface_control(&self.object,output.as_mut_ptr())};
        if failure.is_null(){Ok(unsafe{native_surface_control_sdk::SurfaceControl::from_owned_reference(output.assume_init())})}
        else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
    }
}
