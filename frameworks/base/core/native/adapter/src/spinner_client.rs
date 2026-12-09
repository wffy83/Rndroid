// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/BaseAdapter.java
//   Copyright (C) 2007 The Android Open Source Project
// frameworks/base/core/java/android/widget/SpinnerAdapter.java
//   Copyright (C) 2007 The Android Open Source Project

//! Safe APP handles for Spinner and its actual adapter interface.
#![deny(unsafe_op_in_unsafe_fn)]

use super::{
    check, listener_client, receive, ArrayAdapter, BaseAdapter, ItemClickAction, ItemLongClickAction,
    ItemSelectedAction, ItemValue,
};
use crate::{ConstructorContext, View, ViewObjectResult, ViewResult};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::{Theme, XmlParserSdkView};
use std::{ffi::c_void, mem::MaybeUninit, ptr, rc::Rc};

type Result<T> = std::result::Result<T, CallbackFailure>;

/// The original SpinnerAdapter capability. BaseAdapter and ArrayAdapter expose
/// this on the same producer-owned object used by ListView.
#[derive(Clone)]
pub struct SpinnerAdapter(Reference);
impl SpinnerAdapter {
    /// Borrows the existing handle for an Android API using SpinnerAdapter.
    #[doc(hidden)]
    pub fn as_reference(&self) -> &Reference { &self.0 }

    /// Supplies the original dropdown row on the adapter's owning Looper.
    pub fn drop_down_row(
        &self,
        position: i32,
        recycled: Option<&View<'_>>,
        parent: Option<&View<'_>>,
    ) -> Result<Option<ViewResult>> {
        super::adapter_row(&self.0, position, recycled, parent, true)
    }
}
impl From<&ArrayAdapter> for SpinnerAdapter {
    fn from(adapter: &ArrayAdapter) -> Self { Self(adapter.as_list_adapter().as_reference().clone()) }
}
impl From<&BaseAdapter> for SpinnerAdapter {
    fn from(adapter: &BaseAdapter) -> Self { Self(adapter.as_list_adapter().as_reference().clone()) }
}

/// Original Spinner popup selection mode.
#[repr(i32)]
pub enum SpinnerMode {
    /// Selects the mode from the current styled attributes.
    Theme = -1,
    /// Shows the choices in an AlertDialog.
    Dialog = 0,
    /// Anchors a list of choices to the Spinner.
    Dropdown = 1,
}

/// The original View allocation on its constructing or receiving Looper.
pub struct Spinner(ViewResult);

impl Spinner {
    /// Creates a Spinner with the original default style and theme-selected mode.
    pub fn new(context: &ConstructorContext) -> Result<Self> {
        Self::with_style(context, None, None, 0, SpinnerMode::Theme, None)
    }

    /// Creates a Spinner with an explicit popup mode and the default style.
    pub fn with_mode(context: &ConstructorContext, mode: SpinnerMode) -> Result<Self> {
        Self::with_style(context, None, None, 0, mode, None)
    }

    /// Creates a Spinner with the supplied XML/style, mode and optional popup theme.
    pub fn with_style(context: &ConstructorContext, attributes: Option<&XmlParserSdkView>,
        style: Option<u32>, resource: u32, mode: SpinnerMode, theme: Option<&Theme>) -> Result<Self> {
        let theme = theme.map(Theme::as_reference);
        let result = receive(|output| unsafe {
            native_spinner_sdk_new(context, attributes.map_or(ptr::null(), ptr::from_ref),
                style.is_none(), style.unwrap_or_default(), resource, mode as i32,
                theme.as_ref(), output)
        })?;
        Ok(Self(ViewResult::from_owned(result)))
    }

    /// Reuses a concrete Spinner returned by an inflater or a ViewGroup.
    pub fn from_view_result(view: ViewResult) -> Result<Self> {
        let spinner = Self(view);
        spinner.gravity()?;
        Ok(spinner)
    }

