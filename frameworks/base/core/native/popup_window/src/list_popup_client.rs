// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/ListPopupWindow.java
//   Copyright (C) 2010 The Android Open Source Project

//! Safe APP access to the Framework ListPopupWindow.
#![deny(unsafe_op_in_unsafe_fn)]
use crate::{
    adapter::{
        install_click, install_selected, receive_item, ItemClickAction, ItemListener, ItemResult,
        ItemSelectedAction, ItemValue, ListAdapter,
    },
    item_listener_abi::TouchInvoke,
    ConstructorContext, TouchListener, View, ViewObjectResult, ViewResult,
};
use native_application_abi::Reference;
use native_drawable_client::{class_abi::DrawableValue, Drawable};
use native_handler_runtime::CallbackFailure;
use native_key_event_client::BorrowedKeyEvent;
use native_system_resources_client::XmlParserSdkView;
use std::{ffi::c_void, mem::MaybeUninit, ptr, rc::Rc};

/// An owned ListPopupWindow on its creating UI thread.
pub struct ListPopupWindow(Reference);

impl ListPopupWindow {
    /// Places the prompt above the scrollable rows.
    pub const POSITION_PROMPT_ABOVE: i32 = 0;
    /// Places the prompt below the scrollable rows.
    pub const POSITION_PROMPT_BELOW: i32 = 1;

    /// Creates a popup with its Context's list popup style.
    pub fn new(
        context: &ConstructorContext,
        attrs: Option<&XmlParserSdkView>,
    ) -> Result<Self, CallbackFailure> {
        Self::styled(context, attrs, None, 0)
    }

    /// Creates a popup with an explicit style attribute and fallback resource.
    pub fn with_style(
        context: &ConstructorContext,
        attrs: Option<&XmlParserSdkView>,
        attr: u32,
        res: u32,
    ) -> Result<Self, CallbackFailure> {
        Self::styled(context, attrs, Some(attr), res)
    }

    fn styled(
        context: &ConstructorContext,
        attrs: Option<&XmlParserSdkView>,
        attr: Option<u32>,
        res: u32,
    ) -> Result<Self, CallbackFailure> {
        receive(|output| unsafe {
            native_list_popup_window_sdk_new(
                context,
                attrs.map_or(ptr::null(), ptr::from_ref),
                attr.is_none(),
                attr.unwrap_or_default(),
                res,
                output,
            )
        })
        .map(Self)
    }

    /// Replaces the same adapter observed by the visible popup and its list.
    pub fn set_adapter(&self, adapter: Option<&ListAdapter>) -> Result<(), CallbackFailure> {
        check(unsafe {
            native_list_popup_window_sdk_set_adapter(
                &self.0,
                adapter.map_or(ptr::null(), |adapter| adapter.as_reference()),
            )
        })
    }

    /// Sets the View to which the popup window is anchored.
    pub fn set_anchor_view(&self, anchor: Option<&View<'_>>) -> Result<(), CallbackFailure> {
        check(unsafe {
            native_list_popup_window_sdk_set_anchor(
                &self.0,
                anchor.map_or(ptr::null(), |anchor| anchor.as_reference()),
            )
        })
    }

    /// Returns the original anchor retained by this popup.
    pub fn anchor_view(&self) -> Result<Option<ViewResult>, CallbackFailure> {
        self.receive_view(native_list_popup_window_sdk_anchor)
    }

    /// Creates the listener for drag-to-open from this original source View.
    pub fn create_drag_to_open_listener(
        &self,
        source: &View<'_>,
    ) -> Result<TouchListener, CallbackFailure> {
        let mut invoke = MaybeUninit::uninit();
        let instance = receive(|listener| unsafe {
            native_list_popup_window_sdk_drag_listener(
                &self.0,
                source.as_reference(),
                listener,
                invoke.as_mut_ptr(),
            )
        })?;
        Ok(unsafe { TouchListener::from_framework(instance, invoke.assume_init(), source.as_reference().clone()) })
    }

    /// Installs a callback on the owning Looper for Window dismissal.
    pub fn set_on_dismiss<F>(&self, callback: Option<Rc<F>>) -> Result<(), CallbackFailure>
    where
        F: Fn() -> Result<(), CallbackFailure> + 'static,
    {
        crate::popup_window::install_dismiss_callback(callback, |raw| unsafe {
            native_list_popup_window_sdk_dismiss_listener(&self.0, raw)
        })
    }

