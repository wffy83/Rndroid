// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/ListPopupWindow.java
//   Copyright (C) 2010 The Android Open Source Project

//! Public ListPopupWindow calls on the same native owner.
use super::forwarding::ForwardingListener;
use super::{ListPopupWindow, Result, MATCH_PARENT, WRAP_CONTENT};
use crate::native_motion_event_client::BorrowedMotionEvent;
use crate::{
    native_adapter::{
        acquire_adapter, foreign_click_listener, foreign_selected_listener, write_item_result,
        ItemListener, ItemResult,
    },
    native_menu::PopupMenu,
    native_view::{
        acquire_view_reference, constructor_attributes, constructor_context,
        item_listener_abi::TouchInvoke,
        object_abi::{ConstructorContext, Object},
        object_owner::{check_ui_owner, result as view_result},
        ViewObject, ViewReference,
    },
};
use native_application_abi::{DeclaredReferenceClass, Reference};
use native_drawable_client::class_abi::DrawableValue;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::XmlParserSdkView;
use native_utf16::EncodeUtf16 as _;
use std::{ffi::c_void, ptr, sync::{Arc, Mutex, PoisonError}};

static CLASS: DeclaredReferenceClass = DeclaredReferenceClass::new();

struct ListPopupLease {
    popup: Arc<ListPopupWindow>,
    // An independent SDK Popup holds its original anchor. The resident popup
    // only keeps an inward link: a drag listener installed on that View can
    // own the popup without retaining the View that owns the listener.
    anchor: Mutex<Option<ViewReference>>,
}

// API: M:android.widget.ListPopupWindow#createDragToOpenListener(android.view.View)
unsafe extern "C" fn retain_forwarder(data: *const c_void) {
    unsafe { Arc::increment_strong_count(data.cast::<ForwardingListener>()) };
}

// API: M:android.widget.ListPopupWindow#createDragToOpenListener(android.view.View)
unsafe extern "C" fn release_forwarder(data: *const c_void) {
    drop(unsafe { Arc::from_raw(data.cast::<ForwardingListener>()) });
}

// API: M:android.view.View.OnTouchListener#onTouch(android.view.View,android.view.MotionEvent)
unsafe extern "C" fn forward_touch(
    data: *const c_void,
    _view: &Object,
    event: BorrowedMotionEvent<'_>,
    _source: *const Reference,
    _view_identity: usize,
    output: *mut bool,
) -> *mut c_void {
    let listener = unsafe { &*data.cast::<ForwardingListener>() };
    finish(unsafe { forward_event(listener, event, output) })
}

unsafe fn forward_event(
    listener: &ForwardingListener, event: BorrowedMotionEvent<'_>, output: *mut bool,
) -> Result<()> {
    let event = unsafe {
        event.as_raw().cast::<crate::native_motion_event::MotionEvent>().as_ref()
    }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let handled = unsafe { listener.on_touch(event)? };
    unsafe { output.write(handled) };
    Ok(())
}

// API: M:android.widget.PopupMenu#getDragToOpenListener()
unsafe extern "C" fn retain_popup_forwarder(data: *const c_void) {
    unsafe { Arc::increment_strong_count(data.cast::<PopupMenu>()) };
}

// API: M:android.widget.PopupMenu#getDragToOpenListener()
unsafe extern "C" fn release_popup_forwarder(data: *const c_void) {
    drop(unsafe { Arc::from_raw(data.cast::<PopupMenu>()) });
}

// API: M:android.view.View.OnTouchListener#onTouch(android.view.View,android.view.MotionEvent)
unsafe extern "C" fn popup_forward_touch(
    data: *const c_void,
    _view: &Object,
    event: BorrowedMotionEvent<'_>,
    _source: *const Reference,
    _view_identity: usize,
    output: *mut bool,
) -> *mut c_void {
    let popup = unsafe { &*data.cast::<PopupMenu>() };
    finish((|| {
        let listener = popup.drag_listener().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { forward_event(listener, event, output) }
    })())
}

/// # Safety
/// Original popup and source remain live on their hierarchy Looper, with writable results.
// API: M:android.widget.ListPopupWindow#createDragToOpenListener(android.view.View)
#[no_mangle]
pub unsafe extern "C" fn native_list_popup_window_sdk_drag_listener(
    input: &Reference,
    source: &Reference,
    listener: *mut Reference,
    invoke: *mut TouchInvoke,
) -> *mut c_void {
    finish((|| {
        let popup = unsafe { receiver(input)? };
        let source = unsafe { acquire_view_reference(source)? };
        check_ui_owner(source.view())?;
        let forwarder = unsafe { ForwardingListener::new(popup, &source)? };
        unsafe { write_forwarder(forwarder, listener, invoke) };
        Ok(())
    })())
}

