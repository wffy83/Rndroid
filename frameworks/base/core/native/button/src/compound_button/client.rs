// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/CheckBox.java
//   Copyright (C) 2006 The Android Open Source Project

//! Safe CheckBox construction and original CompoundButton operations.
#![deny(unsafe_op_in_unsafe_fn)]

use super::CompoundButton;
use native_application_abi::Reference;
use native_color_state_list_client::ColorStateList;
use native_drawable_client::{class_abi::DrawableValue, Drawable};
use native_handler_runtime::CallbackFailure;
use native_icon_sdk::Icon;
use native_system_resources_client::XmlParserSdkView;
use native_view_client::{
    AutofillValue, ConstructorContext, ScopedViewResult, View, ViewObjectResult as Object,
    ViewResult,
};
use std::{
    ffi::c_void,
    mem::MaybeUninit,
    panic::{catch_unwind, AssertUnwindSafe},
    ptr::{self, NonNull},
    rc::Rc,
};

#[path = "sdk_abi.rs"]
mod abi;

/// The original owned CheckBox and its owner-local View capability.
pub struct CheckBox(ViewResult);

impl CheckBox {
    /// Creates a CheckBox using the original checkboxStyle.
    pub fn new(context: &ConstructorContext) -> Result<Self, CallbackFailure> {
        Self::from_attributes(context, None)
    }

    /// Creates a CheckBox with optional original XML attributes.
    pub fn from_attributes(
        context: &ConstructorContext,
        attributes: Option<&XmlParserSdkView>,
    ) -> Result<Self, CallbackFailure> {
        Self::construct(context, attributes, None, 0)
    }

    /// Creates a CheckBox with an explicit theme style attribute.
    pub fn with_style_attribute(
        context: &ConstructorContext,
        attributes: Option<&XmlParserSdkView>,
        style: u32,
    ) -> Result<Self, CallbackFailure> {
        Self::with_style(context, attributes, style, 0)
    }

    /// Creates a CheckBox with theme style attribute and fallback resource.
    pub fn with_style(
        context: &ConstructorContext,
        attributes: Option<&XmlParserSdkView>,
        style: u32,
        fallback: u32,
    ) -> Result<Self, CallbackFailure> {
        Self::construct(context, attributes, Some(style), fallback)
    }

    fn construct(
        context: &ConstructorContext,
        attributes: Option<&XmlParserSdkView>,
        style: Option<u32>,
        fallback: u32,
    ) -> Result<Self, CallbackFailure> {
        receive(|output| unsafe {
            native_check_box_sdk_new(
                context,
                attributes.map_or(ptr::null(), ptr::from_ref),
                style.is_none(),
                style.unwrap_or_default(),
                fallback,
                output,
            )
        })
        .map(|view| Self(ViewResult::from_owned(view)))
    }

    /// Borrows the original View operations on this CheckBox.
    pub fn view(&self) -> &View<'static> {
        self.0.view()
    }

    /// Transfers the same owning result for admission to a ViewGroup.
    pub fn into_view_result(self) -> ViewResult {
        self.0
    }

    /// Reads the original checked field.
    pub fn is_checked(&self) -> Result<bool, CallbackFailure> {
        CompoundButton::is_checked(self.view())
    }

    /// Sets the original checked field and dispatches its original listeners.
    pub fn set_checked(&self, checked: bool) -> Result<(), CallbackFailure> {
        CompoundButton::set_checked(self.view(), checked)
    }

    /// Toggles the original checked field.
    pub fn toggle(&self) -> Result<(), CallbackFailure> {
        CompoundButton::toggle(self.view())
    }
}

/// Receives an actual CompoundButton check change on the View's Looper.
pub trait CheckedChangeAction: 'static {
    /// Handles the original View and its current checked value.
    fn checked_changed(
        &self,
        button: &ScopedViewResult<'_>,
        checked: bool,
    ) -> Result<(), CallbackFailure>;
}

impl CompoundButton {
    /// Applies a toggle value through the same checked state and listeners.
    pub fn autofill(view: &View<'_>, value: Option<&AutofillValue>) -> Result<(), CallbackFailure> {
        check(unsafe {
            native_compound_button_sdk_autofill(
                view.as_reference(),
                value.map_or(ptr::null(), |value| value.as_reference()),
            )
        })
    }

