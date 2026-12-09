// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Activity.java
// Copyright (C) 2006 The Android Open Source Project

//! Public Activity and ActionBar calls on either of the original ActionBar owners.
#[path = "action_bar_navigation_sdk.rs"]
mod navigation;
use super::{action_bar::ActivityActionBar, sdk::receiver, ActivityBaseReference};
use crate::{
    native_activity_client::image_abi::{MenuCallback, OptionsMenuOperation},
    native_handler_runtime_owner::OwnerLocalValue,
    native_spannable::{self, TextRef},
    native_toolbar::action_bar::{ActionBarLayoutParams, VisibilityListener},
    native_view::{
        acquire_view_reference, constructor_attributes, layout_params_sdk,
        object_abi::{ConstructorContext, Object},
        object_owner::{check_ui_owner, result as view_result},
        DrawableReference,
    },
};
use native_application_abi::{DeclaredReferenceClass, Reference, SourceLease};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, ptr, sync::Arc};

type Result<T> = std::result::Result<T, CallbackFailure>;
static ACTION_BAR: DeclaredReferenceClass = DeclaredReferenceClass::new();

struct Lease {
    bar: ActivityActionBar,
    owner: std::thread::ThreadId,
    code: SourceLease,
}

type VisibilityCallback = unsafe extern "C" fn(*const c_void, bool) -> *mut c_void;

struct LocalListener {
    instance: Reference,
    notify: VisibilityCallback,
}

/// # Safety
/// The ActionBar and optional callback descriptor remain valid on their original owner.
// API: M:android.app.ActionBar#addOnMenuVisibilityListener(android.app.ActionBar.OnMenuVisibilityListener), M:android.app.ActionBar#removeOnMenuVisibilityListener(android.app.ActionBar.OnMenuVisibilityListener)
#[no_mangle]
pub unsafe extern "C" fn native_action_bar_sdk_menu_visibility_listener(
    input: &Reference,
    install: bool,
    instance: Option<&Reference>,
    notify: Option<VisibilityCallback>,
) -> *mut c_void {
    finish((|| {
        let lease = action_bar_lease(input)?;
        let bar = &lease.bar;
        if !install {
            bar.remove_menu_visibility_listener(
                instance.map(|instance| instance.as_ptr() as usize),
            );
            return Ok(());
        }
        let listener = if let Some(instance) = instance {
            let identity = instance.as_ptr() as usize;
            let notify = notify.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let local = OwnerLocalValue::bind(
                LocalListener {
                    instance: instance.clone(),
                    notify,
                },
                Some(lease.code.clone()),
            )
            .map_err(|_| CallbackFailure::new(native_handler_runtime::LooperError::WrongThread))?;
            let listener = Arc::new(move |visible| {
                local
                    .with(|listener| {
                        let failure =
                            unsafe { (listener.notify)(listener.instance.as_ptr(), visible) };
                        if failure.is_null() {
                            Ok(())
                        } else {
                            Err(unsafe { CallbackFailure::from_owned_handle(failure) })
                        }
                    })
                    .map_err(CallbackFailure::new)?
            });
            Some((identity, listener as Arc<VisibilityListener>))
        } else {
            None
        };
        bar.add_menu_visibility_listener(listener);
        Ok(())
    })())
}

fn action_bar_lease(input: &Reference) -> Result<&Lease> {
    if !input.has_class(ACTION_BAR.identity()) {
        return Err(native_throwable_sdk::class_cast_message(None));
    }
    let lease = unsafe { &*input.as_ptr().cast::<Lease>() };
    if lease.owner != std::thread::current().id() {
        return Err(CallbackFailure::new(
            native_handler_runtime::LooperError::WrongThread,
        ));
    }
    Ok(lease)
}

fn bar(input: &Reference) -> Result<&ActivityActionBar> {
    action_bar_lease(input).map(|lease| &lease.bar)
}

fn finish(result: Result<()>) -> *mut c_void {
    result
        .err()
        .map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}

