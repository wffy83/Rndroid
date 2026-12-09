// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Display/WindowManager Android SDK projections. Listener registration,
//! generation cancellation and queue state remain in their existing Frame owners.
use super::{complete, reference_result, Error, NativeApplicationContext};
use native_context_sdk_abi::{Complete, DisplayListenerDispatch, Reference, ReferenceResult};
use native_handler_runtime::{CallbackFailure, Handler};
use std::{ffi::c_void, mem::size_of, sync::{Arc, Mutex}};

struct Listener {
    dispatch: DisplayListenerDispatch,
    // LAST: the foreign dispatch/object release has returned before its whole
    // ServiceRecord/EngineWrapper and image source can retire.
    source: native_application_abi::SharedReference,
}

/// The original ContextImpl.getDisplay call, rather than a default-id manager substitute.
/// # Safety
/// context is its live Frame issuer; output is writable through the synchronous call.
// API: M:android.content.Context#getDisplay()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_context_display(context: *const c_void,
    present: *mut bool, output: *mut native_display_client::Display) -> *mut c_void {
    match (*context.cast::<NativeApplicationContext>()).get_display() {
        Ok(display) => {
            present.write(display.is_some());
            if let Some(display) = display { output.write(display); }
            std::ptr::null_mut()
        }
        Err(original) => original.into_owned_handle(),
    }
}
impl Listener {
    fn invoke(&self, callback: unsafe extern "C" fn(*const c_void, i32) -> *mut c_void,
        id: i32) -> Result<(), CallbackFailure> {
        let raw = unsafe { callback(self.dispatch.object.as_ptr(), id) };
        if raw.is_null() { Ok(()) } else { Err(unsafe {
            CallbackFailure::from_owned_handle(raw)
        }) }
    }
}
impl crate::native_display_manager_client::DisplayListener for Listener {
    fn identity(&self) -> usize { self.dispatch.object.as_ptr() as usize }
    fn on_display_added(&self, id: i32) -> Result<(), CallbackFailure> {
        self.invoke(self.dispatch.added, id)
    }
    fn on_display_changed(&self, id: i32) -> Result<(), CallbackFailure> {
        self.invoke(self.dispatch.changed, id)
    }
    fn on_display_removed(&self, id: i32) -> Result<(), CallbackFailure> {
        self.invoke(self.dispatch.removed, id)
    }
}

/// Original Context DisplayManager fetcher, retaining its actual Global/cache and Context.
/// # Safety
/// context is the same ContextImpl-issued SDK payload and completion is synchronous.
// API: M:android.content.Context#getSystemService(Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_display_manager(context: *const c_void,
    receive: ReferenceResult, output: *mut c_void) {
    let result = (*context.cast::<NativeApplicationContext>()).display_manager()
        .map(Some).map_err(|error| Error::Original(crate::native_display_manager_global::creation_failure(error)));
    reference_result(result, receive, output);
}

/// Original getDisplay on this same Context fetcher's weak per-display cache.
/// # Safety
/// owner is its issued facade and output is writable through this synchronous call.
// API: M:android.hardware.display.DisplayManager#getDisplay(int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_display_get(owner: *const c_void, id: i32,
    present: *mut bool, output: *mut native_display_client::Display) -> *mut c_void {
    use crate::native_display_manager_client::GetDisplayError;
    let result = (*owner.cast::<super::super::NativeContextDisplayManager>()).get_display(id)
        .map_err(|failure| match failure {
            GetDisplayError::Query(original) => crate::native_display_manager_global::display_query_failure(original),
            GetDisplayError::Context(diagnostic) | GetDisplayError::Resources(diagnostic) =>
                super::super::context_failure::boundary(diagnostic),
        });
    match result {
        Ok(display) => {
            present.write(display.is_some());
            if let Some(display) = display { output.write(display); }
            std::ptr::null_mut()
        }
        Err(original) => original.into_owned_handle(),
    }
}

/// Visits the original getDisplays(null) results in display-manager order.
/// # Safety
/// The facade and callback are live through RETURN. Each visit transfers an
/// owning reference to one existing Display, including on callback failure.
// API: M:android.hardware.display.DisplayManager#getDisplays()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_display_get_displays(
    owner: *const c_void, output: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, native_display_client::Display) -> *mut c_void,
) -> *mut c_void {
    use crate::native_display_manager_client::{GetDisplayError, GetDisplaysError};
    let result = (*owner.cast::<super::super::NativeContextDisplayManager>()).get_displays()
        .map_err(|failure| match failure {
            GetDisplaysError::Query(original) | GetDisplaysError::Display(GetDisplayError::Query(original)) =>
                crate::native_display_manager_global::display_query_failure(original),
            GetDisplaysError::Display(GetDisplayError::Context(diagnostic) | GetDisplayError::Resources(diagnostic)) =>
                super::super::context_failure::boundary(diagnostic),
        });
    match result {
        Err(failure) => failure.into_owned_handle(),
        Ok(displays) => {
            for display in displays {
                let failure = receive(output, display);
                if !failure.is_null() {
                    return failure;
                }
            }
            std::ptr::null_mut()
        }
    }
}

