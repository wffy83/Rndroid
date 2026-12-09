// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Activity.java
// Copyright (C) 2006 The Android Open Source Project

//! Safe APP Activity and ActionBar calls retaining the original owner.
#![deny(unsafe_op_in_unsafe_fn)]

use super::{image_abi::{MenuCallback, OptionsMenuOperation}, Activity};
use native_application_abi::Reference;
use native_drawable_client::Drawable;
use native_handler_runtime::CallbackFailure;
use native_spannable_client::CharSequence;
use native_view_client::{menu::{Menu, MenuInflater, MenuItem}, object_abi::Object, ConstructorContext, LayoutParams, View, ViewResult};
use native_system_resources_client::XmlParserSdkView;
use std::{ffi::c_void, marker::PhantomData, mem::MaybeUninit, ptr, rc::Rc};

type Result<T> = std::result::Result<T, CallbackFailure>;

#[path = "action_bar_navigation_client.rs"]
mod navigation;
pub use navigation::{ActionBarTab, OnNavigationListener};

#[repr(u32)]
enum DrawablePosition {
    Icon = 0,
    Logo = 1,
    HomeAsUp = 2,
    Background = 3,
    StackedBackground = 4,
    SplitBackground = 5,
}

/// An owned handle to an Activity's original ActionBar on the UI thread.
pub struct ActionBar(Reference, PhantomData<Rc<()>>);

/// The original mutable ActionBar.LayoutParams with width, height, margins and gravity.
#[derive(Clone)]
pub struct ActionBarLayoutParams(LayoutParams);

impl ActionBarLayoutParams {
    /// Creates parameters with the original start and vertically centered gravity.
    pub fn new(width: i32, height: i32) -> Result<Self> {
        receive(|output| unsafe { native_action_bar_layout_params_create(width, height, None, output) }).map(Self)
    }

    /// Creates parameters with the supplied size and gravity.
    pub fn with_gravity(width: i32, height: i32, gravity: i32) -> Result<Self> {
        receive(|output| unsafe { native_action_bar_layout_params_create(width, height, Some(&gravity), output) }).map(Self)
    }

    /// Creates wrap-content, match-parent parameters with the supplied gravity.
    pub fn from_gravity(gravity: i32) -> Result<Self> { Self::with_gravity(-2, -1, gravity) }

    /// Parses original ActionBar layout attributes from this Context and XML.
    pub fn from_xml(context: &ConstructorContext, attributes: &XmlParserSdkView) -> Result<Self> {
        receive(|output| unsafe { native_action_bar_layout_params_from_xml(context, attributes, output) }).map(Self)
    }

    /// Copies this ActionBar.LayoutParams, including gravity and relative margins.
    pub fn copy_of(source: &Self) -> Result<Self> {
        receive(|output| unsafe { native_action_bar_layout_params_copy(source.0.as_reference(), true, output) }).map(Self)
    }

    /// Calls the original generic ViewGroup.LayoutParams copy overload.
    pub fn copy_from_layout_params(source: &LayoutParams) -> Result<Self> {
        receive(|output| unsafe { native_action_bar_layout_params_copy(source.as_reference(), false, output) }).map(Self)
    }

    /// Borrows the same inherited width, height and margin fields.
    pub fn layout_params(&self) -> &LayoutParams { &self.0 }

    /// Reads the gravity field of these parameters.
    pub fn gravity(&self) -> Result<i32> {
        receive(|output| unsafe { native_action_bar_layout_params_gravity(self.0.as_reference(), None, output) })
    }

    /// Writes gravity without replacing the parameters or requesting layout.
    pub fn set_gravity(&self, gravity: i32) -> Result<()> {
        finish(unsafe { native_action_bar_layout_params_gravity(self.0.as_reference(), Some(&gravity), ptr::null_mut()) })
    }
}

type VisibilityCallback = unsafe extern "C" fn(*const c_void, bool) -> *mut c_void;

/// One owner-thread ActionBar.OnMenuVisibilityListener, used for add and remove.
pub struct MenuVisibilityListener(Reference, VisibilityCallback);