    /// Borrows the same View for inherited operations.
    pub fn view(&self) -> &View<'static> { self.0.view() }

    /// Transfers the retained original View for admission to a parent.
    pub fn into_view_result(self) -> ViewResult { self.0 }

    /// Installs or clears the original SpinnerAdapter.
    pub fn set_adapter(&self, adapter: Option<&SpinnerAdapter>) -> Result<()> {
        check(unsafe { native_spinner_sdk_adapter(self.view().as_reference(), true,
            adapter.map(SpinnerAdapter::as_reference), ptr::null_mut(), ptr::null_mut()) })
    }

    /// Retains the currently installed SpinnerAdapter, if any.
    pub fn adapter(&self) -> Result<Option<SpinnerAdapter>> {
        let mut present = false;
        let mut output = MaybeUninit::uninit();
        check(unsafe { native_spinner_sdk_adapter(self.view().as_reference(), false, None, &mut present, output.as_mut_ptr()) })?;
        Ok(present.then(|| SpinnerAdapter(unsafe { output.assume_init() })))
    }

    /// Registers selection delivery on the Spinner’s owning Looper.
    pub fn set_on_item_selected_listener<T: ItemSelectedAction>(&self, listener: Option<Rc<T>>) -> Result<()> {
        listener_client::install_selected(self.view().as_reference(), listener,
            listener_client::native_list_view_sdk_set_on_item_selected_listener)
    }

    /// Preserves Spinner's original RuntimeException for item-click registration.
    pub fn set_on_item_click_listener<T: ItemClickAction>(&self, listener: Option<Rc<T>>) -> Result<()> {
        listener_client::install_click(self.view().as_reference(), listener,
            listener_client::native_list_view_sdk_set_on_item_click_listener)
    }

    /// Registers the inherited AdapterView long-click listener on its Looper.
    pub fn set_on_item_long_click_listener<T: ItemLongClickAction>(&self, listener: Option<Rc<T>>) -> Result<()> {
        listener_client::install_long_click(self.view().as_reference(), listener)
    }

    /// Invokes the inherited AdapterView item-click operation.
    pub fn perform_item_click(&self, row: Option<&View<'_>>, position: i32, id: i64) -> Result<bool> {
        listener_client::perform_item_click(self.view(), row, position, id)
    }

    /// Returns the original selected adapter object, if it is present.
    pub fn selected_item(&self) -> Result<Option<ItemValue>> {
        super::item(self.view(), true, 0)
    }

    /// Returns the item at the given position, retaining the original object.
    pub fn item_at_position(&self, position: i32) -> Result<Option<ItemValue>> {
        super::item(self.view(), false, position)
    }

    /// Returns the original selected item's ID or the AdapterView invalid ID.
    pub fn selected_item_id(&self) -> Result<i64> {
        super::item_id(self.view(), true, 0)
    }

    /// Returns the original ID for the given adapter position.
    pub fn item_id_at_position(&self, position: i32) -> Result<i64> {
        super::item_id(self.view(), false, position)
    }

    /// Returns the adapter position containing the supplied View, or the invalid position.
    pub fn position_for_view(&self, child: Option<&View<'_>>) -> Result<i32> {
        super::position_for_view(self.view(), child)
    }

    /// Sets or clears the View displayed when the adapter's data is empty.
    pub fn set_empty_view(&self, empty: Option<&View<'_>>) -> Result<()> {
        super::set_empty_view(self.view(), empty)
    }

    /// Returns the retained original empty View, if present.
    pub fn empty_view(&self) -> Result<Option<ViewResult>> { super::associated_view(self.view(), true) }

    /// Sets the original next selected position and requests layout.
    pub fn set_selection(&self, position: i32) -> Result<()> {
        check(unsafe { native_spinner_sdk_select(self.view().as_reference(), position, false, false) })
    }

    /// Updates the selected item immediately and requests animation for an on-screen position.
    pub fn set_selection_animated(&self, position: i32, animate: bool) -> Result<()> {
        check(unsafe { native_spinner_sdk_select(self.view().as_reference(), position, true, animate) })
    }

