// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Real original SDK calls into this same Framework Service constructor/allocation.
use crate::native_abstract_input_method_service::{service::InputMethodService, service_abi::{InputConnectionReference, InputMethodServiceReference}};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::Arc};
use binder::unstable_api::AsNative;

fn result(value: Result<(), CallbackFailure>) -> *mut c_void {
    value.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
unsafe fn service(raw: *const c_void) -> Arc<InputMethodService> {
    Arc::increment_strong_count(raw.cast::<InputMethodService>());
    Arc::from_raw(raw.cast::<InputMethodService>())
}
/// Original public superclass constructor.
/// # Safety
/// output is writable uninitialized storage; only success writes an owning capability.
// API: C:android.inputmethodservice.InputMethodService#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_input_method_service_new(output: *mut InputMethodServiceReference) -> *mut c_void {
    result((|| {
        let service = InputMethodService::new()?;
        output.write(InputMethodServiceReference {
            object: native_application_abi::SharedReference::from_owned(service.as_reference()),
            abstract_service: native_application_abi::SharedReference::from_owned(
                service.abstract_service().as_reference()),
            enable_hardware_acceleration, on_create, on_bind, on_destroy, on_compute_insets,
            resources, default_shared_preferences, main_executor_handler,
            audio_manager, vibrator, accessibility_manager, retained_context,
            current_input_editor_info, is_fullscreen_mode, package_manager,
            application_flags, input_method_manager, package_name, window_manager,
            content_resolver, shared_preferences, files_directory_path,
            check_self_permission, application_source_directory, register_receiver,
            unregister_receiver, theme_context, on_finish_input, inflate_input_layout, navigation_bar_color,
            user_unlocked, set_input_view, on_finish_input_view, is_input_view_shown,
            set_window_height, on_evaluate_input_view_shown, current_input_connection,
            on_configuration_changed, on_evaluate_fullscreen_mode, update_fullscreen_mode });
        Ok(())
    })())
}

type Connection = Arc<dyn crate::native_input_binding::InputConnection>;

// API: M:android.inputmethodservice.InputMethodService#getCurrentInputConnection()
unsafe extern "C" fn current_input_connection(raw: *const c_void,
    output: *mut InputConnectionReference, found: *mut bool) -> *mut c_void {
    let connection = service(raw).current_input_connection();
    found.write(connection.is_some());
    if let Some(connection) = connection {
        output.write(InputConnectionReference {
            object: unsafe { native_application_abi::Reference::from_raw_parts(
                Arc::into_raw(Arc::new(connection)).cast(),
                retain_connection,
                release_connection,
            ) },
            commit_text,
            batch_edit,
            delete_surrounding_text,
            perform_editor_action,
            set_composing_region,
            cursor_text,
            cursor_caps_mode,
            surrounding_text,
            extracted_text,
        });
    }
    std::ptr::null_mut()
}

// API: M:android.inputmethodservice.InputMethodService#getCurrentInputConnection()
unsafe extern "C" fn retain_connection(raw: *const c_void) {
    Arc::increment_strong_count(raw.cast::<Connection>());
}

// API: M:android.inputmethodservice.InputMethodService#getCurrentInputConnection()
unsafe extern "C" fn release_connection(raw: *const c_void) {
    drop(Arc::from_raw(raw.cast::<Connection>()));
}

// API: M:android.view.inputmethod.InputConnection#commitText(CharSequence,int)
unsafe extern "C" fn commit_text(raw: *const c_void, data: *const u16, length: usize,
    cursor: i32, accepted: *mut bool) -> *mut c_void {
    let connection = &*raw.cast::<Connection>();
    let text = if data.is_null() { None } else {
        Some(crate::native_spannable::PlainText::from_owned(std::slice::from_raw_parts(data, length).to_vec()))
    };
    result(connection.commit_text(text.as_ref(), cursor).map(|value| accepted.write(value)))
}

