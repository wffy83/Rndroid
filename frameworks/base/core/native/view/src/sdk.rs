// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/view/View.java
//   Copyright (C) 2006 The Android Open Source Project

//! Public View operations on the resident original View and its complete allocation lease.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_view::{ViewPropertyAnimatorReference, ViewReference};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;

/// # Safety
/// The View stays live on its original Looper through drawable initialization.
// API: M:android.view.View#setScrollIndicators(int), M:android.view.View#setScrollIndicators(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_scroll_indicators(
    view: *const Reference, indicators: i32, mask: i32,
) -> *mut c_void {
    unsafe {
        super::object_owner::with_receiver_read(view, |read| {
            read.view().set_scroll_indicators(indicators, mask)
        })
    }.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// # Safety
/// The View is live on its owner Looper and the result slot is writable.
// API: M:android.view.View#getScrollIndicators()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_scroll_indicators(
    view: *const Reference, output: *mut i32,
) -> *mut c_void {
    unsafe {
        super::object_owner::with_receiver_read(view, |read| {
            output.write(read.view().scroll_indicators());
            Ok(())
        })
    }.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// # Safety
/// The same View remains live on its owner Looper.
// API: M:android.view.View#setHorizontalFadingEdgeEnabled(boolean), M:android.view.View#setVerticalFadingEdgeEnabled(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_fading_edge_enabled(
    view: *const Reference, horizontal: bool, enabled: bool,
) -> *mut c_void {
    unsafe {
        super::object_owner::with_receiver_read(view, |read| {
            read.view().set_fading_edge_enabled(horizontal, enabled)
        })
    }.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// # Safety
/// The View remains live on its owner Looper and the output slot is writable.
// API: M:android.view.View#isHorizontalFadingEdgeEnabled(), M:android.view.View#isVerticalFadingEdgeEnabled()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_fading_edge_enabled(
    view: *const Reference, horizontal: bool, output: *mut bool,
) -> *mut c_void {
    unsafe {
        super::object_owner::with_receiver_read(view, |read| {
            output.write(read.view().fading_edge_enabled(horizontal));
            Ok(())
        })
    }.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// # Safety
/// The View remains live on its owner Looper and the output slot is writable.
// API: M:android.view.View#getHorizontalFadingEdgeLength(), M:android.view.View#getVerticalFadingEdgeLength()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_fading_edge_length(
    view: *const Reference, horizontal: bool, output: *mut i32,
) -> *mut c_void {
    unsafe {
        super::object_owner::with_receiver_read(view, |read| {
            output.write(read.view().fading_edge_length(horizontal));
            Ok(())
        })
    }.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// # Safety
/// The View remains live on its owner Looper.
// API: M:android.view.View#setFadingEdgeLength(int)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_fading_edge_length(
    view: *const Reference, length: i32,
) -> *mut c_void {
    unsafe {
        super::object_owner::with_receiver_read(view, |read| read.view().set_fading_edge_length(length))
    }.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// # Safety
/// The same View and writable bounds remain live on the View's original owner.
// API: M:android.view.View#getWindowVisibleDisplayFrame(android.graphics.Rect)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_window_visible_display_frame(
    view: *const Reference, output: *mut [i32; 4],
) -> *mut c_void {
    super::object_owner::with_receiver_read(view, |read| {
        let rect = read.view().window_display_frame(true)?;
        output.write([rect.left, rect.top, rect.right, rect.bottom]);
        Ok(())
    }).err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// # Safety
/// The same View receiver is live on its owner Looper.
// API: M:android.view.View#setScrollBarStyle(int), M:android.view.View#setVerticalScrollbarPosition(int)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_scrollbar_geometry(
    view: *const Reference, position: bool, value: i32,
) -> *mut c_void {
    super::object_owner::with_receiver_read(view, |read| {
        read.receiver.allocation()?.set_scrollbar_geometry(position, value)
    }).err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// # Safety
/// The View is live on its owner Looper and the output slot is writable.
// API: M:android.view.View#getScrollBarStyle(), M:android.view.View#getVerticalScrollbarPosition(), M:android.view.View#getVerticalScrollbarWidth()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_scrollbar_geometry(
    view: *const Reference, output: *mut i32, property: i32,
) -> *mut c_void {
    super::object_owner::with_receiver_read(view, |read| {
        let view = read.view();
        let value = match property {
            0 => view.scrollbar_style_and_position().0,
            1 => view.scrollbar_style_and_position().1,
            2 => view.scrollbar_size(true)?,
            _ => return Err(native_throwable_sdk::illegal_argument_message(None)),
        };
        output.write(value);
        Ok(())
    }).err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Original ViewGroup focusability bits on the SAME group allocation.
/// # Safety
/// The actual original ViewGroup receiver remains resident through RETURN.
// API: M:android.view.ViewGroup#getDescendantFocusability()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_descendant_focusability(input:*const Reference,output:*mut i32)->*mut c_void{
    crate::native_view::object_owner::with_receiver_read(input,|read|{output.write(read.receiver.allocation()?.inherited_group().ok_or_else(native_throwable_sdk::null_pointer_failure)?.descendant_focusability());Ok(())}).err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original getSuggestedMinimumWidth, including the actual background minimum.
/// # Safety
/// Same complete receiver/Drawable source on its serialized hierarchy owner.
// API: M:android.view.View#getSuggestedMinimumWidth()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_suggested_minimum_width(input:*const Reference,output:*mut i32)->*mut c_void{
    crate::native_view::object_owner::with_receiver_read(input,|read|{output.write(read.view().suggested_minimum_width()?);Ok(())}).err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original static getDefaultSize and the SAME Frame MeasureSpec policy.
// API: M:android.view.View#getDefaultSize(int,int)
#[no_mangle]
pub extern "C" fn native_view_sdk_default_size(size:i32,spec:i32)->i32{
    crate::native_view::measurement::default_size(size,spec)
}
/// Same actual View allocation's default Object.hashCode.
/// # Safety
/// The original receiver and its reference remain live through the call.
// API: M:java.lang.Object#hashCode()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_identity_hash_code(input:*const Reference,output:*mut i32)->*mut c_void{
    receiver(input).map(|view| output.write(view.view().object_identity_hash_code()))
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Original same-View selection and its real drawable/hierarchy notifications.
/// # Safety
/// Complete original receiver, actual hierarchy caller and code root.
// API: M:android.view.View#setSelected(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_selected(input:*const Reference,selected:bool)->*mut c_void{
    crate::native_view::object_owner::with_receiver_read(input,|read|read.receiver.allocation()?.set_selected(selected)).err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original copy of a nullable Rect into this View's private mClipBounds.
/// # Safety
/// Same original graphics/hierarchy caller and retained actual Rect argument.
// API: M:android.view.View#setClipBounds(android.graphics.Rect)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_clip_bounds(input:*const Reference,bounds:*const Reference)->*mut c_void{
    let result=crate::native_view::object_owner::with_receiver_read(input,|read|{
        let bounds=bounds.as_ref().map(|bounds|crate::native_rect_sdk_owner::acquire(bounds)).transpose()?;
        let bounds=bounds.as_ref().map(|bounds|*bounds.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        read.view().set_clip_bounds(bounds)
    });result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original View superclass onApplyWindowInsets, not an identity return.
/// # Safety
/// Same receiver/context and canonical nullable WindowInsets through RETURN.
// API: M:android.view.View#onApplyWindowInsets(android.view.WindowInsets)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_super_on_apply_insets(input:*const Reference,insets:Option<&super::object_abi::WindowInsetsValue>,
    present:*mut bool,output:*mut super::object_abi::WindowInsetsValue)->*mut c_void{
    let result=(||{let view=receiver(input)?;
        let insets=insets.map(|value| crate::native_window_insets::sdk::acquire_reference(value.as_reference())).transpose()?;
        let result=view.view().on_apply_window_insets_super(view.allocation()?.as_ref(),insets)?;
        present.write(result.is_some());if let Some(result)=result{output.write(crate::native_window_insets::sdk::issue_value(&result));}
        Ok::<_,CallbackFailure>(())})();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// # Safety
/// Same actual hierarchy owner; no APP-side scrollbar state is inferred.
// API: M:android.view.View#awakenScrollBars()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_awaken_scroll_bars(input:*const Reference,output:*mut bool)->*mut c_void{
    crate::native_view::object_owner::with_receiver_read(input,|read|{output.write(read.view().awaken_scroll_bars()?);Ok(())}).err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same complete attached View/Root and writable owned nullable result slots.
// API: M:android.view.View#getRootWindowInsets()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_root_window_insets(input:*const Reference,present:*mut bool,
    output:*mut super::object_abi::WindowInsetsValue)->*mut c_void{
    let result=(||{let view=receiver(input)?;let insets=view.view().get_root_window_insets()?;
        present.write(insets.is_some());if let Some(insets)=insets{
            output.write(crate::native_window_insets::sdk::issue_value(&insets));}Ok::<_,CallbackFailure>(())})();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

unsafe fn scroll_metric(input:*const Reference,output:*mut i32,
    query:impl FnOnce(&dyn crate::native_view::ViewObject)->Result<i32,CallbackFailure>)->*mut c_void{
    crate::native_view::object_owner::with_receiver_read(input,|read|{output.write(query(read.receiver.allocation()?.as_ref())?);Ok(())}).err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

unsafe fn horizontal_scroll_super(input: *const Reference, output: *mut i32,
    query: impl FnOnce(&super::View) -> i32) -> *mut c_void {
    super::object_owner::with_receiver_read(input, |read| {
        output.write(query(read.view()));
        Ok(())
    }).err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original computeHorizontalScrollRange dispatch on the same allocation.
/// # Safety
/// Same original hierarchy owner, retained View and writable integer output.
// API: M:android.view.View#computeHorizontalScrollRange()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_compute_horizontal_scroll_range(input:*const Reference,output:*mut i32)->*mut c_void{
    scroll_metric(input,output,|view|view.compute_horizontal_scroll_range())
}
/// Original computeHorizontalScrollOffset dispatch on the same allocation.
/// # Safety
/// Same original hierarchy owner, retained View and writable integer output.
// API: M:android.view.View#computeHorizontalScrollOffset()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_compute_horizontal_scroll_offset(input:*const Reference,output:*mut i32)->*mut c_void{
    scroll_metric(input,output,|view|view.compute_horizontal_scroll_offset())
}
/// Original computeHorizontalScrollExtent dispatch on the same allocation.
/// # Safety
/// Same original hierarchy owner, retained View and writable integer output.
// API: M:android.view.View#computeHorizontalScrollExtent()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_compute_horizontal_scroll_extent(input:*const Reference,output:*mut i32)->*mut c_void{
    scroll_metric(input,output,|view|view.compute_horizontal_scroll_extent())
}
/// Original computeVerticalScrollRange dispatch on the same allocation.
/// # Safety
/// Same original hierarchy owner, retained View and writable integer output.
// API: M:android.view.View#computeVerticalScrollRange()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_compute_vertical_scroll_range(input:*const Reference,output:*mut i32)->*mut c_void{
    scroll_metric(input,output,|view|view.compute_vertical_scroll_range())
}
/// Original computeVerticalScrollOffset dispatch on the same allocation.
/// # Safety
/// Same original hierarchy owner, retained View and writable integer output.
// API: M:android.view.View#computeVerticalScrollOffset()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_compute_vertical_scroll_offset(input:*const Reference,output:*mut i32)->*mut c_void{
    scroll_metric(input,output,|view|view.compute_vertical_scroll_offset())
}
/// Original computeVerticalScrollExtent dispatch on the same allocation.
/// # Safety
/// Same original hierarchy owner, retained View and writable integer output.
// API: M:android.view.View#computeVerticalScrollExtent()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_compute_vertical_scroll_extent(input:*const Reference,output:*mut i32)->*mut c_void{
    scroll_metric(input,output,|view|view.compute_vertical_scroll_extent())
}
/// Original computeHorizontalScrollRange native superclass body on the same allocation.
/// # Safety
/// Same original hierarchy owner, retained View and writable integer output.
// API: M:android.view.View#computeHorizontalScrollRange()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_super_compute_horizontal_scroll_range(input:*const Reference,output:*mut i32)->*mut c_void{
    horizontal_scroll_super(input, output, super::View::width)
}
/// Original computeHorizontalScrollOffset native superclass body on the same allocation.
/// # Safety
/// Same original hierarchy owner, retained View and writable integer output.
// API: M:android.view.View#computeHorizontalScrollOffset()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_super_compute_horizontal_scroll_offset(input:*const Reference,output:*mut i32)->*mut c_void{
    horizontal_scroll_super(input, output, |view| view.scroll()[0])
}
/// Original computeHorizontalScrollExtent native superclass body on the same allocation.
/// # Safety
/// Same original hierarchy owner, retained View and writable integer output.
// API: M:android.view.View#computeHorizontalScrollExtent()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_super_compute_horizontal_scroll_extent(input:*const Reference,output:*mut i32)->*mut c_void{
    horizontal_scroll_super(input, output, super::View::width)
}
/// Original computeVerticalScrollRange native superclass body on the same allocation.
/// # Safety
/// Same original hierarchy owner, retained View and writable integer output.
// API: M:android.view.View#computeVerticalScrollRange()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_super_compute_vertical_scroll_range(input:*const Reference,output:*mut i32)->*mut c_void{
    scroll_metric(input,output,|view|view.compute_vertical_scroll_range_super())
}
/// Original computeVerticalScrollOffset native superclass body on the same allocation.
/// # Safety
/// Same original hierarchy owner, retained View and writable integer output.
// API: M:android.view.View#computeVerticalScrollOffset()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_super_compute_vertical_scroll_offset(input:*const Reference,output:*mut i32)->*mut c_void{
    scroll_metric(input,output,|view|view.compute_vertical_scroll_offset_super())
}
/// Original computeVerticalScrollExtent native superclass body on the same allocation.
/// # Safety
/// Same original hierarchy owner, retained View and writable integer output.
// API: M:android.view.View#computeVerticalScrollExtent()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_super_compute_vertical_scroll_extent(input:*const Reference,output:*mut i32)->*mut c_void{
    scroll_metric(input,output,|view|view.compute_vertical_scroll_extent_super())
}
/// # Safety
/// Same retained View and writable original two-int coordinate projection.
// API: M:android.view.View#getScrollX(), M:android.view.View#getScrollY()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_scroll(input:*const Reference,output:*mut i32)->*mut c_void{
    crate::native_view::object_owner::capture_receiver(input).map(|view|std::ptr::copy_nonoverlapping(view.view().scroll().as_ptr(),output,2))
        .err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Complete actual View/declaring payload on its original hierarchy owner.
