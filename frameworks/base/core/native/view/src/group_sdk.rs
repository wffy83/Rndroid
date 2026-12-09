// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Original View/ViewGroup methods on the same complete hierarchy allocation.
use crate::native_view::{LayoutParamsObject, ViewObject, ViewReference};
use crate::native_view::object_owner::check_ui_owner;
use native_application_abi::Reference;

/// Updates the original traversal-after slot and notifies accessibility.
/// # Safety
/// Same serialized main View owner through its notification.
// API: M:android.view.View#setAccessibilityTraversalAfter(int)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_accessibility_traversal_after(
    value: *const Reference, id: i32,
) -> *mut c_void {
    error(crate::native_view::object_owner::with_receiver_read(value, |read|
        read.view().set_constructor_traversal(1, id)))
}
/// Original requestFocus() selects FOCUS_DOWN then the same allocation's virtual request.
/// # Safety
/// Complete original receiver on MAIN; output writable and no field lock spans the call.
// API: M:android.view.View#requestFocus()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_request_focus(value:*const Reference,output:*mut bool)->*mut c_void{
    error((||{let view=receiver(value)?;
        output.write(view.allocation()?.request_focus(130,None)?);Ok(())})())
}
use native_handler_runtime::CallbackFailure;
/// # Safety
/// Same original View receiver and UI owner with writable completion storage.
// API: M:android.view.View#requestAccessibilityFocus()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_request_accessibility_focus(value: *const Reference,
    output: *mut bool) -> *mut c_void {
    error(crate::native_view::object_owner::with_receiver_read(value, |read| {
        output.write(read.view().request_accessibility_focus(read)?);
        Ok(())
    }))
}
/// Original virtual View.setEnabled, including TextView's actual superclass.
/// # Safety
/// Same complete View/Context and serialized hierarchy owner through RETURN.
// API: M:android.view.View#setEnabled(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_enabled(input:*const Reference,enabled:bool)->*mut std::ffi::c_void{
    error(crate::native_view::object_owner::with_receiver_read(input,|read|read.receiver.allocation()?.set_enabled_in_read(enabled,read)))
}
/// # Safety
/// Same retained original View and serialized hierarchy owner through RETURN.
// API: M:android.view.View#setClickable(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_clickable(input:*const native_application_abi::Reference,
    clickable:bool)->*mut std::ffi::c_void{
    let result=(||{let receiver=crate::native_view::sdk::receiver(input)?;
        receiver.view().set_clickable(clickable)
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// The same rooted View and exclusive Boolean output are live through return.
// API: M:android.view.View#isClickable()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_is_clickable(value: *const Reference,
    output: *mut bool) -> *mut c_void {
    error(crate::native_view::object_owner::with_receiver_read(value, |read| {
        output.write(read.receiver.allocation()?.is_clickable()?);
        Ok(())
    }))
}
use std::{ffi::c_void,sync::Arc};
/// # Safety
/// Original same complete View/hierarchy through virtual RTL callbacks.
// API: M:android.view.View#setLayoutDirection(int)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_layout_direction(input:*const Reference,direction:i32)->*mut c_void{
    let result=(||{
        let receiver=crate::native_view::sdk::receiver(input)?;
        receiver.view().set_layout_direction(direction)
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original explicit superclass call on the SAME ViewGroup/WindowInsets.
/// # Safety
/// Complete same hierarchy, canonical nullable Insets and output on its owner.
// API: M:android.view.View#dispatchApplyWindowInsets(android.view.WindowInsets)
#[no_mangle]
pub unsafe extern "C" fn native_view_group_sdk_super_dispatch_insets(input:*const Reference,
    insets:Option<&super::object_abi::WindowInsetsValue>,present:*mut bool,output:*mut super::object_abi::WindowInsetsValue)->*mut c_void{
    let result=(||{let view=crate::native_view::sdk::receiver(input)?;
        let allocation=view.allocation()?;let group=allocation.inherited_group()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let insets=insets.map(|value| crate::native_window_insets::sdk::acquire_reference(value.as_reference())).transpose()?;
        let result=view.with_read(|read| group.dispatch_apply_window_insets_super(allocation.as_ref(),insets,Some(read)))?;
        present.write(result.is_some());if let Some(result)=result{output.write(crate::native_window_insets::sdk::issue_value(&result));}
        Ok::<_,CallbackFailure>(())})();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
unsafe fn receiver(value:*const Reference)->Result<ViewReference,CallbackFailure>{crate::native_view::sdk::receiver(value)}

/// # Safety
/// The original hierarchy and serialized graphics owner remain live through return.
// API: M:android.view.ViewGroup#setClipChildren(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_view_group_sdk_set_clip_children(value: *const Reference, enabled: bool)
    -> *mut c_void {
    error((|| receiver(value)?.allocation()?.inherited_group()
        .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?.set_clip_children(enabled))())
}

/// # Safety
/// The actual View and its original hierarchy owner survive all callbacks.
// API: M:android.view.View#setPaddingRelative(int,int,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_padding_relative(view: *const Reference,
    start: i32, top: i32, end: i32, bottom: i32) -> *mut c_void {
    error(crate::native_view::object_owner::with_receiver_read(view, |read|
        read.view().set_padding_relative(start, top, end, bottom)))
}
/// # Safety
/// Same complete receiver, nullable original controller result and UI owner.
// API: M:android.view.View#getWindowInsetsController()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_window_insets_controller(value:*const Reference,present:*mut bool,output:*mut Reference)->*mut c_void{
    error((||{let view=receiver(value)?;let controller=view.view().window_insets_controller_reference()?;
        present.write(controller.is_some());if let Some(controller)=controller{output.write(controller);}Ok(())})())
}
/// # Safety
/// Complete same View/source through its actual virtual focus operation.
// API: M:android.view.View#clearFocus()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_clear_focus(value:*const Reference)->*mut c_void{
    error((||{let view=receiver(value)?;view.allocation()?.clear_focus()})())
}
/// # Safety
/// Same actual View and four writable original-bound outputs.
// API: M:android.view.View#getLeft(), M:android.view.View#getTop(), M:android.view.View#getRight(), M:android.view.View#getBottom()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_bounds(value:*const Reference,output:*mut i32)->*mut c_void{
    error(crate::native_view::object_owner::capture_receiver(value).map(|view|std::ptr::copy_nonoverlapping(view.view().bounds().as_ptr(),output,4)))
}
/// # Safety
/// Same group/child and original hierarchy owner.
// API: M:android.view.ViewGroup#indexOfChild(android.view.View)
#[no_mangle]
pub unsafe extern "C" fn native_view_group_sdk_index_of_child(value:*const Reference,child:*const Reference,
    output:*mut i32)->*mut c_void{
    error((||{let view=receiver(value)?;let child=receiver(child)?;
        output.write(view.allocation()?.inherited_group().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .index_of_child(&child.allocation()?));Ok(())})())
}
/// # Safety
/// Original serialized complete hierarchy through selected child removal.
// API: M:android.view.ViewGroup#removeViewAt(int)
#[no_mangle]
pub unsafe extern "C" fn native_view_group_sdk_remove_view_at(value:*const Reference,index:i32)->*mut c_void{
    error((||{let view=receiver(value)?;view.allocation()?.inherited_group()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?.remove_view_at(index,Some(&view))})())
}
/// # Safety
/// Same complete actual parent through temporary-detach source retirement.
// API: M:android.view.ViewGroup#detachViewFromParent(int)
#[no_mangle]
pub unsafe extern "C" fn native_view_group_sdk_detach_view(value:*const Reference,index:i32)->*mut c_void{
    error((||{let view=receiver(value)?;check_ui_owner(view.view())?;view.allocation()?.inherited_group()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?.detach_view_from_parent(index)})())
}
/// # Safety
/// Same complete temporarily detached child, parent and original parameter object.
// API: M:android.view.ViewGroup#attachViewToParent(android.view.View,int,android.view.ViewGroup.LayoutParams)
#[no_mangle]
pub unsafe extern "C" fn native_view_group_sdk_attach_view(value:*const Reference,child:*const Reference,
    index:i32,params:*const Reference)->*mut c_void{
    error((||{let view=receiver(value)?;let child=receiver(child)?;
        check_ui_owner(view.view())?;check_ui_owner(child.view())?;
        let params_reference=params.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let params=crate::native_view::layout_params_sdk::receiver(params_reference)?;
        view.allocation()?.inherited_group().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .attach_view_to_parent(child.allocation()?,index,params)})())
}
/// # Safety
/// Same original detached child and parent through real detach/removal callbacks.
// API: M:android.view.ViewGroup#removeDetachedView(android.view.View,boolean)
#[no_mangle]
pub unsafe extern "C" fn native_view_group_sdk_remove_detached(value:*const Reference,child:*const Reference,
    animate:bool)->*mut c_void{
    error((||{let view=receiver(value)?;let child=receiver(child)?;
        check_ui_owner(view.view())?;check_ui_owner(child.view())?;
        view.allocation()?.inherited_group().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .remove_detached_view(child.allocation()?,animate,Some(&view),Some(&child))})())
}
/// # Safety
/// Same serialized View/HWUI owner and complete invalidation hierarchy.
// API: M:android.view.View#offsetTopAndBottom(int)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_offset_top_bottom(value:*const Reference,offset:i32)->*mut c_void{
    error(receiver(value).and_then(|view|view.view().offset_top_and_bottom(offset)))
}
/// # Safety
/// Same serialized View/HWUI owner and complete invalidation hierarchy.
// API: M:android.view.View#offsetLeftAndRight(int)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_offset_left_right(value:*const Reference,offset:i32)->*mut c_void{
    error(receiver(value).and_then(|view|view.view().offset_left_and_right(offset)))
}
/// # Safety
/// Same complete group and current focused child's original outward root.
// API: M:android.view.ViewGroup#getFocusedChild()
#[no_mangle]
pub unsafe extern "C" fn native_view_group_sdk_focused_child(value:*const Reference,
    present:*mut bool,output:*mut crate::native_view::object_abi::Object)->*mut c_void{
    error((||{let view=receiver(value)?;let child=view.allocation()?.inherited_group()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?.focused_child()?;
        present.write(child.is_some());if let Some(child)=child{output.write(crate::native_view::object_owner::result(child));}Ok(())})())
}
/// # Safety
/// Actual original group allocation, serialized hierarchy owner.
// API: M:android.view.ViewGroup#setDescendantFocusability(int)
#[no_mangle]
pub unsafe extern "C" fn native_view_group_sdk_set_descendant_focusability(value:*const Reference,flags:i32)->*mut c_void{
    error((||receiver(value)?.allocation()?.inherited_group().ok_or_else(native_throwable_sdk::null_pointer_failure)?
        .set_descendant_focusability(flags))())
}
/// # Safety
/// Same actual group and original serialized hierarchy owner.
// API: M:android.view.ViewGroup#setMotionEventSplittingEnabled(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_view_group_sdk_set_motion_event_splitting(value:*const Reference,split:bool)->*mut c_void{
    error((||{let view=receiver(value)?;view.allocation()?.inherited_group()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?.set_motion_event_splitting_enabled(split);Ok(())})())
}
/// # Safety
/// Actual same group, serialized original hierarchy owner and complete source.
// API: M:android.view.ViewGroup#setChildrenDrawingOrderEnabled(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_view_group_sdk_set_children_drawing_order_enabled(value:*const Reference,
    enabled:bool)->*mut c_void{
    error((||{let view=receiver(value)?;view.allocation()?.inherited_group()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?.set_children_drawing_order_enabled(enabled);Ok(())})())
}
/// Explicit original ViewGroup.onAttachedToWindow superclass, on the SAME allocation.
/// # Safety
/// Same whole attached hierarchy and original main owner.
// API: M:android.view.View#onAttachedToWindow()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_super_attached(value:*const Reference)->*mut c_void{
    error((||{let view=receiver(value)?;let allocation=view.allocation()?;
        // This SDK entry already owns the SAME complete API receiver. Keep
        // its source through the explicit super body and original CF boundary.
        let result=view.with_read(|read| match allocation.inherited_group(){Some(group)=>group.on_attached_to_window_super(allocation.as_ref(),read),
            None=>view.view().on_attached_to_window_super(allocation.as_ref(),read)});
        result})())
}
/// Explicit original ViewGroup.onDetachedFromWindow superclass (cached layout mode).
/// # Safety
/// Same whole attached hierarchy and original main owner.
// API: M:android.view.View#onDetachedFromWindow()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_super_detached(value:*const Reference)->*mut c_void{
    error((||{let view=receiver(value)?;if let Some(group)=view.allocation()?.inherited_group(){
        group.on_detached_from_window_super();}Ok(())})())
}
/// Original nullable getWindowToken, not getApplicationWindowToken.
/// # Safety
/// Same live View; success transfers one canonical Binder retention.
// API: M:android.view.View#getWindowToken()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_window_token(value:*const Reference,
    output:*mut *mut binder::unstable_api::AIBinder)->*mut c_void{
    use binder::unstable_api::AsNative;
    error((||{let view=crate::native_view::object_owner::capture_receiver(value)?;let token=view.view().get_window_token()?;
        let raw=token.map_or(std::ptr::null_mut(),|mut token|{
            extern "C"{fn AIBinder_incStrong(value:*mut binder::unstable_api::AIBinder);}
            let raw=token.as_native_mut();AIBinder_incStrong(raw);raw});
        output.write(raw);Ok(())})())
}
/// Same original View.getX/RenderNode, used by PagedView's transition offset.
/// # Safety
/// Live hierarchy owner and writable output; no field loan crosses HWUI.
// API: M:android.view.View#getX()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_get_x(value:*const Reference,output:*mut f32)->*mut c_void{
    error(crate::native_view::object_owner::capture_receiver(value).and_then(|view|{
        output.write(view.view().x()?); Ok(()) }))
}
/// Original visibility mutation and its real parent/layout invalidations.
/// # Safety
/// Same complete API View or selected original field and serialized UI owner;
/// retain its exact old receiver/pair and code through callbacks.
// API: M:android.view.View#setVisibility(int)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_visibility(value:*const Reference,visibility:i32)->*mut c_void{
    error(crate::native_view::object_owner::with_receiver_read(value,|read|read.view().set_visibility_in_read(visibility,read)))
}
/// Original View.setVisibility body for a subclass's explicit super call.
/// # Safety
/// Same receiver and original serialized hierarchy owner as setVisibility.
// API: M:android.view.View#setVisibility(int)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_visibility_super(value: *const Reference,
    visibility: i32) -> *mut c_void {
    error(crate::native_view::object_owner::with_receiver_read(value, |read|
        read.view().set_visibility_super_in_read(visibility, read)))
}
fn error(value:Result<(),CallbackFailure>)->*mut c_void {
    value.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original public removeAllViewsInLayout; state/callbacks remain ViewGroup's.
/// # Safety
/// Complete actual group and children remain rooted on the hierarchy owner.
// API: M:android.view.ViewGroup#removeAllViewsInLayout()
#[no_mangle]
pub unsafe extern "C" fn native_view_group_sdk_remove_all_in_layout(value:*const Reference)->*mut c_void{
    error((||{let view=receiver(value)?;
        view.allocation()?.inherited_group().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .remove_all_views_in_layout(Some(&view))})())
}
/// Original setHapticFeedbackEnabled flag setter.
/// # Safety
/// Same complete View and serialized hierarchy owner.
// API: M:android.view.View#setHapticFeedbackEnabled(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_haptic_feedback_enabled(value:*const Reference,enabled:bool)->*mut c_void{
    error(receiver(value).and_then(|view|view.view().set_flags(if enabled{0x10000000}else{0},0x10000000)))
}
/// Original View.performHapticFeedback(int,int), retaining the actual ViewRoot.
/// # Safety
/// Same valid View and serialized hierarchy owner, with writable result.
// API: M:android.view.View#performHapticFeedback(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_perform_haptic_feedback(
    value: *const Reference, effect: i32, flags: i32, output: *mut bool,
) -> *mut c_void {
    error(crate::native_view::object_owner::with_receiver_read(value, |read| {
        output.write(read.view().perform_haptic_feedback(effect, flags)?);
        Ok(())
    }))
}
/// Same original default-focus-highlight boolean, without a substitute Drawable.
/// # Safety
/// Same complete View on its hierarchy owner.
// API: M:android.view.View#setDefaultFocusHighlightEnabled(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_default_focus_highlight_enabled(value:*const Reference,enabled:bool)->*mut c_void{
    error(receiver(value).map(|view|view.view().set_default_focus_highlight_enabled(enabled)))
}
/// Explicit inherited View.onMeasure, not recursion into PagedView's override.
/// # Safety
/// Same complete receiver and original hierarchy owner.
// API: M:android.view.View#onMeasure(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_super_on_measure(value:*const Reference,width:i32,height:i32)->*mut c_void{
    error((||{let view=receiver(value)?;let allocation=view.allocation()?;
        view.view().on_measure_super(allocation.as_ref(),width,height)})())
}
/// Original public scrollTo body on this same View.
/// # Safety
/// Same original hierarchy owner and complete allocation.
// API: M:android.view.View#scrollTo(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_scroll_to(value:*const Reference,x:i32,y:i32)->*mut c_void{
    error(receiver(value).and_then(|view|view.allocation()?.scroll_to(x,y)))
}
/// Original ViewGroup.measureChildren/measureChild path and same LayoutParams.
/// # Safety
/// Same complete hierarchy owner through each child's actual virtual measure.
// API: M:android.view.ViewGroup#measureChildren(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_view_group_sdk_measure_children(value:*const Reference,width:i32,height:i32)->*mut c_void{
    error((||{let view=receiver(value)?;let allocation=view.allocation()?;
        let group=allocation.inherited_group().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let (children,count)=group.rooted_child_array()?;
        for index in 0..count{
            children.with_child(index,|child|{
                let child = child.inherited_view();
                if child.visibility() == 8 { return Ok(()); }
                measure_child(allocation.as_ref(), &child.reference()?, width, height)
            })?;
        }Ok(())
    })())
}