// API: M:android.view.inputmethod.InputConnection#beginBatchEdit(), M:android.view.inputmethod.InputConnection#endBatchEdit()
unsafe extern "C" fn batch_edit(raw: *const c_void, begin: bool, accepted: *mut bool) -> *mut c_void {
    let connection = &*raw.cast::<Connection>();
    let changed = if begin { connection.begin_batch_edit() } else { connection.end_batch_edit() };
    result(changed.map(|value| accepted.write(value)))
}

// API: M:android.view.inputmethod.InputConnection#deleteSurroundingText(int,int), M:android.view.inputmethod.InputConnection#deleteSurroundingTextInCodePoints(int,int)
unsafe extern "C" fn delete_surrounding_text(raw: *const c_void, before: i32, after: i32,
    code_points: bool, accepted: *mut bool) -> *mut c_void {
    let connection = &*raw.cast::<Connection>();
    let outcome = if code_points { connection.delete_surrounding_text_in_code_points(before, after) }
        else { connection.delete_surrounding_text(before, after) };
    result(outcome.map(|value| accepted.write(value)))
}

// API: M:android.view.inputmethod.InputConnection#performEditorAction(int)
unsafe extern "C" fn perform_editor_action(raw: *const c_void, action: i32,
    accepted: *mut bool) -> *mut c_void {
    let connection = unsafe { &*raw.cast::<Connection>() };
    result(connection.perform_editor_action(action).map(|value| unsafe { accepted.write(value) }))
}

// API: M:android.view.inputmethod.InputConnection#getTextBeforeCursor(int,int), M:android.view.inputmethod.InputConnection#getTextAfterCursor(int,int), M:android.view.inputmethod.InputConnection#getSelectedText(int)
unsafe extern "C" fn cursor_text(raw: *const c_void, operation: u8, length: i32, flags: i32,
    present: *mut bool, output: *mut native_application_abi::Reference,
) -> *mut c_void {
    use crate::native_input_binding::remote_text::{Query, Reply};
    result((|| {
        let connection = unsafe { &*raw.cast::<Connection>() };
        let query = match operation {
            0 => Query::Before { length, flags },
            1 => Query::After { length, flags },
            2 => Query::Selected { flags },
            _ => return Err(native_throwable_sdk::illegal_argument_message(None)),
        };
        let Reply::Text(value) = connection.query_text(query)? else {
            return Err(native_throwable_sdk::class_cast_message(None));
        };
        unsafe {
            present.write(value.is_some());
            if let Some(value) = value { output.write(crate::native_spannable::sdk::reference(value)); }
        }
        Ok(())
    })())
}

// API: M:android.view.inputmethod.InputConnection#setComposingRegion(int,int)
unsafe extern "C" fn set_composing_region(raw: *const c_void, start: i32, end: i32, result_value: *mut bool) -> *mut c_void {
    let connection = unsafe { &*raw.cast::<Connection>() };
    result(connection.set_composing_region(start, end).map(|accepted| unsafe { result_value.write(accepted) }))
}

// API: M:android.view.inputmethod.InputConnection#getCursorCapsMode(int)
unsafe extern "C" fn cursor_caps_mode(raw: *const c_void, requested: i32, output: *mut i32) -> *mut c_void {
    use crate::native_input_binding::remote_text::{Query, Reply};
    result((|| {
        let connection = unsafe { &*raw.cast::<Connection>() };
        let Reply::CapsMode(value) = connection.query_text(Query::CapsMode { modes: requested })? else {
            return Err(native_throwable_sdk::class_cast_message(None));
        };
        unsafe { output.write(value) };
        Ok(())
    })())
}
// API: M:android.view.inputmethod.InputConnection#getSurroundingText(int,int,int)
unsafe extern "C" fn surrounding_text(raw: *const c_void, before: i32, after: i32, flags: i32,
    present: *mut bool, output: *mut crate::native_abstract_input_method_service::service_abi::SurroundingTextValue) -> *mut c_void {
    use crate::native_abstract_input_method_service::service_abi::SurroundingTextValue;
    use crate::native_input_binding::remote_text::{Query, Reply};
    result((|| {
        let connection = unsafe { &*raw.cast::<Connection>() };
        let Reply::Surrounding(value) = connection.query_text(Query::Surrounding { before, after, flags })? else {
            return Err(native_throwable_sdk::class_cast_message(None));
        };
        unsafe { present.write(value.is_some()); }
        if let Some(value) = value {
            let (text, [selection_start, selection_end, offset]) = value.parts();
            unsafe { output.write(SurroundingTextValue { text: crate::native_spannable::sdk::reference(text.clone()),
                selection_start, selection_end, offset }); }
        }
        Ok(())
    })())
}