/// Original nullable-Handler overload. The complete callback/source is retained
/// before delegate construction, lookup, registration or synchronous callback can accept it.
/// # Safety
/// owner, dispatch and source are borrowed live; handler transfers one canonical
/// Handler owner lease if non-null. dispatch has this exact paired table layout.
// API: M:android.hardware.display.DisplayManager#registerDisplayListener(android.hardware.display.DisplayManager.DisplayListener,android.os.Handler)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_display_register(owner: *const c_void,
    dispatch: *const DisplayListenerDispatch, handler: *const c_void,
    source: *const Reference) -> *mut c_void {
    let source = native_application_abi::SharedReference::from_owned(
        source.as_ref().expect("Display registration complete source").clone(),
    );
    let handler = (!handler.is_null()).then(|| Handler::from_owned_native_handle(handler));
    let result = (|| {
        let dispatch = dispatch.as_ref().expect("nonnull original DisplayListener");
        if dispatch.struct_size as usize != size_of::<DisplayListenerDispatch>() || dispatch.reserved != 0 {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
                "Native DisplayListener has an invalid exact-size receipt")));
        }
        let listener: Arc<dyn crate::native_display_manager_client::DisplayListener> = Arc::new(Listener {
            dispatch: dispatch.clone(), source: source.clone(),
        });
        (*owner.cast::<super::super::NativeContextDisplayManager>())
            .register_display_listener_with_optional_handler(listener, handler.as_ref())
            .map_err(crate::native_display_manager_global::display_query_failure)
    })();
    result.err().map_or(std::ptr::null_mut(), |failure|
        failure.into_owned_handle())
}

/// Same listener allocation identity; Global invalidates its existing queued generation.
/// # Safety
/// owner is the fetcher-issued facade; the APP holds the same listener through this call.
// API: M:android.hardware.display.DisplayManager#unregisterDisplayListener(android.hardware.display.DisplayManager.DisplayListener)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_display_unregister(owner: *const c_void,
    identity: usize) -> *mut c_void {
    (*owner.cast::<super::super::NativeContextDisplayManager>())
        .unregister_display_listener_identity(identity)
        .map_err(crate::native_display_manager_global::display_query_failure)
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original ContextImpl.getDisplayId query, including its actual default-display fallback.
/// # Safety
/// context and scalar output are live through synchronous completion.
// API: M:android.content.Context#getDisplayId()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_display_id(context: *const c_void,
    value: *mut i32, receive: Complete, output: *mut c_void) {
    let result = (*context.cast::<NativeApplicationContext>()).get_display_id()
        .map_err(|error| Error::Original(super::super::context_failure::boundary(error)))
        .map(|id| value.write(id));
    complete(result, receive, output);
}

/// Original same cached WindowManager followed by getCurrentWindowMetrics. The
/// ResourcesManager monitor and lazy-insets capture remain in its original controller.
/// # Safety
/// context is its original issued payload and receive is synchronous.
// API: M:android.view.WindowManager#getCurrentWindowMetrics(), M:android.content.Context#getSystemService(Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_current_window_metrics(context: *const Reference,
    receive: ReferenceResult, output: *mut c_void) {
    let result = context.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)
        .and_then(|reference| NativeApplicationContext::retain_api_reference(reference))
        .and_then(|context| context.window_manager().and_then(|manager| manager.current_window_metrics()))
        .map(Some).map_err(Error::Original);
    reference_result(result, receive, output);
}

/// Original Context WindowManager CachedServiceFetcher, retaining its SAME Context
/// and actual cached manager. No new Context Arc, manager or metrics snapshot is made.
/// # Safety
/// context is its owner-issued complete Context reference and receive is synchronous.
// API: M:android.content.Context#getSystemService(Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_window_manager(context: *const Reference,
    receive: ReferenceResult, output: *mut c_void) {
    let result = context.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)
        .and_then(|reference| NativeApplicationContext::retain_api_reference(reference))
        .and_then(|context| context.window_manager())
        .map(Some).map_err(Error::Original);
    reference_result(result, receive, output);
}