unsafe fn set_action_bar_drawable(
    bar: &ActivityActionBar,
    position: u32,
    drawable: Option<DrawableReference>,
) -> Result<()> {
    unsafe {
        match position {
            0 => bar.set_icon_or_logo(false, drawable),
            1 => bar.set_icon_or_logo(true, drawable),
            2 => bar.set_home_as_up_indicator(drawable),
            3..=5 => bar.set_background(position, drawable),
            _ => Err(native_throwable_sdk::illegal_argument_message(None)),
        }
    }
}

/// # Safety
/// The ActionBar and nullable Drawable are valid references on the UI owner.
// API: M:android.app.ActionBar#setIcon(android.graphics.drawable.Drawable), M:android.app.ActionBar#setLogo(android.graphics.drawable.Drawable), M:android.app.ActionBar#setHomeAsUpIndicator(android.graphics.drawable.Drawable), M:android.app.ActionBar#setBackgroundDrawable(android.graphics.drawable.Drawable), M:android.app.ActionBar#setStackedBackgroundDrawable(android.graphics.drawable.Drawable), M:android.app.ActionBar#setSplitBackgroundDrawable(android.graphics.drawable.Drawable)
#[no_mangle]
pub unsafe extern "C" fn native_action_bar_sdk_set_drawable(
    input: &Reference,
    position: u32,
    drawable: Option<&Reference>,
) -> *mut c_void {
    finish(bar(input).and_then(|bar| {
        let drawable = drawable
            .map(|drawable| unsafe { crate::native_graphics_drawable::sdk::acquire(drawable) })
            .transpose()?;
        unsafe { set_action_bar_drawable(bar, position, drawable) }
    }))
}

/// # Safety
/// The ActionBar is live on its UI owner.
// API: M:android.app.ActionBar#setIcon(int), M:android.app.ActionBar#setLogo(int), M:android.app.ActionBar#setHomeAsUpIndicator(int)
#[no_mangle]
pub unsafe extern "C" fn native_action_bar_sdk_set_drawable_resource(
    input: &Reference,
    position: u32,
    resource: u32,
) -> *mut c_void {
    finish(bar(input).and_then(|bar| unsafe {
        let drawable = bar.drawable_resource(resource)?;
        set_action_bar_drawable(bar, position, drawable)
    }))
}

/// # Safety
/// The ActionBar and nullable description are live on the UI owner.
// API: M:android.app.ActionBar#setHomeActionContentDescription(CharSequence)
#[no_mangle]
pub unsafe extern "C" fn native_action_bar_sdk_set_home_content_description(
    input: &Reference,
    description: Option<&Reference>,
) -> *mut c_void {
    finish(bar(input).and_then(|bar| unsafe {
        let description = description
            .map(|text| native_spannable::sdk::acquire(text))
            .transpose()?;
        bar.set_home_content_description(description.map(|text| text.resident()))
    }))
}

/// # Safety
/// The ActionBar is live on its UI owner.
// API: M:android.app.ActionBar#setHomeActionContentDescription(int)
#[no_mangle]
pub unsafe extern "C" fn native_action_bar_sdk_set_home_description_resource(
    input: &Reference,
    resource: u32,
) -> *mut c_void {
    finish(bar(input).and_then(|bar| unsafe {
        let text = if resource == 0 {
            None
        } else {
            let text = bar.text_resource(resource)?;
            Some(native_spannable::PlainText::from_owned(
                text.text().to_utf16()?,
            ))
        };
        bar.set_home_content_description(text)
    }))
}

/// # Safety
/// The ActionBar and output slot are valid on the UI owner.
// API: M:android.app.ActionBar#getThemedContext()
#[no_mangle]
pub unsafe extern "C" fn native_action_bar_sdk_themed_context(
    input: &Reference,
    output: *mut ConstructorContext,
) -> *mut c_void {
    finish(bar(input).and_then(|bar| {
        let context = bar.themed_context()?;
        let object = context.retained_context()?;
        unsafe {
            output.write(crate::native_view::constructor_context::for_inflation(
                context, object,
            ));
        }
        Ok(())
    }))
}