// API: M:android.view.inputmethod.InputConnection#getExtractedText(android.view.inputmethod.ExtractedTextRequest,int)
unsafe extern "C" fn extracted_text(raw: *const c_void,
    request: *const crate::native_abstract_input_method_service::service_abi::ExtractedTextRequest, flags: i32,
    present: *mut bool, output: *mut crate::native_abstract_input_method_service::service_abi::ExtractedTextValue)
    -> *mut c_void {
    use crate::native_abstract_input_method_service::service_abi::ExtractedTextValue;
    use crate::native_editor_info::extracted_text::ExtractedTextRequest;
    use crate::native_input_binding::remote_text::{Query, Reply};
    use std::mem::MaybeUninit;
    result((|| {
        let connection = unsafe { &*raw.cast::<Connection>() };
        let request = unsafe { request.as_ref() }.map(|request| ExtractedTextRequest { token: request.token,
            flags: request.flags, hint_max_lines: request.hint_max_lines, hint_max_chars: request.hint_max_chars });
        let Reply::Extracted(value) = connection.query_text(Query::Extracted { request, flags })? else {
            return Err(native_throwable_sdk::class_cast_message(None));
        };
        unsafe { present.write(value.is_some()); }
        if let Some(value) = value {
            let reference = |text: &crate::native_spannable::TextLease|
                MaybeUninit::new(crate::native_spannable::sdk::reference(text.clone()));
            unsafe { output.write(ExtractedTextValue { text_available: value.text.is_some(), hint_available: value.hint.is_some(),
                text: value.text.as_ref().map_or_else(MaybeUninit::uninit, reference),
                hint: value.hint.as_ref().map_or_else(MaybeUninit::uninit, reference), start_offset: value.start_offset,
                partial_start_offset: value.partial_start_offset, partial_end_offset: value.partial_end_offset,
                selection_start: value.selection_start, selection_end: value.selection_end, flags: value.flags }); }
        }
        Ok(())
    })())
}

// API: M:android.inputmethodservice.InputMethodService#setInputView(android.view.View)
unsafe extern "C" fn set_input_view(raw: *const c_void,
    view: *const native_application_abi::Reference) -> *mut c_void {
    result((|| {
        let view = crate::native_view::ViewReference::from_borrowed_reference(
            view.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)
            .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        service(raw).set_input_view(&view)
    })())
}

// API: M:android.inputmethodservice.InputMethodService#onFinishInputView(boolean)
unsafe extern "C" fn on_finish_input_view(raw: *const c_void, finishing: bool) -> *mut c_void {
    result(service(raw).on_finish_input_view(finishing))
}

// API: M:android.inputmethodservice.InputMethodService#isInputViewShown()
unsafe extern "C" fn is_input_view_shown(raw: *const c_void) -> bool {
    service(raw).is_input_view_shown()
}

// API: M:android.view.Window#setAttributes(android.view.WindowManager.LayoutParams)
unsafe extern "C" fn set_window_height(raw: *const c_void, height: i32) -> *mut c_void {
    result(service(raw).set_window_height(height))
}