    /// Retains the currently laid-out selected row, if present.
    pub fn selected_view(&self) -> Result<Option<ViewResult>> { super::associated_view(self.view(), false) }

    /// Returns the adapter position at this point or the original invalid position.
    pub fn point_to_position(&self, x: i32, y: i32) -> Result<i32> {
        receive(|output| unsafe { native_spinner_sdk_point_to_position(self.view().as_reference(), x, y, output) })
    }

    /// Returns the current or pending selected adapter position.
    pub fn selection(&self) -> Result<i32> {
        super::selected_position(self.view())
    }

    /// Returns the original AdapterView item count.
    pub fn count(&self) -> Result<i32> {
        super::count(self.view())
    }

    /// Returns the gravity used for the selected row.
    pub fn gravity(&self) -> Result<i32> { self.configuration(0) }
    /// Sets the selected row gravity and updates layout.
    pub fn set_gravity(&self, value: i32) -> Result<()> { self.set_configuration(0, value) }
    /// Returns the current horizontal dropdown offset.
    pub fn drop_down_horizontal_offset(&self) -> Result<i32> { self.configuration(1) }
    /// Sets the horizontal offset when using a dropdown.
    pub fn set_drop_down_horizontal_offset(&self, value: i32) -> Result<()> { self.set_configuration(1, value) }
    /// Returns the configured vertical dropdown offset.
    pub fn drop_down_vertical_offset(&self) -> Result<i32> { self.configuration(2) }
    /// Sets the vertical offset when using a dropdown.
    pub fn set_drop_down_vertical_offset(&self, value: i32) -> Result<()> { self.set_configuration(2, value) }
    /// Returns the configured dropdown width, including layout constants.
    pub fn drop_down_width(&self) -> Result<i32> { self.configuration(3) }
    /// Sets the dropdown width when using a dropdown.
    pub fn set_drop_down_width(&self, value: i32) -> Result<()> { self.set_configuration(3, value) }

    fn configuration(&self, property: u32) -> Result<i32> {
        receive(|output| unsafe { native_spinner_sdk_configuration(self.view().as_reference(), property, None, output) })
    }

    fn set_configuration(&self, property: u32, value: i32) -> Result<()> {
        check(unsafe { native_spinner_sdk_configuration(self.view().as_reference(), property, Some(&value), ptr::null_mut()) })
    }
}

extern "C" {
    fn native_spinner_sdk_new(context: &ConstructorContext, attrs: *const XmlParserSdkView, default_style: bool,
        attribute: u32, resource: u32, mode: i32, theme: Option<&Reference>, output: *mut ViewObjectResult) -> *mut c_void;
    fn native_spinner_sdk_adapter(input: &Reference, write: bool, adapter: Option<&Reference>,
        present: *mut bool, output: *mut Reference) -> *mut c_void;
    fn native_spinner_sdk_select(input: &Reference, position: i32, immediate: bool, animate: bool) -> *mut c_void;
    fn native_spinner_sdk_point_to_position(input: &Reference, x: i32, y: i32, output: *mut i32) -> *mut c_void;
    fn native_spinner_sdk_configuration(input: &Reference, property: u32, value: Option<&i32>, output: *mut i32) -> *mut c_void;
}

use native_drawable_client::{class_abi::DrawableValue, Drawable};
use native_spannable_client::CharSequence;

impl Spinner {
    /// Retains the original Context in which popup content is inflated.
    pub fn popup_context(&self) -> Result<ConstructorContext> {
        receive(|output| unsafe { native_spinner_sdk_popup_context(self.view().as_reference(), output) })
    }

    /// Returns the original nullable prompt as a CharSequence.
    pub fn prompt(&self) -> Result<Option<CharSequence>> {
        let mut present = false;
        let mut output = MaybeUninit::uninit();
        check(unsafe { native_spinner_sdk_prompt(self.view().as_reference(), false, None, None, &mut present, output.as_mut_ptr()) })?;
        Ok(present.then(|| unsafe { CharSequence::from_reference(output.assume_init()) }))
    }