impl MenuVisibilityListener {
    /// Declares a menu-visibility callback on this Activity's UI thread.
    pub fn new<F: Fn(bool) -> Result<()> + 'static>(callback: F) -> Self {
        let callback = Rc::into_raw(Rc::new(callback));
        let reference = unsafe {
            Reference::from_raw_parts(callback.cast(), retain_listener::<F>, release_listener::<F>)
        };
        Self(reference, dispatch_visibility::<F>)
    }
}

// API: M:android.app.ActionBar#addOnMenuVisibilityListener(android.app.ActionBar.OnMenuVisibilityListener)
unsafe extern "C" fn retain_listener<F>(instance: *const c_void) {
    unsafe { Rc::increment_strong_count(instance.cast::<F>()) };
}

// API: M:android.app.ActionBar#addOnMenuVisibilityListener(android.app.ActionBar.OnMenuVisibilityListener)
unsafe extern "C" fn release_listener<F>(instance: *const c_void) {
    drop(unsafe { Rc::from_raw(instance.cast::<F>()) });
}

// API: M:android.app.ActionBar.OnMenuVisibilityListener#onMenuVisibilityChanged(boolean)
unsafe extern "C" fn dispatch_visibility<F: Fn(bool) -> Result<()>>(
    instance: *const c_void,
    visible: bool,
) -> *mut c_void {
    let callback = unsafe { &*instance.cast::<F>() };
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| callback(visible)))
        .unwrap_or_else(|_| {
            Err(CallbackFailure::new(std::io::Error::other(
                "ActionBar menu visibility listener panicked",
            )))
        })
        .err()
        .map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}

impl Activity {
    /// Sets this Activity's title and dispatches the original title callback.
    pub fn set_title(&self, title: Option<&CharSequence>) -> Result<()> {
        finish(unsafe {
            native_activity_sdk_set_title(
                &self.0,
                title.map_or(ptr::null(), |text| text.as_reference()),
            )
        })
    }

    /// Installs the nullable Toolbar as this Activity's ActionBar.
    pub fn set_action_bar(&self, toolbar: Option<&View<'_>>) -> Result<()> {
        finish(unsafe {
            native_activity_sdk_set_action_bar(
                &self.0,
                toolbar.map_or(ptr::null(), |view| view.as_reference()),
            )
        })
    }

    /// Returns this Activity's ActionBar, when installed.
    pub fn action_bar(&self) -> Result<Option<ActionBar>> {
        let mut present = false;
        let mut output = MaybeUninit::uninit();
        finish(unsafe {
            native_activity_sdk_action_bar(&self.0, &mut present, output.as_mut_ptr())
        })?;
        Ok(present.then(|| ActionBar(unsafe { output.assume_init() }, PhantomData)))
    }

    /// Finishes the Activity after the original exit transition if applicable.
    pub fn finish_after_transition(&self) -> Result<()> {
        finish(unsafe { native_activity_sdk_finish_after_transition(&self.0) })
    }

    /// Invokes the inherited Activity navigation-up handling.
    pub fn on_navigate_up(&self) -> Result<bool> {
        let mut handled = false;
        finish(unsafe { native_activity_sdk_super_on_navigate_up(&self.0, &mut handled) })?;
        Ok(handled)
    }

    /// Opens the Activity's original options menu, if the Window has that feature.
    pub fn open_options_menu(&self) -> Result<()> {
        self.options_menu(OptionsMenuOperation::Open)
    }

    /// Closes the Activity's original options menu.
    pub fn close_options_menu(&self) -> Result<()> {
        self.options_menu(OptionsMenuOperation::Close)
    }

    /// Schedules repopulation of the Activity's original options menu.
    pub fn invalidate_options_menu(&self) -> Result<()> {
        self.options_menu(OptionsMenuOperation::Invalidate)
    }

    fn options_menu(&self, operation: OptionsMenuOperation) -> Result<()> {
        finish(unsafe { native_activity_sdk_options_menu(&self.0, operation as u32) })
    }

    /// Invokes the inherited Activity menu-open behavior on its UI owner.
    pub fn on_menu_opened(&self, feature: i32, menu: Option<&Menu>) -> Result<bool> {
        self.super_menu_callback(MenuCallback::Opened, feature, menu)
    }