/// Original getCurrentWindowMetrics on the getter-issued manager itself, without
/// a second Context.getSystemService call or different manager allocation.
/// # Safety
/// manager is this same-version issuer's WindowManagerReference API payload.
// API: M:android.view.WindowManager#getCurrentWindowMetrics()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_window_manager_current_metrics(manager: *const c_void,
    receive: ReferenceResult, output: *mut c_void) {
    let result = (*manager.cast::<crate::native_window_manager_impl::WindowManagerReference>())
        .current_window_metrics().map(Some).map_err(Error::Original);
    reference_result(result, receive, output);
}

/// Original addView on the Context-getter-issued manager and shared WMG.
/// # Safety
/// The manager, View and LayoutParams are live SDK leases. The original View
/// source remains rooted through construction, callbacks and release.
// API: M:android.view.ViewManager#addView(android.view.View,android.view.ViewGroup.LayoutParams)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_window_manager_add_view(manager: *const c_void,
    view: *const Reference, params: *const Reference) -> *mut c_void {
    let result = (|| {
        let view = view.as_ref().map(|value| crate::native_view::ViewReference::acquire_from_reference(value))
            .transpose()?.flatten();
        if let Some(view) = &view {
            crate::native_view::object_owner::check_ui_owner(view.view())?;
        }
        let params = params.as_ref().and_then(|value|
            crate::native_window_manager_layout_params::WindowAttributesReference::from_borrowed_reference(value))
            .ok_or_else(|| native_throwable_sdk::illegal_argument_message(Some(
                &"Params must be WindowManager.LayoutParams".encode_utf16().collect::<Vec<_>>())))?;
        (*manager.cast::<crate::native_window_manager_impl::WindowManagerReference>()).add_view(view.as_ref(), &params)
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original updateViewLayout, including View/params validation in the same WMG.
/// # Safety
/// Same retained manager, View, attributes and complete APP source.
// API: M:android.view.ViewManager#updateViewLayout(android.view.View,android.view.ViewGroup.LayoutParams)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_window_manager_update_view(manager: *const c_void,
    view: *const Reference, params: *const Reference) -> *mut c_void {
    let result = (|| {
        let view = view.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let view = crate::native_view::ViewReference::acquire_from_reference(view)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        crate::native_view::object_owner::check_ui_owner(view.view())?;
        let params = params.as_ref().and_then(|value|
            crate::native_window_manager_layout_params::WindowAttributesReference::from_borrowed_reference(value));
        (*manager.cast::<crate::native_window_manager_impl::WindowManagerReference>()).update_view_layout(&view, params.as_ref())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original removeViewImmediate on this manager's same shared WindowManagerGlobal.
/// # Safety
/// Same retained View and complete source through detach and final release.
// API: M:android.view.WindowManager#removeViewImmediate(android.view.View)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_window_manager_remove_view_immediate(manager: *const c_void,
    view: *const Reference) -> *mut c_void {
    let result = (|| {
        let view = view.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let view = crate::native_view::ViewReference::acquire_from_reference(view)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        crate::native_view::object_owner::check_ui_owner(view.view())?;
        (*manager.cast::<crate::native_window_manager_impl::WindowManagerReference>()).remove_view_immediate(&view)
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Same controller's original possible-maximum query, emitting borrowed same-object references.
/// # Safety
/// manager is its live SDK payload; receive clones any escaping references synchronously.
// API: M:android.view.WindowManager#getPossibleMaximumWindowMetrics(int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_window_manager_possible_metrics(manager: *const c_void,
    display_id: i32, receive: unsafe extern "C" fn(*mut c_void, *const Reference, usize) -> *mut c_void,
    output: *mut c_void) -> *mut c_void {
    match (*manager.cast::<crate::native_window_manager_impl::WindowManagerReference>())
        .possible_maximum_window_metrics(display_id) {
        Ok(values) => receive(output, values.as_ptr(), values.len()),
        Err(failure) => failure.into_owned_handle(),
    }
}

/// Original WindowMetrics.toString, including its nullable unevaluated Insets field.
/// # Safety
/// metrics is its retained owner object; receive consumes only a synchronous borrowed span.
// API: M:java.lang.Object#toString()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_window_metrics_text(metrics: *const c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> *mut c_void,
    output: *mut c_void) -> *mut c_void {
    match (*metrics.cast::<crate::native_window_manager_impl::WindowMetrics>()).diagnostic_text() {
        Ok(text) => receive(output, text.as_ptr(), text.len()),
        Err(failure) => failure.into_owned_handle(),
    }
}

/// Same WindowManager fetcher and controller, with maxBounds captured under
/// ResourcesManager's original monitor; no lazy Insets query occurs here.
/// # Safety
/// context and synchronous result sink are original live SDK leases.
// API: M:android.view.WindowManager#getMaximumWindowMetrics(), M:android.content.Context#getSystemService(Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_maximum_window_metrics(context: *const Reference,
    receive: ReferenceResult, output: *mut c_void) {
    let result = context.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)
        .and_then(|reference| NativeApplicationContext::retain_api_reference(reference))
        .and_then(|context| context.window_manager().and_then(|manager| manager.maximum_window_metrics()))
        .map(Some).map_err(Error::Original);
    reference_result(result, receive, output);
}

/// Original lazy WindowMetrics.getWindowInsets returns the same cached value.
/// # Safety
/// metrics is its constructor-issued object and sink is synchronous.
// API: M:android.view.WindowMetrics#getWindowInsets()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_window_metrics_insets(metrics: *const c_void,
    receive: ReferenceResult, output: *mut c_void) {
    match (*metrics.cast::<crate::native_window_manager_impl::WindowMetrics>()).window_insets() {
        Ok(value) => {
            let reference = crate::native_window_insets::sdk::reference(&value);
            receive(output, &reference, native_context_sdk_abi::StatusRef::OK, std::ptr::null_mut());
        }
        Err(failure) => receive(output, std::ptr::null(), native_context_sdk_abi::StatusRef::OK,
            failure.into_owned_handle()),
    }
}

/// Original current per-type insets, with the same immutable Insets/NONE object.
/// # Safety
/// insets is its original WindowInsets API value; values has four writable i32s.
// API: M:android.view.WindowInsets#getInsets(int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_window_insets_get(insets: *const c_void,
    types: i32, values: *mut i32, receive: ReferenceResult, output: *mut c_void) {
    let value = (*insets.cast::<crate::native_window_insets::WindowInsets>()).get_insets(types);
    std::ptr::copy_nonoverlapping(value.values().as_ptr(), values, 4);
    let reference = crate::native_graphics_insets::sdk::reference(&value);
    receive(output, &reference, native_context_sdk_abi::StatusRef::OK, std::ptr::null_mut());
}

/// Original getSystemWindowInsetBottom from this same owner's compat policy.
/// # Safety
/// Same canonical WindowInsets and writable synchronous scalar result.
// API: M:android.view.WindowInsets#getSystemWindowInsetBottom()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_window_insets_system_bottom(insets:*const c_void,
    output:*mut i32){
    output.write((*insets.cast::<crate::native_window_insets::WindowInsets>()).system_window_insets().values()[3]);
}
/// # Safety
/// Same canonical retained WindowInsets and writable synchronous scalar output.
// API: M:android.view.WindowInsets#isVisible(int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_window_insets_visible(insets:*const c_void,
    types:i32,output:*mut bool){
    output.write((*insets.cast::<crate::native_window_insets::WindowInsets>()).is_visible(types));
}