/// # Safety
/// Actual ViewGroup and child on their original serialized hierarchy owner.
// API: M:android.view.ViewGroup#measureChild(android.view.View,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_view_group_sdk_measure_child(
    parent: *const Reference, child: *const Reference, width: i32, height: i32,
) -> *mut c_void {
    error((|| {
        let parent = receiver(parent)?;
        let allocation = parent.allocation()?;
        allocation.inherited_group().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        measure_child(allocation.as_ref(), &receiver(child)?, width, height)
    })())
}

unsafe fn measure_child(parent: &dyn ViewObject, child: &ViewReference, width: i32, height: i32)
    -> Result<(), CallbackFailure> {
    if let Some(scroll) = parent.scroll_view_superclass() {
        return unsafe { scroll.measure_child(child, [width, height]) };
    }
    let params = child.view().layout_params().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let [left, top, right, bottom] = parent.inherited_view().padding();
    let (child_width, child_height) = params.size();
    child.measure(
        crate::native_view::ViewGroup::child_measure_spec(width, left.wrapping_add(right), child_width),
        crate::native_view::ViewGroup::child_measure_spec(height, top.wrapping_add(bottom), child_height),
    )
}
/// Original View flag setter, with its real drawing/layout invalidations.
/// # Safety
/// Same actual Full or selected functional View read on its hierarchy owner,
/// with the original target/old pairs retained through callbacks.
// API: M:android.view.View#setWillNotDraw(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_will_not_draw(value:*const Reference,enabled:bool)->*mut c_void{
    error(crate::native_view::object_owner::with_receiver_read(value,|read|read.view().set_will_not_draw_in_read(enabled,read)))
}
/// Original ViewGroup flag, not an APP mirrored clip state.
/// # Safety
/// Same complete ViewGroup on its hierarchy owner.
// API: M:android.view.ViewGroup#setClipToPadding(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_view_group_sdk_set_clip_to_padding(value:*const Reference,enabled:bool)->*mut c_void{
    error((||{let view=receiver(value)?;view.allocation()?.inherited_group()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?.set_clip_to_padding(enabled)})())
}
/// Original persistent drawing cache flag.
/// # Safety
/// Same complete ViewGroup and original serialized caller.
// API: M:android.view.ViewGroup#setAlwaysDrawnWithCacheEnabled(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_view_group_sdk_set_always_drawn_with_cache(value:*const Reference,enabled:bool)->*mut c_void{
    error((||{let view=receiver(value)?;view.allocation()?.inherited_group()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?.set_always_drawn_with_cache_enabled(enabled);Ok(())})())
}
/// Original Drawable.setCallback when its actual callback is this View. Only
/// the weak original callback field is stored by Drawable's allocating owner.
/// # Safety
/// Canonical Drawable/View references and their original serialized UI owner.
// API: M:android.graphics.drawable.Drawable#setCallback(android.graphics.drawable.Drawable.Callback)
#[no_mangle]
pub unsafe extern "C" fn native_drawable_sdk_set_view_callback(drawable:*const Reference,view:*const Reference)->*mut c_void{
    error((||{
        let drawable=drawable.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let drawable=crate::native_graphics_drawable::sdk::acquire(drawable)?;
        let view=view.as_ref().map(|view|receiver(view)).transpose()?;
        let callback=view.as_ref().map(|view|view.view().clone()as Arc<dyn crate::native_graphics_drawable::BackgroundDrawableCallback>);
        crate::native_graphics_drawable::borrow_instance(crate::native_view::construction::drawable_handle(&drawable)).set_callback(callback);
        Ok::<_,CallbackFailure>(())
    })())
}
/// Original protected View.verifyDrawable superclass, without invoking the
/// declaring class a second time from its explicit super call.
/// # Safety
/// Same complete View/non-null Drawable and original hierarchy owner.
// API: M:android.view.View#verifyDrawable(android.graphics.drawable.Drawable)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_verify_drawable_super(value:*const Reference,drawable:*const Reference,
    output:*mut bool)->*mut c_void{
    error((||{
        let view=receiver(value)?;
        let drawable=crate::native_graphics_drawable::sdk::acquire(drawable.as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let who = crate::native_view::construction::drawable_handle(&drawable);
        let allocation = view.allocation()?;
        let verified = match allocation.text_view_superclass() {
            Some(text) => text.verify_text_drawable_super(who)?,
            None => view.view().verify_drawable(who),
        };
        output.write(verified);
        Ok(())
    })())
}
struct ParentLease{
    _parent:Arc<dyn crate::native_view::ViewParent>,
    _source:native_application_abi::SourceLease,
}
/// Original removeView receiver accepts either its actual View API object or
/// the same resident ViewParent returned by getParent followed by a real cast.
/// # Safety
/// Original serialized hierarchy owner and complete parent/child API borrows.
// API: M:android.view.ViewGroup#removeView(android.view.View)
#[no_mangle]
pub unsafe extern "C" fn native_view_group_sdk_remove_view(value:*const Reference,child:*const Reference)->*mut c_void{
    error((||{
        let value=value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let (group,source)=if value.has_class(native_application_abi::ReferenceClass::VIEW_PARENT){
            let parent=&*value.as_ptr().cast::<ParentLease>();
            (parent._parent.inherited_group().ok_or_else(||native_throwable_sdk::class_cast_message(None))?,None)
        }else{
            let source=receiver(value)?;
            let group=source.allocation()?.inherited_group().ok_or_else(||native_throwable_sdk::class_cast_message(None))?;
            (group,Some(source))
        };
        let child=child.as_ref().map(|value|receiver(value)).transpose()?;
        let allocation=child.as_ref().map(|value|value.allocation()).transpose()?;
        group.remove_view(allocation,source.as_ref(),child.as_ref())
    })())
}
/// # Safety
/// Same original complete ViewGroup on its serialized hierarchy owner.
// API: M:android.view.ViewGroup#removeAllViews()
#[no_mangle]
pub unsafe extern "C" fn native_view_group_sdk_remove_all(value:*const Reference)->*mut c_void{
    error((||{let source=receiver(value)?;let owner=source.allocation()?;
        owner.inherited_group().ok_or_else(||native_throwable_sdk::class_cast_message(None))?
            .remove_all_views(Some(&source))})())
}
// API: M:android.view.View#getParent()
unsafe extern "C" fn retain_parent(data:*const c_void){Arc::increment_strong_count(data.cast::<ParentLease>());}
// API: M:android.view.View#getParent()
unsafe extern "C" fn release_parent(data:*const c_void){drop(Arc::from_raw(data.cast::<ParentLease>()));}
/// Original nullable ViewParent, retained with that SAME parent's source. The
/// accompanying identity is resident allocation metadata, not identityHashCode
/// or a fabricated View cast for ViewRootImpl.
/// # Safety
/// Same complete View/main hierarchy owner and writable result storage.
// API: M:android.view.View#getParent()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_parent(value:*const Reference,present:*mut bool,
    output:*mut Reference,identity:*mut usize,view_present:*mut bool,
    view_member:*mut crate::native_view::object_abi::Member)->*mut c_void{
    error((||{
        let view=receiver(value)?;let field=view.with_read(|read|read.parent_field_read())?;
        if let Some(field)=field{
            let parent=field.parent.clone();
            let source=parent.source_root_independent()?;
            // Actual constructor-issued View ancestry, not a class-name
            // check, a ViewRootImpl surrogate or a second getParent query.
            let member=parent.inherited_group().map(|group|group.view.reference())
                .transpose()?
                .map(crate::native_view::object_owner::result).map(|result|result.member);
            identity.write(parent.source_allocation_identity());
            view_present.write(member.is_some());if let Some(member)=member{view_member.write(member);}
            output.write(unsafe { Reference::from_class_parts(Arc::into_raw(Arc::new(ParentLease{_parent:parent,_source:source})).cast(),
                retain_parent,release_parent, native_application_abi::ReferenceClass::VIEW_PARENT) });
            present.write(true);
        }else{present.write(false);view_present.write(false);}
        Ok(())
    })())
}
/// Original View.setId field, including NO_ID; no APP id cache is maintained.
/// # Safety
/// Same original hierarchy owner and retained View API receiver.
// API: M:android.view.View#setId(int)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_id(value:*const Reference,id:i32)->*mut c_void{
    error(crate::native_view::object_owner::with_receiver_read(value,|read|{read.view().set_id(id);Ok(())}))
}
/// Original View.setScaleX; the RenderNode, invalidations and sanitation stay
/// in the existing View setter body, not in an APP transformation mirror.
/// # Safety
/// Same complete View/Context on the original main hierarchy owner.
// API: M:android.view.View#setScaleX(float)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_scale_x(value:*const Reference,scale:f32)->*mut c_void{
    error(crate::native_view::object_owner::with_receiver_read(value,|read|read.view().set_constructor_transform(crate::native_view::construction_properties::Transform::ScaleX,scale)))
}
/// Original View.setScaleY on the same actual RenderNode/receiver.
/// # Safety
/// Same complete View/main caller through invalidation and error release.
// API: M:android.view.View#setScaleY(float)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_scale_y(value:*const Reference,scale:f32)->*mut c_void{
    error(crate::native_view::object_owner::with_receiver_read(value,|read|read.view().set_constructor_transform(crate::native_view::construction_properties::Transform::ScaleY,scale)))
}
/// Original attached window visibility read, including the unattached GONE value.
/// # Safety
/// Same complete View/main caller and writable output.
// API: M:android.view.View#getWindowVisibility()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_window_visibility(value:*const Reference,output:*mut i32)->*mut c_void{
    error(crate::native_view::object_owner::capture_receiver(value).and_then(|view|{
        output.write(view.view().window_visibility()?); Ok(()) }))
}
/// Original ancestor traversal, not an APP visibility cache.
/// # Safety
/// Same complete View/hierarchy main caller and writable output.
// API: M:android.view.View#isShown()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_is_shown(value:*const Reference,output:*mut bool)->*mut c_void{
    error(receiver(value).and_then(|view|{output.write(view.view().is_shown()?);Ok(())}))
}
/// Original plain-String content description selected by the model label.
/// # Safety
/// Same View/source, borrowed immutable UTF16 input and original main owner.
// API: M:android.view.View#setContentDescription(CharSequence)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_content_description(value:*const Reference,text:*const u16,
    length:usize,present:bool,sequence:*const Reference)->*mut c_void{
    error(receiver(value).and_then(|view|{
        if let Some(sequence)=sequence.as_ref(){
            let input=crate::native_spannable::sdk::acquire(sequence)?;
            return view.with_read(|read| view.view().set_content_description_sequence(Some(input),Some(read)));
        }
        let input=present.then(||Arc::new(if length==0{Vec::new()}else{
            std::slice::from_raw_parts(text,length).to_vec()}));
        view.with_read(|read| view.view().set_content_description(input,Some(read)))
    }))
}
/// Inherited View.getResources returns its same mResources field, rather than
/// invoking Context.getResources again or selecting Application resources.
/// # Safety
/// Same live MAIN View with its already-held full receiver or explicit finite
/// field loan. This nonvirtual field copy invokes no APP callback and exports
/// only the independently retained Resources, never a View or field-loan source.
/// Output is consumed only after a successful present result.
// API: M:android.view.View#getResources()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_get_resources(value:*const Reference,present:*mut bool,
    output:*mut native_system_resources_client::ResourcesSdkView)->*mut c_void{
    error((||{
        let view=crate::native_view::object_owner::capture_receiver(value)?;
        let resources=view.view().fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).resources.clone();
        let resources=resources.map(|resources|resources.sdk_view(crate::native_system_resources::system_sdk_view)
            .map_err(|error|error.into_callback_failure())).transpose()?;
        present.write(resources.is_some());if let Some(resources)=resources{output.write(resources);}
        Ok(())
    })())
}
/// Same original protected dimension publication and optical-mode adjustment.
/// # Safety
/// Same complete allocation retained on its measurement/main owner.
// API: M:android.view.View#setMeasuredDimension(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_measured_dimension(value:*const Reference,width:i32,height:i32)
    ->*mut c_void{
    error((||{let view=receiver(value)?;let allocation=view.allocation()?;
        view.view().set_measured_dimension(allocation.as_ref(),width,height)})())
}
/// Original measured field getters, with the measured-state mask preserved.
/// # Safety
/// Same retained View and two writable output ints.
// API: M:android.view.View#getMeasuredWidth(), M:android.view.View#getMeasuredHeight()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_measured_size(value:*const Reference,output:*mut i32)->*mut c_void{
    error(receiver(value).map(|view|{output.write(view.view().measured_width());
        output.add(1).write(view.view().measured_height());}))
}