// API: M:android.app.Service#onConfigurationChanged(android.content.res.Configuration)
unsafe extern "C" fn on_configuration_changed(raw: *const c_void,
    configuration: *const native_application_abi::Reference) -> *mut c_void {
    result((|| {
        let configuration = crate::native_configuration::ConfigurationReference::from_borrowed_reference(
            configuration.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        service(raw).on_configuration_changed(&configuration)
    })())
}
// API: M:android.inputmethodservice.InputMethodService#onEvaluateInputViewShown()
unsafe extern "C" fn on_evaluate_input_view_shown(raw: *const c_void, shown: *mut bool) -> *mut c_void {
    result(service(raw).on_evaluate_input_view_shown().map(|value| shown.write(value)))
}
// API: M:android.inputmethodservice.InputMethodService#onEvaluateFullscreenMode()
unsafe extern "C" fn on_evaluate_fullscreen_mode(raw: *const c_void, fullscreen: *mut bool) -> *mut c_void {
    result(service(raw).on_evaluate_fullscreen_mode().map(|value| fullscreen.write(value)))
}
// API: M:android.inputmethodservice.InputMethodService#updateFullscreenMode()
unsafe extern "C" fn update_fullscreen_mode(raw: *const c_void) -> *mut c_void {
    result(service(raw).update_fullscreen_mode())
}
// API: M:android.content.Context#getSystemService(Class<T>), M:android.os.UserManager#isUserUnlocked()
unsafe extern "C" fn user_unlocked(raw: *const c_void, present: *mut bool, output: *mut bool) -> *mut c_void {
    result((|| {
        let (callbacks, _source) = service(raw).active()?;
        let unlocked = callbacks.user_unlocked()?;
        present.write(unlocked.is_some());
        if let Some(unlocked) = unlocked { output.write(unlocked); }
        Ok(())
    })())
}
// API: M:android.view.Window#setNavigationBarColor(int)
unsafe extern "C" fn navigation_bar_color(raw: *const c_void, color: i32) -> *mut c_void {
    let service = service(raw);
    result((|| {
        let (_callbacks, _source) = service.active()?;
        service.set_navigation_bar_color(color)
    })())
}
// API: M:android.view.LayoutInflater#from(android.content.Context), M:android.view.LayoutInflater#inflate(int,android.view.ViewGroup)
unsafe extern "C" fn inflate_input_layout(raw: *const c_void,
    wrapper: *const crate::native_context_theme_wrapper_sdk::ContextThemeWrapper, res: u32,
    output: *mut native_view_client::ViewObjectResult) -> *mut c_void {
    result((|| {
        let (callbacks, _source) = service(raw).active()?;
        let wrapper = wrapper.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let inflater = crate::native_context_theme_wrapper::inflater_for_sdk(wrapper, || callbacks.layout_inflater())?;
        let view = inflater.reference()?.inflate(res, None, false, &crate::native_view::ConstructorResources::framework())?;
        // The owner and the SDK compile the same repr(C) View result declaration.
        output.cast::<crate::native_view::object_abi::Object>().write(crate::native_view::object_owner::result(view));
        Ok(())
    })())
}
// API: C:android.view.ContextThemeWrapper#<init>(android.content.Context,int)
unsafe extern "C" fn theme_context(raw: *const c_void, resource: u32,
    output: *mut crate::native_context_theme_wrapper_sdk::ContextThemeWrapper) -> *mut c_void {
    result((|| {
        let (callbacks, _source) = service(raw).active()?;
        (|| {
            output.write(callbacks.theme_context(resource)?);
            Ok(())
        })()
    })())
}
// API: M:android.inputmethodservice.InputMethodService#onFinishInput()
unsafe extern "C" fn on_finish_input(raw: *const c_void) -> *mut c_void {
    result(service(raw).on_finish_input())
}
// API: M:android.inputmethodservice.InputMethodService#enableHardwareAcceleration()
unsafe extern "C" fn enable_hardware_acceleration(raw: *const c_void, output: *mut bool) -> *mut c_void {
    result((|| { output.write(service(raw).enable_hardware_acceleration()?); Ok(()) })())
}
// API: M:android.app.Service#onCreate()
unsafe extern "C" fn on_create(raw: *const c_void) -> *mut c_void { result(service(raw).on_create()) }
// API: M:android.inputmethodservice.AbstractInputMethodService#onBind(android.content.Intent)
unsafe extern "C" fn on_bind(raw: *const c_void, output: *mut *mut c_void) -> *mut c_void {
    result((|| {
        let mut binder = service(raw).on_bind()?;
        let raw = binder.as_native_mut();
        AIBinder_incStrong(raw);
        output.write(raw.cast());
        Ok(())
    })())
}
// API: M:android.app.Service#onDestroy()
unsafe extern "C" fn on_destroy(raw: *const c_void) -> *mut c_void { result(service(raw).on_destroy()) }
// API: M:android.inputmethodservice.InputMethodService#onComputeInsets(android.inputmethodservice.InputMethodService.Insets)
unsafe extern "C" fn on_compute_insets(raw: *const c_void, insets: *const crate::native_abstract_input_method_service::insets_abi::InsetsReference) -> *mut c_void {
    result((|| {
        let insets = crate::native_abstract_input_method_service::insets::Insets::from_borrowed_reference(&(*insets).object)?;
        service(raw).on_compute_insets(&insets)
    })())
}
extern "C" { fn AIBinder_incStrong(binder: *mut binder::unstable_api::AIBinder); }
// API: M:android.content.ContextWrapper#registerReceiver(android.content.BroadcastReceiver,android.content.IntentFilter,String,android.os.Handler,int)
unsafe extern "C" fn register_receiver(raw: *const c_void, receiver: *const native_application_abi::Reference,
    input: *mut c_void, handler: *const c_void) -> *mut c_void {
    // Adoption precedes active/parse failures, exactly as at the Context SDK boundary.
    let handler = if handler.is_null() { None } else {
        Some(native_handler_runtime::Handler::from_owned_native_handle(handler))
    };
    result((|| {
        let (callbacks, _source) = service(raw).active()?;
        (|| {
            let mut parcel = binder::binder_impl::BorrowedParcel::from_raw(input.cast())
                .ok_or_else(|| native_binder_failure_sdk::status_to_callback_failure(
                    binder::StatusCode::UNEXPECTED_NULL.into()))?;
            parcel.set_data_position(0).map_err(|error|
                native_binder_failure_sdk::status_to_callback_failure(error.into()))?;
            let registration = native_context_sdk_abi::ReceiverRegistrationSpec::read_from(&parcel)
                .map_err(|error| native_binder_failure_sdk::status_to_callback_failure(error.into()))?;
            let sticky = callbacks.register_receiver(&*receiver, registration, handler.as_ref())?;
            parcel.set_data_position(0).map_err(|error|
                native_binder_failure_sdk::status_to_callback_failure(error.into()))?;
            parcel.write(&sticky.is_some()).map_err(|error|
                native_binder_failure_sdk::status_to_callback_failure(error.into()))?;
            if let Some(sticky) = sticky {
                sticky.write_to(&mut parcel).map_err(|error|
                    native_binder_failure_sdk::status_to_callback_failure(error.into()))?;
            }
            Ok(())
        })()
    })())
}
// API: M:android.content.ContextWrapper#unregisterReceiver(android.content.BroadcastReceiver)
unsafe extern "C" fn unregister_receiver(raw: *const c_void,
    receiver: *const native_application_abi::Reference) -> *mut c_void {
    result((|| {
        let (callbacks, _source) = service(raw).active()?;
        callbacks.unregister_receiver(&*receiver)
    })())
}
// API: M:android.inputmethodservice.InputMethodService#getCurrentInputEditorInfo()
unsafe extern "C" fn current_input_editor_info(raw: *const c_void, output: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const crate::native_editor_info_client::EditorInfo)) -> *mut c_void {
    let info = service(raw).current_input_editor_info().map(|info| info.sdk_reference());
    receive(output, info.as_ref().map_or(std::ptr::null(), |info| info));
    std::ptr::null_mut()
}
// API: M:android.inputmethodservice.InputMethodService#isFullscreenMode()
unsafe extern "C" fn is_fullscreen_mode(raw: *const c_void) -> bool {
    service(raw).is_fullscreen_mode()
}