/// # Safety
/// The ActionBar is live on its UI owner.
// API: M:android.app.ActionBar#setHomeButtonEnabled(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_action_bar_sdk_set_home_button_enabled(
    input: &Reference,
    _enabled: bool,
) -> *mut c_void {
    // The Toolbar navigation button is enabled whenever present.
    finish(bar(input).map(|_| ()))
}

/// # Safety
/// The original Activity is live on its owner and the title is a live text reference or null.
// API: M:android.app.Activity#setTitle(CharSequence)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_set_title(
    activity: *const Reference,
    title: *const Reference,
) -> *mut c_void {
    finish((|| {
        let base = unsafe { receiver(activity)? };
        let callback = base.paired_callback()?;
        let title = unsafe { title.as_ref() }
            .map(|title| unsafe { crate::native_spannable::sdk::acquire(title) })
            .transpose()?;
        unsafe { base.set_title_text(&callback, title.as_ref()) }
    })())
}

// API: M:android.app.Activity#getActionBar()
unsafe extern "C" fn retain(lease: *const c_void) {
    unsafe { Arc::increment_strong_count(lease.cast::<Lease>()) };
}

// API: M:android.app.Activity#getActionBar()
unsafe extern "C" fn release(lease: *const c_void) {
    drop(unsafe { Arc::from_raw(lease.cast::<Lease>()) });
}

/// # Safety
/// The original Activity and optional Toolbar remain live on their owner.
// API: M:android.app.Activity#setActionBar(android.widget.Toolbar)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_set_action_bar(
    activity: *const Reference,
    toolbar: *const Reference,
) -> *mut c_void {
    finish((|| {
        let base = unsafe { receiver(activity)? };
        let toolbar = if toolbar.is_null() {
            None
        } else {
            let view = unsafe { acquire_view_reference(toolbar)? };
            check_ui_owner(view.view())?;
            Some(view)
        };
        unsafe { base.set_action_bar(toolbar.as_ref()) }
    })())
}

/// # Safety
/// The original Activity and nullable result slots are valid on its owner.
// API: M:android.app.Activity#getActionBar()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_action_bar(
    activity: *const Reference,
    present: *mut bool,
    output: *mut Reference,
) -> *mut c_void {
    finish((|| {
        let base = unsafe { receiver(activity)? };
        let bar = unsafe { base.get_action_bar()? };
        unsafe {
            present.write(bar.is_some());
        }
        if let Some(bar) = bar {
            let lease = Arc::new(Lease {
                bar,
                owner: std::thread::current().id(),
                code: base.paired_callback()?.activity_code_source()?,
            });
            unsafe {
                output.write(Reference::from_class_parts(
                    Arc::into_raw(lease).cast(),
                    retain,
                    release,
                    ACTION_BAR.identity(),
                ));
            }
        }
        Ok(())
    })())
}

/// # Safety
/// The retained original ActionBar is live on its UI owner.
// API: M:android.app.ActionBar#setDisplayOptions(int), M:android.app.ActionBar#setDisplayOptions(int,int), M:android.app.ActionBar#setDisplayUseLogoEnabled(boolean), M:android.app.ActionBar#setDisplayShowHomeEnabled(boolean), M:android.app.ActionBar#setDisplayHomeAsUpEnabled(boolean), M:android.app.ActionBar#setDisplayShowTitleEnabled(boolean), M:android.app.ActionBar#setDisplayShowCustomEnabled(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_action_bar_sdk_set_display_options(
    input: &Reference,
    value: i32,
    mask: i32,
) -> *mut c_void {
    finish(bar(input).and_then(|bar| unsafe { bar.set_display_options(value, mask) }))
}

/// # Safety
/// The retained ActionBar and output are live on its UI owner.
// API: M:android.app.ActionBar#getDisplayOptions()
#[no_mangle]
pub unsafe extern "C" fn native_action_bar_sdk_display_options(
    input: &Reference,
    output: *mut i32,
) -> *mut c_void {
    finish(bar(input).map(|bar| unsafe { output.write(bar.display_options()) }))
}