/// Original getChildCount, without a child-array snapshot.
/// # Safety
/// The same ViewGroup Full or functional field read, original main owner and
/// writable output remain live. Standard inputs keep their API acceptance.
// API: M:android.view.ViewGroup#getChildCount()
#[no_mangle]
pub unsafe extern "C" fn native_view_group_sdk_child_count(value:*const Reference,
    output:*mut i32)->*mut c_void {
    error(crate::native_view::object_owner::with_receiver_read(value,|read|{
        let group=read.receiver.allocation()?.inherited_group().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        output.write(group.child_count() as i32);Ok(())}))
}
/// Original getChildAt: selects the actual slot before source callbacks and returns null out of range.
/// # Safety
/// Same original main owner and uninitialized output, consumed only if present.
// API: M:android.view.ViewGroup#getChildAt(int)
#[no_mangle]
pub unsafe extern "C" fn native_view_group_sdk_child_at(value:*const Reference,index:i32,
    present:*mut bool,output:*mut crate::native_view::object_abi::Object)->*mut c_void {
    error((||{let view=receiver(value)?;
        let group=view.allocation()?.inherited_group().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        group.with_child_at_rooted(index as usize,|_child,source|{
            present.write(source.is_some());
            if let Some(source)=source{output.write(crate::native_view::object_owner::result(source.clone()));}
            Ok(())
        })
    })())
}
/// Synchronous getChildAt on the ViewGroup's hierarchy thread.
/// # Safety
/// The receiver must be an owner-issued View reference. `data` and `receive`
/// must be valid until return. The borrowed child is valid inside `receive`.
// API: M:android.view.ViewGroup#getChildAt(int)
#[no_mangle]
pub unsafe extern "C" fn native_view_group_sdk_with_child_at(value: *const Reference,
    index: i32, data: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const crate::native_view::object_abi::Object) -> *mut c_void)
    -> *mut c_void {
    error(crate::native_view::object_owner::with_receiver_read(value, |read| {
        crate::native_view::object_owner::check_ui_owner(read.view())?;
        let allocation = read.receiver.allocation()?;
        let group = allocation.inherited_group()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        group.with_child_at_loan(index as usize, read.receiver, |child| {
            let child = child.map(crate::native_view::object_owner::read_result);
            let failure = receive(data, child.as_ref().map_or(std::ptr::null(), |child| child));
            if failure.is_null() { Ok(()) } else {
                Err(CallbackFailure::from_owned_handle(failure))
            }
        })
    }))
}
/// Same actual nullable mLayoutParams allocation.
/// # Safety
/// Same original main owner and writable result, consumed only when present.
// API: M:android.view.View#getLayoutParams()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_layout_params(value:*const Reference,
    present:*mut bool,output:*mut Reference)->*mut c_void {
    error((||{let view=receiver(value)?;match view.view().layout_params(){
        None=>present.write(false),
        Some(crate::native_view::ViewLayoutParamsReference::Group(params))=>{
            output.write(crate::native_view::layout_params_sdk::reference(params)?);present.write(true);
        },
        Some(crate::native_view::ViewLayoutParamsReference::Window(_))=>{
            return Err(CallbackFailure::new(UnpairedWindowParams));
        },
    };Ok(())})())
}
/// Same actual WindowManager.LayoutParams allocation if `getLayoutParams() instanceof WindowManager.LayoutParams`.
/// # Safety
/// Same original view owner and writable result, consumed only when present.
// API: M:android.view.View#getLayoutParams()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_window_layout_params(value:*const Reference,
    present:*mut bool,output:*mut Reference)->*mut c_void {
    error((||{let view=receiver(value)?;
        crate::native_view::object_owner::check_ui_owner(view.view())?;
        match view.view().layout_params(){
        Some(crate::native_view::ViewLayoutParamsReference::Window(params))=>{
            output.write(params.as_reference());present.write(true);
        },
        _=>present.write(false),
    };Ok(())})())
}
/// Original public setLayoutParams, preserving null rejection before field replacement.
/// Accepts both ViewGroup.LayoutParams and WindowManager.LayoutParams.
/// # Safety
/// Same original serialized object and same parameter reference through all callbacks.
// API: M:android.view.View#setLayoutParams(android.view.ViewGroup.LayoutParams)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_layout_params(value:*const Reference,
    params:*const Reference)->*mut c_void {
    error((||{let view=receiver(value)?;
        crate::native_view::object_owner::check_ui_owner(view.view())?;
        if let Some(params) = params.as_ref() {
            if let Some(window_params) = crate::native_window_manager_layout_params::WindowAttributesReference::from_borrowed_reference(params) {
                return view.view().set_window_layout_params(&window_params);
            }
        }
        let params=params.as_ref().map(|params|crate::native_view::layout_params_sdk::receiver(params)).transpose()?;
        view.view().set_layout_params(params)
    })())
}
/// Original View.isAttachedToWindow, not an APP-side readiness flag.
/// # Safety
/// Same live View main owner and writable output.
// API: M:android.view.View#isAttachedToWindow()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_is_attached(value:*const Reference,output:*mut bool)->*mut c_void {
    error(receiver(value).map(|view|output.write(view.view().is_attached_to_window())))
}
/// Original getWidth/getHeight and padding field reads at the actual call site.
/// # Safety
/// Same View owner and six writable output ints.
// API: M:android.view.View#getWidth(), M:android.view.View#getHeight(), M:android.view.View#getPaddingLeft(), M:android.view.View#getPaddingTop(), M:android.view.View#getPaddingRight(), M:android.view.View#getPaddingBottom()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_geometry(value:*const Reference,output:*mut i32)->*mut c_void {
    error(crate::native_view::object_owner::capture_receiver(value).map(|view|{
        output.write(view.view().width());output.add(1).write(view.view().height());
        std::ptr::copy_nonoverlapping(view.view().padding().as_ptr(),output.add(2),4);
    }))
}