    /// Returns this button's current toggle value when enabled.
    pub fn autofill_value(view: &View<'_>) -> Result<Option<AutofillValue>, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let present = receive(|present| unsafe {
            native_compound_button_sdk_autofill_value(
                view.as_reference(),
                present,
                output.as_mut_ptr(),
            )
        })?;
        Ok(present.then(|| unsafe { AutofillValue::from_reference(output.assume_init()) }))
    }

    /// Returns the original Android Autofill type for the button's enabled state.
    pub fn autofill_type(view: &View<'_>) -> Result<i32, CallbackFailure> {
        receive(|output| unsafe {
            native_compound_button_sdk_autofill_type(view.as_reference(), output)
        })
    }

    /// Runs the selected CompoundButton subclass's original toggle.
    pub fn toggle(view: &View<'_>) -> Result<(), CallbackFailure> {
        check(unsafe { native_compound_button_sdk_toggle(view.as_reference()) })
    }

    /// Sets the nullable button image.
    pub fn set_button_drawable(
        view: &View<'_>,
        drawable: Option<&Drawable>,
    ) -> Result<(), CallbackFailure> {
        check(unsafe {
            native_compound_button_sdk_set_drawable(
                view.as_reference(),
                drawable.map_or(ptr::null(), |value| value.as_reference()),
            )
        })
    }

    /// Loads the nullable Icon using this button's actual Context. None clears the image.
    pub fn set_button_icon(view: &View<'_>, icon: Option<&Icon>) -> Result<(), CallbackFailure> {
        check(unsafe { native_compound_button_sdk_set_icon(view.as_reference(),
            icon.map_or(ptr::null(), |icon| icon.as_reference())) })
    }

    /// Resolves the image on the original View's Context. Zero clears it.
    pub fn set_button_drawable_resource(
        view: &View<'_>,
        resource: u32,
    ) -> Result<(), CallbackFailure> {
        check(unsafe {
            native_compound_button_sdk_set_drawable_resource(view.as_reference(), resource)
        })
    }

    /// Returns the same retained button image when one is installed.
    pub fn button_drawable(view: &View<'_>) -> Result<Option<Drawable>, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let present = receive(|present| unsafe {
            native_compound_button_sdk_drawable(view.as_reference(), present, output.as_mut_ptr())
        })?;
        Ok(present.then(|| Drawable::from_value(unsafe { output.assume_init() })))
    }

    /// Sets the nullable button tint list.
    pub fn set_button_tint_list(
        view: &View<'_>,
        tint: Option<&ColorStateList>,
    ) -> Result<(), CallbackFailure> {
        check(unsafe {
            native_compound_button_sdk_set_tint(
                view.as_reference(),
                tint.map_or(ptr::null(), ColorStateList::as_native_handle)
                    .cast_mut(),
            )
        })
    }

    /// Returns the same retained nullable button tint list.
    pub fn button_tint_list(view: &View<'_>) -> Result<Option<ColorStateList>, CallbackFailure> {
        let handle = receive(|output| unsafe {
            native_compound_button_sdk_tint(view.as_reference(), output)
        })?;
        Ok(
            NonNull::new(handle)
                .map(|handle| unsafe { ColorStateList::from_native_handle(handle) }),
        )
    }

    /// Sets the nullable Android BlendMode value for the button tint.
    pub fn set_button_tint_blend_mode(
        view: &View<'_>,
        mode: Option<i32>,
    ) -> Result<(), CallbackFailure> {
        check(unsafe {
            native_compound_button_sdk_set_blend_mode(
                view.as_reference(),
                mode.is_some(),
                mode.unwrap_or_default(),
            )
        })
    }

    /// Sets the tint using the Android PorterDuff.Mode native value.
    pub fn set_button_tint_mode(view: &View<'_>, mode: Option<i32>) -> Result<(), CallbackFailure> {
        Self::set_button_tint_blend_mode(view, mode.filter(|mode| (0..=17).contains(mode)))
    }

    /// Reads the nullable Android BlendMode value for the button tint.
    pub fn button_tint_blend_mode(view: &View<'_>) -> Result<Option<i32>, CallbackFailure> {
        let mut value = 0;
        let present = receive(|present| unsafe {
            native_compound_button_sdk_blend_mode(view.as_reference(), present, &mut value)
        })?;
        Ok(present.then_some(value))
    }

    /// Returns the legacy tint mode when the current blend mode has an equivalent.
    pub fn button_tint_mode(view: &View<'_>) -> Result<Option<i32>, CallbackFailure> {
        Ok(Self::button_tint_blend_mode(view)?.filter(|mode| (0..=17).contains(mode)))
    }

    /// Installs or clears an owner-local checked-change callback.
    pub fn set_checked_change_action<T: CheckedChangeAction>(
        view: &View<'_>,
        listener: Option<Rc<T>>,
    ) -> Result<(), CallbackFailure> {
        let listener = listener.map(|value| abi::Listener {
            instance: unsafe {
                Reference::from_raw_parts(Rc::into_raw(value).cast(), retain::<T>, release::<T>)
            },
            invoke: invoke::<T>,
        });
        check(unsafe {
            native_compound_button_sdk_set_listener(
                view.as_reference(),
                listener.as_ref().map_or(ptr::null(), ptr::from_ref),
            )
        })
    }
}

