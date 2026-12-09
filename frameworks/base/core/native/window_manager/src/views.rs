// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! WindowManagerGlobal.addView's original concrete Root-construction body.
//! This same-owner crate borrows the one registry/mLock; it owns no lists,
//! singleton, Root factory, Context authority or alternate global manager.
#![allow(missing_docs)]
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use crate::native_view::ViewReference;
use crate::native_window_manager_layout_params::WindowAttributesReference;
use crate::native_window_manager_global_registry::{WindowManagerGlobal, view_text};
use std::sync::{Arc, atomic::Ordering::Relaxed};

/// Original addView with its same mutable LayoutParams, live tables and catch.
/// # Safety
/// Caller retains the actual View, Context/APP image and nullable parent Window
/// on their original owner through Root construction, callbacks and final release.
pub unsafe fn add_view(global: &Arc<WindowManagerGlobal>, view: Option<&ViewReference>,
    attributes: &WindowAttributesReference, display: Option<&native_display_client::Display>,
    parent: Option<&dyn crate::native_window_manager_global::ParentWindow>, user_id: i32,
    attached_component: Option<native_application_abi::SourceLease>)
    -> Result<(), CallbackFailure> {
    let view = view.ok_or_else(|| argument("view must not be null"))?;
    let display = display.ok_or_else(|| argument("display must not be null"))?;
    // The actual caller already holds the original WindowManager.LayoutParams
    // class allocation; a foreign/plain class never reaches this typed entry.
    let params = attributes.attributes();
    if let Some(parent) = parent { parent.adjust_layout_params_for_sub_window(attributes)?; }
    else if let Some(context) = view.view().context() {
        if context.application_flags()? & 0x2000_0000 != 0 {
            params.flags.fetch_or(0x0100_0000, Relaxed);
        }
    }

    let _lock = global.monitor.enter();
    global.start_watching_properties()?;
    let index = global.find_view_locked(view, false)?;
    if let Some(index) = index {
        let dying = global.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .dying_views.iter().any(|candidate| candidate.same_instance(view));
        if dying { global.root_at(index)?.do_die()?; }
        else {
            let mut message = "View ".to_utf16_vec();
            message.extend(view_text(Some(view))?);
            message.extend(" has already been added to the window manager.".encode_utf16());
            return Err(native_throwable_sdk::illegal_state_message(Some(&message)));
        }
    }

    let mut panel_parent = None;
    if (1000..=1999).contains(&params.window_type.load(Relaxed)) {
        let count = global.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).views.len();
        for index in 0..count {
            let window = global.root_at(index)?.window_token();
            let token = params.token.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            if token.as_ref() == Some(&window) { panel_parent = Some(global.view_at(index)?); }
        }
    }
    let mut windowless_session = None;
    if params.token.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some()
        && panel_parent.is_none() {
        let mut index = 0;
        loop {
            let maybe_parent = {
                let fields = global.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if index >= fields.windowless_roots.len() { break; }
                fields.windowless_roots[index].clone()
            };
            let window = maybe_parent.window_token();
            let token = params.token.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            if token.as_ref() == Some(&window) {
                windowless_session = maybe_parent.window_session();
                break;
            }
            index += 1;
        }
    }

    // Original constructor-argument order: getContext, Display, then the
    // default WMG.getWindowSession and new WindowLayout delegation. Native
    // context_source only clones the already-rooted View's same ownership.
    let context = view.view().context().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let source = view.context_source()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let (session, layout) = match windowless_session {
        Some(session) => (Some(session), crate::native_window_layout::WindowLayout::windowless()),
        None => (crate::native_window_manager_global_session::get_window_session()?,
            crate::native_window_layout::WindowLayout::default()),
    };
    let root = crate::native_view_root_impl_instance::ViewRootImpl::create_owned(context, source,
        display.clone(), session, layout)?;
    view.view().set_window_layout_params(attributes)?;
    let root_port = root.window_root_lease(attached_component);
    {
        let mut fields = global.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.views.push(view.clone());
        fields.roots.push(root_port);
        fields.params.push(attributes.clone());
    }
    // Java catches RuntimeException only. A cleanup failure replaces the
    // original failure; no additional rollback applies to another Throwable.
    let result = root.set_view(view, params, panel_parent.as_ref(), user_id);
    if let Err(failure) = result {
        if native_throwable_sdk::borrowed_readout(&failure)
            .map_or(false, |readout| readout.operations.runtime_exception) {
            let view_index = match index {
                Some(index) => Some(index),
                None => global.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .views.len().checked_sub(1),
            };
            if let Some(index) = view_index { global.remove_view_locked(index, true)?; }
        }
        return Err(failure);
    }
    Ok(())
}
fn argument(message: &str) -> CallbackFailure {
    native_throwable_sdk::illegal_argument_message(Some(&message.to_utf16_vec()))
}

unsafe fn global_from(global: *const native_application_abi::Reference)
    -> Result<Arc<WindowManagerGlobal>, CallbackFailure> {
    let global = global.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    Arc::increment_strong_count(global.as_ptr().cast::<WindowManagerGlobal>());
    Ok(Arc::from_raw(global.as_ptr().cast::<WindowManagerGlobal>()))
}

/// Original WindowManagerGlobal.addView(view, params, display, null parent, userId),
/// as Shell's starting-window creator calls it directly.
/// # Safety
/// global is the getInstance Reference; view/params are live API References; display
/// is a borrowed nullable Display SDK view; all stay rooted on the caller's main owner.
// API: M:android.view.WindowManagerGlobal#addView(android.view.View,android.view.ViewGroup.LayoutParams,android.view.Display,android.view.Window,int)
#[no_mangle]
pub unsafe extern "C" fn native_window_manager_global_sdk_add_view(global: *const native_application_abi::Reference,
    view: *const native_application_abi::Reference, params: *const native_application_abi::Reference,
    display: *const native_display_client::Display, user_id: i32) -> *mut std::ffi::c_void {
    (|| {
        let global = global_from(global)?;
        let view = view.as_ref().map(|value| ViewReference::acquire_from_reference(value)).transpose()?.flatten();
        let params = params.as_ref().and_then(|value| WindowAttributesReference::from_borrowed_reference(value))
            .ok_or_else(|| argument("Params must be WindowManager.LayoutParams"))?;
        let display = display.as_ref().cloned();
        add_view(&global, view.as_ref(), &params, display.as_ref(), None, user_id, None)
    })().err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original WindowManagerGlobal.removeView(view, immediate).
/// # Safety
/// global is the getInstance Reference and view a live View API Reference.
// API: M:android.view.WindowManagerGlobal#removeView(android.view.View,boolean)
#[no_mangle]
pub unsafe extern "C" fn native_window_manager_global_sdk_remove_view(global: *const native_application_abi::Reference,
    view: *const native_application_abi::Reference, immediate: bool) -> *mut std::ffi::c_void {
    (|| {
        let global = global_from(global)?;
        let view = view.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let view = ViewReference::acquire_from_reference(view)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        global.remove_view(&view, immediate)
    })().err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
