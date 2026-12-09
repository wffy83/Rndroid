// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Stateless original ViewGroup/geometry/layout API on the actual View object.
use super::{View,ViewResult,ViewObjectResult,LayoutParams};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,mem::MaybeUninit};
impl View<'_> {
    /// Reads the original checked state of a View implementing Checkable.
    pub fn checked(&self) -> Result<bool, CallbackFailure> {
        self.access_checked(0, false)
    }

    /// Changes the checked state of the original Checkable View.
    pub fn set_checked(&self, checked: bool) -> Result<(), CallbackFailure> {
        self.access_checked(1, checked).map(|_| ())
    }

    /// Calls the View's original Checkable.toggle implementation.
    pub fn toggle_checked(&self) -> Result<(), CallbackFailure> {
        self.access_checked(2, false).map(|_| ())
    }

    fn access_checked(&self, operation: u8, mut value: bool) -> Result<bool, CallbackFailure> {
        extern "C" { fn native_view_sdk_checkable(view: *const Reference, operation: u8, value: *mut bool) -> *mut c_void; }
        unsafe { check(native_view_sdk_checkable(self.as_reference(), operation, &mut value)) }?;
        Ok(value)
    }

    /// Original ViewGroup.removeView on this same actual group, not its parent.
    pub fn remove_view(&self,child:Option<&View>)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_group_sdk_remove_view(value:*const Reference,child:*const Reference)->*mut c_void;}
        unsafe {
            check(native_view_group_sdk_remove_view(self.as_reference(),child.map_or(std::ptr::null(),|child|child.as_reference())))
        }
    }
    /// Reads this View’s current padding on each side.
    pub fn padding(&self)->Result<[i32;4],CallbackFailure> {
        let values=self.geometry()?;Ok([values[2],values[3],values[4],values[5]])
    }
    /// Original no-argument requestFocus selects FOCUS_DOWN and a null prior rect.
    pub fn request_focus(&self)->Result<bool,CallbackFailure>{
        extern "C"{fn native_view_sdk_request_focus(value:*const Reference,output:*mut bool)->*mut c_void;}
        unsafe {
            let mut output=false;check(native_view_sdk_request_focus(self.as_reference(),&mut output))?;Ok(output)
        }
    }
    /// Requests accessibility focus on this original View.
    pub fn request_accessibility_focus(&self) -> Result<bool, CallbackFailure> {
        extern "C" {
            fn native_view_sdk_request_accessibility_focus(view: *const Reference,
                output: *mut bool) -> *mut c_void;
        }
        unsafe {
            let mut focused = false;
            check(native_view_sdk_request_accessibility_focus(self.as_reference(), &mut focused))?;
            Ok(focused)
        }
    }
    /// Sets the clickable flag while keeping the original listener.
    pub fn set_clickable(&self,clickable:bool)->Result<(),CallbackFailure> {
        extern "C"{fn native_view_sdk_set_clickable(input:*const Reference,clickable:bool)->*mut c_void;}
        unsafe {
            check(native_view_sdk_set_clickable(self.as_reference(),clickable))
        }
    }
    /// Reads the original clickable flag.
    pub fn is_clickable(&self) -> Result<bool, CallbackFailure> {
        extern "C" {
            fn native_view_sdk_is_clickable(view: *const Reference, output: *mut bool) -> *mut c_void;
        }
        unsafe {
            let mut clickable = false;
            check(native_view_sdk_is_clickable(self.as_reference(), &mut clickable))?;
            Ok(clickable)
        }
    }
    /// Clears focus through the original hierarchy.
    pub fn clear_focus(&self)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_sdk_clear_focus(value:*const Reference)->*mut c_void;}
        unsafe {
            check(native_view_sdk_clear_focus(self.as_reference()))
        }
    }
    /// Returns the original insets controller obtained through this View's window.
    pub fn window_insets_controller(&self)->Result<Option<native_window_insets_controller_client::WindowInsetsController>,CallbackFailure>{
        extern "C"{fn native_view_sdk_window_insets_controller(value:*const Reference,present:*mut bool,output:*mut Reference)->*mut c_void;}
        unsafe {
            let mut present=false;let mut output=MaybeUninit::uninit();
            check(native_view_sdk_window_insets_controller(self.as_reference(),&mut present,output.as_mut_ptr()))?;
            Ok(present.then(||native_window_insets_controller_client::WindowInsetsController::from_owned_reference(output.assume_init())))
        }
    }
    /// Original ViewGroup superclass on the same receiver and nullable Insets.
    pub fn dispatch_apply_window_insets_super(&self, insets: Option<&super::object_abi::WindowInsetsValue>)
        -> Result<Option<super::object_abi::WindowInsetsValue>, CallbackFailure> {
        use super::object_abi::WindowInsetsValue;
        extern "C" {
            fn native_view_group_sdk_super_dispatch_insets(view: *const Reference, insets: Option<&WindowInsetsValue>,
                present: *mut bool, output: *mut WindowInsetsValue) -> *mut c_void;
        }
        let mut output = MaybeUninit::uninit();
        let mut present = false;
        unsafe {
            check(native_view_group_sdk_super_dispatch_insets(self.as_reference(), insets,
                &mut present, output.as_mut_ptr()))?;
            Ok(present.then(|| output.assume_init()))
        }
    }
    /// Original same-View left, top, right and bottom fields, in that order.
    pub fn bounds(&self)->Result<[i32;4],CallbackFailure>{
        extern "C"{fn native_view_sdk_bounds(value:*const Reference,out:*mut i32)->*mut c_void;}
        let mut value=[0;4];unsafe{check(native_view_sdk_bounds(self.as_reference(),value.as_mut_ptr()))?;}Ok(value)
    }
    /// Original View.getHitRect in parent coordinates, including its attached matrix.
    pub fn hit_rect(&self) -> Result<[i32; 4], CallbackFailure> {
        let [left, top, right, bottom] = self.bounds()?;
        let matrix = self.matrix()?;
        if matrix.is_identity()? || !self.is_attached_to_window()? {
            return Ok([left, top, right, bottom]);
        }
        let mut rect = [0.0, 0.0, right.wrapping_sub(left) as f32, bottom.wrapping_sub(top) as f32];
        matrix.map_rect(&mut rect)?;
        Ok([
            (rect[0] as i32).wrapping_add(left),
            (rect[1] as i32).wrapping_add(top),
            (rect[2] as i32).wrapping_add(left),
            (rect[3] as i32).wrapping_add(top),
        ])
    }
    /// Original indexOfChild using the actual same child allocation.
    pub fn index_of_child(&self,child:&View)->Result<i32,CallbackFailure>{
        extern "C"{fn native_view_group_sdk_index_of_child(value:*const Reference,child:*const Reference,out:*mut i32)->*mut c_void;}
        let mut value=0;unsafe{check(native_view_group_sdk_index_of_child(self.as_reference(),child.as_reference(),&mut value))?;}Ok(value)
    }
    /// Removes the indexed child with its original callbacks.
    pub fn remove_view_at(&self,index:i32)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_group_sdk_remove_view_at(value:*const Reference,index:i32)->*mut c_void;}
        unsafe {
            check(native_view_group_sdk_remove_view_at(self.as_reference(),index))
        }
    }
    /// Temporarily detaches the indexed child from its parent.
    pub fn detach_view_from_parent(&self,index:i32)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_group_sdk_detach_view(value:*const Reference,index:i32)->*mut c_void;}
        unsafe { check(native_view_group_sdk_detach_view(self.as_reference(),index)) }
    }
    /// Reattaches the temporarily detached child with its layout parameters.
    pub fn attach_view_to_parent(&self,child:&View,index:i32,params:&LayoutParams)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_group_sdk_attach_view(value:*const Reference,child:*const Reference,index:i32,params:*const Reference)->*mut c_void;}
        unsafe { check(native_view_group_sdk_attach_view(self.as_reference(),child.as_reference(),index,params.as_reference())) }
    }
    /// Completes removal of the temporarily detached child.
    pub fn remove_detached_view(&self,child:&View,animate:bool)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_group_sdk_remove_detached(value:*const Reference,child:*const Reference,animate:bool)->*mut c_void;}
        unsafe { check(native_view_group_sdk_remove_detached(self.as_reference(),child.as_reference(),animate)) }
    }
    /// Offsets the View vertically through its original invalidation path.
    pub fn offset_top_and_bottom(&self,offset:i32)->Result<(),CallbackFailure> {
        extern "C"{fn native_view_sdk_offset_top_bottom(value:*const Reference,offset:i32)->*mut c_void;}
        unsafe {
            check(native_view_sdk_offset_top_bottom(self.as_reference(),offset))
        }
    }
    /// Offsets the View horizontally through its original invalidation path.
    pub fn offset_left_and_right(&self,offset:i32)->Result<(),CallbackFailure> {
        extern "C"{fn native_view_sdk_offset_left_right(value:*const Reference,offset:i32)->*mut c_void;}
        unsafe {
            check(native_view_sdk_offset_left_right(self.as_reference(),offset))
        }
    }
    /// Returns the currently focused child retained by this group.
    pub fn focused_child(&self)->Result<Option<ViewResult>,CallbackFailure> {
        extern "C"{fn native_view_group_sdk_focused_child(view:*const Reference,present:*mut bool,
            output:*mut ViewObjectResult)->*mut c_void;}
        unsafe {
            let mut present=false;let mut output=MaybeUninit::uninit();
            check(native_view_group_sdk_focused_child(self.as_reference(),&mut present,output.as_mut_ptr()))?;
            Ok(present.then(||ViewResult::from_owned(output.assume_init())))
        }
    }
    /// Sets the original ViewGroup descendant-focusability flags.
    pub fn set_descendant_focusability(&self,value:i32)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_group_sdk_set_descendant_focusability(view:*const Reference,value:i32)->*mut c_void;}
        unsafe {
            check(native_view_group_sdk_set_descendant_focusability(self.as_reference(),value))
        }
    }
}
/// The original getParent object, not a View surrogate or an APP parent cache.
#[derive(Clone)]
pub struct ViewParent{view:Option<super::ViewMember>,identity:usize,_object:Reference}
impl ViewParent{
    /// Same actual parent's optional View facet. ViewRootImpl remains a real
    /// non-View parent, never a substituted View or a successful checkcast.
    /// The getter keeps the original parent and its owner-thread lease alive.
    pub fn as_view(&self)->Result<Option<ViewResult>,CallbackFailure>{
        self.view.as_ref().map(super::ViewMember::rooted).transpose()
    }
    /// Actual ViewGroup cast and removeView on this SAME parent object.
    pub fn remove_view(&self,child:Option<&super::View>)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_group_sdk_remove_view(parent:*const Reference,child:*const Reference)->*mut c_void;}
        unsafe {
            check(native_view_group_sdk_remove_view(&self._object,child.map_or(std::ptr::null(),|child|child.as_reference())))
        }
    }
    /// Same-object equality against constructor-issued actual View metadata.
    /// A non-View parent remains its own object; it is never cast to a View.
    pub fn is_same_view(&self,view:&super::ViewWeak)->bool{self.identity==view.identity()}
}
extern "C" {
    fn native_view_group_sdk_child_count(view:*const Reference,output:*mut i32)->*mut c_void;
    fn native_view_group_sdk_child_at(view:*const Reference,index:i32,present:*mut bool,output:*mut ViewObjectResult)->*mut c_void;
    fn native_view_sdk_layout_params(view:*const Reference,present:*mut bool,output:*mut LayoutParams)->*mut c_void;
    fn native_view_sdk_set_layout_params(view:*const Reference,params:*const Reference)->*mut c_void;
    fn native_view_sdk_get_fits_system_windows(view: *const Reference, output: *mut bool) -> *mut c_void;
    fn native_view_sdk_set_fits_system_windows(view: *const Reference, enabled: bool) -> *mut c_void;
    fn native_view_sdk_request_apply_insets(view: *const Reference) -> *mut c_void;
    fn native_view_sdk_is_attached(view:*const Reference,output:*mut bool)->*mut c_void;
    fn native_view_sdk_geometry(view:*const Reference,output:*mut i32)->*mut c_void;
    fn native_view_sdk_set_padding(view:*const Reference,input:*const i32)->*mut c_void;
    fn native_view_sdk_measure(view:*const Reference,width:i32,height:i32)->*mut c_void;
    fn native_view_sdk_layout(view:*const Reference,left:i32,top:i32,right:i32,bottom:i32)->*mut c_void;
    fn native_view_group_sdk_add_view(view:*const Reference,child:*const Reference,index:i32,params:*const Reference)->*mut c_void;
}
impl View<'_> {
    /// Original same-View virtual including framework TextView/Editor effects.
    pub fn set_enabled(&self,enabled:bool)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_sdk_set_enabled(input:*const Reference,enabled:bool)->*mut std::ffi::c_void;}
        unsafe {
            check(native_view_sdk_set_enabled(self.as_reference(),enabled))
        }
    }
    /// Same attached ViewRootImpl through the public AttachedSurfaceControl interface.
    pub fn root_surface_control(&self)->Result<Option<native_view_root_impl_client::ViewRoot>,CallbackFailure>{
        extern "C"{fn native_view_sdk_root_surface_control(input:*const Reference,present:*mut bool,
            output:*mut native_view_root_impl_client::root_abi::Object)->*mut std::ffi::c_void;}
        unsafe {
            let mut present=false;let mut output=std::mem::MaybeUninit::uninit();
            let failure=native_view_sdk_root_surface_control(self.as_reference(),&mut present,output.as_mut_ptr());
            if failure.is_null(){Ok(if present{Some(native_view_root_impl_client::ViewRoot::from_owned(output.assume_init()))}else{None})}
            else{Err(CallbackFailure::from_owned_handle(failure))}
        }
    }
    /// Same actual attached Root. Detached returns real null; a dead non-null
    /// binding remains its original failure, never a replacement Root.
    pub fn view_root_impl(&self)->Result<Option<native_view_root_impl_client::ViewRoot>,CallbackFailure>{
        extern "C"{fn native_view_sdk_view_root(input:*const Reference,present:*mut bool,
            output:*mut native_view_root_impl_client::root_abi::Object)->*mut std::ffi::c_void;}
        unsafe {
            let mut present=false;let mut output=std::mem::MaybeUninit::uninit();
            let failure=native_view_sdk_view_root(self.as_reference(),&mut present,output.as_mut_ptr());
            if failure.is_null(){Ok(if present{Some(native_view_root_impl_client::ViewRoot::from_owned(output.assume_init()))}else{None})}
            else{Err(CallbackFailure::from_owned_handle(failure))}
        }
    }
    /// Controls whether drawing order follows the original child-order callback.
    pub fn set_children_drawing_order_enabled(&self,enabled:bool)->Result<(),CallbackFailure> {
        extern "C"{fn native_view_group_sdk_set_children_drawing_order_enabled(value:*const Reference,enabled:bool)->*mut c_void;}
        unsafe {
            check(native_view_group_sdk_set_children_drawing_order_enabled(self.as_reference(),enabled))
        }
    }
    /// Controls how the group dispatches pointer events to its children.
    pub fn set_motion_event_splitting_enabled(&self,split:bool)->Result<(),CallbackFailure> {
        extern "C"{fn native_view_group_sdk_set_motion_event_splitting(value:*const Reference,split:bool)->*mut c_void;}
        unsafe {
            check(native_view_group_sdk_set_motion_event_splitting(self.as_reference(),split))
        }
    }
    /// Invokes the original inherited onAttachedToWindow body on this same View.
    pub fn on_attached_to_window_super(&self)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_sdk_super_attached(value:*const Reference)->*mut c_void;}
        unsafe {
            check(native_view_sdk_super_attached(self.as_reference()))
        }
    }
    /// Invokes the original inherited onDetachedFromWindow body on this same View.
    pub fn on_detached_from_window_super(&self)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_sdk_super_detached(value:*const Reference)->*mut c_void;}
        unsafe {
            check(native_view_sdk_super_detached(self.as_reference()))
        }
    }
    /// Returns the actual nullable window-token Binder of this same attached View.
    pub fn window_token(&self)->Result<Option<binder::SpIBinder>,CallbackFailure>{
        extern "C"{fn native_view_sdk_window_token(value:*const Reference,
            output:*mut *mut binder::unstable_api::AIBinder)->*mut c_void;}
        unsafe {
            let mut token=std::ptr::null_mut();check(native_view_sdk_window_token(self.as_reference(),&mut token))?;
            Ok(if token.is_null(){None}else{binder::unstable_api::new_spibinder(token)})
        }
    }
    /// Original removeAllViews includes requestLayout/invalidate after removal.
    pub fn remove_all_views(&self)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_group_sdk_remove_all(group:*const Reference)->*mut c_void;}
        unsafe {
            check(native_view_group_sdk_remove_all(self.as_reference()))
        }
    }
    /// Original visibility mutation, not an APP mirror or child-array edit.
    pub fn set_visibility(&self,visibility:i32)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_sdk_set_visibility(value:*const Reference,visibility:i32)->*mut c_void;}
        unsafe {
            check(native_view_sdk_set_visibility(self.as_reference(),visibility))
        }
    }
    /// Executes the View superclass visibility setter on the same receiver.
    pub fn set_visibility_super(&self, visibility: i32) -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_view_sdk_set_visibility_super(view: *const Reference, visibility: i32) -> *mut c_void;
        }
        unsafe {
            check(native_view_sdk_set_visibility_super(self.as_reference(), visibility))
        }
    }
    /// Original removeAllViewsInLayout, including its same-array detach loop.
    pub fn remove_all_views_in_layout(&self)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_group_sdk_remove_all_in_layout(value:*const Reference)->*mut c_void;}
        unsafe {
            check(native_view_group_sdk_remove_all_in_layout(self.as_reference()))
        }
    }
    /// Same original haptic flag on this View.
    pub fn set_haptic_feedback_enabled(&self,enabled:bool)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_sdk_set_haptic_feedback_enabled(value:*const Reference,enabled:bool)->*mut c_void;}
        unsafe {
            check(native_view_sdk_set_haptic_feedback_enabled(self.as_reference(),enabled))
        }
    }
    /// Original View.performHapticFeedback through the attached ViewRoot.
    pub fn perform_haptic_feedback(&self, effect: i32, flags: i32) -> Result<bool, CallbackFailure> {
        extern "C" {
            fn native_view_sdk_perform_haptic_feedback(value: *const Reference, effect: i32,
                flags: i32, output: *mut bool) -> *mut c_void;
        }
        unsafe {
            let mut handled = false;
            check(native_view_sdk_perform_haptic_feedback(self.as_reference(), effect, flags, &mut handled))?;
            Ok(handled)
        }
    }
    /// Controls the original focus highlight.
    pub fn set_default_focus_highlight_enabled(&self,enabled:bool)->Result<(),CallbackFailure> {
        extern "C"{fn native_view_sdk_set_default_focus_highlight_enabled(value:*const Reference,enabled:bool)->*mut c_void;}
        unsafe {
            check(native_view_sdk_set_default_focus_highlight_enabled(self.as_reference(),enabled))
        }
    }
    /// Explicit inherited View.onMeasure body.
    pub fn on_measure_super(&self,width:i32,height:i32)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_sdk_super_on_measure(value:*const Reference,width:i32,height:i32)->*mut c_void;}
        unsafe {
            check(native_view_sdk_super_on_measure(self.as_reference(),width,height))
        }
    }
    /// Original scrollTo; Native missing positive scroll behavior stays an error.
    pub fn scroll_to(&self,x:i32,y:i32)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_sdk_scroll_to(value:*const Reference,x:i32,y:i32)->*mut c_void;}
        unsafe {
            check(native_view_sdk_scroll_to(self.as_reference(),x,y))
        }
    }
    /// Original group loop, same real child parameters and measure dispatch.
    pub fn measure_children(&self,width:i32,height:i32)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_group_sdk_measure_children(value:*const Reference,width:i32,height:i32)->*mut c_void;}
        unsafe {
            check(native_view_group_sdk_measure_children(self.as_reference(),width,height))
        }
    }
    /// Original ViewGroup.measureChild, including its virtual child measure.
    pub fn measure_child(&self, child: &View, width: i32, height: i32)
        -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_view_group_sdk_measure_child(parent: *const Reference, child: *const Reference,
                width: i32, height: i32) -> *mut c_void;
        }
        unsafe {
            check(native_view_group_sdk_measure_child(self.as_reference(), child.as_reference(), width, height))
        }
    }
    /// Original View drawing flag body.
    pub fn set_will_not_draw(&self,value:bool)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_sdk_set_will_not_draw(view:*const Reference,value:bool)->*mut c_void;}
        unsafe {
            check(native_view_sdk_set_will_not_draw(self.as_reference(),value))
        }
    }
    /// Original group clipping setter and invalidation.
    pub fn set_clip_to_padding(&self,value:bool)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_group_sdk_set_clip_to_padding(view:*const Reference,value:bool)->*mut c_void;}
        unsafe {
            check(native_view_group_sdk_set_clip_to_padding(self.as_reference(),value))
        }
    }
    /// Original ViewGroup.setClipChildren on the same group and child RenderNodes.
    pub fn set_clip_children(&self, enabled: bool) -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_view_group_sdk_set_clip_children(value: *const Reference, enabled: bool) -> *mut c_void;
        }
        unsafe {
            check(native_view_group_sdk_set_clip_children(self.as_reference(), enabled))
        }
    }
    /// Original group drawing-cache flag.
    pub fn set_always_drawn_with_cache_enabled(&self,value:bool)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_group_sdk_set_always_drawn_with_cache(view:*const Reference,value:bool)->*mut c_void;}
        unsafe {
            check(native_view_group_sdk_set_always_drawn_with_cache(self.as_reference(),value))
        }
    }
    /// Original one-argument addView, not an APP-created default LayoutParams.
    pub fn add_view_default(&self,child:Option<&View>)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_group_sdk_add_view_default(view:*const Reference,child:*const Reference)->*mut c_void;}
        unsafe {
            check(native_view_group_sdk_add_view_default(self.as_reference(),child.map_or(std::ptr::null(),|child|child.as_reference())))
        }
    }
    /// Same original indexed overload with the child's actual XML parameters.
    pub fn add_view_at(&self,child:Option<&View>,index:i32)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_group_sdk_add_view_at(value:*const Reference,child:*const Reference,index:i32)->*mut c_void;}
        unsafe {
            check(native_view_group_sdk_add_view_at(self.as_reference(),child.map_or(std::ptr::null(),|child|child.as_reference()),index))
        }
    }
    /// Sets this View’s accessibility importance.
    pub fn set_important_for_accessibility(&self,mode:i32)->Result<(),CallbackFailure> {
        extern "C"{fn native_view_sdk_set_important_for_accessibility(value:*const Reference,mode:i32)->*mut c_void;}
        unsafe {
            check(native_view_sdk_set_important_for_accessibility(self.as_reference(),mode))
        }
    }
    /// Explicit original protected superclass body for declaring verifyDrawable.
    pub fn verify_drawable_super(&self,drawable:&native_drawable_client::Drawable)->Result<bool,CallbackFailure>{
        extern "C"{fn native_view_sdk_verify_drawable_super(view:*const Reference,drawable:*const Reference,
            output:*mut bool)->*mut c_void;}
        unsafe {
            let mut output=false;check(native_view_sdk_verify_drawable_super(self.as_reference(),drawable.as_reference(),&mut output))?;Ok(output)
        }
    }
    /// Same original nullable getParent field, independently rooted across
    /// subsequent mutations of this child or its parent's hierarchy.
    pub fn parent(&self)->Result<Option<ViewParent>,CallbackFailure>{
        extern "C"{fn native_view_sdk_parent(view:*const Reference,present:*mut bool,
            output:*mut Reference,identity:*mut usize,view_present:*mut bool,
            view_member:*mut super::object_abi::Member)->*mut c_void;}
        unsafe {
            let mut present=false;let mut output=MaybeUninit::uninit();let mut identity=0;
            let mut view_present=false;let mut view_member=MaybeUninit::uninit();
            check(native_view_sdk_parent(self.as_reference(),&mut present,output.as_mut_ptr(),&mut identity,
                &mut view_present,view_member.as_mut_ptr()))?;
            Ok(present.then(||ViewParent{view:if view_present{Some(super::ViewMember::from_abi(view_member.assume_init()))}else{None},
                identity,_object:output.assume_init()}))
        }
    }
    /// Updates the original View identifier.
    pub fn set_id(&self,id:i32)->Result<(),CallbackFailure> {
        extern "C"{fn native_view_sdk_set_id(view:*const Reference,id:i32)->*mut c_void;}
        unsafe {
            check(native_view_sdk_set_id(self.as_reference(),id))
        }
    }

    /// Sets the traversal predecessor.
    pub fn set_accessibility_traversal_after(&self, id: i32) -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_view_sdk_set_accessibility_traversal_after(value: *const Reference, id: i32) -> *mut c_void;
        }
        unsafe {
            check(native_view_sdk_set_accessibility_traversal_after(self.as_reference(), id))
        }
    }
    /// Sets the original RenderNode’s horizontal scale.
    pub fn set_scale_x(&self,scale:f32)->Result<(),CallbackFailure> {
        extern "C"{fn native_view_sdk_set_scale_x(view:*const Reference,scale:f32)->*mut c_void;}
        unsafe {
            check(native_view_sdk_set_scale_x(self.as_reference(),scale))
        }
    }
    /// Sets the original RenderNode’s vertical scale.
    pub fn set_scale_y(&self,scale:f32)->Result<(),CallbackFailure> {
        extern "C"{fn native_view_sdk_set_scale_y(view:*const Reference,scale:f32)->*mut c_void;}
        unsafe {
            check(native_view_sdk_set_scale_y(self.as_reference(),scale))
        }
    }
    /// Reads the last window visibility delivered to this View.
    pub fn window_visibility(&self)->Result<i32,CallbackFailure> {
        extern "C"{fn native_view_sdk_window_visibility(value:*const Reference,output:*mut i32)->*mut c_void;}
        unsafe {
            let mut output=0;check(native_view_sdk_window_visibility(self.as_reference(),&mut output))?;Ok(output)
        }
    }
    /// Original parent-chain visibility traversal.
    pub fn is_shown(&self)->Result<bool,CallbackFailure>{
        extern "C"{fn native_view_sdk_is_shown(value:*const Reference,output:*mut bool)->*mut c_void;}
        unsafe {
            let mut output=false;check(native_view_sdk_is_shown(self.as_reference(),&mut output))?;Ok(output)
        }
    }
    /// Original getGlobalVisibleRect with a mutable Rect on the current hierarchy.
    pub fn global_visible_rect(&self, bounds: &mut [i32; 4]) -> Result<bool, CallbackFailure> {
        extern "C" {
            fn native_view_sdk_global_visible_rect(value: *const Reference, bounds: *mut [i32; 4],
                visible: *mut bool) -> *mut c_void;
        }
        unsafe {
            let mut visible = false;
            check(native_view_sdk_global_visible_rect(self.as_reference(), bounds, &mut visible))?;
            Ok(visible)
        }
    }
    /// Original model's nullable plain-String content description.
    pub fn set_content_description(&self,value:Option<&[u16]>)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_sdk_content_description(value:*const Reference,text:*const u16,
            length:usize,present:bool,sequence:*const Reference)->*mut c_void;}
        unsafe {
            check(native_view_sdk_content_description(self.as_reference(),value.map_or(std::ptr::null(),|v|v.as_ptr()),
                value.map_or(0,|v|v.len()),value.is_some(),std::ptr::null()))
        }
    }
    /// Sets the same nullable content-description sequence.
    pub fn set_content_description_sequence(&self,value:Option<&native_spannable_client::CharSequence>)
        ->Result<(),CallbackFailure>{
        extern "C"{fn native_view_sdk_content_description(view:*const Reference,text:*const u16,
            length:usize,present:bool,sequence:*const Reference)->*mut c_void;}
        unsafe {
            check(native_view_sdk_content_description(self.as_reference(),std::ptr::null(),0,false,
                value.map_or(std::ptr::null(),|value|value.as_reference())))
        }
    }
    /// Inherited View.getResources, retaining this same View's original field.
    pub fn resources(&self)->Result<Option<native_system_resources_client::Resources>,CallbackFailure>{
        extern "C"{fn native_view_sdk_get_resources(value:*const Reference,present:*mut bool,
            output:*mut native_system_resources_client::ResourcesSdkView)->*mut c_void;}
        unsafe {
            let mut present=false;let mut output=MaybeUninit::uninit();
            check(native_view_sdk_get_resources(self.as_reference(),&mut present,output.as_mut_ptr()))?;
            Ok(present.then(||native_system_resources_client::Resources::from_sdk_view(output.assume_init())))
        }
    }
    /// Same protected setMeasuredDimension; measured state and optical Insets
    /// use the original complete allocation, not an APP-only dimension cache.
    pub fn set_measured_dimension(&self,width:i32,height:i32)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_sdk_set_measured_dimension(value:*const Reference,width:i32,height:i32)->*mut c_void;}
        unsafe {
            check(native_view_sdk_set_measured_dimension(self.as_reference(),width,height))
        }
    }
    /// Reads the current measured width and height.
    pub fn measured_size(&self)->Result<[i32;2],CallbackFailure> {
        extern "C"{fn native_view_sdk_measured_size(value:*const Reference,output:*mut i32)->*mut c_void;}
        unsafe {
            let mut output=[0;2];check(native_view_sdk_measured_size(self.as_reference(),output.as_mut_ptr()))?;Ok(output)
        }
    }
    /// Original live getChildCount.
    pub fn child_count(&self)->Result<i32,CallbackFailure>{
        unsafe {
            let mut value=0;check(native_view_group_sdk_child_count(self.as_reference(),&mut value))?;Ok(value)
        }
    }
    /// Original same nullable child and declaring facet; no retained array snapshot.
    pub fn child_at(&self,index:i32)->Result<Option<ViewResult>,CallbackFailure>{
        unsafe {
            let mut present=false;let mut value=MaybeUninit::uninit();
            check(native_view_group_sdk_child_at(self.as_reference(),index,&mut present,value.as_mut_ptr()))?;
            Ok(present.then(||ViewResult::from_owned(value.assume_init())))
        }
    }
    /// Visits the current child on this ViewGroup's owner thread. The callback
    /// runs synchronously with `None` for an out-of-range index. Use `child_at`
    /// or root the child's member to keep an independent View after the callback.
    pub fn with_child_at<R, F>(&self, index: i32, call: F)
        -> Result<R, CallbackFailure>
        where F: for<'scope> FnOnce(Option<&'scope crate::ScopedViewResult<'scope>>) -> Result<R, CallbackFailure> {
        struct Read<F, R> { call: Option<F>, output: Option<R> }
        // API: M:android.view.ViewGroup#getChildAt(int)
        unsafe extern "C" fn receive<F, R>(data: *mut c_void,
            child: *const crate::object_abi::Object) -> *mut c_void
            where F: for<'scope> FnOnce(Option<&'scope crate::ScopedViewResult<'scope>>) -> Result<R, CallbackFailure> {
            let read = unsafe { &mut *data.cast::<Read<F, R>>() };
            let child = unsafe { child.as_ref() }.map(crate::ScopedViewResult::borrowed);
            let call = read.call.take().expect("getChildAt callback runs once");
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| call(child.as_ref())))
                .unwrap_or_else(|_| Err(CallbackFailure::new(std::io::Error::other("getChildAt callback panicked"))));
            match result {
                Ok(value) => { read.output = Some(value); std::ptr::null_mut() },
                Err(error) => error.into_owned_handle(),
            }
        }
        extern "C" {
            fn native_view_group_sdk_with_child_at(value: *const Reference, index: i32,
                data: *mut c_void,
                receive: unsafe extern "C" fn(*mut c_void, *const crate::object_abi::Object) -> *mut c_void)
                -> *mut c_void;
        }
        let mut read = Read { call: Some(call), output: None };
        unsafe {
            check(native_view_group_sdk_with_child_at(self.as_reference(), index,
                (&mut read as *mut Read<F, R>).cast(), receive::<F, R>))?;
        }
        Ok(read.output.expect("successful getChildAt called its synchronous consumer"))
    }
    /// Same original mutable parameter object or original null.
    pub fn layout_params(&self)->Result<Option<LayoutParams>,CallbackFailure>{
        unsafe {
            let mut present=false;let mut value=MaybeUninit::uninit();
            check(native_view_sdk_layout_params(self.as_reference(),&mut present,value.as_mut_ptr()))?;
            Ok(present.then(|| value.assume_init()))
        }
    }
    /// Gets the original layout parameters when they are WindowManager.LayoutParams.
    pub fn window_layout_params(&self) -> Result<Option<native_window_layout_params_sdk::LayoutParams>, CallbackFailure> {
        extern "C" {
            fn native_view_sdk_window_layout_params(view: *const Reference, present: *mut bool,
                output: *mut Reference) -> *mut c_void;
        }
        let mut present = false;
        let mut value = MaybeUninit::uninit();
        unsafe {
            check(native_view_sdk_window_layout_params(self.as_reference(), &mut present, value.as_mut_ptr()))?;
            Ok(present.then(|| native_window_layout_params_sdk::LayoutParams::from_owned_reference(value.assume_init())))
        }
    }
    /// Explicit original setter, never implicit on an SDK field write.
    pub fn set_layout_params(&self,params:Option<&LayoutParams>)->Result<(),CallbackFailure>{
        unsafe {
            check(native_view_sdk_set_layout_params(self.as_reference(),
                params.map_or(std::ptr::null(),|value|value.as_reference())))
        }
    }
    /// Installs these same WindowManager.LayoutParams on the View's hierarchy thread.
    pub fn set_window_layout_params(&self, params: &native_window_layout_params_sdk::LayoutParams)
        -> Result<(), CallbackFailure> {
        unsafe { check(native_view_sdk_set_layout_params(self.as_reference(), params.as_reference())) }
    }
    /// Original attach-info test.
    pub fn is_attached_to_window(&self)->Result<bool,CallbackFailure>{
        unsafe {
            let mut value=false;check(native_view_sdk_is_attached(self.as_reference(),&mut value))?;Ok(value)
        }
    }
    /// Reads the original fitsSystemWindows flag.
    pub fn fits_system_windows(&self) -> Result<bool, CallbackFailure> {
        unsafe {
            let mut value = false;
            check(native_view_sdk_get_fits_system_windows(self.as_reference(), &mut value))?;
            Ok(value)
        }
    }
    /// Sets the original fitsSystemWindows flag.
    pub fn set_fits_system_windows(&self, enabled: bool) -> Result<(), CallbackFailure> {
        unsafe {
            check(native_view_sdk_set_fits_system_windows(self.as_reference(), enabled))
        }
    }
    /// Requests insets through the original parent hierarchy.
    pub fn request_apply_insets(&self) -> Result<(), CallbackFailure> {
        unsafe {
            check(native_view_sdk_request_apply_insets(self.as_reference()))
        }
    }

    /// Returns the current dimensions and padding.
    pub fn geometry(&self)->Result<[i32;6],CallbackFailure> {
        unsafe {
            let mut value=[0;6];check(native_view_sdk_geometry(self.as_reference(),value.as_mut_ptr()))?;Ok(value)
        }
    }
    /// Reads the View’s position including its RenderNode translation.
    pub fn x(&self)->Result<f32,CallbackFailure> {
        extern "C"{fn native_view_sdk_get_x(value:*const Reference,output:*mut f32)->*mut c_void;}
        unsafe {
            let mut value=0.0;check(native_view_sdk_get_x(self.as_reference(),&mut value))?;Ok(value)
        }
    }
    /// Original setPadding.
    pub fn set_padding(&self,value:[i32;4])->Result<(),CallbackFailure>{
        unsafe {
            check(native_view_sdk_set_padding(self.as_reference(),value.as_ptr()))
        }
    }
    /// Updates padding using the original layout direction.
    pub fn set_padding_relative(&self, start: i32, top: i32, end: i32, bottom: i32)
        -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_view_sdk_set_padding_relative(view: *const Reference,
                start: i32, top: i32, end: i32, bottom: i32) -> *mut c_void;
        }
        unsafe {
            check(native_view_sdk_set_padding_relative(self.as_reference(), start, top, end, bottom))
        }
    }
    /// Original explicit super.setPadding on this same allocation.
    pub fn set_padding_super(&self,value:[i32;4])->Result<(),CallbackFailure>{
        extern "C"{fn native_view_sdk_set_padding_super(value:*const Reference,input:*const i32)->*mut c_void;}
        unsafe {
            check(native_view_sdk_set_padding_super(self.as_reference(),value.as_ptr()))
        }
    }
    /// The visible display frame of the attached window, in screen coordinates.
    /// A detached View queries the default display.
    pub fn window_visible_display_frame(&self) -> Result<[i32; 4], CallbackFailure> {
        extern "C" {
            fn native_view_sdk_window_visible_display_frame(view: *const Reference, output: *mut [i32; 4]) -> *mut c_void;
        }
        let mut output = MaybeUninit::uninit();
        unsafe {
            check(native_view_sdk_window_visible_display_frame(self.as_reference(), output.as_mut_ptr()))?;
            Ok(output.assume_init())
        }
    }

    /// Sets the scrollbar's inside/outside and inset/overlay flags.
    pub fn set_scroll_bar_style(&self, style: i32) -> Result<(), CallbackFailure> {
        self.set_scrollbar_geometry(false, style)
    }

    /// Sets the vertical scrollbar side using the original placement constant.
    pub fn set_vertical_scrollbar_position(&self, position: i32) -> Result<(), CallbackFailure> {
        self.set_scrollbar_geometry(true, position)
    }

    /// Returns the scrollbar's current inside/outside and inset/overlay flags.
    pub fn scroll_bar_style(&self) -> Result<i32, CallbackFailure> {
        self.scrollbar_geometry(0)
    }

    /// Returns the requested vertical scrollbar placement constant.
    pub fn vertical_scrollbar_position(&self) -> Result<i32, CallbackFailure> {
        self.scrollbar_geometry(1)
    }

    /// Returns the vertical scrollbar width, including the active fast scrollbar.
    pub fn vertical_scrollbar_width(&self) -> Result<i32, CallbackFailure> {
        self.scrollbar_geometry(2)
    }

    fn set_scrollbar_geometry(&self, position: bool, value: i32) -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_view_sdk_set_scrollbar_geometry(view: *const Reference, position: bool, value: i32) -> *mut c_void;
        }
        unsafe { check(native_view_sdk_set_scrollbar_geometry(self.as_reference(), position, value)) }
    }

    fn scrollbar_geometry(&self, property: i32) -> Result<i32, CallbackFailure> {
        extern "C" {
            fn native_view_sdk_scrollbar_geometry(view: *const Reference, output: *mut i32, property: i32) -> *mut c_void;
        }
        let mut output = std::mem::MaybeUninit::<i32>::uninit();
        unsafe {
            check(native_view_sdk_scrollbar_geometry(self.as_reference(), output.as_mut_ptr(), property))?;
            Ok(output.assume_init())
        }
    }

    /// Original full measure, including the real declaring override.
    pub fn measure(&self,width:i32,height:i32)->Result<(),CallbackFailure>{
        unsafe {
            check(native_view_sdk_measure(self.as_reference(),width,height))
        }
    }
    /// Original full layout, not the explicit superclass callback.
    pub fn layout(&self,bounds:[i32;4])->Result<(),CallbackFailure>{
        unsafe {
            check(native_view_sdk_layout(self.as_reference(),bounds[0],bounds[1],bounds[2],bounds[3]))
        }
    }
    /// Original three-argument addView; actual parent owns child references/root publication.
    pub fn add_view(&self,child:Option<&View>,index:i32,params:&LayoutParams)->Result<(),CallbackFailure>{
        unsafe {
            check(native_view_group_sdk_add_view(self.as_reference(),
                child.map_or(std::ptr::null(),|value|value.as_reference()),index,params.as_reference()))
        }
    }
}
impl View<'_> {
    /// Reads bounds in screen coordinates.
    pub fn bounds_on_screen(&self) -> Result<[i32; 4], CallbackFailure> {
        extern "C" {
            fn native_view_sdk_bounds_on_screen(view: *const Reference, output: *mut i32) -> *mut c_void;
        }
        unsafe {
            let mut bounds = [0; 4];
            check(native_view_sdk_bounds_on_screen(self.as_reference(), bounds.as_mut_ptr()))?;
            Ok(bounds)
        }
    }

    /// Adds the same original View layout-change listener on this View's owner.
    pub fn add_layout_change_listener(&self, listener: &LayoutChangeListener)
        -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_view_sdk_add_layout_change_listener(
                view: *const Reference, listener: *const native_application_abi::SharedReference,
                invoke: unsafe extern "C" fn(*const c_void, *const Reference, *const i32, *const i32) -> *mut c_void,
            ) -> *mut c_void;
        }
        unsafe {
            check(native_view_sdk_add_layout_change_listener(self.as_reference(), &listener.0, fire_layout_change))
        }
    }

    /// Removes the same original listener while retaining in-progress layout callbacks.
    pub fn remove_layout_change_listener(&self, listener: &LayoutChangeListener)
        -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_view_sdk_remove_layout_change_listener(view: *const Reference, listener: *const native_application_abi::SharedReference) -> *mut c_void;
        }
        unsafe { check(native_view_sdk_remove_layout_change_listener(self.as_reference(), &listener.0)) }
    }
    /// Writes the original screen coordinates into the caller’s array.
    pub fn location_on_screen(&self,output:Option<&mut[i32]>)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_sdk_location_on_screen(view:*const Reference,out:*mut i32,length:usize)->*mut c_void;}
        unsafe {
            let (output,length)=match output{Some(array)=>(array.as_mut_ptr(),array.len()),None=>(std::ptr::null_mut(),0)};
            check(native_view_sdk_location_on_screen(self.as_reference(),output,length))
        }
    }
    /// Fills the original location in window coordinates.
    pub fn location_in_window(&self, output: Option<&mut [i32]>)
        -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_view_sdk_location_in_window(view: *const Reference, output: *mut i32,
                length: usize) -> *mut c_void;
        }
        unsafe {
            let (output, length) = output.map_or((std::ptr::null_mut(), 0),
                |array| (array.as_mut_ptr(), array.len()));
            check(native_view_sdk_location_in_window(self.as_reference(), output, length))
        }
    }
    /// Updates the background through the original drawable path.
    pub fn set_background_color(&self,color:u32)->Result<(),CallbackFailure> {
        extern "C"{fn native_view_sdk_set_background_color(view:*const Reference,color:u32)->*mut c_void;}
        unsafe {
            check(native_view_sdk_set_background_color(self.as_reference(),color))
        }
    }
    /// Reads the original RenderNode’s horizontal translation.
    pub fn translation_x(&self)->Result<f32,CallbackFailure> {self.original_transform(0)}
    /// Sets rotation through the original RenderNode invalidation path.
    pub fn set_rotation(&self,value:f32)->Result<(),CallbackFailure> {
        extern "C"{fn native_view_sdk_set_rotation(view:*const Reference,value:f32)->*mut c_void;}
        unsafe {
            check(native_view_sdk_set_rotation(self.as_reference(),value))
        }
    }
    /// Reads the original RenderNode’s vertical translation.
    pub fn translation_y(&self)->Result<f32,CallbackFailure> {self.original_transform(1)}
    /// Reads the original horizontal pivot.
    pub fn pivot_x(&self)->Result<f32,CallbackFailure> {self.original_transform(2)}
    /// Reads the original vertical pivot.
    pub fn pivot_y(&self)->Result<f32,CallbackFailure> {self.original_transform(3)}
    /// Reads the original horizontal scale.
    pub fn scale_x(&self)->Result<f32,CallbackFailure> {self.original_transform(4)}
    /// Reads the original vertical scale.
    pub fn scale_y(&self)->Result<f32,CallbackFailure> {self.original_transform(5)}
    fn original_transform(&self,kind:u32)->Result<f32,CallbackFailure> {
        extern "C"{fn native_view_sdk_transform_get(view:*const Reference,kind:u32,output:*mut f32)->*mut c_void;}
        unsafe {
            let mut output=0.0;check(native_view_sdk_transform_get(self.as_reference(),kind,&mut output))?;Ok(output)
        }
    }
    /// Updates the original horizontal pivot.
    pub fn set_pivot_x(&self,value:f32)->Result<(),CallbackFailure> {self.original_set_pivot(true,value)}
    /// Updates the original vertical pivot.
    pub fn set_pivot_y(&self,value:f32)->Result<(),CallbackFailure> {self.original_set_pivot(false,value)}
    fn original_set_pivot(&self,horizontal:bool,value:f32)->Result<(),CallbackFailure> {
        extern "C"{fn native_view_sdk_set_pivot(view:*const Reference,horizontal:bool,value:f32)->*mut c_void;}
        unsafe {
            check(native_view_sdk_set_pivot(self.as_reference(),horizontal,value))
        }
    }
}
unsafe fn check(value:*mut c_void)->Result<(),CallbackFailure>{
    if value.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(value))}
}
impl View<'_> {
    /// Updates layout direction and resolves the original relative properties.
    pub fn set_layout_direction(&self,direction:i32)->Result<(),CallbackFailure> {
        extern "C"{fn native_view_sdk_set_layout_direction(input:*const Reference,direction:i32)->*mut c_void;}
        unsafe {
            check(native_view_sdk_set_layout_direction(self.as_reference(),direction))
        }
    }
}