/// # Safety
/// The two SDK outputs are writable and receive the matched original listener.
unsafe fn write_forwarder(
    forwarder: Arc<ForwardingListener>,
    listener: *mut Reference,
    invoke: *mut TouchInvoke,
) {
    let instance = unsafe {
        Reference::from_raw_parts(Arc::into_raw(forwarder).cast(), retain_forwarder, release_forwarder)
    };
    unsafe {
        listener.write(instance);
        invoke.write(forward_touch);
    }
}

/// # Safety
/// The popup already owns its original drag listener and both SDK outputs are writable.
pub(crate) unsafe fn write_popup_forwarder(
    popup: Arc<PopupMenu>, listener: *mut Reference, invoke: *mut TouchInvoke,
) {
    // One listener per PopupMenu. The receipt retains its owner without the
    // outward PopupMenu SDK lease, which also roots the anchor View.
    let instance = unsafe {
        Reference::from_raw_parts(Arc::into_raw(popup).cast(), retain_popup_forwarder, release_popup_forwarder)
    };
    unsafe {
        listener.write(instance);
        invoke.write(popup_forward_touch);
    }
}

// API: C:android.widget.ListPopupWindow#<init>(android.content.Context)
unsafe extern "C" fn retain(data: *const c_void) {
    unsafe { Arc::increment_strong_count(data.cast::<ListPopupLease>()) };
}

// API: C:android.widget.ListPopupWindow#<init>(android.content.Context)
unsafe extern "C" fn release(data: *const c_void) {
    drop(unsafe { Arc::from_raw(data.cast::<ListPopupLease>()) });
}

unsafe fn lease<'a>(window: *const Reference) -> Result<&'a ListPopupLease> {
    let window =
        unsafe { window.as_ref() }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !window.has_class(CLASS.identity()) {
        return Err(native_throwable_sdk::class_cast_message(None));
    }
    let lease = unsafe { &*window.as_ptr().cast::<ListPopupLease>() };
    lease.popup.popup.check_owner()?;
    Ok(lease)
}

unsafe fn receiver<'a>(window: *const Reference) -> Result<&'a ListPopupWindow> {
    Ok(unsafe { lease(window)? }.popup.as_ref())
}