// API: M:android.content.ContextWrapper#getApplicationInfo()
unsafe extern "C" fn application_flags(raw: *const c_void, output: *mut u32) -> *mut c_void {
    result((|| {
        let (callbacks, _source) = service(raw).active()?;
        output.write(callbacks.application_flags()?);
        Ok(())
    })())
}

// API: M:android.content.ContextWrapper#getPackageName()
unsafe extern "C" fn package_name(raw: *const c_void, output: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const u16, usize)) -> *mut c_void {
    result((|| {
        let (callbacks, _source) = service(raw).active()?;
        let name = callbacks.package_name()?;
        receive(output, name.as_ptr(), name.len());
        Ok(())
    })())
}

// API: M:android.content.ContextWrapper#getFilesDir()
unsafe extern "C" fn files_directory_path(raw: *const c_void, output: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const u16, usize)) -> *mut c_void {
    result((|| {
        let (callbacks, _source) = service(raw).active()?;
        let path = callbacks.files_directory_path()?;
        receive(output, path.as_ptr(), path.len());
        Ok(())
    })())
}

// API: M:android.content.ContextWrapper#checkSelfPermission(String)
unsafe extern "C" fn check_self_permission(raw: *const c_void, permission: *const u8,
    length: usize, output: *mut i32) -> *mut c_void {
    result((|| {
        let (callbacks, _source) = service(raw).active()?;
        // Only the same non-null &str SDK ingress reads this constructor-issued callback.
        let permission = std::str::from_utf8_unchecked(
            std::slice::from_raw_parts(permission, length));
        output.write(callbacks.check_self_permission(permission)?);
        Ok(())
    })())
}