impl View<'_> {
    /// Original ViewGroup superclass touch dispatch.
    pub fn super_dispatch_touch_event(&self, event: super::BorrowedMotionEvent<'_>) -> Result<bool, CallbackFailure> {
        extern "C" {
            fn native_view_group_sdk_super_dispatch_touch(view: *const Reference,
                event: *const c_void, output: *mut bool) -> *mut c_void;
        }
        let mut handled = false;
        unsafe { check(native_view_group_sdk_super_dispatch_touch(self.as_reference(), event.as_raw(), &mut handled)) }?;
        Ok(handled)
    }
    /// Original virtual ViewGroup interception.
    pub fn on_intercept_touch_event(&self, event: super::BorrowedMotionEvent<'_>) -> Result<bool, CallbackFailure> {
        extern "C" {
            fn native_view_group_sdk_intercept_touch(view: *const Reference,
                event: *const c_void, output: *mut bool) -> *mut c_void;
        }
        let mut handled = false;
        unsafe { check(native_view_group_sdk_intercept_touch(self.as_reference(), event.as_raw(), &mut handled)) }?;
        Ok(handled)
    }
    /// Original key dispatch to the same focused ViewGroup child.
    pub fn super_dispatch_key_event(&self, event: super::BorrowedKeyEvent<'_>) -> Result<bool, CallbackFailure> {
        extern "C" {
            fn native_view_sdk_super_dispatch_key_event(view: *const Reference,
                event: *const c_void, output: *mut bool) -> *mut c_void;
        }
        let mut handled = false;
        unsafe { check(native_view_sdk_super_dispatch_key_event(self.as_reference(), event.as_raw(), &mut handled)) }?;
        Ok(handled)
    }

    /// Original ViewGroup superclass interception.
    pub fn super_on_intercept_touch_event(&self, event: super::BorrowedMotionEvent<'_>) -> Result<bool, CallbackFailure> {
        extern "C" {
            fn native_view_group_sdk_super_intercept_touch(view: *const Reference,
                event: *const c_void, output: *mut bool) -> *mut c_void;
        }
        let mut handled = false;
        unsafe { check(native_view_group_sdk_super_intercept_touch(self.as_reference(), event.as_raw(), &mut handled)) }?;
        Ok(handled)
    }
    /// Original Group virtual request; state remains in its real hierarchy.
    pub fn request_disallow_intercept_touch_event(&self,disallow:bool)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_parent_sdk_request_disallow(value:*const Reference,disallow:bool)->*mut c_void;}
        unsafe {
            check(native_view_parent_sdk_request_disallow(self.as_reference(),disallow))
        }
    }
    /// Original Group superclass request, bypassing only this APP override.
    pub fn super_request_disallow_intercept_touch_event(&self,disallow:bool)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_group_sdk_super_request_disallow(value:*const Reference,disallow:bool)->*mut c_void;}
        unsafe {
            check(native_view_group_sdk_super_request_disallow(self.as_reference(),disallow))
        }
    }
}
impl ViewParent {
    /// Original interface request on the actual returned parent, including ViewRootImpl.
    pub fn request_disallow_intercept_touch_event(&self,disallow:bool)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_parent_sdk_request_disallow(value:*const Reference,disallow:bool)->*mut c_void;}
        unsafe {
            check(native_view_parent_sdk_request_disallow(&self._object,disallow))
        }
    }
}