fn finish(result: Result<()>) -> *mut c_void {
    result
        .err()
        .map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// # Safety
/// Original popup and nullable listener are borrowed on the same Looper.
// API: M:android.widget.ListPopupWindow#setOnItemClickListener(android.widget.AdapterView.OnItemClickListener)
#[no_mangle]
pub unsafe extern "C" fn native_list_popup_window_sdk_item_click_listener(
    input: &Reference,
    listener: *const ItemListener,
) -> *mut c_void {
    finish((|| {
        let popup = unsafe { receiver(input)? };
        let listener = unsafe { listener.as_ref() }
            .map(foreign_click_listener)
            .transpose()?;
        let retired = std::mem::replace(&mut popup.fields().item_click, listener);
        drop(retired);
        Ok(())
    })())
}

/// # Safety
/// Original popup and nullable listener are borrowed on the same Looper.
// API: M:android.widget.ListPopupWindow#setOnItemSelectedListener(android.widget.AdapterView.OnItemSelectedListener)
#[no_mangle]
pub unsafe extern "C" fn native_list_popup_window_sdk_item_selected_listener(
    input: &Reference,
    listener: *const ItemListener,
) -> *mut c_void {
    finish((|| {
        let popup = unsafe { receiver(input)? };
        let listener = unsafe { listener.as_ref() }
            .map(foreign_selected_listener)
            .transpose()?;
        let retired = std::mem::replace(&mut popup.fields().item_selected, listener);
        drop(retired);
        Ok(())
    })())
}

/// # Safety
/// Original popup and output slot stay live on the same Looper.
// API: M:android.widget.ListPopupWindow#performItemClick(int)
#[no_mangle]
pub unsafe extern "C" fn native_list_popup_window_sdk_perform_item_click(
    input: &Reference,
    position: i32,
    output: *mut bool,
) -> *mut c_void {
    finish((|| {
        let result = unsafe { receiver(input)? }.perform_item_click(position)?;
        unsafe { output.write(result) };
        Ok(())
    })())
}

/// # Safety
/// Original popup remains live on its Looper through selection.
// API: M:android.widget.ListPopupWindow#setSelection(int), M:android.widget.ListPopupWindow#clearListSelection()
#[no_mangle]
pub unsafe extern "C" fn native_list_popup_window_sdk_set_selection(
    input: &Reference,
    clear: bool,
    position: i32,
) -> *mut c_void {
    finish(unsafe { receiver(input) }.and_then(|popup| {
        if clear {
            popup.clear_list_selection()
        } else {
            popup.set_selection(position)
        }
    }))
}

/// # Safety
/// Original popup remains live on its Looper, with a writable slot for each value.
// API: M:android.widget.ListPopupWindow#getSelectedItemPosition(), M:android.widget.ListPopupWindow#getSelectedItemId()
#[no_mangle]
pub unsafe extern "C" fn native_list_popup_window_sdk_selection_identity(
    input: &Reference,
    position: *mut i32,
    id: *mut i64,
) -> *mut c_void {
    finish(unsafe {
        receiver(input).and_then(|popup| {
            let (selection, item_id) = popup.selection_identity()?;
            position.write(selection);
            id.write(item_id);
            Ok(())
        })
    })
}

/// # Safety
/// Popup is live on its Looper with both result slots writable.
// API: M:android.widget.ListPopupWindow#getSelectedItem()
#[no_mangle]
pub unsafe extern "C" fn native_list_popup_window_sdk_selected_item(
    input: &Reference,
    kind: *mut i32,
    output: *mut ItemResult,
) -> *mut c_void {
    finish((|| {
        let item = unsafe { receiver(input)? }.selected_item()?;
        unsafe { write_item_result(item, kind, output) };
        Ok(())
    })())
}

/// # Safety
/// Popup is live on its original Looper and the nullable result slots are writable.
// API: M:android.widget.ListPopupWindow#getSelectedView()
#[no_mangle]
pub unsafe extern "C" fn native_list_popup_window_sdk_selected_view(
    input: &Reference,
    present: *mut bool,
    output: *mut Object,
) -> *mut c_void {
    finish((|| {
        let view = unsafe { receiver(input)? }.selected_view()?;
        unsafe { write_view(view, present, output) };
        Ok(())
    })())
}

unsafe fn write_view(view: Option<ViewReference>, present: *mut bool, output: *mut Object) {
    unsafe {
        present.write(view.is_some());
        if let Some(view) = view {
            output.write(view_result(view));
        }
    }
}

unsafe fn optional_owned_view(input: *const Reference) -> Result<Option<ViewReference>> {
    if input.is_null() {
        return Ok(None);
    }
    let view = unsafe { acquire_view_reference(input)? };
    check_ui_owner(view.view())?;
    Ok(Some(view))
}

/// # Safety
/// The active popup is live and the action is posted to its original Handler.
// API: M:android.widget.ListPopupWindow#postShow()
#[no_mangle]
pub unsafe extern "C" fn native_list_popup_window_sdk_post_show(input: &Reference) -> *mut c_void {
    finish(unsafe { receiver(input) }.and_then(ListPopupWindow::post_show))
}

/// # Safety
/// Popup and borrowed KeyEvent stay live on the same UI Looper through dispatch.
// API: M:android.widget.ListPopupWindow#onKeyDown(int,android.view.KeyEvent), M:android.widget.ListPopupWindow#onKeyUp(int,android.view.KeyEvent), M:android.widget.ListPopupWindow#onKeyPreIme(int,android.view.KeyEvent)
#[no_mangle]
pub unsafe extern "C" fn native_list_popup_window_sdk_key(
    input: &Reference,
    phase: u32,
    code: i32,
    event: *const c_void,
    output: *mut bool,
) -> *mut c_void {
    finish((|| {
        let popup = unsafe { receiver(input)? };
        let event = unsafe { event.cast::<crate::native_key_event::KeyEvent>().as_ref() }
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let handled = match phase {
            0 => unsafe { popup.on_key_down(code, event)? },
            1 => unsafe { popup.on_key_up(code, event)? },
            2 => unsafe { popup.on_key_pre_ime(code, event)? },
            _ => return Err(native_throwable_sdk::illegal_argument_message(None)),
        };
        unsafe { output.write(handled) };
        Ok(())
    })())
}

/// # Safety
/// Constructor arguments and writable output remain valid during construction.
// API: C:android.widget.ListPopupWindow#<init>(android.content.Context), C:android.widget.ListPopupWindow#<init>(android.content.Context,android.util.AttributeSet), C:android.widget.ListPopupWindow#<init>(android.content.Context,android.util.AttributeSet,int), C:android.widget.ListPopupWindow#<init>(android.content.Context,android.util.AttributeSet,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_list_popup_window_sdk_new(
    context: *const ConstructorContext,
    attrs: *const XmlParserSdkView,
    default_style: bool,
    attr: u32,
    res: u32,
    output: *mut Reference,
) -> *mut c_void {
    finish((|| {
        let context =
            unsafe { context.as_ref() }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let args = unsafe { constructor_context::arguments(context)? };
        let mut parser = unsafe { constructor_attributes(attrs)? };
        let attr = if default_style {
            super::super::r::LIST_POPUP_WINDOW_STYLE
        } else {
            attr
        };
        let popup = unsafe { ListPopupWindow::new(args.context, parser.as_mut(), [attr, res])? };
        let lease = Arc::new(ListPopupLease { popup, anchor: Mutex::new(None) });
        let reference = unsafe {
            Reference::from_class_parts(
                Arc::into_raw(lease).cast(),
                retain,
                release,
                CLASS.identity(),
            )
        };
        unsafe { output.write(reference) };
        Ok(())
    })())
}