    /// Invokes the inherited Activity panel-close behavior on its UI owner.
    pub fn on_panel_closed(&self, feature: i32, menu: Option<&Menu>) -> Result<()> {
        self.super_menu_callback(MenuCallback::PanelClosed, feature, menu).map(|_| ())
    }

    /// Invokes the inherited options-menu close handling, including a parent Activity.
    pub fn on_options_menu_closed(&self, menu: Option<&Menu>) -> Result<()> {
        self.super_menu_callback(MenuCallback::OptionsClosed, 0, menu).map(|_| ())
    }

    /// Invokes the inherited context-menu close handling, including a parent Activity.
    pub fn on_context_menu_closed(&self, menu: &Menu) -> Result<()> {
        self.super_menu_callback(MenuCallback::ContextClosed, 6, Some(menu)).map(|_| ())
    }

    /// Runs the inherited Activity options-menu creation, including a parent if present.
    pub fn on_create_options_menu(&self, menu: &Menu) -> Result<bool> {
        self.super_menu_callback(MenuCallback::CreateParentOptions, 0, Some(menu))
    }

    /// Runs the inherited Activity options-menu preparation.
    pub fn on_prepare_options_menu(&self, menu: &Menu) -> Result<bool> {
        self.super_menu_callback(MenuCallback::PrepareParentOptions, 0, Some(menu))
    }

    /// Runs the inherited Activity options-item selection.
    pub fn on_options_item_selected(&self, item: &MenuItem) -> Result<bool> {
        self.super_menu_callback_reference(MenuCallback::ParentOptionsItem, 0, Some(item.as_reference()))
    }

    /// Runs the inherited Activity context-item selection.
    pub fn on_context_item_selected(&self, item: &MenuItem) -> Result<bool> {
        self.super_menu_callback_reference(MenuCallback::ParentContextItem, 6, Some(item.as_reference()))
    }

    /// Returns this Activity's cached inflater with its original ActionBar theme.
    pub fn menu_inflater(&self) -> Result<MenuInflater> {
        let reference = receive(|output| unsafe { native_activity_sdk_get_menu_inflater(&self.0, output) })?;
        Ok(unsafe { MenuInflater::from_callback_reference(&reference) })
    }

    pub(crate) fn create_fragment_options_menu(&self, menu: &Menu) -> Result<bool> {
        self.super_menu_callback(MenuCallback::CreateFragmentOptions, 0, Some(menu))
    }

    pub(crate) fn prepare_fragment_options_menu(&self, menu: &Menu) -> Result<bool> {
        self.super_menu_callback(MenuCallback::PrepareFragmentOptions, 0, Some(menu))
    }

    fn super_menu_callback(&self, op: MenuCallback, feature: i32, menu: Option<&Menu>) -> Result<bool> {
        self.super_menu_callback_reference(op, feature, menu.map(Menu::as_reference))
    }

    fn super_menu_callback_reference(&self, op: MenuCallback, feature: i32, arg: Option<&Reference>) -> Result<bool> {
        let mut accepted = false;
        finish(unsafe {
            native_activity_sdk_super_menu_callback(&self.0, op as u32, feature, arg, &mut accepted)
        })?;
        Ok(accepted)
    }
}

impl ActionBar {
    /// Returns the original ActionBar's themed Context.
    pub fn themed_context(&self) -> Result<ConstructorContext> {
        receive(|output| unsafe { native_action_bar_sdk_themed_context(&self.0, output) })
    }

    /// Sets the icon used by the home area.
    pub fn set_icon(&self, icon: Option<&Drawable>) -> Result<()> {
        self.set_drawable(DrawablePosition::Icon, icon)
    }

    /// Loads the home icon from the original themed Context. Zero clears it.
    pub fn set_icon_resource(&self, resource: u32) -> Result<()> {
        self.set_drawable_resource(DrawablePosition::Icon, resource)
    }

    /// Sets the logo used when the original display options select it.
    pub fn set_logo(&self, logo: Option<&Drawable>) -> Result<()> {
        self.set_drawable(DrawablePosition::Logo, logo)
    }

