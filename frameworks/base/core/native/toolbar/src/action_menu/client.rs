// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! APP access to the original ActionMenuView through checked View loans.
#![deny(unsafe_op_in_unsafe_fn)]

use crate::{
    menu::{item_click, Menu, MenuItem, MenuItemClick},
    ConstructorContext, LayoutParams, View, ViewObjectResult, ViewResult,
};
use native_application_abi::Reference;
use native_configuration_client::Configuration;
use native_drawable_client::{class_abi::DrawableValue, Drawable};
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::XmlParserSdkView;
use std::{ffi::c_void, mem::MaybeUninit, ptr, rc::Rc};

type Result<T> = std::result::Result<T, CallbackFailure>;

/// Public ActionMenuView operations on the original View's UI owner.
pub struct ActionMenuView;

/// The original ActionMenuView layout parameters with a LinearLayout superclass.
pub struct ActionMenuLayoutParams(LayoutParams);

impl ActionMenuLayoutParams {
    /// Creates parameters with the supplied width and height.
    pub fn new(width: i32, height: i32) -> Result<Self> {
        Self::receive(|output| unsafe { native_action_menu_layout_params_new(width, height, output) })
    }

    /// Reads the original size, margins, weight and gravity from XML attributes.
    pub fn from_xml(context: &ConstructorContext, attributes: Option<&XmlParserSdkView>) -> Result<Self> {
        Self::receive(|output| unsafe { native_action_menu_layout_params_xml(context, attributes, output) })
    }

    /// Copies the same type's original LinearLayout fields and overflow flag.
    pub fn copy_of(source: &Self) -> Result<Self> {
        Self::receive(|output| unsafe { native_action_menu_layout_params_copy(source.0.as_reference(), true, output) })
    }

    /// Copies the fields of the base ViewGroup.LayoutParams constructor overload.
    pub fn copy_from_layout_params(source: &LayoutParams) -> Result<Self> {
        Self::receive(|output| unsafe { native_action_menu_layout_params_copy(source.as_reference(), false, output) })
    }

    /// Copies the inherited dimensions of a WindowManager.LayoutParams object.
    pub fn copy_from_window_layout_params(source: &native_window_layout_params_sdk::LayoutParams) -> Result<Self> {
        Self::receive(|output| unsafe { native_action_menu_layout_params_copy(source.as_reference(), false, output) })
    }

    /// Borrows the original parameters for an existing View or LinearLayout API.
    pub fn layout_params(&self) -> &LayoutParams { &self.0 }

    fn receive(invoke: impl FnOnce(*mut LayoutParams) -> *mut c_void) -> Result<Self> {
        let mut output = MaybeUninit::uninit();
        unsafe { super::result(invoke(output.as_mut_ptr()))? };
        Ok(Self(unsafe { output.assume_init() }))
    }
}

impl ActionMenuView {
    /// Constructs the original ActionMenuView with the optional XML attributes.
    pub fn new(
        context: &ConstructorContext,
        attrs: Option<&XmlParserSdkView>,
    ) -> Result<ViewResult> {
        let mut output = MaybeUninit::uninit();
        unsafe {
            super::result(native_action_menu_view_sdk_new(
                context,
                attrs.map_or(ptr::null(), ptr::from_ref),
                output.as_mut_ptr(),
            ))?;
            Ok(ViewResult::from_owned(output.assume_init()))
        }
    }

    /// Returns the menu displayed by the original View.
    pub fn menu(view: &View<'_>) -> Result<Menu> {
        let mut output = MaybeUninit::uninit();
        unsafe {
            super::result(native_action_menu_view_sdk_menu(
                view.as_reference(),
                output.as_mut_ptr(),
            ))?;
            Ok(Menu::from_owner(output.assume_init()))
        }
    }

    /// Generates parameters in the View's own Context. Attributes may be absent.
    pub fn generate_layout_params(view: &View<'_>, attributes: Option<&XmlParserSdkView>) -> Result<ActionMenuLayoutParams> {
        ActionMenuLayoutParams::receive(|output| unsafe {
            native_action_menu_view_sdk_generate_layout_xml(view.as_reference(), attributes, output)
        })
    }

    /// Generates parameters from an existing ViewGroup object, or uses the View's defaults.
    pub fn generate_layout_params_from(view: &View<'_>, source: Option<&LayoutParams>) -> Result<ActionMenuLayoutParams> {
        ActionMenuLayoutParams::receive(|output| unsafe {
            native_action_menu_view_sdk_generate_layout(view.as_reference(), source.map(LayoutParams::as_reference), output)
        })
    }

    /// Generates centered ActionMenuView parameters from the WindowManager.LayoutParams base dimensions.
    pub fn generate_layout_params_from_window(
        view: &View<'_>, source: &native_window_layout_params_sdk::LayoutParams,
    ) -> Result<ActionMenuLayoutParams> {
        ActionMenuLayoutParams::receive(|output| unsafe {
            native_action_menu_view_sdk_generate_layout(view.as_reference(), Some(source.as_reference()), output)
        })
    }

    /// Generates the original vertically centered wrap-content parameters.
    pub fn generate_default_layout_params(view: &View<'_>) -> Result<ActionMenuLayoutParams> {
        Self::generate_layout_params_from(view, None)
    }

    /// Updates the original menu presenter for the supplied Configuration.
    pub fn on_configuration_changed(view: &View<'_>, configuration: &Configuration) -> Result<()> {
        unsafe { super::result(native_action_menu_view_sdk_lifecycle(
            view.as_reference(), Some(configuration.as_reference()), false,
        )) }
    }