/// # Safety
/// Original popup and optional adapter remain live on their owner.
// API: M:android.widget.ListPopupWindow#setAdapter(android.widget.ListAdapter)
#[no_mangle]
pub unsafe extern "C" fn native_list_popup_window_sdk_set_adapter(
    input: *const Reference,
    adapter: *const Reference,
) -> *mut c_void {
    finish((|| {
        let popup = unsafe { receiver(input)? };
        let adapter = unsafe { adapter.as_ref() }
            .map(acquire_adapter)
            .transpose()?;
        popup.set_adapter(adapter)
    })())
}

/// # Safety
/// Popup and optional anchor remain live on the same UI owner.
// API: M:android.widget.ListPopupWindow#setAnchorView(android.view.View)
#[no_mangle]
pub unsafe extern "C" fn native_list_popup_window_sdk_set_anchor(
    input: *const Reference,
    anchor: *const Reference,
) -> *mut c_void {
    finish((|| {
        let lease = unsafe { lease(input)? };
        let anchor = unsafe { optional_owned_view(anchor)? };
        lease.popup.set_anchor(anchor.as_ref());
        let retired = {
            let mut retained = lease.anchor.lock().unwrap_or_else(PoisonError::into_inner);
            std::mem::replace(&mut *retained, anchor)
        };
        drop(retired);
        Ok(())
    })())
}

/// # Safety
/// The receiver and nullable result slots stay live through the original anchor read.
// API: M:android.widget.ListPopupWindow#getAnchorView()
#[no_mangle]
pub unsafe extern "C" fn native_list_popup_window_sdk_anchor(
    input: &Reference,
    present: *mut bool,
    output: *mut Object,
) -> *mut c_void {
    finish(unsafe {
        receiver(input).and_then(ListPopupWindow::anchor)
            .map(|anchor| write_view(anchor, present, output))
    })
}

/// # Safety
/// The popup and optional callback descriptor remain live on its Looper.
// API: M:android.widget.ListPopupWindow#setOnDismissListener(android.widget.PopupWindow.OnDismissListener)
#[no_mangle]
pub unsafe extern "C" fn native_list_popup_window_sdk_dismiss_listener(
    input: &Reference,
    listener: *const super::super::abi::OnDismiss,
) -> *mut c_void {
    finish(unsafe {
        receiver(input).and_then(|popup| {
            super::super::sdk::set_dismiss_listener(&popup.popup, listener.as_ref())
        })
    })
}

/// # Safety
/// The receiver and optional Drawable remain live on the original UI Looper.
// API: M:android.widget.ListPopupWindow#setBackgroundDrawable(android.graphics.drawable.Drawable), M:android.widget.ListPopupWindow#setListSelector(android.graphics.drawable.Drawable)
#[no_mangle]
pub unsafe extern "C" fn native_list_popup_window_sdk_set_drawable(
    input: &Reference,
    background: bool,
    drawable: *const Reference,
) -> *mut c_void {
    finish((|| {
        let popup = unsafe { receiver(input)? };
        let drawable = unsafe {
            drawable
                .as_ref()
                .map(|value| crate::native_graphics_drawable::sdk::acquire(value))
                .transpose()?
        };
        if background {
            unsafe { popup.popup.set_background(drawable) }
        } else {
            let retired = std::mem::replace(&mut popup.fields().selector, drawable);
            drop(retired);
            Ok(())
        }
    })())
}