    /// Sets or clears the prompt for the original popup mode.
    pub fn set_prompt(&self, title: Option<&CharSequence>) -> Result<()> {
        check(unsafe { native_spinner_sdk_prompt(self.view().as_reference(), true, title.map(CharSequence::as_reference),
            None, ptr::null_mut(), ptr::null_mut()) })
    }

    /// Loads the prompt from the original Spinner Context resources.
    pub fn set_prompt_resource(&self, resource: u32) -> Result<()> {
        check(unsafe { native_spinner_sdk_prompt(self.view().as_reference(), true, None, Some(&resource),
            ptr::null_mut(), ptr::null_mut()) })
    }

    /// Returns the original dropdown background if present.
    pub fn popup_background(&self) -> Result<Option<Drawable>> {
        let mut present = false;
        let mut output = MaybeUninit::uninit();
        check(unsafe { native_spinner_sdk_popup_background(self.view().as_reference(), false, None, None,
            &mut present, output.as_mut_ptr()) })?;
        Ok(present.then(|| Drawable::from_value(unsafe { output.assume_init() })))
    }

    /// Sets or clears the dropdown background drawable.
    pub fn set_popup_background(&self, background: Option<&Drawable>) -> Result<()> {
        check(unsafe { native_spinner_sdk_popup_background(self.view().as_reference(), true, background.map(Drawable::as_reference),
            None, ptr::null_mut(), ptr::null_mut()) })
    }

    /// Loads a background using the popup Context’s resources and theme.
    pub fn set_popup_background_resource(&self, resource: u32) -> Result<()> {
        check(unsafe { native_spinner_sdk_popup_background(self.view().as_reference(), true, None, Some(&resource),
            ptr::null_mut(), ptr::null_mut()) })
    }
}

extern "C" {
    fn native_spinner_sdk_popup_context(input: &Reference, output: *mut ConstructorContext) -> *mut c_void;
    fn native_spinner_sdk_prompt(input: &Reference, write: bool, title: Option<&Reference>, id: Option<&u32>,
        present: *mut bool, output: *mut Reference) -> *mut c_void;
    fn native_spinner_sdk_popup_background(input: &Reference, write: bool, drawable: Option<&Reference>, id: Option<&u32>,
        present: *mut bool, output: *mut DrawableValue) -> *mut c_void;
}

impl Spinner {
    /// Applies a list autofill value to this Spinner's original selection.
    pub fn autofill(&self, value: Option<&crate::AutofillValue>) -> Result<()> {
        check(unsafe { native_spinner_sdk_autofill(self.view().as_reference(),
            value.map(crate::AutofillValue::as_reference)) })
    }

    /// Retains the current list selection for Autofill while the widget is enabled.
    pub fn autofill_value(&self) -> Result<Option<crate::AutofillValue>> {
        let mut output = MaybeUninit::uninit();
        let present = receive(|present| unsafe {
            native_spinner_sdk_autofill_value(self.view().as_reference(), present, output.as_mut_ptr())
        })?;
        Ok(present.then(|| unsafe { crate::AutofillValue::from_reference(output.assume_init()) }))
    }

    /// Returns the original list Autofill type when the Spinner is enabled.
    pub fn autofill_type(&self) -> Result<i32> {
        receive(|output| unsafe { native_spinner_sdk_autofill_type(self.view().as_reference(), output) })
    }
}

extern "C" {
    fn native_spinner_sdk_autofill(input: &Reference, value: Option<&Reference>) -> *mut c_void;
    fn native_spinner_sdk_autofill_value(input: &Reference, present: *mut bool, output: *mut Reference) -> *mut c_void;
    fn native_spinner_sdk_autofill_type(input: &Reference, output: *mut i32) -> *mut c_void;
}