// API: F:android.content.pm.ApplicationInfo#sourceDir
unsafe extern "C" fn application_source_directory(raw: *const c_void, output: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const u16, usize)) -> *mut c_void {
    result((|| {
        let (callbacks, _source) = service(raw).active()?;
        let path = callbacks.application_source_directory()?;
        let (data, length) = path.as_ref().map_or((std::ptr::null(), 0),
            |path| (path.as_ptr(), path.len()));
        receive(output, data, length);
        Ok(())
    })())
}

fn object_reference<T>(object: Arc<T>) -> native_application_abi::Reference {
    // Lifetime callbacks of the already returned public API receiver/result.
    // They do not construct another manager or expose a retain/release API.
    // API: M:android.content.Context#getSystemService(Class<T>), M:android.content.ContextWrapper#getPackageManager(), M:android.content.pm.PackageManager#getPackageInfo(String,int)
    unsafe extern "C" fn retain<T>(raw: *const c_void) {
        Arc::increment_strong_count(raw.cast::<T>());
    }
    // API: M:android.content.Context#getSystemService(Class<T>), M:android.content.ContextWrapper#getPackageManager(), M:android.content.pm.PackageManager#getPackageInfo(String,int)
    unsafe extern "C" fn release<T>(raw: *const c_void) {
        drop(Arc::from_raw(raw.cast::<T>()));
    }
    unsafe { native_application_abi::Reference::from_raw_parts( Arc::into_raw(object).cast(),
        retain::<T>, release::<T> ) }
}

// API: M:android.content.Context#getSystemService(Class<T>)
unsafe extern "C" fn window_manager(raw: *const c_void, output: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const native_application_abi::Reference)) -> *mut c_void {
    result((|| {
        let (callbacks, _source) = service(raw).active()?;
        let manager = callbacks.window_manager()?;
        let capability = manager.map(object_reference);
        receive(output, capability.as_ref().map_or(std::ptr::null(), |manager| manager));
        Ok(())
    })())
}

// API: M:android.content.ContextWrapper#getPackageManager()
unsafe extern "C" fn package_manager(raw: *const c_void, output: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const crate::native_abstract_input_method_service::package_manager_client::PackageManager))
    -> *mut c_void {
    result((|| {
        let (callbacks, _source) = service(raw).active()?;
        let manager = callbacks.package_manager()?;
        // Retains this Context's already cached fields and mPM; no new manager
        // authority or APP-visible Framework Rust allocation is constructed.
        let capability = manager.map(|manager| crate::native_abstract_input_method_service::package_manager_client::PackageManager {
            object: object_reference(Arc::new(manager)), package_info });
        receive(output, capability.as_ref().map_or(std::ptr::null(), |manager| manager));
        Ok(())
    })())
}