/// # Safety
/// The receiver and nullable result slots remain live through return.
// API: M:android.widget.ListPopupWindow#getBackground()
#[no_mangle]
pub unsafe extern "C" fn native_list_popup_window_sdk_background(
    input: &Reference,
    present: *mut bool,
    output: *mut DrawableValue,
) -> *mut c_void {
    finish(unsafe {
        receiver(input).map(|popup| {
            let background = popup.popup.state().background.clone();
            present.write(background.is_some());
            if let Some(background) = background {
                output.write(DrawableValue::from_owner(
                    crate::native_graphics_drawable::sdk::reference(&background),
                ));
            }
        })
    })
}

/// # Safety
/// The original popup and optional four-coordinate Rect remain live through return.
// API: M:android.widget.ListPopupWindow#setEpicenterBounds(android.graphics.Rect)
#[no_mangle]
pub unsafe extern "C" fn native_list_popup_window_sdk_set_epicenter(
    input: &Reference,
    bounds: *const [i32; 4],
) -> *mut c_void {
    finish(unsafe {
        receiver(input).map(|popup| {
            popup.fields().epicenter =
                bounds
                    .as_ref()
                    .map(|&[left, top, right, bottom]| crate::native_rect::Rect {
                        left,
                        top,
                        right,
                        bottom,
                    });
        })
    })
}

/// # Safety
/// The popup and nullable Rect result slots remain valid through return.
// API: M:android.widget.ListPopupWindow#getEpicenterBounds()
#[no_mangle]
pub unsafe extern "C" fn native_list_popup_window_sdk_epicenter(
    input: &Reference,
    present: *mut bool,
    output: *mut [i32; 4],
) -> *mut c_void {
    finish(unsafe {
        receiver(input).map(|popup| {
            let epicenter = popup.fields().epicenter;
            present.write(epicenter.is_some());
            if let Some(bounds) = epicenter {
                output.write([bounds.left, bounds.top, bounds.right, bounds.bottom]);
            }
        })
    })
}

/// # Safety
/// Popup and optional prompt remain live on the current UI owner.
// API: M:android.widget.ListPopupWindow#setPromptView(android.view.View)
#[no_mangle]
pub unsafe extern "C" fn native_list_popup_window_sdk_set_prompt_view(
    input: *const Reference,
    prompt: *const Reference,
) -> *mut c_void {
    finish((|| {
        let popup = unsafe { receiver(input)? };
        let prompt = unsafe { optional_owned_view(prompt)? };
        unsafe { popup.set_prompt_view(prompt) }
    })())
}

/// # Safety
/// Popup is live on its UI owner and output remains writable.
// API: M:android.widget.ListPopupWindow#getPromptPosition()
#[no_mangle]
pub unsafe extern "C" fn native_list_popup_window_sdk_prompt_position(
    input: *const Reference,
    output: *mut i32,
) -> *mut c_void {
    finish(unsafe { receiver(input).map(|popup| output.write(popup.fields().prompt_position)) })
}

/// # Safety
/// Original popup and its content remain live on their window Looper.
// API: M:android.widget.ListPopupWindow#show(), M:android.widget.ListPopupWindow#dismiss()
#[no_mangle]
pub unsafe extern "C" fn native_list_popup_window_sdk_show(
    input: *const Reference,
    show: bool,
) -> *mut c_void {
    finish((|| {
        let popup = unsafe { receiver(input)? };
        if show {
            unsafe { popup.show() }
        } else {
            unsafe { popup.dismiss() }
        }
    })())
}

/// # Safety
/// Original popup is live and output remains writable.
// API: M:android.widget.ListPopupWindow#isShowing()
#[no_mangle]
pub unsafe extern "C" fn native_list_popup_window_sdk_is_showing(
    input: *const Reference,
    output: *mut bool,
) -> *mut c_void {
    finish(unsafe { receiver(input).map(|popup| output.write(popup.popup.is_showing())) })
}

/// # Safety
/// The popup is live on its original Looper and result slots are writable.
// API: M:android.widget.ListPopupWindow#getListView()
#[no_mangle]
pub unsafe extern "C" fn native_list_popup_window_sdk_list_view(
    input: &Reference,
    present: *mut bool,
    output: *mut Object,
) -> *mut c_void {
    finish((|| {
        let popup = unsafe { receiver(input)? };
        let list = popup.list();
        let view = list
            .map(|list| list.inherited_view().reference())
            .transpose()?;
        unsafe { write_view(view, present, output) };
        Ok(())
    })())
}