/// # Safety
/// The actual View/Context hierarchy and original serialized owner survive parent dispatch.
// API: M:android.view.View#getGlobalVisibleRect(android.graphics.Rect)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_global_visible_rect(value: *const Reference,
    bounds: *mut [i32; 4], visible: *mut bool) -> *mut c_void {
    let result = crate::native_view::object_owner::with_receiver_read(value, |read| {
        let [left, top, right, bottom] = *bounds;
        let mut rect = crate::native_rect::Rect { left, top, right, bottom };
        let result = read.view().global_visible_rect(Some(&mut rect), None);
        bounds.write([rect.left, rect.top, rect.right, rect.bottom]);
        visible.write(result?);
        Ok(())
    });
    error(result)
}
/// Original setPadding with the same resolution/invalidation side effects.
/// # Safety
/// The actual main View owner and four input ints remain live.
// API: M:android.view.View#setPadding(int,int,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_padding(value:*const Reference,input:*const i32)->*mut c_void {
    error(crate::native_view::object_owner::with_receiver_read(value,|read|read.view().set_padding([*input,*input.add(1),*input.add(2),*input.add(3)])))
}
/// Same View's explicit superclass padding body, without virtual redispatch.
/// # Safety
/// Original receiver/root and four live input ints through RETURN.
// API: M:android.view.View#setPadding(int,int,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_padding_super(value:*const Reference,input:*const i32)->*mut c_void {
    error(crate::native_view::object_owner::with_receiver_read(value,|read|read.view().set_padding_super([*input,*input.add(1),*input.add(2),*input.add(3)])))
}
/// Actual measure on the complete same subclass, not a call to a copied base.
/// # Safety
/// Original serialized hierarchy/component/image through callback and failure return.
// API: M:android.view.View#measure(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_measure(value:*const Reference,width:i32,height:i32)->*mut c_void {
    error(crate::native_view::object_owner::with_receiver_read(value,|read|read.measure(width,height)))
}
/// Actual original layout virtual dispatch on this same complete allocation.
/// # Safety
/// Original serialized hierarchy/component/image through callback and failure return.
// API: M:android.view.View#layout(int,int,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_layout(value:*const Reference,left:i32,top:i32,right:i32,bottom:i32)->*mut c_void {
    error(crate::native_view::object_owner::with_receiver_read(value,|read|read.receiver.allocation()?.layout_in_read(left,top,right,bottom,read)))
}