impl View<'_> {
    /// Original getLocalVisibleRect mutates the same Rect even on a failing parent callback.
    pub fn get_local_visible_rect(&self,rect:Option<&native_rect_client::Rect>)->Result<bool,CallbackFailure>{
        extern "C"{fn native_view_sdk_get_local_visible_rect(view:*const Reference,rect:*const Reference,out:*mut bool)->*mut c_void;}
        unsafe {
            let mut visible=false;
            check(native_view_sdk_get_local_visible_rect(self.as_reference(),
                rect.map_or(std::ptr::null(),|rect|rect.as_reference()),&mut visible))?;
            Ok(visible)
        }
    }
}


type OnLayout = dyn Fn(&View, [i32; 4], [i32; 4]) -> Result<(), CallbackFailure> + Send + Sync;

struct LayoutCallback(Box<OnLayout>);

/// Same original listener allocation for registration, dispatch and removal.
pub struct LayoutChangeListener(native_application_abi::SharedReference);

impl LayoutChangeListener {
    /// Creates one View.OnLayoutChangeListener object.
    pub fn new(
        callback: impl Fn(&View, [i32; 4], [i32; 4]) -> Result<(), CallbackFailure> + Send + Sync + 'static,
    ) -> Self {
        Self(unsafe { native_application_abi::SharedReference::from_owned(Reference::from_raw_parts(
            std::sync::Arc::into_raw(std::sync::Arc::new(LayoutCallback(Box::new(callback)))).cast(),
            retain_layout_callback,
            release_layout_callback,
        )) })
    }
}

// API: M:android.view.View#addOnLayoutChangeListener(android.view.View.OnLayoutChangeListener)
unsafe extern "C" fn retain_layout_callback(data: *const c_void) {
    std::sync::Arc::increment_strong_count(data.cast::<LayoutCallback>());
}

// API: M:android.view.View#removeOnLayoutChangeListener(android.view.View.OnLayoutChangeListener)
unsafe extern "C" fn release_layout_callback(data: *const c_void) {
    drop(std::sync::Arc::from_raw(data.cast::<LayoutCallback>()));
}

// API: M:android.view.View.OnLayoutChangeListener#onLayoutChange(android.view.View,int,int,int,int,int,int,int,int)
unsafe extern "C" fn fire_layout_change(
    data: *const c_void, view: *const Reference, bounds: *const i32, previous: *const i32,
) -> *mut c_void {
    let owner = &*data.cast::<LayoutCallback>();
    let incoming = &*view;
    let view = View::issue(incoming.clone(), incoming);
    (owner.0)(&view, bounds.cast::<[i32; 4]>().read(), previous.cast::<[i32; 4]>().read())
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