/// # Safety
/// Original popup remains live on its owner through the layout option change.
// API: M:android.widget.ListPopupWindow#setWidth(int), M:android.widget.ListPopupWindow#setHeight(int), M:android.widget.ListPopupWindow#setModal(boolean), M:android.widget.ListPopupWindow#setHorizontalOffset(int), M:android.widget.ListPopupWindow#setVerticalOffset(int), M:android.widget.ListPopupWindow#setDropDownGravity(int), M:android.widget.ListPopupWindow#setInputMethodMode(int), M:android.widget.ListPopupWindow#setPromptPosition(int), M:android.widget.ListPopupWindow#setSoftInputMode(int), M:android.widget.ListPopupWindow#setAnimationStyle(int), M:android.widget.ListPopupWindow#setWindowLayoutType(int), M:android.widget.ListPopupWindow#setContentWidth(int)
#[no_mangle]
pub unsafe extern "C" fn native_list_popup_window_sdk_set_layout(
    input: *const Reference,
    option: u32,
    value: i32,
) -> *mut c_void {
    finish((|| {
        let popup = unsafe { receiver(input)? };
        match option {
            0 => popup.fields().dimensions[0] = value,
            1 => {
                if value < 0 && !matches!(value, MATCH_PARENT | WRAP_CONTENT) {
                    if popup.context.application_target_sdk()? >= 26 {
                        return Err(native_throwable_sdk::illegal_argument_message(Some(
                            &"Invalid height. Must be a positive value, MATCH_PARENT, or WRAP_CONTENT.".to_utf16_vec(),
                        )));
                    }
                    crate::log_println::println(6, &"ListPopupWindow".to_utf16_vec(),
                        &format!("Negative value {value} passed to ListPopupWindow#setHeight produces undefined results").to_utf16_vec());
                }
                popup.fields().dimensions[1] = value;
            }
            2 => {
                popup.fields().modal = value != 0;
                popup.popup.state().options.focusable = value != 0;
            }
            3 => popup.fields().offsets[0] = value,
            4 => {
                let mut state = popup.fields();
                state.offsets[1] = value;
                state.vertical_offset_set = true;
            }
            5 => popup.fields().gravity = value,
            6 => popup.popup.state().options.input_method_mode = value,
            7 => popup.fields().prompt_position = value,
            8 => popup.popup.state().options.soft_input_mode = value,
            9 => popup.popup.state().options.animation_style = value,
            10 => popup.fields().layout_type = value,
            11 => unsafe { popup.set_content_width(value)? },
            _ => return Err(native_throwable_sdk::illegal_argument_message(None)),
        }
        Ok(())
    })())
}

/// # Safety
/// The popup stays live on its Looper and output is writable.
// API: M:android.widget.ListPopupWindow#getWidth(), M:android.widget.ListPopupWindow#getHeight(), M:android.widget.ListPopupWindow#isModal(), M:android.widget.ListPopupWindow#getHorizontalOffset(), M:android.widget.ListPopupWindow#getVerticalOffset(), M:android.widget.ListPopupWindow#getInputMethodMode(), M:android.widget.ListPopupWindow#isInputMethodNotNeeded(), M:android.widget.ListPopupWindow#getSoftInputMode(), M:android.widget.ListPopupWindow#getAnimationStyle()
#[no_mangle]
pub unsafe extern "C" fn native_list_popup_window_sdk_layout(
    input: &Reference,
    option: u32,
    output: *mut i32,
) -> *mut c_void {
    finish((|| {
        let popup = unsafe { receiver(input)? };
        let value = match option {
            0 | 1 => popup.fields().dimensions[option as usize],
            2 => i32::from(popup.fields().modal),
            3 => popup.fields().offsets[0],
            4 => {
                let fields = popup.fields();
                if fields.vertical_offset_set {
                    fields.offsets[1]
                } else {
                    0
                }
            }
            6 => popup.popup.state().options.input_method_mode,
            8 => popup.popup.state().options.soft_input_mode,
            9 => popup.popup.state().options.animation_style,
            _ => return Err(native_throwable_sdk::illegal_argument_message(None)),
        };
        unsafe { output.write(value) };
        Ok(())
    })())
}