    /// Runs the original detach callback, including dismissal of pending and active popups.
    pub fn on_detached_from_window(view: &View<'_>) -> Result<()> {
        unsafe { super::result(native_action_menu_view_sdk_lifecycle(view.as_reference(), None, true)) }
    }

    /// Reads the theme resource used for popups.
    pub fn popup_theme(view: &View<'_>) -> Result<u32> {
        let mut output = 0;
        unsafe {
            super::result(native_action_menu_view_sdk_popup_theme(
                view.as_reference(),
                &mut output,
            ))?;
        }
        Ok(output)
    }

    /// Sets the theme resource used for popups.
    pub fn set_popup_theme(view: &View<'_>, theme: u32) -> Result<()> {
        unsafe {
            super::result(native_action_menu_view_sdk_set_popup_theme(
                view.as_reference(),
                theme,
            ))
        }
    }

    /// Returns the Drawable displayed by the overflow button, if any.
    pub fn overflow_icon(view: &View<'_>) -> Result<Option<Drawable>> {
        let mut present = false;
        let mut output = MaybeUninit::uninit();
        unsafe {
            super::result(native_action_menu_view_sdk_overflow_icon(
                view.as_reference(),
                &mut present,
                output.as_mut_ptr(),
            ))?;
            Ok(present.then(|| Drawable::from_value(output.assume_init())))
        }
    }

    /// Sets or clears the Drawable displayed by the overflow button.
    pub fn set_overflow_icon(view: &View<'_>, drawable: Option<&Drawable>) -> Result<()> {
        unsafe {
            super::result(native_action_menu_view_sdk_set_overflow_icon(
                view.as_reference(),
                drawable.map_or(ptr::null(), |drawable| drawable.as_reference()),
            ))
        }
    }

    /// Schedules opening the original overflow window if entries are available.
    pub fn show_overflow_menu(view: &View<'_>) -> Result<bool> {
        Self::overflow(view, 0)
    }
    /// Cancels a pending open or closes the original window.
    pub fn hide_overflow_menu(view: &View<'_>) -> Result<bool> {
        Self::overflow(view, 1)
    }
    /// Reports whether the original overflow window is showing.
    pub fn is_overflow_menu_showing(view: &View<'_>) -> Result<bool> {
        Self::overflow(view, 2)
    }

    /// Dismisses the current overflow and action item popups.
    pub fn dismiss_popup_menus(view: &View<'_>) -> Result<()> {
        unsafe { super::result(native_action_menu_view_sdk_dismiss(view.as_reference())) }
    }

    /// Installs the original menu-item callback on the View's Looper.
    pub fn set_on_menu_item_click<F>(view: &View<'_>, callback: Option<Rc<F>>) -> Result<()>
    where
        F: Fn(&MenuItem) -> Result<bool> + 'static,
    {
        item_click(callback, |callback| unsafe {
            native_action_menu_view_sdk_click(view.as_reference(), callback)
        })
    }

    fn overflow(view: &View<'_>, operation: u32) -> Result<bool> {
        let mut output = false;
        unsafe {
            super::result(native_action_menu_view_sdk_overflow(
                view.as_reference(),
                operation,
                &mut output,
            ))?;
        }
        Ok(output)
    }
}

extern "C" {
    fn native_action_menu_layout_params_new(width: i32, height: i32, output: *mut LayoutParams) -> *mut c_void;
    fn native_action_menu_layout_params_xml(context: &ConstructorContext, attrs: Option<&XmlParserSdkView>,
        output: *mut LayoutParams) -> *mut c_void;
    fn native_action_menu_layout_params_copy(source: &Reference, typed: bool, output: *mut LayoutParams) -> *mut c_void;
    fn native_action_menu_view_sdk_generate_layout_xml(view: &Reference, attrs: Option<&XmlParserSdkView>,
        output: *mut LayoutParams) -> *mut c_void;
    fn native_action_menu_view_sdk_generate_layout(view: &Reference, source: Option<&Reference>,
        output: *mut LayoutParams) -> *mut c_void;
    fn native_action_menu_view_sdk_lifecycle(view: &Reference, configuration: Option<&Reference>,
        detached: bool) -> *mut c_void;
    fn native_action_menu_view_sdk_new(
        context: &ConstructorContext,
        attrs: *const XmlParserSdkView,
        output: *mut ViewObjectResult,
    ) -> *mut c_void;
    fn native_action_menu_view_sdk_menu(
        view: *const Reference,
        output: *mut Reference,
    ) -> *mut c_void;
    fn native_action_menu_view_sdk_popup_theme(
        view: *const Reference,
        output: *mut u32,
    ) -> *mut c_void;
    fn native_action_menu_view_sdk_set_popup_theme(
        view: *const Reference,
        theme: u32,
    ) -> *mut c_void;
    fn native_action_menu_view_sdk_set_overflow_icon(
        view: *const Reference,
        icon: *const Reference,
    ) -> *mut c_void;
    fn native_action_menu_view_sdk_overflow_icon(
        view: *const Reference,
        present: *mut bool,
        output: *mut DrawableValue,
    ) -> *mut c_void;
    fn native_action_menu_view_sdk_overflow(
        view: *const Reference,
        operation: u32,
        output: *mut bool,
    ) -> *mut c_void;
    fn native_action_menu_view_sdk_dismiss(view: *const Reference) -> *mut c_void;
    fn native_action_menu_view_sdk_click(
        view: *const Reference,
        callback: Option<&MenuItemClick<'_>>,
    ) -> *mut c_void;
}
