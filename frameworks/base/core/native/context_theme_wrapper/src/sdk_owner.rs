// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Publishes the existing original constructor, without moving any Context state.
use native_application_abi::{Reference, SharedReference};
use crate::native_context_theme_wrapper_sdk::ContextThemeWrapper as Sdk;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::{ResourcesSdkView, ResourceReadError, Theme};
use crate::native_view::ViewContext;
use std::{ffi::c_void, sync::Arc};
struct Lease {
    context: Arc<super::InflationThemeContext>,
    // Retire the actual base/component only after all wrapper destruction returns.
    source: SharedReference,
}
// API: C:android.view.ContextThemeWrapper#<init>(android.content.Context,int)
unsafe extern "C" fn retain(raw: *const c_void) {
    Arc::increment_strong_count(raw.cast::<Lease>());
}
// API: C:android.view.ContextThemeWrapper#<init>(android.content.Context,int)
unsafe extern "C" fn release(raw: *const c_void) { drop(Arc::from_raw(raw.cast::<Lease>())); }
// API: M:android.content.ContextWrapper#getResources()
unsafe extern "C" fn resources(raw: *const c_void, output: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const ResourcesSdkView)) -> *mut c_void {
    let owner = &*raw.cast::<Lease>();
    (|| -> Result<(), CallbackFailure> {
        let resources = owner.context.view_resources()?;
        let view = resources.as_ref().map(|resources|
            resources.sdk_view(crate::native_system_resources::system_sdk_view)
                .map_err(ResourceReadError::into_callback_failure)).transpose()?;
        receive(output, view.as_ref().map_or(std::ptr::null(), |value| value));
        Ok(())
    })().err().map_or(std::ptr::null_mut(), |error|
        error.into_owned_handle())
}

// API: M:android.content.Context#getTheme()
unsafe extern "C" fn theme(raw: *const c_void, output: *mut Theme) -> *mut c_void {
    let owner = &*raw.cast::<Lease>();
    let result = owner.context.view_theme().and_then(|theme|
        theme.ok_or_else(native_throwable_sdk::null_pointer_failure));
    match result {
        Ok(theme) => {
            output.write(theme);
            std::ptr::null_mut()
        }
        Err(error) => error.into_owned_handle(),
    }
}
/// Original ContextThemeWrapper(base, themeResId), with lazy original resources.
/// # Safety
/// Base is this actual Context facet, kept on its original main owner through
/// construction; an outward source promotes the same complete component.
pub unsafe fn new_sdk(base: Arc<dyn ViewContext>, resource: u32) -> Result<Sdk, CallbackFailure> {
    let context = super::InflationThemeContext::new(base, resource)?;
    let source = context.retained_context()?;
    Ok(Sdk { object: unsafe { SharedReference::from_owned(Reference::from_class_parts( Arc::into_raw(Arc::new(Lease { context, source })).cast(),
        retain, release, REFERENCE_CLASS.identity())) }, get_resources: resources, get_theme: theme })
}

/// Gets the actual inflater cached by the original ContextThemeWrapper.
/// # Safety
/// The caller runs on the original attached Context's main owner.
pub unsafe fn inflater_for_sdk(wrapper: &Sdk,
    from_base: impl FnOnce() -> Result<Arc<crate::native_layout_inflater::LayoutInflater>, CallbackFailure>)
    -> Result<Arc<crate::native_layout_inflater::LayoutInflater>, CallbackFailure> {
    let object = wrapper.object.as_reference();
    if !object.has_class(REFERENCE_CLASS.identity()) {
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidInput,
            "expected this Framework's ContextThemeWrapper reference")));
    }
    let owner = &*object.as_ptr().cast::<Lease>();
    owner.context.layout_inflater_from(from_base)
}

/// Original ContextThemeWrapper(Context base, Resources.Theme theme): the same wrapper
/// owner with mThemeResource 0 and mTheme assigned to the given Theme object, issued as
/// the constructor Context argument its Views and LayoutInflater.from(wrapper) receive.
/// # Safety
/// base is a live constructor Context argument; theme borrows a live Theme SDK view;
/// output is writable and adopts one owned constructor argument.
// API: C:android.view.ContextThemeWrapper#<init>(android.content.Context,android.content.res.Resources.Theme)
#[no_mangle]
pub unsafe extern "C" fn native_context_theme_wrapper_sdk_new_with_theme(
    base: *const crate::native_view::object_abi::ConstructorContext, theme: *const Theme,
    output: *mut crate::native_view::object_abi::ConstructorContext) -> *mut c_void {
    (|| -> Result<(), CallbackFailure> {
        let base = base.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let active = crate::native_view::constructor_context::arguments(base)?;
        let theme = theme.as_ref();
        if theme.is_some_and(|theme| !theme.has_original_owner()) {
            return Err(native_throwable_sdk::class_cast_message(None));
        }
        let context = super::InflationThemeContext::new(active.context.clone(), 0)?;
        context.set_theme_object(theme.cloned());
        let object = crate::native_view::ViewContext::retained_context(context.as_ref())?;
        output.write(crate::native_view::constructor_context::for_inflation(context, object));
        Ok(())
    })().err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