// API: M:android.view.View#onScrollChanged(int,int,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_on_scroll_changed(input:*const Reference,x:i32,y:i32,old_x:i32,old_y:i32)->*mut c_void{
    crate::native_view::object_owner::with_receiver_read(input,|read|read.view().on_scroll_changed([x,y],[old_x,old_y])).err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same serialized View/parent through Animation.detach and invalidation.
// API: M:android.view.View#clearAnimation()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_clear_animation(input:*const Reference)->*mut c_void{
    crate::native_view::object_owner::with_receiver_read(input,|read|read.view().clear_animation()).err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// # Safety
/// Same complete View and writable result. Detached really returns null.
// API: M:android.view.View#getDisplay()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_display(input:*const Reference,present:*mut bool,
    output:*mut native_display_client::Display)->*mut c_void{
    let result=(||{let view=receiver(input)?;
        let display=view.view().attach_info().and_then(|attach|attach.display.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone());
        present.write(display.is_some());if let Some(display)=display{output.write(display);}
        Ok::<_,CallbackFailure>(())})();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same actual allocation, including ViewGroup's original child state count.
// API: M:android.view.View#hasTransientState()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_has_transient_state(input:*const Reference,output:*mut bool)->*mut c_void{
    receiver(input).and_then(|view|view.with_allocation(|allocation|{output.write(allocation.has_transient_state());Ok(())})).err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same original actual runtime class, not an SDK-side cached false flag.
// API: M:android.view.View#isInEditMode()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_is_in_edit_mode(input:*const Reference,output:*mut bool)->*mut c_void{
    receiver(input).and_then(|view|view.with_allocation(|allocation|{output.write(allocation.is_in_edit_mode());Ok(())})).err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Actual original View/RenderNode on its serialized staging owner.
// API: M:android.view.View#getMatrix()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_matrix(input:*const Reference,output:*mut Reference)->*mut c_void{
    let result=(||{let view=receiver(input)?;output.write(crate::native_graphics_matrix_client::sdk::reference(view.view().get_matrix()?));
        Ok::<_,CallbackFailure>(())})();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// # Safety
/// Canonical retained View, original hierarchy owner and writable output.
// API: M:android.view.View#isLayoutRequested()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_is_layout_requested(input:*const Reference,out:*mut bool)->*mut c_void{
    crate::native_view::object_owner::capture_receiver(input).map(|view|out.write(view.view().is_layout_requested())).err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same actual View and writable primitive output.
// API: M:android.view.View#getMinimumWidth()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_minimum_width(input:*const Reference,out:*mut i32)->*mut c_void{
    crate::native_view::object_owner::capture_receiver(input).map(|view|out.write(view.view().minimum_width())).err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same actual View and writable primitive output.
// API: M:android.view.View#getMinimumHeight()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_minimum_height(input:*const Reference,out:*mut i32)->*mut c_void{
    receiver(input).and_then(|view|view.with_allocation(|allocation|{out.write(allocation.minimum_height());Ok(())})).err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same actual View on its serialized hierarchy owner.
// API: M:android.view.View#setMinimumHeight(int)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_minimum_height(input: *const Reference, height: i32) -> *mut c_void {
    crate::native_view::object_owner::with_receiver_read(input, |read| read.view().set_minimum_height(height))
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same actual View on its serialized hierarchy/RenderNode owner.
// API: M:android.view.View#setElevation(float)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_elevation(input: *const Reference, elevation: f32) -> *mut c_void {
    crate::native_view::object_owner::with_receiver_read(input, |read| read.view().set_elevation(elevation))
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same actual View on its serialized hierarchy/RenderNode owner.
// API: M:android.view.View#setClipToOutline(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_clip_to_outline(input: *const Reference, clip: bool) -> *mut c_void {
    crate::native_view::object_owner::with_receiver_read(input, |read| read.view().set_clip_to_outline(clip))
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same complete concrete View on its original virtual-query owner.
// API: M:android.view.View#getLayoutDirection()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_layout_direction(input:*const Reference,out:*mut i32)->*mut c_void{
    receiver(input).and_then(|view|view.with_allocation(|allocation|{out.write(allocation.get_layout_direction()?);Ok(())})).err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same complete actual View and original hierarchy owner.
// API: M:android.view.View#hasFocus()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_has_focus(input:*const Reference,out:*mut bool)->*mut c_void{
    receiver(input).and_then(|view|view.with_allocation(|allocation|{out.write(allocation.has_focus());Ok(())})).err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same rooted live hierarchy through original descendant queries.
// API: M:android.view.View#hasFocusable()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_has_focusable(input:*const Reference,out:*mut bool)->*mut c_void{
    receiver(input).and_then(|view|view.with_allocation(|allocation|{out.write(allocation.has_focusable()?);Ok(())})).err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// # Safety
/// Same actual View and complete Context source through original setter.
// API: M:android.view.View#setScrollContainer(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_scroll_container(input:*const Reference,value:bool)->*mut c_void{
    crate::native_view::object_owner::with_receiver_read(input,|read|read.receiver.receiver.inherited_view().set_scroll_container(value)).err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same View MAIN owner through original setFlags callbacks.
// API: M:android.view.View#setFocusableInTouchMode(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_focusable_in_touch_mode(input:*const Reference,value:bool)->*mut c_void{
    crate::native_view::object_owner::with_receiver_read(input,|read|read.view().set_focusable_in_touch_mode(value)).err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Canonical retained View and writable output.
// API: M:android.view.View#getOverScrollMode()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_over_scroll_mode(input:*const Reference,out:*mut i32)->*mut c_void{
    crate::native_view::object_owner::capture_receiver(input).map(|view|out.write(view.view().over_scroll_mode())).err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Canonical retained View and writable output.
// API: M:android.view.View#getImportantForAutofill()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_important_for_autofill(input:*const Reference,out:*mut i32)->*mut c_void{
    crate::native_view::object_owner::capture_receiver(input).map(|view|out.write(view.view().important_for_autofill())).err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Canonical View on its original serialized field owner.
// API: M:android.view.View#setImportantForAutofill(int)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_important_for_autofill(input:*const Reference,value:i32)->*mut c_void{
    receiver(input).map(|view|view.view().set_important_for_autofill(value)).err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Canonical retained View and writable output.
// API: M:android.view.View#getImportantForAccessibility()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_important_for_accessibility(input:*const Reference,out:*mut i32)->*mut c_void{
    crate::native_view::object_owner::capture_receiver(input).map(|view|out.write(view.view().important_for_accessibility())).err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Canonical actual View and original debug/Theme call owner.
// API: M:android.view.View#saveAttributeDataForStyleable(android.content.Context,int[],android.util.AttributeSet,android.content.res.TypedArray,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_save_attribute_data_for_styleable(input:*const Reference)->*mut c_void{
    receiver(input).and_then(|view|view.view().save_attribute_data_for_styleable()).err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Original View(Context, AttributeSet) superclass allocation. Declaring-class
/// metadata is issued by the SAME loaded image; it is not a class name registry.
/// # Safety
/// Context/parser/declared methods are same-version borrowed API arguments on
/// their original main owner. The code lease is resident before any APP retain.
// API: C:android.view.View#<init>(android.content.Context,android.util.AttributeSet)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_new(
    context: *const crate::native_view::object_abi::ConstructorContext,
    attributes: *const native_system_resources_client::XmlParserSdkView,
    class_name: *const u16, class_name_length: usize,
    declared: *const crate::native_view::class_abi::ClassOperations,
    output: *mut crate::native_view::object_abi::Object) -> *mut c_void {
    native_view_sdk_new_with_style(context, attributes, 0, class_name, class_name_length,
        declared, output)
}

