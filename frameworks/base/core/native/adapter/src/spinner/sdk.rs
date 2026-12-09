// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Safe SDK operations on the original Spinner allocation and its adapter.

use super::{popup::Mode, Result, Spinner, SpinnerAdapter, SPINNER_STYLE};
use crate::{
    native_adapter::acquire_adapter,
    native_view::{
        acquire_view_reference, constructor_attributes, constructor_context,
        object_abi::{ConstructorContext, Object},
        object_owner::{check_ui_owner, result as view_result},
        ConstructorResources,
    },
};
use native_application_abi::{DeclaredReferenceClass, Reference};
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::{Theme, XmlParserSdkView};
use std::{ffi::c_void, ptr, sync::Arc};

static CLASS: DeclaredReferenceClass = DeclaredReferenceClass::new();

struct AdapterLease(Arc<dyn SpinnerAdapter>);

pub(crate) fn acquire_spinner_adapter(input: &Reference) -> Result<Arc<dyn SpinnerAdapter>> {
    if input.has_class(CLASS.identity()) {
        return Ok(unsafe { &*input.as_ptr().cast::<AdapterLease>() }.0.clone());
    }
    acquire_adapter(input)?.into_spinner_adapter().ok_or_else(|| native_throwable_sdk::class_cast_message(None))
}

// API: M:android.widget.AbsSpinner#getAdapter()
unsafe extern "C" fn retain(input: *const c_void) {
    unsafe { Arc::increment_strong_count(input.cast::<AdapterLease>()) };
}

// API: M:android.widget.AbsSpinner#getAdapter()
unsafe extern "C" fn release(input: *const c_void) {
    drop(unsafe { Arc::from_raw(input.cast::<AdapterLease>()) });
}

fn adapter_reference(adapter: Arc<dyn SpinnerAdapter>) -> Reference {
    let lease = Arc::new(AdapterLease(adapter));
    unsafe { Reference::from_class_parts(Arc::into_raw(lease).cast(), retain, release, CLASS.identity()) }
}

fn finish(result: Result<()>) -> *mut c_void {
    result.err().map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}

unsafe fn with_spinner<T>(input: &Reference, run: impl FnOnce(&Spinner) -> Result<T>) -> Result<T> {
    let view = unsafe { acquire_view_reference(input)? };
    check_ui_owner(view.view())?;
    let allocation = view.allocation()?;
    run(allocation.spinner_superclass().ok_or_else(|| native_throwable_sdk::class_cast_message(None))?)
}

/// # Safety
/// The original constructor Context, Theme and XML loans remain on the same Looper.
// API: C:android.widget.Spinner#<init>(android.content.Context), C:android.widget.Spinner#<init>(android.content.Context,int), C:android.widget.Spinner#<init>(android.content.Context,android.util.AttributeSet), C:android.widget.Spinner#<init>(android.content.Context,android.util.AttributeSet,int), C:android.widget.Spinner#<init>(android.content.Context,android.util.AttributeSet,int,int), C:android.widget.Spinner#<init>(android.content.Context,android.util.AttributeSet,int,int,int), C:android.widget.Spinner#<init>(android.content.Context,android.util.AttributeSet,int,int,int,android.content.res.Resources.Theme)
#[no_mangle]
pub unsafe extern "C" fn native_spinner_sdk_new(context: &ConstructorContext, attrs: *const XmlParserSdkView,
    default_style: bool, attribute: u32, resource: u32, mode: i32, theme: Option<&Reference>,
    output: *mut Object) -> *mut c_void {
    finish((|| {
        let arguments = unsafe { constructor_context::arguments(context)? };
        let mut parser = unsafe { constructor_attributes(attrs)? };
        let layout = parser.as_ref().map_or(0, |parser| parser.source_resource_id());
        let attribute = if default_style { SPINNER_STYLE } else { attribute };
        let theme = theme.map(|theme| Theme::from_reference(theme.clone())
            .map_err(|_| native_throwable_sdk::class_cast_message(None))).transpose()?;
        let widget = unsafe { Spinner::new(arguments.context, &ConstructorResources::framework(), parser.as_mut(),
            layout, [attribute, resource], mode, theme)? };
        unsafe { output.write(view_result(widget.view().reference()?)) };
        Ok(())
    })())
}