/// Original one-argument overload, including its distinct null-child failure
/// and virtual default-parameter construction before addView's field changes.
/// # Safety
/// Same complete parent/child and original hierarchy owner.
// API: M:android.view.ViewGroup#addView(android.view.View)
#[no_mangle]
pub unsafe extern "C" fn native_view_group_sdk_add_view_default(value:*const Reference,child:*const Reference)->*mut c_void{
    error((||{let view=receiver(value)?;let group=view.allocation()?.inherited_group()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let source=child.as_ref().map(|child|receiver(child)).transpose()?;
        let child=source.as_ref().map(|child|child.allocation()).transpose()?;
        group.add_view_default_in_source(child,source.as_ref(),Some(&view))})())
}
/// Original indexed overload, without an APP reconstruction of LayoutParams.
/// # Safety
/// Same complete group/child and original serialized owner.
// API: M:android.view.ViewGroup#addView(android.view.View,int)
#[no_mangle]
pub unsafe extern "C" fn native_view_group_sdk_add_view_at(value:*const Reference,child:*const Reference,index:i32)->*mut c_void{
    error((||{let view=receiver(value)?;let group=view.allocation()?.inherited_group()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let source=child.as_ref().map(|child|receiver(child)).transpose()?;
        let child=source.as_ref().map(|child|child.allocation()).transpose()?;
        group.add_view_at_in_source(child,index,source.as_ref(),Some(&view))})())
}
/// Same original accessibility mode setter and notification branch.
/// # Safety
/// Same complete actual View and original caller/root.
// API: M:android.view.View#setImportantForAccessibility(int)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_important_for_accessibility(value:*const Reference,mode:i32)->*mut c_void{
    error(receiver(value).and_then(|view|view.view().set_important_for_accessibility(mode)))
}
/// Same original explicit parameters overload; source rooting stays in ViewGroup.
/// # Safety
/// Complete parent/child and LayoutParams are owned on the actual main hierarchy.
// API: M:android.view.ViewGroup#addView(android.view.View,int,android.view.ViewGroup.LayoutParams)
#[no_mangle]
pub unsafe extern "C" fn native_view_group_sdk_add_view(value:*const Reference,child:*const Reference,
    index:i32,params:*const Reference)->*mut c_void {
    error((||{
        let view=receiver(value)?;
        let group=view.allocation()?.inherited_group().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let source=child.as_ref().map(|child|receiver(child)).transpose()?;
        let child=source.as_ref().map(|child|child.allocation()).transpose()?;
        let params:Arc<dyn LayoutParamsObject>=crate::native_view::layout_params_sdk::receiver(
            params.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        group.add_view_in_source(child,index,params,source.as_ref(),Some(&view))
    })())
}
#[derive(Debug)]
struct UnpairedWindowParams;
impl std::fmt::Display for UnpairedWindowParams{
    fn fmt(&self,out:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
        out.write_str("WindowManager.LayoutParams requires its original Window SDK facet")
    }
}
impl std::error::Error for UnpairedWindowParams{}

/// Original View.dispatchTouchEvent on its actual receiver, including a declared override.
/// # Safety
/// Same UI View/source and actual opaque Frame MotionEvent through callback RETURN.
// API: M:android.view.View#dispatchTouchEvent(android.view.MotionEvent)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_dispatch_touch_event(value:*const Reference,event:*const c_void,
    output:*mut bool)->*mut c_void {
    error(crate::native_view::object_owner::with_receiver_read(value,|read| {
        let event=event.cast::<crate::native_motion_event::MotionEvent>().as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        output.write(read.receiver.allocation()?.dispatch_touch_event(event)?);Ok(())
    }))
}
/// Original virtual View.onTouchEvent; widget native bodies stay in their owners.
/// # Safety
/// Same UI View/source and actual Frame event through RETURN.
// API: M:android.view.View#onTouchEvent(android.view.MotionEvent)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_on_touch_event(value:*const Reference,event:*const c_void,
    output:*mut bool)->*mut c_void {
    error(crate::native_view::object_owner::with_receiver_read(value,|read| {
        let event=event.cast::<crate::native_motion_event::MotionEvent>().as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        output.write(read.receiver.allocation()?.on_touch_event(event)?);Ok(())
    }))
}
/// Declaring APP invokes its actual native onTouchEvent superclass without redispatch.
/// # Safety
/// Same original UI receiver, borrowed event and selected native superclass.
// API: M:android.view.View#onTouchEvent(android.view.MotionEvent)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_super_on_touch_event(value:*const Reference,event:*const c_void,
    output:*mut bool)->*mut c_void {
    error(crate::native_view::object_owner::with_receiver_read(value,|read| {
        let event=event.cast::<crate::native_motion_event::MotionEvent>().as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        output.write(read.receiver.allocation()?.on_touch_event_super(event)?);Ok(())
    }))
}