/// Same constructor with the original defStyleAttr selected by the subclass.
/// # Safety
/// The original retained Context/parser and declaring operations survive construction.
// API: C:android.view.View#<init>(android.content.Context,android.util.AttributeSet,int)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_new_with_style(
    context: *const crate::native_view::object_abi::ConstructorContext,
    attributes: *const native_system_resources_client::XmlParserSdkView,
    def_style_attribute: u32,
    class_name: *const u16, class_name_length: usize,
    declared: *const crate::native_view::class_abi::ClassOperations,
    output: *mut crate::native_view::object_abi::Object) -> *mut c_void {
    let result = (|| {
        let arguments = crate::native_view::constructor_context::arguments(&*context)?;
        let constructed=(||{
        let class = constructor_class(declared, &*arguments.context)?;
        struct Methods(Option<std::sync::Arc<crate::native_view::ApplicationClass>>);
        impl crate::native_view::ViewConstructorOverrides for Methods {
            fn application_class(&self) -> Option<std::sync::Arc<crate::native_view::ApplicationClass>> {
                self.0.clone()
            }
            fn is_frame_layout(&self) -> bool { false }
            unsafe fn on_scroll_changed(&self,view:&crate::native_view::View,position:[i32;2],old:[i32;2])
                ->Result<(),CallbackFailure>{
                let allocation=crate::native_view::ViewObject::inherited_view(view);
                self.0.as_ref().and_then(|class|class.on_scroll_changed(&allocation,position,old))
                    .unwrap_or_else(||view.on_constructor_scroll_changed(position,old))
            }
            fn on_set_alpha(&self, view: &crate::native_view::View, alpha: i32)
                -> Result<bool, CallbackFailure> {
                let view = crate::native_view::ViewObject::inherited_view(view);
                self.0.as_ref().and_then(|class| unsafe { class.on_set_alpha(&view, alpha) })
                    .unwrap_or(Ok(false))
            }
            unsafe fn set_background(&self, view: &std::sync::Arc<crate::native_view::View>,
                background: Option<crate::native_view::DrawableReference>) -> Result<(), CallbackFailure> {
                view.set_background_drawable(background)
            }
            unsafe fn set_foreground_gravity(&self, view: &std::sync::Arc<crate::native_view::View>, gravity: i32)
                -> Result<(), CallbackFailure> { view.set_foreground_gravity(gravity) }
        }
        let mut parser = constructor_attributes(attributes)?;
        let source = parser.as_ref().map_or(0, |parser| parser.source_resource_id());
        let view = crate::native_view::View::new_styled_with_style_and_overrides(arguments.context,
            std::slice::from_raw_parts(class_name, class_name_length),
            &crate::native_view::ConstructorResources::framework(), parser.as_mut(), source,
            [def_style_attribute, 0], &Methods(class))?;
        let allocation: std::sync::Arc<dyn crate::native_view::ViewObject> = view.clone();
        view.bind_allocation(&allocation);
        Ok::<_, CallbackFailure>(crate::native_view::object_owner::result(view.reference()?))
        })()?;
        Ok::<_,CallbackFailure>(constructed)
    })();
    match result {
        Ok(value) => { output.write(value); std::ptr::null_mut() }
        Err(error) => error.into_owned_handle(),
    }
}