    /// Sets the original popup background.
    pub fn set_background_drawable(
        &self,
        drawable: Option<&Drawable>,
    ) -> Result<(), CallbackFailure> {
        self.set_drawable(true, drawable)
    }

    /// Sets the selector used for the list at its next construction.
    pub fn set_list_selector(&self, drawable: Option<&Drawable>) -> Result<(), CallbackFailure> {
        self.set_drawable(false, drawable)
    }

    fn set_drawable(
        &self,
        background: bool,
        drawable: Option<&Drawable>,
    ) -> Result<(), CallbackFailure> {
        check(unsafe {
            native_list_popup_window_sdk_set_drawable(
                &self.0,
                background,
                drawable.map_or(ptr::null(), |value| value.as_reference()),
            )
        })
    }

    /// Retains the same drawable that the popup uses as its background.
    pub fn background(&self) -> Result<Option<Drawable>, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let present = receive(|present| unsafe {
            native_list_popup_window_sdk_background(&self.0, present, output.as_mut_ptr())
        })?;
        Ok(present.then(|| Drawable::from_value(unsafe { output.assume_init() })))
    }

    /// Sets defensive-copy epicenter bounds in anchor-relative coordinates.
    pub fn set_epicenter_bounds(&self, bounds: Option<[i32; 4]>) -> Result<(), CallbackFailure> {
        check(unsafe {
            native_list_popup_window_sdk_set_epicenter(
                &self.0,
                bounds.as_ref().map_or(ptr::null(), ptr::from_ref),
            )
        })
    }

    /// Returns the optional epicenter as left, top, right and bottom coordinates.
    pub fn epicenter_bounds(&self) -> Result<Option<[i32; 4]>, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let present = receive(|present| unsafe {
            native_list_popup_window_sdk_epicenter(&self.0, present, output.as_mut_ptr())
        })?;
        Ok(present.then(|| unsafe { output.assume_init() }))
    }

    /// Sets an optional prompt in the same popup as the list.
    pub fn set_prompt_view(&self, prompt: Option<&View<'_>>) -> Result<(), CallbackFailure> {
        check(unsafe {
            native_list_popup_window_sdk_set_prompt_view(
                &self.0,
                prompt.map_or(ptr::null(), |prompt| prompt.as_reference()),
            )
        })
    }

    /// Original position of the prompt relative to the list.
    pub fn prompt_position(&self) -> Result<i32, CallbackFailure> {
        receive(|output| unsafe { native_list_popup_window_sdk_prompt_position(&self.0, output) })
    }

    /// Installs the original item click listener for this popup's list.
    pub fn set_item_click_action<T: ItemClickAction>(
        &self,
        listener: Option<Rc<T>>,
    ) -> Result<(), CallbackFailure> {
        install_click(
            &self.0,
            listener,
            native_list_popup_window_sdk_item_click_listener,
        )
    }

    /// Installs the original item selection listener for this popup's list.
    pub fn set_item_selected_action<T: ItemSelectedAction>(
        &self,
        listener: Option<Rc<T>>,
    ) -> Result<(), CallbackFailure> {
        install_selected(
            &self.0,
            listener,
            native_list_popup_window_sdk_item_selected_listener,
        )
    }

    /// Delivers the popup item-click callback for the requested adapter position.
    pub fn perform_item_click(&self, position: i32) -> Result<bool, CallbackFailure> {
        receive(|output| unsafe {
            native_list_popup_window_sdk_perform_item_click(&self.0, position, output)
        })
    }

    /// Selects a position in the shown popup.
    pub fn set_selection(&self, position: i32) -> Result<(), CallbackFailure> {
        check(unsafe { native_list_popup_window_sdk_set_selection(&self.0, false, position) })
    }

    /// Clears the selection highlight on this popup's list.
    pub fn clear_list_selection(&self) -> Result<(), CallbackFailure> {
        check(unsafe { native_list_popup_window_sdk_set_selection(&self.0, true, 0) })
    }

    /// Reads the selected adapter position or the original invalid position.
    pub fn selected_item_position(&self) -> Result<i32, CallbackFailure> {
        self.selection_identity().map(|(position, _)| position)
    }

    /// Reads the ID of the selected adapter item or the original invalid row ID.
    pub fn selected_item_id(&self) -> Result<i64, CallbackFailure> {
        self.selection_identity().map(|(_, id)| id)
    }

    fn selection_identity(&self) -> Result<(i32, i64), CallbackFailure> {
        let mut id = MaybeUninit::uninit();
        let position = receive(|position| unsafe {
            native_list_popup_window_sdk_selection_identity(&self.0, position, id.as_mut_ptr())
        })?;
        Ok((position, unsafe { id.assume_init() }))
    }

    /// Retains the original selected adapter item, if one is selected.
    pub fn selected_item(&self) -> Result<Option<ItemValue>, CallbackFailure> {
        receive_item(|kind, output| unsafe {
            native_list_popup_window_sdk_selected_item(&self.0, kind, output)
        })
    }

    /// Retains the selected row when it is visible in the shown popup.
    pub fn selected_view(&self) -> Result<Option<ViewResult>, CallbackFailure> {
        self.receive_view(native_list_popup_window_sdk_selected_view)
    }

    /// Sets the prompt position for the next content construction.
    pub fn set_prompt_position(&self, position: i32) -> Result<(), CallbackFailure> {
        self.set_layout(7, position)
    }

    /// Shows the actual window or updates its measured size and position.
    pub fn show(&self) -> Result<(), CallbackFailure> {
        check(unsafe { native_list_popup_window_sdk_show(&self.0, true) })
    }

    /// Posts the original show operation on the Context's main Handler.
    pub fn post_show(&self) -> Result<(), CallbackFailure> {
        check(unsafe { native_list_popup_window_sdk_post_show(&self.0) })
    }

    /// Forwards key-down from the anchoring View to the shown list.
    pub fn on_key_down(
        &self,
        code: i32,
        event: BorrowedKeyEvent<'_>,
    ) -> Result<bool, CallbackFailure> {
        self.forward_key(0, code, event)
    }

    /// Forwards key-up and dismisses after a confirmed list selection.
    pub fn on_key_up(
        &self,
        code: i32,
        event: BorrowedKeyEvent<'_>,
    ) -> Result<bool, CallbackFailure> {
        self.forward_key(1, code, event)
    }

    /// Uses the anchor's dispatcher state to track and dismiss on Back or Escape.
    pub fn on_key_pre_ime(
        &self,
        code: i32,
        event: BorrowedKeyEvent<'_>,
    ) -> Result<bool, CallbackFailure> {
        self.forward_key(2, code, event)
    }

    fn forward_key(
        &self,
        phase: u32,
        code: i32,
        event: BorrowedKeyEvent<'_>,
    ) -> Result<bool, CallbackFailure> {
        receive(|output| unsafe {
            native_list_popup_window_sdk_key(&self.0, phase, code, event.as_raw(), output)
        })
    }

    /// Dismisses the window and releases its retained list.
    pub fn dismiss(&self) -> Result<(), CallbackFailure> {
        check(unsafe { native_list_popup_window_sdk_show(&self.0, false) })
    }

    /// Reports the PopupWindow's current showing state.
    pub fn is_showing(&self) -> Result<bool, CallbackFailure> {
        receive(|output| unsafe { native_list_popup_window_sdk_is_showing(&self.0, output) })
    }

    /// Retains the popup's actual list View, when it has been created.
    pub fn list_view(&self) -> Result<Option<ViewResult>, CallbackFailure> {
        self.receive_view(native_list_popup_window_sdk_list_view)
    }

    fn receive_view(
        &self,
        read: unsafe extern "C" fn(&Reference, *mut bool, *mut ViewObjectResult) -> *mut c_void,
    ) -> Result<Option<ViewResult>, CallbackFailure> {
        let mut result = MaybeUninit::uninit();
        let present: bool =
            receive(|present| unsafe { read(&self.0, present, result.as_mut_ptr()) })?;
        Ok(present.then(|| ViewResult::from_owned(unsafe { result.assume_init() })))
    }

    /// Sets whether this popup is modal and focusable.
    pub fn set_modal(&self, modal: bool) -> Result<(), CallbackFailure> {
        self.set_layout(2, i32::from(modal))
    }
    /// Sets the requested window width.
    pub fn set_width(&self, width: i32) -> Result<(), CallbackFailure> {
        self.set_layout(0, width)
    }
    /// Sets the requested window height.
    pub fn set_height(&self, height: i32) -> Result<(), CallbackFailure> {
        self.set_layout(1, height)
    }
    /// Sets the horizontal offset from the anchor.
    pub fn set_horizontal_offset(&self, pixels: i32) -> Result<(), CallbackFailure> {
        self.set_layout(3, pixels)
    }
    /// Sets the vertical offset from the anchor.
    pub fn set_vertical_offset(&self, pixels: i32) -> Result<(), CallbackFailure> {
        self.set_layout(4, pixels)
    }
    /// Sets the horizontal dropdown gravity.
    pub fn set_drop_down_gravity(&self, gravity: i32) -> Result<(), CallbackFailure> {
        self.set_layout(5, gravity)
    }
    /// Sets the PopupWindow input method mode.
    pub fn set_input_method_mode(&self, mode: i32) -> Result<(), CallbackFailure> {
        self.set_layout(6, mode)
    }

    /// Sets soft-input WindowManager flags.
    pub fn set_soft_input_mode(&self, mode: i32) -> Result<(), CallbackFailure> {
        self.set_layout(8, mode)
    }
    /// Sets the window animation style resource.
    pub fn set_animation_style(&self, style: i32) -> Result<(), CallbackFailure> {
        self.set_layout(9, style)
    }
    /// Sets the original WindowManager type used for display.
    pub fn set_window_layout_type(&self, kind: i32) -> Result<(), CallbackFailure> {
        self.set_layout(10, kind)
    }
    /// Sets width for content plus background padding.
    pub fn set_content_width(&self, width: i32) -> Result<(), CallbackFailure> {
        self.set_layout(11, width)
    }

    /// Requested popup width or Android layout dimension.
    pub fn width(&self) -> Result<i32, CallbackFailure> {
        self.layout(0)
    }
    /// Requested popup height or Android layout dimension.
    pub fn height(&self) -> Result<i32, CallbackFailure> {
        self.layout(1)
    }
    /// Reports whether the popup takes focus as a modal window.
    pub fn is_modal(&self) -> Result<bool, CallbackFailure> {
        Ok(self.layout(2)? != 0)
    }
    /// Horizontal offset from the anchor.
    pub fn horizontal_offset(&self) -> Result<i32, CallbackFailure> {
        self.layout(3)
    }
    /// Explicit vertical offset or zero when background padding supplies it.
    pub fn vertical_offset(&self) -> Result<i32, CallbackFailure> {
        self.layout(4)
    }
    /// Current PopupWindow input method mode.
    pub fn input_method_mode(&self) -> Result<i32, CallbackFailure> {
        self.layout(6)
    }
    /// Reports whether this popup assumes the IME is unnecessary.
    pub fn is_input_method_not_needed(&self) -> Result<bool, CallbackFailure> {
        Ok(self.input_method_mode()? == 2)
    }
    /// Current WindowManager soft-input flags.
    pub fn soft_input_mode(&self) -> Result<i32, CallbackFailure> {
        self.layout(8)
    }
    /// Current window animation style resource or sentinel.
    pub fn animation_style(&self) -> Result<i32, CallbackFailure> {
        self.layout(9)
    }

    fn layout(&self, option: u32) -> Result<i32, CallbackFailure> {
        receive(|output| unsafe { native_list_popup_window_sdk_layout(&self.0, option, output) })
    }

    fn set_layout(&self, option: u32, value: i32) -> Result<(), CallbackFailure> {
        check(unsafe { native_list_popup_window_sdk_set_layout(&self.0, option, value) })
    }
}