/// Original Group superclass dispatch, preserving the actual derived onTouchEvent receiver.
/// # Safety
/// Same UI hierarchy, View source and borrowed Frame MotionEvent through RETURN.
// API: M:android.view.View#dispatchTouchEvent(android.view.MotionEvent)
#[no_mangle]
pub unsafe extern "C" fn native_view_group_sdk_super_dispatch_touch(value:*const Reference,event:*const c_void,output:*mut bool)->*mut c_void{
    error(crate::native_view::object_owner::with_receiver_read(value,|read|{
        let event=event.cast::<crate::native_motion_event::MotionEvent>().as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let receiver=read.receiver.allocation()?;
        let group=receiver.inherited_group().ok_or_else(||native_throwable_sdk::class_cast_message(None))?;
        output.write(group.dispatch_touch_event_super(receiver.as_ref(),event)?);Ok(())
    }))
}
/// Original virtual Group interception.
/// # Safety
/// Same UI Group/event/declaring code through callback RETURN.
// API: M:android.view.ViewGroup#onInterceptTouchEvent(android.view.MotionEvent)
#[no_mangle]
pub unsafe extern "C" fn native_view_group_sdk_intercept_touch(value:*const Reference,event:*const c_void,output:*mut bool)->*mut c_void{
    error(crate::native_view::object_owner::with_receiver_read(value,|read|{
        let event=event.cast::<crate::native_motion_event::MotionEvent>().as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        output.write(read.receiver.allocation()?.on_intercept_touch_event(event)?);Ok(())
    }))
}
/// Original native superclass interception, without APP redispatch.
/// # Safety
/// Same original UI receiver, event and selected native superclass.
// API: M:android.view.ViewGroup#onInterceptTouchEvent(android.view.MotionEvent)
#[no_mangle]
pub unsafe extern "C" fn native_view_group_sdk_super_intercept_touch(value:*const Reference,event:*const c_void,output:*mut bool)->*mut c_void{
    error(crate::native_view::object_owner::with_receiver_read(value,|read|{
        let event=event.cast::<crate::native_motion_event::MotionEvent>().as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        output.write(read.receiver.allocation()?.on_intercept_touch_event_super(event)?);Ok(())
    }))
}
/// Same getParent interface object (including Root), or actual ViewGroup receiver.
/// # Safety
/// Constructor-issued retained parent/View object on its original UI owner.
// API: M:android.view.ViewParent#requestDisallowInterceptTouchEvent(boolean), M:android.view.ViewGroup#requestDisallowInterceptTouchEvent(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_view_parent_sdk_request_disallow(value:*const Reference,disallow:bool)->*mut c_void{
    error((||{
        let value=value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let result=if value.has_class(native_application_abi::ReferenceClass::VIEW_PARENT){
            (*value.as_ptr().cast::<ParentLease>())._parent.request_disallow_intercept_touch_event(disallow)
        }else{receiver(value)?.allocation()?.request_disallow_intercept_touch_event(disallow)};
        result
    })())
}
/// Same original Group superclass flag store and ancestor notification.
/// # Safety
/// Same UI group/source through parent callback RETURN.
// API: M:android.view.ViewGroup#requestDisallowInterceptTouchEvent(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_view_group_sdk_super_request_disallow(value:*const Reference,disallow:bool)->*mut c_void{
    error(crate::native_view::object_owner::with_receiver_read(value,|read|{
        read.receiver.allocation()?.inherited_group().ok_or_else(||native_throwable_sdk::class_cast_message(None))?
            .request_disallow_intercept_super(disallow)
    }))
}