/// # Safety
/// The retained ActionBar and output are live on its UI owner.
// API: M:android.app.ActionBar#getHeight()
#[no_mangle]
pub unsafe extern "C" fn native_action_bar_sdk_height(
    input: &Reference,
    output: *mut i32,
) -> *mut c_void {
    finish(bar(input).and_then(|bar| bar.height().map(|height| unsafe { output.write(height) })))
}

/// # Safety
/// The retained original ActionBar is live on its UI owner.
// API: M:android.app.ActionBar#show(), M:android.app.ActionBar#hide()
#[no_mangle]
pub unsafe extern "C" fn native_action_bar_sdk_set_showing(
    input: &Reference,
    showing: bool,
) -> *mut c_void {
    finish(bar(input).and_then(|bar| unsafe { bar.set_showing(showing) }))
}

/// # Safety
/// The retained ActionBar and output are live on its UI owner.
// API: M:android.app.ActionBar#isShowing()
#[no_mangle]
pub unsafe extern "C" fn native_action_bar_sdk_is_showing(
    input: &Reference,
    output: *mut bool,
) -> *mut c_void {
    finish(bar(input).and_then(|bar| bar.is_showing().map(|showing| unsafe { output.write(showing) })))
}

/// # Safety
/// The retained original ActionBar is live on its UI owner.
// API: M:android.app.ActionBar#setElevation(float)
#[no_mangle]
pub unsafe extern "C" fn native_action_bar_sdk_set_elevation(
    input: &Reference,
    value: f32,
) -> *mut c_void {
    finish(bar(input).and_then(|bar| unsafe { bar.set_elevation(value) }))
}

/// # Safety
/// The retained ActionBar and output are live on its UI owner.
// API: M:android.app.ActionBar#getElevation()
#[no_mangle]
pub unsafe extern "C" fn native_action_bar_sdk_elevation(
    input: &Reference,
    output: *mut f32,
) -> *mut c_void {
    finish(bar(input).and_then(|bar| unsafe { bar.elevation().map(|value| output.write(value)) }))
}

/// # Safety
/// Same retained ActionBar and nullable input or writable result on its UI owner.
// API: M:android.app.ActionBar#setHideOnContentScrollEnabled(boolean), M:android.app.ActionBar#isHideOnContentScrollEnabled()
#[no_mangle]
pub unsafe extern "C" fn native_action_bar_sdk_hide_on_content_scroll(
    input: &Reference, value: Option<&bool>, output: *mut bool,
) -> *mut c_void {
    finish(bar(input).and_then(|bar| {
        if let Some(value) = value { return bar.set_hide_on_content_scroll_enabled(*value); }
        unsafe { output.write(false) };
        Ok(())
    }))
}

/// # Safety
/// Same retained ActionBar and nullable input or writable result on its UI owner.
// API: M:android.app.ActionBar#setHideOffset(int), M:android.app.ActionBar#getHideOffset()
#[no_mangle]
pub unsafe extern "C" fn native_action_bar_sdk_hide_offset(
    input: &Reference, value: Option<&i32>, output: *mut i32,
) -> *mut c_void {
    finish(bar(input).and_then(|bar| {
        if let Some(value) = value { return bar.set_hide_offset(*value); }
        unsafe { output.write(bar.hide_offset()?) };
        Ok(())
    }))
}

fn set_title_text(bar: &ActivityActionBar, subtitle: bool, text: Option<TextRef>) -> Result<()> {
    unsafe {
        if subtitle {
            bar.set_subtitle(text)
        } else {
            bar.set_title(text)
        }
    }
}

/// # Safety
/// The retained ActionBar and optional title are live on its UI owner.
// API: M:android.app.ActionBar#setTitle(CharSequence), M:android.app.ActionBar#setSubtitle(CharSequence)
#[no_mangle]
pub unsafe extern "C" fn native_action_bar_sdk_set_title(
    input: &Reference,
    subtitle: bool,
    title: Option<&Reference>,
) -> *mut c_void {
    finish(bar(input).and_then(|bar| {
        let text = title
            .map(|title| unsafe { native_spannable::sdk::acquire(title) })
            .transpose()?;
        set_title_text(bar, subtitle, text.map(|text| text.resident()))
    }))
}