/// Original nullable getDisplayCutout, retaining the SAME immutable cutout in
/// its original geometry owner rather than allocating an APP copy or wrapper.
/// # Safety
/// insets is its issued WindowInsets and the synchronous sink retains the result.
// API: M:android.view.WindowInsets#getDisplayCutout()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_window_insets_cutout(insets: *const c_void,
    receive: ReferenceResult, output: *mut c_void) {
    // API: M:android.view.WindowInsets#getDisplayCutout()
    unsafe extern "C" fn retain(data: *const c_void) {
        let borrowed = std::mem::ManuallyDrop::new(
            crate::native_display_geometry_value_client::DefaultCutout::adopt(data));
        std::mem::forget(crate::native_display_geometry_value_client::DefaultCutout::clone(&borrowed));
    }
    // API: M:android.view.WindowInsets#getDisplayCutout()
    unsafe extern "C" fn release(data: *const c_void) {
        drop(crate::native_display_geometry_value_client::DefaultCutout::adopt(data));
    }
    let value = (*insets.cast::<crate::native_window_insets::WindowInsets>()).display_cutout();
    let reference = value.map(|value| {
        let owned = value.clone();
        let data = owned.as_owner_handle();
        std::mem::forget(owned);
        unsafe { Reference::from_raw_parts(data, retain, release) }
    });
    receive(output, reference.as_ref().map_or(std::ptr::null(), |value| value),
        native_context_sdk_abi::StatusRef::OK, std::ptr::null_mut());
}