/// Actual ViewGroup superclass constructor of the declaring APP class. It is
/// not replaced by View or FrameLayout; the same group's real children/layout
/// methods and original styled View/ViewGroup construction remain authoritative.
/// # Safety
/// Same main constructor Context, XML cursor, declaring methods/code and output.
// API: C:android.view.ViewGroup#<init>(android.content.Context,android.util.AttributeSet,int), C:android.view.ViewGroup#<init>(android.content.Context)
#[no_mangle]
pub unsafe extern "C" fn native_view_group_sdk_new(
    context:*const crate::native_view::object_abi::ConstructorContext,
    attributes:*const native_system_resources_client::XmlParserSdkView,def_style_attribute:u32,
    class_name:*const u16,class_name_length:usize,declared:*const crate::native_view::class_abi::ClassOperations,
    output:*mut crate::native_view::object_abi::Object)->*mut c_void{
    let result=(||{
        let arguments=crate::native_view::constructor_context::arguments(&*context)?;
        let constructed=(||{
        let class=constructor_class(declared, &*arguments.context)?;
        struct Methods(Option<std::sync::Arc<crate::native_view::ApplicationClass>>);
        impl crate::native_view::ViewConstructorOverrides for Methods{
            fn application_class(&self)->Option<std::sync::Arc<crate::native_view::ApplicationClass>>{self.0.clone()}
            fn is_frame_layout(&self)->bool{false}
            unsafe fn on_scroll_changed(&self,view:&crate::native_view::View,position:[i32;2],old:[i32;2])
                ->Result<(),CallbackFailure>{
                let allocation=crate::native_view::ViewObject::inherited_view(view);
                self.0.as_ref().and_then(|class|class.on_scroll_changed(&allocation,position,old))
                    .unwrap_or_else(||view.on_constructor_scroll_changed(position,old))
            }
            fn on_set_alpha(&self,view:&crate::native_view::View,alpha:i32)->Result<bool,CallbackFailure>{
                let view=crate::native_view::ViewObject::inherited_view(view);
                self.0.as_ref().and_then(|class|unsafe{class.on_set_alpha(&view,alpha)}).unwrap_or(Ok(false))
            }
            unsafe fn set_background(&self,view:&std::sync::Arc<crate::native_view::View>,
                background:Option<crate::native_view::DrawableReference>)->Result<(),CallbackFailure>{
                view.set_background_drawable(background)
            }
            unsafe fn set_foreground_gravity(&self,view:&std::sync::Arc<crate::native_view::View>,gravity:i32)
                ->Result<(),CallbackFailure>{view.set_foreground_gravity(gravity)}
        }
        let mut parser=constructor_attributes(attributes)?;
        let source=parser.as_ref().map_or(0,|parser|parser.source_resource_id());
        let group=crate::native_view::ViewGroup::new_styled_with_style_and_overrides(arguments.context,
            std::slice::from_raw_parts(class_name,class_name_length),&crate::native_view::ConstructorResources::framework(),
            parser.as_mut(),source,[def_style_attribute,0],&Methods(class))?;
        Ok::<_,CallbackFailure>(crate::native_view::object_owner::result(group.view().reference()?))
        })()?;
        Ok::<_,CallbackFailure>(constructed)
    })();
    match result{Ok(value)=>{output.write(value);std::ptr::null_mut()},Err(error)=>error.into_owned_handle()}
}
/// Original selected Context.getSystemService on its constructor-issued facet.
/// # Safety
/// Same Context/receiver and borrowed Parcel; optional Handler transfers one reference.
// API: M:android.content.Context#registerReceiver(android.content.BroadcastReceiver,android.content.IntentFilter,String,android.os.Handler,int)
#[no_mangle]
pub unsafe extern "C" fn native_view_context_sdk_register_receiver(
    context: *const crate::native_view::object_abi::ConstructorContext, receiver: *const Reference,
    raw: *mut c_void, handler: *const c_void) -> *mut c_void {
    let handler = if handler.is_null() { None } else {
        Some(native_handler_runtime::Handler::from_owned_native_handle(handler))
    };
    let result = (|| {
        let arguments = crate::native_view::constructor_context::arguments(&*context)?;
        let mut parcel = binder::binder_impl::BorrowedParcel::from_raw(raw.cast())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        parcel.set_data_position(0).map_err(|error| native_binder_failure_sdk::status_to_callback_failure(error.into()))?;
        let spec = native_context_sdk::ReceiverRegistrationSpec::read_from(&parcel)
            .map_err(|error| native_binder_failure_sdk::status_to_callback_failure(error.into()))?;
        let receiver = native_context_sdk::NativeBroadcastReceiverObject::from_borrowed_reference(&*receiver);
        let sticky = arguments.context.register_receiver(&receiver, spec, handler.as_ref())?;
        parcel.set_data_position(0).map_err(|error| native_binder_failure_sdk::status_to_callback_failure(error.into()))?;
        parcel.write(&sticky.is_some()).map_err(|error| native_binder_failure_sdk::status_to_callback_failure(error.into()))?;
        if let Some(sticky) = sticky { sticky.write_to(&mut parcel)
            .map_err(|error| native_binder_failure_sdk::status_to_callback_failure(error.into()))?; }
        Ok::<_, CallbackFailure>(())
    })(); result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Original explicit unregisterReceiver on this same constructor-issued Context.
/// # Safety
/// Context and receiver stay rooted until the actual owner return.
// API: M:android.content.Context#unregisterReceiver(android.content.BroadcastReceiver)
#[no_mangle]
pub unsafe extern "C" fn native_view_context_sdk_unregister_receiver(
    context: *const crate::native_view::object_abi::ConstructorContext, receiver: *const Reference) -> *mut c_void {
    let result = (|| {
        let arguments = crate::native_view::constructor_context::arguments(&*context)?;
        let receiver = native_context_sdk::NativeBroadcastReceiverObject::from_borrowed_reference(&*receiver);
        arguments.context.unregister_receiver(&receiver)
    })(); result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original selected Context.getSystemService on its constructor-issued facet.
/// # Safety
/// Same live Context argument and writable result; absent leaves output untouched.
// API: M:android.content.Context#getSystemService(Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_view_context_sdk_wallpaper_manager(
    context:*const crate::native_view::object_abi::ConstructorContext,present:*mut bool,
    output:*mut native_wallpaper_manager_client::WallpaperManagerSdkView)->*mut c_void{
    let result=(||{
        let arguments=crate::native_view::constructor_context::arguments(&*context)?;
        let manager=arguments.context.wallpaper_manager()?;
        present.write(manager.is_some());
        if let Some(manager)=manager{output.write(manager.into_sdk_view());}
        Ok::<_,CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// This same original parser is borrowed, not reopened or advanced by metadata.
/// # Safety
/// Same original View/staging owner, no storage loan spans property callbacks.
// API: M:android.view.View#setTranslationX(float), M:android.view.View#setTranslationY(float)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_translation(value:*const Reference,horizontal:bool,offset:f32)->*mut c_void{
    let result=crate::native_view::object_owner::with_receiver_read(value,|read|{
        let property=if horizontal{crate::native_view::construction_properties::Transform::TranslationX}
            else{crate::native_view::construction_properties::Transform::TranslationY};
        read.view().set_constructor_transform(property,offset)
    });result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// This same original parser is borrowed, not reopened or advanced by metadata.
/// # Safety
/// Non-null attributes are the exact live XmlBlock callback/API pair.
pub unsafe fn constructor_attributes(attributes: *const native_system_resources_client::XmlParserSdkView)
    -> Result<Option<native_system_resources_client::XmlResourceParser>, CallbackFailure> {
    attributes.as_ref().map(|attributes|
        native_system_resources_client::XmlResourceParser::from_sdk_view(attributes.clone())
            .map_err(|_| CallbackFailure::new(InvalidViewConstructorArguments))).transpose()
}

/// Original declaring class/image lease, shared by the native widget constructors.
/// # Safety
/// Methods/code belong to the same loaded image and the serialized constructor caller.
pub(crate) unsafe fn constructor_class(
    declared: *const crate::native_view::class_abi::ClassOperations,
    context: &dyn crate::native_view::ViewContext,
) -> Result<Option<std::sync::Arc<crate::native_view::ApplicationClass>>, CallbackFailure> {
    let Some(declared) = declared.as_ref() else { return Ok(None); };
    let constructors = context.declared_view_constructors()?
        .ok_or_else(|| CallbackFailure::new(InvalidViewConstructorArguments))?;
    // Retain the LoadedApk's declaring code through owner-local release.
    let source = native_application_abi::SourceLease::Rust(std::sync::Arc::new(constructors));
    crate::native_view::ApplicationClass::new(declared, source).map(Some)
}

#[derive(Debug)]
struct InvalidViewConstructorArguments;
impl std::fmt::Display for InvalidViewConstructorArguments {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("View superclass constructor is missing its original parser/image argument")
    }
}
impl std::error::Error for InvalidViewConstructorArguments {}

/// Acquire the SAME canonical View API object for an original Framework API
/// fragment. This does not expose an APP class payload or infer its Rust type.
/// # Safety
/// Reference and its resident retention operations remain live through return.
pub unsafe fn receiver(reference: *const Reference) -> Result<ViewReference, CallbackFailure> {
    let reference = reference.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    ViewReference::acquire_from_reference(reference)?
        .ok_or_else(|| CallbackFailure::new(InvalidViewReference))
}

/// Original shallow ArrayList copy: each Rect remains the SAME mutable object.
/// # Safety
/// Same actual View/main owner and borrowed list/Rect capabilities through return.
// API: M:android.view.View#setSystemGestureExclusionRects(java.util.List<android.graphics.Rect>)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_system_gesture_exclusion_rects(input:*const Reference,
    elements:*const *const Reference,length:usize,present:bool)->*mut std::ffi::c_void{
    let result=(||{
        let receiver=receiver(input)?;
        if !present{return receiver.view().set_system_gesture_exclusion_rects(None);}
        let elements=if length==0{&[][..]}else{std::slice::from_raw_parts(elements,length)};
        let mut values=Vec::new();
        values.try_reserve_exact(length).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        for value in elements{
            values.push(value.as_ref().map(|value|crate::native_rect_sdk_owner::acquire(value)).transpose()?);
        }
        let values=crate::native_window_session_client::KeepClearRectList::from_elements(values);
        receiver.view().set_system_gesture_exclusion_rects(Some(&values))
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Original virtual Context.getTheme on the exact inflater/constructor argument.
/// The owner projection is metadata, not a second Context or a replacement cache.
/// # Safety
/// Same live Context/main component; output is read only when present is true.
// API: M:android.content.Context#getTheme()
#[no_mangle]
pub unsafe extern "C" fn native_view_context_sdk_theme(
    context:*const crate::native_view::object_abi::ConstructorContext,present:*mut bool,
    output:*mut native_system_resources_client::Theme)->*mut c_void {
    let result=(||{
        let arguments=crate::native_view::constructor_context::arguments(&*context)?;
        let theme=arguments.context.view_theme()?;
        present.write(theme.is_some());
        if let Some(theme)=theme{output.write(theme);}
        Ok::<_,CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Original Context.getResources on the exact themed constructor argument.
/// It neither substitutes the Activity base nor allocates a second Resources.
/// # Safety
/// Same live constructor Context; present/output remain exclusive until return.
// API: M:android.content.Context#getResources()
#[no_mangle]
pub unsafe extern "C" fn native_view_context_sdk_resources(
    context:*const crate::native_view::object_abi::ConstructorContext,present:*mut bool,
    output:*mut native_system_resources_client::ResourcesSdkView)->*mut c_void{
    let result=(||{
        let arguments=crate::native_view::constructor_context::arguments(&*context)?;
        let resources=arguments.context.view_resources()?;
        let resources=resources.map(|resources|resources.sdk_view(crate::native_system_resources::system_sdk_view)
            .map_err(|error|error.into_callback_failure())).transpose()?;
        present.write(resources.is_some());
        if let Some(resources)=resources{output.write(resources);}
        Ok::<_,CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Original explicit View superclass focus callback, not virtual redispatch.
/// # Safety
/// Same complete receiver/component/code remains on its original hierarchy owner.
// API: M:android.view.View#onWindowFocusChanged(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_super_on_window_focus_changed(view:*const Reference,
    focused:bool)->*mut c_void{
    let result=(||{
        let view=receiver(view)?;
        let allocation=view.allocation()?;
        view.with_read(|read| view.view().on_window_focus_changed_super(allocation.as_ref(),focused,read))
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original protected View superclass visibility callback.
/// # Safety
/// Same actual receiver and hierarchy owner through callback/failure release.
// API: M:android.view.View#onWindowVisibilityChanged(int)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_super_on_window_visibility_changed(view:*const Reference,
    visibility:i32)->*mut c_void{
    let result=(||{receiver(view)?.view().on_window_visibility_changed_super(visibility)})();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Same original ViewGroup dispatchDraw body, with real child virtuals.
/// # Safety
/// Receiver/Canvas are original live allocations on the actual drawing owner.
// API: M:android.view.View#dispatchDraw(android.graphics.Canvas)
#[no_mangle]
pub unsafe extern "C" fn native_view_group_sdk_super_dispatch_draw(view:*const Reference,
    canvas:*const Reference)->*mut c_void{
    let result=(||{
        let view=receiver(view)?;
        let allocation=view.allocation()?;
        let group=allocation.inherited_group().ok_or_else(||native_throwable_sdk::class_cast_message(
            Some(&"View cannot be cast to ViewGroup".to_utf16_vec())))?;
        let canvas=crate::native_render_node::canvas::DrawingCanvasLease::from_sdk_reference(
            canvas.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        view.with_read(|read| group.dispatch_draw_super(&canvas.borrowed(), read))
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Actual View.getBackground nullable Drawable object; its weak callback does
/// not make this result an escaping View/Activity lease.
/// # Safety
/// Same original View owner; present/output are exclusively writable synchronously.
// API: M:android.view.View#getBackground()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_get_background(reference: *const Reference,
    present: *mut bool, output: *mut native_drawable_client::class_abi::DrawableValue) -> *mut c_void {
    match receiver(reference).map(|view| view.view().background()) {
        Ok(value) => { present.write(value.is_some());
            if let Some(value) = value { output.write(native_drawable_client::class_abi::DrawableValue::from_owner(crate::native_graphics_drawable::sdk::reference(&value))); }
            std::ptr::null_mut() }
        Err(error) => error.into_owned_handle(),
    }
}
/// Original View.setBackground delegates to the same setBackgroundDrawable
/// owner; null still executes its original flags/callback/layout work.
/// # Safety
/// Complete original View/Drawable on the hierarchy's actual MAIN owner.
// API: M:android.view.View#setBackground(android.graphics.drawable.Drawable)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_background(reference:*const Reference,background:*const Reference)->*mut c_void{
    (||{let view=receiver(reference)?;
        let background=background.as_ref().map(|value|crate::native_graphics_drawable::sdk::acquire(value)).transpose()?;
        view.view().set_background_drawable(background)})().err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Explicit original superclass setter; a declaring APP method calls this
/// after its own override prefix, without virtual recursion or replacement state.
/// # Safety
/// Same complete View/Context/image on its actual serialized callback owner.
// API: M:android.view.View#setBackgroundColor(int)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_super_set_background_color(reference: *const Reference,
    color: u32) -> *mut c_void {
    receiver(reference).and_then(|view| view.view().set_background_color_super(color)).err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original View.setFocusable(boolean), delegating to its actual int overload.
/// # Safety
/// Same real receiver/Context/component and original setFlags calling owner.
// API: M:android.view.View#setFocusable(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_focusable(reference: *const Reference, focusable: bool)
    -> *mut c_void {
    receiver(reference).and_then(|view| view.view().set_focusable(i32::from(focusable))).err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original visibility field getter, including constructor-time access.
/// # Safety
/// Same original SDK View and writable output on its serialized owner.
// API: M:android.view.View#getVisibility()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_get_visibility(reference: *const Reference,
    output: *mut i32) -> *mut c_void {
    match crate::native_view::object_owner::capture_receiver(reference) {
        Ok(view) => { output.write(view.view().visibility()); std::ptr::null_mut() }
        Err(error) => error.into_owned_handle(),
    }
}

/// Original View.invalidate with its actual parent/drawable/root dispatch.
/// # Safety
/// Same complete View/component/image on its original serialized owner.
// API: M:android.view.View#invalidate()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_invalidate(reference: *const Reference) -> *mut c_void {
    receiver(reference).and_then(|view| view.view().invalidate()).err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Same original outline invalidation/rebuild, not an APP-side cached outline.
/// # Safety
/// Original live MAIN View and its complete source through callback/error return.
// API: M:android.view.View#invalidateOutline()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_invalidate_outline(reference:*const Reference)->*mut c_void{
    let result=(||{let view=receiver(reference)?;
        view.view().invalidate_outline()})();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// # Safety
/// Same hierarchy View and owned original root-view result.
// API: M:android.view.View#getRootView()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_root_view(reference:*const Reference,
    output:*mut crate::native_view::object_abi::Object)->*mut c_void{
    receiver(reference).and_then(|view|view.view().root_view())
        .map(|view|output.write(crate::native_view::object_owner::result(view))).err()
        .map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Explicit original View superclass visibility callback; no APP redispatch.
/// # Safety
/// Original main hierarchy/component and actual dynamic receiver remain rooted.
// API: M:android.view.View#onVisibilityAggregated(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_super_on_visibility_aggregated(reference: *const Reference,
    visible: bool) -> *mut c_void {
    receiver(reference).and_then(|view| {
        let allocation = view.allocation()?;
        view.view().on_visibility_aggregated_super(allocation.as_ref(), visible)
    }).err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// One original findViewById traversal. With no consumer, output is the same
/// independent API result. A supplied synchronous consumer borrows the matched
/// node's existing hierarchy read exactly once (null for miss/NO_ID).
/// # Safety
/// The original View/Context/component stay live on their serialized owner.
/// Consumer data/code stay live and no storage loan spans it; its borrowed
/// node/source cannot escape. Outputs/registrations accept independently.
// API: M:android.view.View#findViewById(int)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_find_view_by_id(reference: *const Reference,
    id: i32, present: *mut bool, output: *mut crate::native_view::object_abi::Object,
    data: *mut c_void,
    receive: Option<unsafe extern "C" fn(*mut c_void, *const crate::native_view::object_abi::Object) -> *mut c_void>) -> *mut c_void {
    *present = false;
    if let Some(receive) = receive {
        return crate::native_view::object_owner::with_receiver_read(reference, |read| {
            let allocation = read.receiver.allocation()?;
            crate::native_view::View::with_found_view_by_id_in_read(&allocation, id, read.receiver, |found| {
                let found = found.map(crate::native_view::object_owner::read_result);
                let failure = receive(data, found.as_ref().map_or(std::ptr::null(), |found| found));
                if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
            })
        }).err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle);
    }
    let result = (|| {
        let view = receiver(reference)?;
        if let Some(found) = view.find_view_by_id(id)? {
            output.write(crate::native_view::object_owner::result(found));
            *present = true;
        }
        Ok::<_, CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Same View.getSystemUiVisibility, read at the original callback's actual time.
/// # Safety
/// The owner-issued SDK lease stays live on this View's serialized callback owner.
// API: M:android.view.View#getSystemUiVisibility()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_get_system_ui_visibility(reference: *const Reference,
    output: *mut i32) -> *mut c_void {
    match crate::native_view::object_owner::capture_receiver(reference) {
        Ok(view) => { output.write(view.view().system_ui_visibility()); std::ptr::null_mut() }
        Err(failure) => failure.into_owned_handle(),
    }
}

/// Same state mutation and original attached-parent callback, without holding field guards.
/// # Safety
/// The same View/component/image remain live on their original serialized caller.
// API: M:android.view.View#setSystemUiVisibility(int)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_system_ui_visibility(reference: *const Reference,
    visibility: i32) -> *mut c_void {
    receiver(reference).and_then(|view| view.view().set_system_ui_visibility(visibility))
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original alpha field query on the actual resident View.
/// # Safety
/// Same-version owner-issued View reference and valid output on the serialized caller.
// API: M:android.view.View#getAlpha()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_get_alpha(reference: *const Reference,
    output: *mut f32) -> *mut c_void {
    match crate::native_view::object_owner::capture_receiver(reference) {
        Ok(view) => { output.write(view.view().alpha()); std::ptr::null_mut() }
        Err(failure) => failure.into_owned_handle(),
    }
}

/// Original View.setAlpha and concrete onSetAlpha/invalidation sequence.
/// # Safety
/// This live complete View/image remains on its original staging owner.
// API: M:android.view.View#setAlpha(float)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_alpha(reference: *const Reference,
    value: f32) -> *mut c_void {
    crate::native_view::object_owner::with_receiver_read(reference,|read|read.receiver.receiver.inherited_view().set_alpha(value)).err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Returns the same cached animator and an escaped complete View/image root.
/// # Safety
/// A valid same-owner View reference and output, on the original caller.
// API: M:android.view.View#animate()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_animate(reference: *const Reference,
    output: *mut Reference) -> *mut c_void {
    match receiver(reference).and_then(|view| view.view().animate()) {
        Ok(animator) => { output.write(animator.as_reference()); std::ptr::null_mut() }
        Err(failure) => failure.into_owned_handle(),
    }
}

unsafe fn animator_receiver(reference: *const Reference)
    -> Result<ViewPropertyAnimatorReference, CallbackFailure> {
    let reference = reference.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    ViewPropertyAnimatorReference::from_borrowed_reference(reference)
        .ok_or_else(|| CallbackFailure::new(InvalidViewReference))
}

/// Adds the alpha holder after canceling any running animation of that property.
/// # Safety
/// Valid same animator/View/image reference on its original serialized caller.
// API: M:android.view.ViewPropertyAnimator#alpha(float)
#[no_mangle]
pub unsafe extern "C" fn native_view_property_animator_alpha(reference: *const Reference,
    value: f32) -> *mut c_void {
    animator_receiver(reference).and_then(|animator| animator.alpha(value))
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Sets the validated duration for subsequent underlying animators.
/// # Safety
/// Valid same-owner animator reference, on its original serialized caller.
// API: M:android.view.ViewPropertyAnimator#setDuration(long)
#[no_mangle]
pub unsafe extern "C" fn native_view_property_animator_set_duration(reference: *const Reference,
    value: i64) -> *mut c_void {
    animator_receiver(reference).and_then(|animator| animator.set_duration(value))
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Sets the original delay of the View's subsequent animation.
/// # Safety
/// Same original serialized animator/Looper reference.
// API: M:android.view.ViewPropertyAnimator#setStartDelay(long)
#[no_mangle]
pub unsafe extern "C" fn native_view_property_animator_start_delay(reference: *const Reference,
    delay: i64) -> *mut c_void {
    animator_receiver(reference).and_then(|animator| animator.set_start_delay(delay))
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Sets or clears the matching pending Runnable.
/// # Safety
/// Actual View and the Runnable issued on its owner remain live through RETURN.
// API: M:android.view.ViewPropertyAnimator#withEndAction(Runnable)
#[no_mangle]
pub unsafe extern "C" fn native_view_property_animator_end_action(reference: *const Reference,
    action: *const super::runnable_abi::Runnable<'_>) -> *mut c_void {
    animator_receiver(reference).and_then(|animator| animator.with_end_action(action.as_ref()))
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// The interpolator is the original owner's borrowed API handle; null stays null.
/// # Safety
/// interpolator is null or a live same-version owner-issued object retained by caller.
/// The actual animator/View/image and serialized original thread remain live.
// API: M:android.view.ViewPropertyAnimator#setInterpolator(android.animation.TimeInterpolator)
#[no_mangle]
pub unsafe extern "C" fn native_view_property_animator_set_interpolator(reference: *const Reference,
    interpolator: *const c_void) -> *mut c_void {
    animator_receiver(reference).map(|animator| animator.set_interpolator(
        if interpolator.is_null() { None } else {
            Some(native_interpolator_client::Interpolator::from_borrowed_handle(interpolator))
        })).err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Starts the pending bundle synchronously through original ValueAnimator.start.
/// # Safety
/// Same serialized caller/Looper and resident animator/View/image reference.
// API: M:android.view.ViewPropertyAnimator#start()
#[no_mangle]
pub unsafe extern "C" fn native_view_property_animator_start(reference: *const Reference) -> *mut c_void {
    animator_receiver(reference).and_then(|animator| animator.start())
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Cancels running and pending alphas using the original listener/end ordering.
/// # Safety
/// Same serialized caller/Looper and resident animator/View/image reference.
// API: M:android.view.ViewPropertyAnimator#cancel()
#[no_mangle]
pub unsafe extern "C" fn native_view_property_animator_cancel(reference: *const Reference) -> *mut c_void {
    animator_receiver(reference).and_then(|animator| animator.cancel())
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

#[derive(Debug)]
struct InvalidViewReference;
impl std::fmt::Display for InvalidViewReference {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("View API received a foreign SDK object")
    }
}
impl std::error::Error for InvalidViewReference {}

/// Original public superclass draw, retaining the actual widget/Decor override.
/// # Safety
/// Same retained concrete View and Canvas on their original graphics owner.
// API: M:android.view.View#draw(android.graphics.Canvas)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_super_draw(view:*const Reference,canvas:*const Reference)->*mut c_void {
    let result=(||{let view=receiver(view)?;let allocation=view.allocation()?;
        let canvas=crate::native_render_node::canvas::DrawingCanvasLease::from_sdk_reference(
            canvas.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        view.with_read(|read|allocation.draw_super_in_read(&canvas.borrowed(),read))
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Original queued invalidation through this actual ViewRootImpl.
/// # Safety
/// Same View/source and original hierarchy owner through queue acceptance and failure RETURN.
// API: M:android.view.View#postInvalidateOnAnimation()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_post_invalidate_on_animation(view:*const Reference)->*mut c_void{
    crate::native_view::object_owner::with_receiver_read(view,|read|read.view().post_invalidate_on_animation())
        .err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Original nullable Paint argument, retained as the same View layer field.
/// # Safety
/// Actual serialized View/Paint and original SDK pair through commit/failure RETURN.
// API: M:android.view.View#setLayerType(int,android.graphics.Paint)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_layer_type(view:*const Reference,kind:i32,
    paint:*const crate::native_graphics_paint::PaintApiReference)->*mut c_void{
    let result=crate::native_view::object_owner::with_receiver_read(view,|read|{
        let paint=paint.as_ref().map(|value|crate::native_graphics_paint::SharedPaint::from_api(value)).transpose()?;
        read.view().set_layer_type(kind,paint)
    });result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original same nullable layer Paint, not a state copy.
/// # Safety
/// Actual serialized View/Paint and original SDK pair through failure RETURN.
// API: M:android.view.View#setLayerPaint(android.graphics.Paint)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_layer_paint(view:*const Reference,
    paint:*const crate::native_graphics_paint::PaintApiReference)->*mut c_void{
    let result=crate::native_view::object_owner::with_receiver_read(view,|read|{
        let paint=paint.as_ref().map(|value|crate::native_graphics_paint::SharedPaint::from_api(value)).transpose()?;
        read.view().set_layer_paint(paint)
    });result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Actual View and writable output on its original owner.
// API: M:android.view.View#getLayerType()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_layer_type(view:*const Reference,out:*mut i32)->*mut c_void{
    crate::native_view::object_owner::with_receiver_read(view,|read|{out.write(read.view().layer_type());Ok(())})
        .err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