/// # Safety
/// The retained original ActionBar is live on its UI owner.
// API: M:android.app.ActionBar#setTitle(int), M:android.app.ActionBar#setSubtitle(int)
#[no_mangle]
pub unsafe extern "C" fn native_action_bar_sdk_set_title_resource(
    input: &Reference,
    subtitle: bool,
    resource: u32,
) -> *mut c_void {
    finish(bar(input).and_then(|bar| {
        let text = (resource != 0)
            .then(|| unsafe { bar.text_resource(resource) })
            .transpose()?;
        set_title_text(bar, subtitle, text)
    }))
}

/// # Safety
/// The retained ActionBar and nullable output slots are live on its UI owner.
// API: M:android.app.ActionBar#getTitle(), M:android.app.ActionBar#getSubtitle()
#[no_mangle]
pub unsafe extern "C" fn native_action_bar_sdk_title(
    input: &Reference,
    subtitle: bool,
    present: *mut bool,
    output: *mut Reference,
) -> *mut c_void {
    finish(bar(input).map(|bar| {
        let title = bar.title_text(subtitle);
        unsafe {
            present.write(title.is_some());
            if let Some(title) = title {
                output.write(native_spannable::sdk::reference(title.rooted()));
            }
        }
    }))
}

/// # Safety
/// The retained ActionBar and optional View remain live on their UI owner.
// API: M:android.app.ActionBar#setCustomView(android.view.View)
#[no_mangle]
pub unsafe extern "C" fn native_action_bar_sdk_set_custom_view(
    input: &Reference,
    view: Option<&Reference>,
) -> *mut c_void {
    finish(bar(input).and_then(|bar| {
        let view = view
            .map(|view| unsafe { acquire_view_reference(view) })
            .transpose()?;
        if let Some(view) = &view {
            check_ui_owner(view.view())?;
        }
        unsafe { bar.set_custom_view(view.as_ref()) }
    }))
}

/// # Safety
/// The original nullable View and LayoutParams arguments are live on the ActionBar owner.
// API: M:android.app.ActionBar#setCustomView(android.view.View,android.app.ActionBar.LayoutParams)
#[no_mangle]
pub unsafe extern "C" fn native_action_bar_sdk_set_custom_view_with_layout(
    input: &Reference, view: Option<&Reference>, params: Option<&Reference>,
) -> *mut c_void {
    finish(bar(input).and_then(|bar| {
        let view = view.map(|view| unsafe { acquire_view_reference(view) }).transpose()?;
        let params = if let Some(view) = &view {
            check_ui_owner(view.view())?;
            params.map(checked_action_bar_layout_params).transpose()?
        } else { None };
        unsafe { bar.set_custom_view_with_layout(view.as_ref(), params) }
    }))
}

fn checked_action_bar_layout_params(input: &Reference) -> Result<Arc<dyn crate::native_view::LayoutParamsObject>> {
    let params = unsafe { layout_params_sdk::receiver(input)? };
    if params.class_name() != ActionBarLayoutParams::CLASS {
        return Err(native_throwable_sdk::class_cast_message(None));
    }
    Ok(params)
}

/// # Safety
/// The output slot accepts one owned original LayoutParams reference.
// API: C:android.app.ActionBar.LayoutParams#<init>(int,int), C:android.app.ActionBar.LayoutParams#<init>(int,int,int), C:android.app.ActionBar.LayoutParams#<init>(int)
#[no_mangle]
pub unsafe extern "C" fn native_action_bar_layout_params_create(width: i32, height: i32,
    gravity: Option<&i32>, output: *mut Reference) -> *mut c_void {
    finish(layout_params_sdk::reference(Arc::new(ActionBarLayoutParams::new(
        width, height, gravity.copied().unwrap_or(ActionBarLayoutParams::DEFAULT_GRAVITY),
    ))).map(|params| unsafe { output.write(params) }))
}