fn check(error: *mut c_void) -> Result<(), CallbackFailure> {
    if error.is_null() {
        Ok(())
    } else {
        Err(unsafe { CallbackFailure::from_owned_handle(error) })
    }
}

fn receive<T>(call: impl FnOnce(*mut T) -> *mut c_void) -> Result<T, CallbackFailure> {
    let mut value = MaybeUninit::uninit();
    check(call(value.as_mut_ptr()))?;
    // Each selected public SDK operation initializes its output on success.
    Ok(unsafe { value.assume_init() })
}

// API: M:android.widget.CompoundButton#setOnCheckedChangeListener(android.widget.CompoundButton.OnCheckedChangeListener)
unsafe extern "C" fn retain<T>(value: *const c_void) {
    unsafe { Rc::increment_strong_count(value.cast::<T>()) };
}

// API: M:android.widget.CompoundButton#setOnCheckedChangeListener(android.widget.CompoundButton.OnCheckedChangeListener)
unsafe extern "C" fn release<T>(value: *const c_void) {
    drop(unsafe { Rc::from_raw(value.cast::<T>()) });
}

// API: M:android.widget.CompoundButton.OnCheckedChangeListener#onCheckedChanged(android.widget.CompoundButton,boolean)
unsafe extern "C" fn invoke<T: CheckedChangeAction>(
    value: *const c_void,
    button: &Object,
    checked: bool,
) -> *mut c_void {
    let action = unsafe { &*value.cast::<T>() };
    let button = ScopedViewResult::borrowed(button);
    catch_unwind(AssertUnwindSafe(|| {
        action.checked_changed(&button, checked)
    }))
    .unwrap_or_else(|_| {
        Err(CallbackFailure::new(std::io::Error::other(
            "checked-change listener panicked",
        )))
    })
    .err()
    .map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}

extern "C" {
    fn native_check_box_sdk_new(
        context: &ConstructorContext,
        attributes: *const XmlParserSdkView,
        default_style: bool,
        style: u32,
        fallback: u32,
        output: *mut Object,
    ) -> *mut c_void;
    fn native_compound_button_sdk_toggle(view: &Reference) -> *mut c_void;
    fn native_compound_button_sdk_autofill(
        view: &Reference,
        value: *const Reference,
    ) -> *mut c_void;
    fn native_compound_button_sdk_autofill_value(
        view: &Reference,
        present: *mut bool,
        out: *mut Reference,
    ) -> *mut c_void;
    fn native_compound_button_sdk_autofill_type(view: &Reference, out: *mut i32) -> *mut c_void;
    fn native_compound_button_sdk_set_drawable(
        view: &Reference,
        drawable: *const Reference,
    ) -> *mut c_void;
    fn native_compound_button_sdk_set_drawable_resource(
        view: &Reference,
        resource: u32,
    ) -> *mut c_void;
    fn native_compound_button_sdk_set_icon(view: &Reference, icon: *const Reference) -> *mut c_void;
    fn native_compound_button_sdk_drawable(
        view: &Reference,
        present: *mut bool,
        output: *mut DrawableValue,
    ) -> *mut c_void;
    fn native_compound_button_sdk_set_tint(view: &Reference, tint: *mut c_void) -> *mut c_void;
    fn native_compound_button_sdk_tint(view: &Reference, output: *mut *mut c_void) -> *mut c_void;
    fn native_compound_button_sdk_set_blend_mode(
        view: &Reference,
        present: bool,
        mode: i32,
    ) -> *mut c_void;
    fn native_compound_button_sdk_blend_mode(
        view: &Reference,
        present: *mut bool,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_compound_button_sdk_set_listener(
        view: &Reference,
        listener: *const abi::Listener,
    ) -> *mut c_void;
}