// API: M:android.content.pm.PackageManager#getPackageInfo(String,int)
unsafe extern "C" fn package_info(raw: *const c_void, units: *const u16, size: usize,
    present: bool, output: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const crate::native_abstract_input_method_service::package_manager_client::PackageInfo))
    -> *mut c_void {
    result((|| {
        let manager = &*raw.cast::<crate::native_context_impl::NativeContextPackageManager>();
        let package = if !present { None } else {
            let units = if size == 0 { &[] } else { std::slice::from_raw_parts(units, size) };
            Some(String::from_utf16(units).map_err(|_| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "PackageManager package argument cannot cross its existing UTF-8 Binder boundary")))?)
        };
        // Exactly one original flags-zero PackageInfo lookup. Its ApplicationInfo
        // is read below from the SAME result rather than a getApplicationInfo query.
        let info = manager.package_info_nullable(package.as_deref())
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        let capability = info.map(|info| crate::native_abstract_input_method_service::package_manager_client::PackageInfo {
            object: native_application_abi::SharedReference::from_owned(object_reference(info)), application_info });
        receive(output, capability.as_ref().map_or(std::ptr::null(), |info| info));
        Ok(())
    })())
}

// API: F:android.content.pm.PackageInfo#applicationInfo, F:android.content.pm.PackageItemInfo#name, F:android.content.pm.PackageItemInfo#packageName, F:android.content.pm.ApplicationInfo#targetSdkVersion
unsafe extern "C" fn application_info(raw: *const c_void, output: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const crate::native_abstract_input_method_service::package_manager_client::ApplicationInfoView))
    -> *mut c_void {
    let info = &*raw.cast::<crate::native_package_framework_cache::OriginalPackageInfo>();
    let Some(app) = &info.application else {
        receive(output, std::ptr::null());
        return std::ptr::null_mut();
    };
    let app = app.generated_fields().expect("received PackageInfo ApplicationInfo");
    let name = &app.name;
    let package = Some(&app.package_name);
    let fields = crate::native_abstract_input_method_service::package_manager_client::ApplicationInfoView {
        name: name.as_ref().map_or(std::ptr::null(), |name| name.as_ptr()),
        name_size: name.as_ref().map_or(0, Vec::len), name_present: name.is_some(),
        package_name: package.map_or(std::ptr::null(), |name| name.as_ptr()),
        package_name_size: package.map_or(0, Vec::len), package_name_present: package.is_some(),
        target_sdk_version: app.target_sdk_version,
    };
    receive(output, &fields);
    std::ptr::null_mut()
}

// API: M:android.content.Context#getSystemService(String)
unsafe extern "C" fn input_method_manager(raw: *const c_void, output: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void,
        *const native_input_method_manager_client::InputMethodManager)) -> *mut c_void {
    result((|| {
        let (callbacks, _source) = service(raw).active()?;
        let manager = callbacks.input_method_manager()?;
        let capability = manager.as_ref().map(crate::native_input_method_manager::InputMethodManager::sdk_reference);
        receive(output, capability.as_ref().map_or(std::ptr::null(), |manager| manager));
        Ok(())
    })())
}

// API: C:android.inputmethodservice.InputMethodService#<init>()
unsafe extern "C" fn retained_context(raw: *const c_void,
    output: *mut native_application_abi::Reference) -> *mut c_void {
    result((|| {
        let (_callbacks, source) = service(raw).active()?;
        output.write(source);
        Ok(())
    })())
}