/// # Safety
/// The constructor Context, original XML and output slot remain live through return.
// API: C:android.app.ActionBar.LayoutParams#<init>(android.content.Context,android.util.AttributeSet)
#[no_mangle]
pub unsafe extern "C" fn native_action_bar_layout_params_from_xml(context: &ConstructorContext,
    attributes: &native_system_resources_client::XmlParserSdkView, output: *mut Reference) -> *mut c_void {
    finish((|| {
        let context = unsafe { crate::native_view::constructor_context::arguments(context)? }.context;
        let mut parser = unsafe { constructor_attributes(attributes)? }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let params = unsafe { ActionBarLayoutParams::from_xml(context.as_ref(), &mut parser)? };
        unsafe { output.write(layout_params_sdk::reference(Arc::new(params))?) };
        Ok(())
    })())
}

/// # Safety
/// The source and output slot remain valid on their original layout owner.
// API: C:android.app.ActionBar.LayoutParams#<init>(android.app.ActionBar.LayoutParams), C:android.app.ActionBar.LayoutParams#<init>(android.view.ViewGroup.LayoutParams)
#[no_mangle]
pub unsafe extern "C" fn native_action_bar_layout_params_copy(source: &Reference, typed: bool,
    output: *mut Reference) -> *mut c_void {
    finish((|| {
        let source = unsafe { layout_params_sdk::receiver(source)? };
        let params = ActionBarLayoutParams::copy(source.as_ref(), typed)?;
        unsafe { output.write(layout_params_sdk::reference(Arc::new(params))?) };
        Ok(())
    })())
}

/// # Safety
/// The same ActionBar.LayoutParams and selected input or output stay live on its owner.
// API: F:android.app.ActionBar.LayoutParams#gravity
#[no_mangle]
pub unsafe extern "C" fn native_action_bar_layout_params_gravity(input: &Reference,
    new: Option<&i32>, output: *mut i32) -> *mut c_void {
    finish(checked_action_bar_layout_params(input).and_then(|params| {
        if let Some(new) = new { params.set_frame_gravity(*new) }
        else {
            let value = params.frame_gravity().ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
            unsafe { output.write(value) };
            Ok(())
        }
    }))
}

/// # Safety
/// The retained original ActionBar is live on its UI owner.
// API: M:android.app.ActionBar#setCustomView(int)
#[no_mangle]
pub unsafe extern "C" fn native_action_bar_sdk_set_custom_layout(
    input: &Reference,
    resource: u32,
) -> *mut c_void {
    finish(bar(input).and_then(|bar| unsafe { bar.inflate_custom_view(resource) }))
}

/// # Safety
/// The retained ActionBar and nullable output slots are live on its UI owner.
// API: M:android.app.ActionBar#getCustomView()
#[no_mangle]
pub unsafe extern "C" fn native_action_bar_sdk_custom_view(
    input: &Reference,
    present: *mut bool,
    output: *mut Object,
) -> *mut c_void {
    finish(bar(input).and_then(|bar| {
        let view = bar.custom_view()?;
        unsafe {
            present.write(view.is_some());
            if let Some(view) = view {
                output.write(view_result(view));
            }
        }
        Ok(())
    }))
}

/// # Safety
/// The Activity and its full component remain live on their owner.
// API: M:android.app.Activity#finishAfterTransition()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_finish_after_transition(
    activity: *const Reference,
) -> *mut c_void {
    finish((|| {
        let base = unsafe { receiver(activity)? };
        let callback = base.paired_callback()?;
        unsafe { base.finish_after_transition(&callback) }
    })())
}

/// # Safety
/// The live original Activity is on its owner and output is writable.
// API: M:android.app.Activity#onNavigateUp()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_super_on_navigate_up(
    activity: *const Reference,
    output: *mut bool,
) -> *mut c_void {
    finish((|| {
        let base = unsafe { receiver(activity)? };
        unsafe { output.write(base.navigate_up_without_parent()?) };
        Ok(())
    })())
}