/// # Safety
/// Spinner and nullable adapter are live, and output is writable on the same Looper.
// API: M:android.widget.AbsSpinner#getAdapter(), M:android.widget.AbsSpinner#setAdapter(android.widget.SpinnerAdapter)
#[no_mangle]
pub unsafe extern "C" fn native_spinner_sdk_adapter(input: &Reference, write: bool,
    adapter: Option<&Reference>, present: *mut bool, output: *mut Reference) -> *mut c_void {
    finish(unsafe { with_spinner(input, |spinner| {
        if write { return spinner.set_adapter(adapter.map(acquire_spinner_adapter).transpose()?); }
        let adapter = spinner.base.adapter();
        present.write(adapter.is_some());
        if let Some(adapter) = adapter { output.write(adapter_reference(adapter)); }
        Ok(())
    }) })
}

/// # Safety
/// Spinner and both optional selection modes are on the original Looper.
// API: M:android.widget.AbsSpinner#setSelection(int), M:android.widget.AbsSpinner#setSelection(int,boolean)
#[no_mangle]
pub unsafe extern "C" fn native_spinner_sdk_select(input: &Reference, position: i32,
    immediate: bool, animate: bool) -> *mut c_void {
    finish(unsafe { with_spinner(input, |spinner| {
        if immediate { spinner.set_selection_animated(position, animate) } else { spinner.set_selection(position) }
    }) })
}

/// # Safety
/// Spinner remains live on its original Looper and the integer output is writable.
// API: M:android.widget.AbsSpinner#pointToPosition(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_spinner_sdk_point_to_position(input: &Reference, x: i32, y: i32,
    output: *mut i32) -> *mut c_void {
    finish(unsafe { with_spinner(input, |spinner| {
        output.write(spinner.base.point_to_position(x, y)?);
        Ok(())
    }) })
}
/// # Safety
/// Spinner and optional transformed integer arguments are on the original Looper.
// API: M:android.widget.Spinner#getGravity(), M:android.widget.Spinner#setGravity(int), M:android.widget.Spinner#getDropDownHorizontalOffset(), M:android.widget.Spinner#setDropDownHorizontalOffset(int), M:android.widget.Spinner#getDropDownVerticalOffset(), M:android.widget.Spinner#setDropDownVerticalOffset(int), M:android.widget.Spinner#getDropDownWidth(), M:android.widget.Spinner#setDropDownWidth(int)
#[no_mangle]
pub unsafe extern "C" fn native_spinner_sdk_configuration(input: &Reference, property: u32,
    value: Option<&i32>, output: *mut i32) -> *mut c_void {
    finish(unsafe { with_spinner(input, |spinner| {
        let current = match (property, value) {
            (0, None) => spinner.gravity(),
            (0, Some(gravity)) => return spinner.set_gravity(*gravity),
            (1..=2, value) => {
                let axis = property as usize - 1;
                let popup = spinner.popup()?;
                popup.require_mode()?;
                if let Mode::Dropdown(popup) = &popup.mode {
                    if let Some(value) = value { popup.set_offset(axis, *value); return Ok(()); }
                    popup.offsets()[axis]
                } else {
                    if value.is_some() {
                        let message = if axis == 0 { "Cannot set horizontal offset for MODE_DIALOG, ignoring" }
                            else { "Cannot set vertical offset for MODE_DIALOG, ignoring" };
                        crate::native_log_output::warning(0, "Spinner", message);
                        return Ok(());
                    }
                    0
                }
            }
            (3, None) => spinner.popup()?.width(),
            (3, Some(value)) => {
                let popup = spinner.popup()?;
                if matches!(&popup.mode, Mode::Dropdown(_)) { popup.set_width(*value); }
                else { crate::native_log_output::warning(0, "Spinner", "Cannot set dropdown width for MODE_DIALOG, ignoring"); }
                return Ok(());
            }
            _ => return Err(native_throwable_sdk::illegal_argument_message(None)),
        };
        output.write(current);
        Ok(())
    }) })
}

/// # Safety
/// Spinner remains on its owner and the Context out slot is writable.
// API: M:android.widget.Spinner#getPopupContext()
#[no_mangle]
pub unsafe extern "C" fn native_spinner_sdk_popup_context(input: &Reference,
    output: *mut ConstructorContext) -> *mut c_void {
    finish(unsafe { with_spinner(input, |spinner| {
        let context = spinner.popup()?.context.clone();
        let source = context.retained_context()?;
        output.write(constructor_context::for_inflation(context, source));
        Ok(())
    }) })
}