// API: M:android.content.Context#getSystemService(String)
unsafe extern "C" fn audio_manager(raw: *const c_void, output: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const crate::native_audio_manager_client::AudioManagerReference)) -> *mut c_void {
    result((|| {
        let (callbacks, _source) = service(raw).active()?;
        let manager = callbacks.audio_manager()?;
        receive(output, manager.as_ref().map_or(std::ptr::null(), |manager| manager));
        Ok(())
    })())
}
// API: M:android.content.Context#getSystemService(String)
unsafe extern "C" fn vibrator(raw: *const c_void, output: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const native_vibrator_reference::VibratorReference)) -> *mut c_void {
    result((|| {
        let (callbacks, _source) = service(raw).active()?;
        let manager = callbacks.vibrator()?;
        receive(output, manager.as_ref().map_or(std::ptr::null(), |manager| manager));
        Ok(())
    })())
}
// API: M:android.content.Context#getSystemService(String)
unsafe extern "C" fn accessibility_manager(raw: *const c_void, output: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const native_application_abi::Reference)) -> *mut c_void {
    result((|| {
        let (callbacks, _source) = service(raw).active()?;
        let manager = callbacks.accessibility_manager()?
            .map(native_accessibility_manager_client::AccessibilityManager::into_reference);
        receive(output, manager.as_ref().map_or(std::ptr::null(), |manager| manager));
        Ok(())
    })())
}

// API: M:android.content.Context#getMainExecutor()
unsafe extern "C" fn main_executor_handler(raw: *const c_void, output: *mut *const c_void) -> *mut c_void {
    result((|| {
        let (callbacks, _source) = service(raw).active()?;
        // The sole callback forwards to the same attached base's AT.mH. Unlike
        // the optional ViewContext facet, this required original getter already
        // reports a missing attachment through its typed Binder failure.
        let handler = callbacks.main_handler()?;
        output.write(handler.into_owned_native_handle());
        Ok(())
    })())
}

// API: M:android.content.ContextWrapper#getResources()
unsafe extern "C" fn resources(raw: *const c_void, output: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void,
        *const native_system_resources_client::ResourcesSdkView)) -> *mut c_void {
    result((|| {
        let (callbacks, _source) = service(raw).active()?;
        (|| {
            let resources = callbacks.resources()?;
            let view = resources.as_ref().map(|resources|
                resources.sdk_view(crate::native_system_resources::system_sdk_view)
                    .map_err(native_system_resources_client::ResourceReadError::into_callback_failure))
                .transpose()?;
            receive(output, view.as_ref().map_or(std::ptr::null(), |view| view));
            Ok(())
        })()
    })())
}
// API: M:android.content.Context#getContentResolver()
unsafe extern "C" fn content_resolver(raw: *const c_void,
    output: *mut native_content_resolver_abi::Resolver) -> *mut c_void {
    result((|| {
        let (callbacks, _source) = service(raw).active()?;
        (|| {
            // The inherited getter clones the existing ContextImpl resolver's
            // same inner authority. This SDK only transfers that owned handle.
            output.write(callbacks.content_resolver()?.into_c_reference());
            Ok(())
        })()
    })())
}
// API: M:android.content.Context#getSharedPreferences(String,int)
unsafe extern "C" fn shared_preferences(raw: *const c_void, name: *const u16,
    length: usize, mode: u32, output: *mut *mut c_void) -> *mut c_void {
    result((|| {
        let (callbacks, _source) = service(raw).active()?;
        (|| {
            let name = if length == 0 { &[] } else { std::slice::from_raw_parts(name, length) };
            // The real DictPackSettings name is a valid nonnull UTF-16 literal.
            // An unrepresentable name remains an explicit existing Native
            // String/path boundary, never repaired or treated as a cache miss.
            let name = String::from_utf16(name).map_err(|error| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::InvalidData, error)))?;
            output.write(callbacks.shared_preferences(&name, mode)?.into_raw());
            Ok(())
        })()
    })())
}
// API: M:android.preference.PreferenceManager#getDefaultSharedPreferences(android.content.Context)
unsafe extern "C" fn default_shared_preferences(raw: *const c_void, output: *mut *mut c_void) -> *mut c_void {
    result((|| {
        let (callbacks, _source) = service(raw).active()?;
        (|| {
            output.write(callbacks.default_shared_preferences()?.into_raw());
            Ok(())
        })()
    })())
}