    /// Loads the logo from the original themed Context. Zero clears it.
    pub fn set_logo_resource(&self, resource: u32) -> Result<()> {
        self.set_drawable_resource(DrawablePosition::Logo, resource)
    }

    /// Replaces the Home-as-Up indicator. Null restores the original default.
    pub fn set_home_as_up_indicator(&self, icon: Option<&Drawable>) -> Result<()> {
        self.set_drawable(DrawablePosition::HomeAsUp, icon)
    }

    /// Loads the Home-as-Up indicator. Zero restores the original default.
    pub fn set_home_as_up_indicator_resource(&self, resource: u32) -> Result<()> {
        self.set_drawable_resource(DrawablePosition::HomeAsUp, resource)
    }

    /// Supplies the accessibility description used by Home-as-Up.
    pub fn set_home_action_content_description(
        &self,
        description: Option<&CharSequence>,
    ) -> Result<()> {
        finish(unsafe {
            native_action_bar_sdk_set_home_content_description(
                &self.0,
                description.map(CharSequence::as_reference),
            )
        })
    }

    /// Loads the Home-as-Up description. Zero restores the original default.
    pub fn set_home_action_content_description_resource(&self, resource: u32) -> Result<()> {
        finish(unsafe { native_action_bar_sdk_set_home_description_resource(&self.0, resource) })
    }

    /// Sets the background of the original ActionBar View.
    pub fn set_background_drawable(&self, background: Option<&Drawable>) -> Result<()> {
        self.set_drawable(DrawablePosition::Background, background)
    }

    /// Sets the stacked background of an ActionBar that supports one.
    pub fn set_stacked_background_drawable(&self, background: Option<&Drawable>) -> Result<()> {
        self.set_drawable(DrawablePosition::StackedBackground, background)
    }

    /// Sets the split background of an ActionBar that supports one.
    pub fn set_split_background_drawable(&self, background: Option<&Drawable>) -> Result<()> {
        self.set_drawable(DrawablePosition::SplitBackground, background)
    }

    /// Changes the home button enabled state where supported by the ActionBar.
    pub fn set_home_button_enabled(&self, enabled: bool) -> Result<()> {
        finish(unsafe { native_action_bar_sdk_set_home_button_enabled(&self.0, enabled) })
    }

    fn set_drawable(&self, position: DrawablePosition, value: Option<&Drawable>) -> Result<()> {
        finish(unsafe {
            native_action_bar_sdk_set_drawable(
                &self.0,
                position as u32,
                value.map(Drawable::as_reference),
            )
        })
    }

    fn set_drawable_resource(&self, position: DrawablePosition, resource: u32) -> Result<()> {
        finish(unsafe {
            native_action_bar_sdk_set_drawable_resource(&self.0, position as u32, resource)
        })
    }

    /// Adds the original menu-visibility listener. Duplicate registrations are distinct.
    pub fn add_on_menu_visibility_listener(
        &self,
        listener: Option<&MenuVisibilityListener>,
    ) -> Result<()> {
        self.change_visibility_listener(listener, true)
    }

    /// Removes the first registration of this same menu-visibility listener.
    pub fn remove_on_menu_visibility_listener(
        &self,
        listener: Option<&MenuVisibilityListener>,
    ) -> Result<()> {
        self.change_visibility_listener(listener, false)
    }

    fn change_visibility_listener(
        &self,
        listener: Option<&MenuVisibilityListener>,
        install: bool,
    ) -> Result<()> {
        finish(unsafe {
            native_action_bar_sdk_menu_visibility_listener(
                &self.0,
                install,
                listener.map(|listener| &listener.0),
                listener.map(|listener| listener.1),
            )
        })
    }

    /// Changes any of the original ActionBar display flags.
    pub fn set_display_options(&self, flags: i32) -> Result<()> {
        self.set_display_options_masked(flags, -1)
    }

    /// Changes only the selected original display flags.
    pub fn set_display_options_masked(&self, flags: i32, mask: i32) -> Result<()> {
        finish(unsafe { native_action_bar_sdk_set_display_options(&self.0, flags, mask) })
    }