fn receive<T>(invoke: impl FnOnce(*mut T) -> *mut c_void) -> Result<T, CallbackFailure> {
    let mut result = MaybeUninit::uninit();
    check(invoke(result.as_mut_ptr()))?;
    Ok(unsafe { result.assume_init() })
}

fn check(error: *mut c_void) -> Result<(), CallbackFailure> {
    if error.is_null() {
        Ok(())
    } else {
        Err(unsafe { CallbackFailure::from_owned_handle(error) })
    }
}

extern "C" {
    fn native_list_popup_window_sdk_drag_listener(
        input: &Reference,
        source: &Reference,
        listener: *mut Reference,
        invoke: *mut TouchInvoke,
    ) -> *mut c_void;
    fn native_list_popup_window_sdk_anchor(
        input: &Reference,
        present: *mut bool,
        output: *mut ViewObjectResult,
    ) -> *mut c_void;
    fn native_list_popup_window_sdk_dismiss_listener(
        input: &Reference,
        listener: *const crate::popup_window::OnDismiss,
    ) -> *mut c_void;
    fn native_list_popup_window_sdk_set_drawable(
        input: &Reference,
        background: bool,
        drawable: *const Reference,
    ) -> *mut c_void;
    fn native_list_popup_window_sdk_background(
        input: &Reference,
        present: *mut bool,
        output: *mut DrawableValue,
    ) -> *mut c_void;
    fn native_list_popup_window_sdk_set_epicenter(
        input: &Reference,
        bounds: *const [i32; 4],
    ) -> *mut c_void;
    fn native_list_popup_window_sdk_epicenter(
        input: &Reference,
        present: *mut bool,
        output: *mut [i32; 4],
    ) -> *mut c_void;
    fn native_list_popup_window_sdk_layout(
        input: &Reference,
        option: u32,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_list_popup_window_sdk_new(
        context: *const ConstructorContext,
        attrs: *const XmlParserSdkView,
        default_style: bool,
        attr: u32,
        res: u32,
        output: *mut Reference,
    ) -> *mut c_void;
    fn native_list_popup_window_sdk_set_adapter(
        input: *const Reference,
        adapter: *const Reference,
    ) -> *mut c_void;
    fn native_list_popup_window_sdk_set_anchor(
        input: *const Reference,
        anchor: *const Reference,
    ) -> *mut c_void;
    fn native_list_popup_window_sdk_set_prompt_view(
        input: *const Reference,
        prompt: *const Reference,
    ) -> *mut c_void;
    fn native_list_popup_window_sdk_prompt_position(
        input: *const Reference,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_list_popup_window_sdk_show(input: *const Reference, show: bool) -> *mut c_void;
    fn native_list_popup_window_sdk_post_show(input: &Reference) -> *mut c_void;
    fn native_list_popup_window_sdk_key(
        input: &Reference,
        phase: u32,
        code: i32,
        event: *const c_void,
        output: *mut bool,
    ) -> *mut c_void;
    fn native_list_popup_window_sdk_is_showing(
        input: *const Reference,
        output: *mut bool,
    ) -> *mut c_void;
    fn native_list_popup_window_sdk_list_view(
        input: &Reference,
        present: *mut bool,
        output: *mut ViewObjectResult,
    ) -> *mut c_void;
    fn native_list_popup_window_sdk_item_click_listener(
        input: &Reference,
        listener: *const ItemListener,
    ) -> *mut c_void;
    fn native_list_popup_window_sdk_item_selected_listener(
        input: &Reference,
        listener: *const ItemListener,
    ) -> *mut c_void;
    fn native_list_popup_window_sdk_perform_item_click(
        input: &Reference,
        position: i32,
        output: *mut bool,
    ) -> *mut c_void;
    fn native_list_popup_window_sdk_set_selection(
        input: &Reference,
        clear: bool,
        position: i32,
    ) -> *mut c_void;
    fn native_list_popup_window_sdk_selection_identity(
        input: &Reference,
        position: *mut i32,
        id: *mut i64,
    ) -> *mut c_void;
    fn native_list_popup_window_sdk_selected_item(
        input: &Reference,
        kind: *mut i32,
        output: *mut ItemResult,
    ) -> *mut c_void;
    fn native_list_popup_window_sdk_selected_view(
        input: &Reference,
        present: *mut bool,
        output: *mut ViewObjectResult,
    ) -> *mut c_void;
    fn native_list_popup_window_sdk_set_layout(
        input: *const Reference,
        option: u32,
        value: i32,
    ) -> *mut c_void;
}