/// # Safety
/// The original Activity and optional Menu are live SDK loans. The result is
/// writable for an open callback. The caller holds the Activity's UI owner.
// API: M:android.app.Activity#onMenuOpened(int,android.view.Menu), M:android.app.Activity#onPanelClosed(int,android.view.Menu), M:android.app.Activity#onOptionsMenuClosed(android.view.Menu), M:android.app.Activity#onContextMenuClosed(android.view.Menu), M:android.app.Activity#onCreatePanelMenu(int,android.view.Menu), M:android.app.Activity#onPreparePanel(int,android.view.View,android.view.Menu), M:android.app.Activity#onCreateOptionsMenu(android.view.Menu), M:android.app.Activity#onPrepareOptionsMenu(android.view.Menu), M:android.app.Activity#onOptionsItemSelected(android.view.MenuItem), M:android.app.Activity#onContextItemSelected(android.view.MenuItem)
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_super_menu_callback(
    activity: &Reference, operation: u32, feature: i32, arg: Option<&Reference>, accepted: *mut bool,
) -> *mut c_void {
    finish((|| {
        let base = menu_activity(activity)?;
        if operation == MenuCallback::ParentOptionsItem as u32 || operation == MenuCallback::ParentContextItem as u32 {
            let item = arg.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let item = crate::native_menu::item_from_reference(item)?;
            let selected = base.super_on_menu_item_selected(operation == MenuCallback::ParentContextItem as u32, item)?;
            unsafe { accepted.write(selected) };
            return Ok(());
        }
        let menu = arg.map(crate::native_menu::menu_from_reference).transpose()?;
        match operation {
            value if value == MenuCallback::Opened as u32 => {
                let opened = unsafe { base.super_on_menu_opened(feature)? };
                unsafe { accepted.write(opened) };
                Ok(())
            }
            value if value == MenuCallback::PanelClosed as u32 => {
                unsafe { base.super_on_panel_closed(feature, menu) }
            }
            value if value == MenuCallback::OptionsClosed as u32 => base.super_on_menu_closed(false, menu),
            value if value == MenuCallback::ContextClosed as u32 => base.super_on_menu_closed(true, menu),
            value if value == MenuCallback::CreateFragmentOptions as u32 => {
                let menu = menu.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let inflater = unsafe { base.options_menu_inflater()? };
                let shown = base.fragments().manager().create_options_menu(menu, &inflater)?;
                unsafe { accepted.write(shown) };
                Ok(())
            }
            value if value == MenuCallback::PrepareFragmentOptions as u32 => {
                let menu = menu.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let shown = base.fragments().manager().prepare_options_menu(menu)?;
                unsafe { accepted.write(shown) };
                Ok(())
            }
            value if value == MenuCallback::CreateParentOptions as u32 || value == MenuCallback::PrepareParentOptions as u32 => {
                let menu = menu.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let shown = base.super_on_options_menu(value == MenuCallback::PrepareParentOptions as u32, menu)?;
                unsafe { accepted.write(shown) };
                Ok(())
            }
            _ => Err(native_throwable_sdk::illegal_argument_message(None)),
        }
    })())
}

/// The original Activity's cached themed inflater.
/// # Safety
/// The caller holds the Activity's UI owner and a writable result.
// API: M:android.app.Activity#getMenuInflater()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_get_menu_inflater(
    activity: &Reference, output: *mut Reference,
) -> *mut c_void {
    finish((|| {
        let base = menu_activity(activity)?;
        let inflater = unsafe { base.options_menu_inflater()? };
        let inflater = crate::native_menu::export_bound_inflater(inflater)?;
        unsafe { output.write(inflater) };
        Ok(())
    })())
}

/// # Safety
/// The reference is the original live Activity supplied by the SDK.
// API: M:android.app.Activity#openOptionsMenu(), M:android.app.Activity#closeOptionsMenu(), M:android.app.Activity#invalidateOptionsMenu()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_options_menu(
    activity: &Reference, operation: u32,
) -> *mut c_void {
    finish((|| {
        let base = menu_activity(activity)?;
        unsafe { base.options_menu(OptionsMenuOperation::try_from(operation)?) }
    })())
}

fn menu_activity(activity: &Reference) -> Result<ActivityBaseReference> {
    let base = unsafe { receiver(activity)? };
    if !base.handler().is_current_thread() {
        return Err(CallbackFailure::new(native_handler_runtime::LooperError::WrongThread));
    }
    Ok(base)
}