    /// Returns the current original ActionBar display flags.
    pub fn display_options(&self) -> Result<i32> {
        receive(|output| unsafe { native_action_bar_sdk_display_options(&self.0, output) })
    }

    /// Uses the logo in place of the icon when the home area is visible.
    pub fn set_display_use_logo_enabled(&self, enabled: bool) -> Result<()> {
        self.set_display_flag(1, enabled)
    }

    /// Controls whether the home area is visible.
    pub fn set_display_show_home_enabled(&self, enabled: bool) -> Result<()> {
        self.set_display_flag(2, enabled)
    }

    /// Controls the original Home-as-Up display flag.
    pub fn set_display_home_as_up_enabled(&self, enabled: bool) -> Result<()> {
        self.set_display_flag(4, enabled)
    }

    /// Controls whether the ActionBar displays its title and subtitle.
    pub fn set_display_show_title_enabled(&self, enabled: bool) -> Result<()> {
        self.set_display_flag(8, enabled)
    }

    /// Shows or hides the current original custom view.
    pub fn set_display_show_custom_enabled(&self, enabled: bool) -> Result<()> {
        self.set_display_flag(16, enabled)
    }

    fn set_display_flag(&self, flag: i32, enabled: bool) -> Result<()> {
        self.set_display_options_masked(if enabled { flag } else { 0 }, flag)
    }

    /// Returns the current layout height of the original ActionBar view.
    pub fn height(&self) -> Result<i32> {
        receive(|output| unsafe { native_action_bar_sdk_height(&self.0, output) })
    }

    /// Shows the ActionBar.
    pub fn show(&self) -> Result<()> {
        finish(unsafe { native_action_bar_sdk_set_showing(&self.0, true) })
    }

    /// Hides the ActionBar and removes it from layout.
    pub fn hide(&self) -> Result<()> {
        finish(unsafe { native_action_bar_sdk_set_showing(&self.0, false) })
    }

    /// Returns whether the ActionBar is visible.
    pub fn is_showing(&self) -> Result<bool> {
        receive(|output| unsafe { native_action_bar_sdk_is_showing(&self.0, output) })
    }

    /// Enables or disables hide-on-scroll according to the original ActionBar policy.
    pub fn set_hide_on_content_scroll_enabled(&self, enabled: bool) -> Result<()> {
        finish(unsafe { native_action_bar_sdk_hide_on_content_scroll(&self.0, Some(&enabled), std::ptr::null_mut()) })
    }

    /// Reports whether the ActionBar hides while its content scrolls.
    pub fn is_hide_on_content_scroll_enabled(&self) -> Result<bool> {
        receive(|output| unsafe { native_action_bar_sdk_hide_on_content_scroll(&self.0, None, output) })
    }

    /// Sets the ActionBar's vertical hide offset in pixels.
    pub fn set_hide_offset(&self, value: i32) -> Result<()> {
        finish(unsafe { native_action_bar_sdk_hide_offset(&self.0, Some(&value), std::ptr::null_mut()) })
    }

    /// Returns the current vertical hide offset in pixels.
    pub fn hide_offset(&self) -> Result<i32> {
        receive(|output| unsafe { native_action_bar_sdk_hide_offset(&self.0, None, output) })
    }

    /// Sets the elevation of the ActionBar view in pixels.
    pub fn set_elevation(&self, elevation: f32) -> Result<()> {
        finish(unsafe { native_action_bar_sdk_set_elevation(&self.0, elevation) })
    }

    /// Returns the elevation of its original View.
    pub fn elevation(&self) -> Result<f32> {
        receive(|output| unsafe { native_action_bar_sdk_elevation(&self.0, output) })
    }

    /// Sets the explicit ActionBar title.
    pub fn set_title(&self, title: Option<&CharSequence>) -> Result<()> {
        finish(unsafe {
            native_action_bar_sdk_set_title(&self.0, false, title.map(CharSequence::as_reference))
        })
    }

    /// Sets the title using this ActionBar's themed Context resources.
    pub fn set_title_resource(&self, resource: u32) -> Result<()> {
        finish(unsafe { native_action_bar_sdk_set_title_resource(&self.0, false, resource) })
    }