/// Reads the same View's FITS_SYSTEM_WINDOWS flag.
/// # Safety
/// The live View is borrowed on its original UI thread and output is writable.
// API: M:android.view.View#getFitsSystemWindows()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_get_fits_system_windows(value: *const Reference,
    output: *mut bool) -> *mut c_void {
    error(receiver(value).map(|view| {
        output.write(view.view().fits_system_windows());
    }))
}

/// Updates the original View flag using its existing setFlags path.
/// # Safety
/// The View and its enclosing source are retained on their original UI thread.
// API: M:android.view.View#setFitsSystemWindows(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_fits_system_windows(value: *const Reference,
    enabled: bool) -> *mut c_void {
    error(receiver(value).and_then(|view| {
        let flags = if enabled { 0x2 } else { 0 };
        view.view().set_flags(flags, 0x2)
    }))
}

/// Requests another insets dispatch through the original ViewParent.
/// # Safety
/// The View and its enclosing source are retained on their original UI thread.
// API: M:android.view.View#requestApplyInsets()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_request_apply_insets(value: *const Reference) -> *mut c_void {
    error(receiver(value).and_then(|view| view.view().request_apply_insets()))
}

/// Original `super.onKeyPreIme` for an APP subclass: the native superclass
/// virtual (for example TextView's text-action-mode Back handling), never the APP slot.
/// # Safety
/// The event pointer borrows a live Framework KeyEvent for this UI operation.
// API: M:android.view.View#onKeyPreIme(int,android.view.KeyEvent)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_super_on_key_pre_ime(value: *const Reference,
    code: i32, event: *const c_void, output: *mut bool) -> *mut c_void {
    error(crate::native_view::object_owner::with_receiver_read(value, |read| {
        let event = event.cast::<crate::native_key_event::KeyEvent>().as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        output.write(read.receiver.allocation()?.on_key_pre_ime(code, event)?);
        Ok(())
    }))
}