/// Original four safe-inset getters on the same returned DisplayCutout value.
/// # Safety
/// cutout is its retained original geometry allocation, values has four slots.
// API: M:android.view.DisplayCutout#getSafeInsetLeft(), M:android.view.DisplayCutout#getSafeInsetTop(), M:android.view.DisplayCutout#getSafeInsetRight(), M:android.view.DisplayCutout#getSafeInsetBottom()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_display_cutout_safe_insets(cutout: *const c_void,
    values: *mut i32) {
    let borrowed = std::mem::ManuallyDrop::new(
        crate::native_display_geometry_value_client::DefaultCutout::adopt(cutout));
    std::ptr::copy_nonoverlapping(borrowed.safe_insets().as_ptr(), values, 4);
}

/// Original maximum Insets query; the returned immutable Insets/NONE keeps
/// the allocating owner's identity in addition to its four public field values.
/// # Safety
/// insets is issued above; values has four writable i32s and sink is synchronous.
// API: M:android.view.WindowInsets#getInsetsIgnoringVisibility(int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_window_insets_ignoring_visibility(insets: *const c_void,
    types: i32, values: *mut i32, receive: ReferenceResult, output: *mut c_void) {
    match (*insets.cast::<crate::native_window_insets::WindowInsets>()).get_insets_ignoring_visibility(types) {
        Ok(value) => {
            std::ptr::copy_nonoverlapping(value.values().as_ptr(), values, 4);
            let reference = crate::native_graphics_insets::sdk::reference(&value);
            receive(output, &reference, native_context_sdk_abi::StatusRef::OK, std::ptr::null_mut());
        }
        Err(failure) => receive(output, std::ptr::null(), native_context_sdk_abi::StatusRef::OK,
            failure.into_owned_handle()),
    }
}

/// Original WindowMetrics.getBounds returns its SAME mutable Rect allocation.
/// # Safety
/// metrics is this producer's retained metrics object; completion is synchronous.
// API: M:android.view.WindowMetrics#getBounds()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_window_metrics_bounds(metrics: *const c_void,
    receive: ReferenceResult, output: *mut c_void) {
    // API: M:android.view.WindowMetrics#getBounds()
    unsafe extern "C" fn retain(data: *const c_void) {
        Arc::increment_strong_count(data.cast::<Mutex<crate::native_rect::Rect>>());
    }
    // API: M:android.view.WindowMetrics#getBounds()
    unsafe extern "C" fn release(data: *const c_void) {
        drop(Arc::from_raw(data.cast::<Mutex<crate::native_rect::Rect>>()));
    }
    let bounds = (*metrics.cast::<crate::native_window_manager_impl::WindowMetrics>()).bounds();
    let reference = unsafe { Reference::from_raw_parts(Arc::into_raw(bounds).cast(), retain, release) };
    receive(output, &reference, native_context_sdk_abi::StatusRef::OK, std::ptr::null_mut());
}

/// Original public Rect fields on the same getBounds object. The caller copies
/// them separately for each original new Rect(bounds), without guessing its origin.
/// # Safety
/// bounds is the original getBounds-issued Rect and values has four writable i32s.
// API: F:android.graphics.Rect#left, F:android.graphics.Rect#top, F:android.graphics.Rect#right, F:android.graphics.Rect#bottom
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_window_bounds_coordinates(bounds: *const c_void,
    values: *mut i32) {
    let bounds = *(*bounds.cast::<Mutex<crate::native_rect::Rect>>()).lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    std::ptr::copy_nonoverlapping([bounds.left, bounds.top, bounds.right, bounds.bottom].as_ptr(), values, 4);
}

/// Original Rect.width on the same bounds object; Java signed subtraction wraps.
/// # Safety
/// bounds is the retained getBounds-issued original Rect allocation.
// API: M:android.graphics.Rect#width()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_window_bounds_width(bounds: *const c_void) -> i32 {
    (*bounds.cast::<Mutex<crate::native_rect::Rect>>()).lock().unwrap_or_else(|error| error.into_inner()).width()
}
/// Original Rect.height on the same bounds object.
/// # Safety
/// bounds is the retained getBounds-issued original Rect allocation.
// API: M:android.graphics.Rect#height()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_window_bounds_height(bounds: *const c_void) -> i32 {
    (*bounds.cast::<Mutex<crate::native_rect::Rect>>()).lock().unwrap_or_else(|error| error.into_inner()).height()
}