    /// Returns the title held by the original Toolbar.
    pub fn title(&self) -> Result<Option<CharSequence>> {
        self.title_text(false)
    }

    /// Sets or clears the subtitle of the original Toolbar.
    pub fn set_subtitle(&self, subtitle: Option<&CharSequence>) -> Result<()> {
        finish(unsafe {
            native_action_bar_sdk_set_title(&self.0, true, subtitle.map(CharSequence::as_reference))
        })
    }

    /// Sets the subtitle using this ActionBar's themed Context resources.
    pub fn set_subtitle_resource(&self, resource: u32) -> Result<()> {
        finish(unsafe { native_action_bar_sdk_set_title_resource(&self.0, true, resource) })
    }

    /// Returns the subtitle held by the original Toolbar.
    pub fn subtitle(&self) -> Result<Option<CharSequence>> {
        self.title_text(true)
    }

    fn title_text(&self, subtitle: bool) -> Result<Option<CharSequence>> {
        let mut present = false;
        let mut output = MaybeUninit::uninit();
        finish(unsafe {
            native_action_bar_sdk_title(&self.0, subtitle, &mut present, output.as_mut_ptr())
        })?;
        Ok(present.then(|| unsafe { CharSequence::from_reference(output.assume_init()) }))
    }

    /// Replaces or clears the original ActionBar custom view.
    pub fn set_custom_view(&self, view: Option<&View<'_>>) -> Result<()> {
        finish(unsafe {
            native_action_bar_sdk_set_custom_view(&self.0, view.map(|view| view.as_reference()))
        })
    }

    /// Installs the custom View with its supplied original ActionBar.LayoutParams.
    pub fn set_custom_view_with_layout(&self, view: Option<&View<'_>>, params: Option<&ActionBarLayoutParams>) -> Result<()> {
        finish(unsafe { native_action_bar_sdk_set_custom_view_with_layout(&self.0,
            view.map(View::as_reference), params.map(|params| params.0.as_reference())) })
    }

    /// Inflates a custom view in the original Toolbar's themed Context.
    pub fn set_custom_view_resource(&self, resource: u32) -> Result<()> {
        finish(unsafe { native_action_bar_sdk_set_custom_layout(&self.0, resource) })
    }

    /// Returns the same custom View whether it is visible or hidden.
    pub fn custom_view(&self) -> Result<Option<ViewResult>> {
        let mut present = false;
        let mut output = MaybeUninit::uninit();
        finish(unsafe {
            native_action_bar_sdk_custom_view(&self.0, &mut present, output.as_mut_ptr())
        })?;
        Ok(present.then(|| ViewResult::from_owned(unsafe { output.assume_init() })))
    }
}

fn finish(error: *mut c_void) -> Result<()> {
    if error.is_null() {
        Ok(())
    } else {
        Err(unsafe { CallbackFailure::from_owned_handle(error) })
    }
}

fn receive<T>(invoke: impl FnOnce(*mut T) -> *mut c_void) -> Result<T> {
    let mut value = MaybeUninit::uninit();
    finish(invoke(value.as_mut_ptr()))?;
    Ok(unsafe { value.assume_init() })
}