/// Original dispatchKeyEvent superclass call on the same View and focused child.
/// # Safety
/// The event pointer borrows a live Framework KeyEvent for this UI operation.
// API: M:android.view.View#dispatchKeyEvent(android.view.KeyEvent)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_super_dispatch_key_event(value: *const Reference,
    event: *const c_void, output: *mut bool) -> *mut c_void {
    error(crate::native_view::object_owner::with_receiver_read(value, |read| {
        let event = event.cast::<crate::native_key_event::KeyEvent>().as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        output.write(read.receiver.allocation()?.dispatch_key_event_super(event)?);
        Ok(())
    }))
}

/// # Safety
/// The original View and the writable flag remain live on the owner Looper.
// API: M:android.widget.Checkable#isChecked(), M:android.widget.Checkable#setChecked(boolean), M:android.widget.Checkable#toggle()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_checkable(view: *const Reference, operation: u8, value: *mut bool)
    -> *mut c_void {
    error((|| {
        let reference = unsafe { receiver(view)? };
        let receiver = reference.allocation()?;
        let supported = match operation {
            0 => match unsafe { super::checkable::get(receiver.as_ref())? } {
                Some(checked) => { unsafe { value.write(checked) }; true }
                None => false,
            },
            1 => unsafe { super::checkable::set(receiver.as_ref(), || Ok(value.read()))? },
            2 => unsafe { super::checkable::toggle(receiver.as_ref())? },
            _ => return Err(native_throwable_sdk::illegal_argument_message(None)),
        };
        if supported { Ok(()) } else { Err(native_throwable_sdk::class_cast_message(None)) }
    })())
}