/// # Safety
/// Spinner and nullable prompt remain on their owner. An accessor receives one owned Text handle.
// API: M:android.widget.Spinner#getPrompt(), M:android.widget.Spinner#setPrompt(CharSequence), M:android.widget.Spinner#setPromptId(int)
#[no_mangle]
pub unsafe extern "C" fn native_spinner_sdk_prompt(input: &Reference, write: bool,
    title: Option<&Reference>, id: Option<&u32>, present: *mut bool, output: *mut Reference) -> *mut c_void {
    finish(unsafe { with_spinner(input, |spinner| {
        let popup = spinner.popup()?;
        if write {
            let title = if let Some(id) = id {
                let context = spinner.view().context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let resources = context.view_resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                Some(crate::native_system_resources::resources_text(&resources, *id)?.resident())
            } else {
                title.map(|title| crate::native_spannable::sdk::resident_from_reference(title)).transpose()?
            };
            popup.require_mode()?;
            popup.set_prompt(title);
        } else {
            popup.require_mode()?;
            let title = popup.prompt();
            present.write(title.is_some());
            if let Some(title) = title { output.write(crate::native_spannable::sdk::reference(title.rooted())); }
        }
        Ok(())
    }) })
}

/// # Safety
/// Spinner and optional Drawable are live on the original owner. Output is writable for the getter.
// API: M:android.widget.Spinner#getPopupBackground(), M:android.widget.Spinner#setPopupBackgroundDrawable(android.graphics.drawable.Drawable), M:android.widget.Spinner#setPopupBackgroundResource(int)
#[no_mangle]
pub unsafe extern "C" fn native_spinner_sdk_popup_background(input: &Reference, write: bool,
    drawable: Option<&Reference>, id: Option<&u32>, present: *mut bool,
    output: *mut native_drawable_client::class_abi::DrawableValue) -> *mut c_void {
    finish(unsafe { with_spinner(input, |spinner| {
        let popup = spinner.popup()?;
        let window = match &popup.mode { Mode::Dropdown(window) => Some(window), _ => None };
        if write {
            let mut next = None;
            if let Some(id) = id {
                let resources = popup.context.view_resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let theme = popup.context.view_theme()?;
                next = crate::native_system_resources::reference_drawable_for_density(resources.borrowed_handle(),
                    *id, 0, theme.as_ref().map_or(ptr::null(), Theme::borrowed_handle))
                    .map_err(|error| error.into_callback_failure())?
                    .map(|drawable| Arc::new(std::sync::Mutex::new(drawable)));
            } else if let Some(drawable) = drawable {
                next = Some(crate::native_graphics_drawable::sdk::acquire(drawable)?);
            }
            if let Some(window) = window { window.set_background(next)?; }
            else {
                crate::native_log_output::warning(0, "Spinner",
                    "setPopupBackgroundDrawable: incompatible spinner mode; ignoring...");
            }
        } else {
            popup.require_mode()?;
            let background = window.and_then(|window| window.background());
            present.write(background.is_some());
            if let Some(background) = background {
                output.write(native_drawable_client::class_abi::DrawableValue::from_owner(
                    crate::native_graphics_drawable::sdk::reference(&background)));
            }
        }
        Ok(())
    }) })
}

/// # Safety
/// Spinner and nullable input value are live on the original hierarchy owner.
// API: M:android.view.View#autofill(android.view.autofill.AutofillValue)
#[no_mangle]
pub unsafe extern "C" fn native_spinner_sdk_autofill(input: &Reference, value: Option<&Reference>) -> *mut c_void {
    finish(unsafe { with_spinner(input, |spinner| {
        use crate::native_autofill_manager::value;
        spinner.autofill(value.map(value::acquire).transpose()?)
    }) })
}

/// # Safety
/// Spinner is live on its hierarchy owner and result slots are writable.
// API: M:android.view.View#getAutofillValue()
#[no_mangle]
pub unsafe extern "C" fn native_spinner_sdk_autofill_value(input: &Reference,
    present: *mut bool, output: *mut Reference) -> *mut c_void {
    finish(unsafe { with_spinner(input, |spinner| {
        let value = spinner.autofill_value();
        present.write(value.is_some());
        if let Some(value) = value { output.write(crate::native_autofill_manager::value::reference(value)); }
        Ok(())
    }) })
}

/// # Safety
/// Spinner is live on its hierarchy owner and the integer result is writable.
// API: M:android.view.View#getAutofillType()
#[no_mangle]
pub unsafe extern "C" fn native_spinner_sdk_autofill_type(input: &Reference, output: *mut i32) -> *mut c_void {
    use crate::native_view::ViewObject;
    finish(unsafe { with_spinner(input, |spinner| {
        output.write(spinner.get_autofill_type()?);
        Ok(())
    }) })
}