extern "C" {
    fn native_action_bar_sdk_hide_on_content_scroll(input: &Reference, value: Option<&bool>, output: *mut bool) -> *mut c_void;
    fn native_action_bar_sdk_hide_offset(input: &Reference, value: Option<&i32>, output: *mut i32) -> *mut c_void;
    fn native_action_bar_sdk_set_custom_view_with_layout(bar: &Reference, view: Option<&Reference>, params: Option<&Reference>) -> *mut c_void;
    fn native_action_bar_layout_params_create(width: i32, height: i32, gravity: Option<&i32>, output: *mut LayoutParams) -> *mut c_void;
    fn native_action_bar_layout_params_from_xml(context: &ConstructorContext, attributes: &XmlParserSdkView, output: *mut LayoutParams) -> *mut c_void;
    fn native_action_bar_layout_params_copy(source: &Reference, typed: bool, output: *mut LayoutParams) -> *mut c_void;
    fn native_action_bar_layout_params_gravity(value: &Reference, new: Option<&i32>, output: *mut i32) -> *mut c_void;
    fn native_action_bar_sdk_themed_context(
        bar: &Reference,
        output: *mut ConstructorContext,
    ) -> *mut c_void;
    fn native_action_bar_sdk_set_drawable(
        bar: &Reference,
        position: u32,
        value: Option<&Reference>,
    ) -> *mut c_void;
    fn native_action_bar_sdk_set_drawable_resource(
        bar: &Reference,
        position: u32,
        resource: u32,
    ) -> *mut c_void;
    fn native_action_bar_sdk_set_home_content_description(
        bar: &Reference,
        description: Option<&Reference>,
    ) -> *mut c_void;
    fn native_action_bar_sdk_set_home_description_resource(
        bar: &Reference,
        resource: u32,
    ) -> *mut c_void;
    fn native_action_bar_sdk_set_home_button_enabled(bar: &Reference, enabled: bool)
        -> *mut c_void;
    fn native_action_bar_sdk_menu_visibility_listener(
        bar: &Reference,
        install: bool,
        instance: Option<&Reference>,
        notify: Option<VisibilityCallback>,
    ) -> *mut c_void;
    fn native_activity_sdk_set_title(
        activity: *const Reference,
        title: *const Reference,
    ) -> *mut c_void;
    fn native_activity_sdk_set_action_bar(
        activity: *const Reference,
        toolbar: *const Reference,
    ) -> *mut c_void;
    fn native_activity_sdk_action_bar(
        activity: *const Reference,
        present: *mut bool,
        output: *mut Reference,
    ) -> *mut c_void;
    fn native_action_bar_sdk_set_display_options(
        bar: &Reference,
        value: i32,
        mask: i32,
    ) -> *mut c_void;
    fn native_action_bar_sdk_display_options(bar: &Reference, output: *mut i32) -> *mut c_void;
    fn native_action_bar_sdk_height(bar: &Reference, output: *mut i32) -> *mut c_void;
    fn native_action_bar_sdk_set_showing(bar: &Reference, showing: bool) -> *mut c_void;
    fn native_action_bar_sdk_is_showing(bar: &Reference, output: *mut bool) -> *mut c_void;
    fn native_action_bar_sdk_set_elevation(bar: &Reference, value: f32) -> *mut c_void;
    fn native_action_bar_sdk_elevation(bar: &Reference, output: *mut f32) -> *mut c_void;
    fn native_action_bar_sdk_set_title(
        bar: &Reference,
        subtitle: bool,
        value: Option<&Reference>,
    ) -> *mut c_void;
    fn native_action_bar_sdk_set_title_resource(
        bar: &Reference,
        subtitle: bool,
        resource: u32,
    ) -> *mut c_void;
    fn native_action_bar_sdk_title(
        bar: &Reference,
        subtitle: bool,
        present: *mut bool,
        output: *mut Reference,
    ) -> *mut c_void;
    fn native_action_bar_sdk_set_custom_view(
        bar: &Reference,
        view: Option<&Reference>,
    ) -> *mut c_void;
    fn native_action_bar_sdk_set_custom_layout(bar: &Reference, resource: u32) -> *mut c_void;
    fn native_action_bar_sdk_custom_view(
        bar: &Reference,
        present: *mut bool,
        output: *mut Object,
    ) -> *mut c_void;
    fn native_activity_sdk_finish_after_transition(activity: *const Reference) -> *mut c_void;
    fn native_activity_sdk_super_on_navigate_up(
        activity: *const Reference,
        output: *mut bool,
    ) -> *mut c_void;
    fn native_activity_sdk_super_menu_callback(
        activity: &Reference, operation: u32, feature: i32, menu: Option<&Reference>, accepted: *mut bool,
    ) -> *mut c_void;
    fn native_activity_sdk_options_menu(activity: &Reference, operation: u32) -> *mut c_void;
    fn native_activity_sdk_get_menu_inflater(activity: &Reference, output: *mut Reference) -> *mut c_void;
}
