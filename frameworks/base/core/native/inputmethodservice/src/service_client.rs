// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/inputmethodservice/InputMethodService.java
// Copyright (C) 2007-2008 The Android Open Source Project

//! APP SDK reference to the unique Framework InputMethodService superclass.

#[cfg(not(native_framework_libcore))]
extern crate self as native_input_method_service_client;
#[cfg(not(native_framework_libcore))]
extern crate native_audio_manager_client;
#[cfg(not(native_framework_libcore))]
extern crate native_context_theme_wrapper_sdk;
#[cfg(not(native_framework_libcore))]
extern crate native_editor_info_client;
#[cfg(native_framework_libcore)]
pub use crate::native_input_method_service_insets_client as insets_abi;
#[cfg(not(native_framework_libcore))]
pub use native_input_method_service_insets_client as insets_abi;
#[cfg(not(native_framework_libcore))]
#[path = "service_abi.rs"] mod abi;
#[cfg(native_framework_libcore)]
use crate::native_abstract_input_method_service::service_abi as abi;
#[cfg(not(native_framework_libcore))]
mod package_manager_client;
#[cfg(native_framework_libcore)]
use crate::native_abstract_input_method_service::package_manager_client;
pub use package_manager_client::{PackageManager};
#[cfg(not(native_framework_libcore))]
pub use package_manager_client::{PackageInfo, PackageInfoError, ApplicationInfoFields, ApplicationInfoView};
pub use abi::InputMethodServiceReference;
pub use abi::{StartInputArguments, ON_START_INPUT, ON_START_INPUT_VIEW, ON_START_CANDIDATES_VIEW};
pub use abi::{CreateInputViewResult, ON_CREATE_INPUT_VIEW, ON_WINDOW_VISIBILITY, SET_INPUT_VIEW};
pub use abi::{KeyArguments, ON_KEY_BEFORE_SUPER};
pub use abi::{UpdateSelectionArguments, ON_UPDATE_SELECTION};
pub use abi::{ON_EVALUATE_FULLSCREEN_MODE, UPDATE_FULLSCREEN_MODE};
pub use abi::ExtractedTextRequest;
pub use crate::native_audio_manager_client::AudioManagerReference as AudioManager;
pub use native_vibrator_reference::VibratorReference as Vibrator;
pub use native_accessibility_manager_client::AccessibilityManager;
pub use crate::native_editor_info_client::EditorInfo;
use native_handler_runtime::CallbackFailure;
#[cfg(native_framework_libcore)]
#[path = "../../spannable/src/client.rs"]
mod spannable_client;
#[cfg(native_framework_libcore)]
use spannable_client::CharSequence;
#[cfg(not(native_framework_libcore))]
use native_spannable_client::CharSequence;
use std::ffi::c_void;
use binder::unstable_api::new_spibinder;

/// Real superclass object retained by the allocating APP subclass.
#[derive(Clone)]
pub struct InputMethodService { reference: InputMethodServiceReference }

/// This Service's retained original InputConnection.
#[derive(Clone)]
pub struct InputConnection(abi::InputConnectionReference);

/// The original editor extract, with UTF-16 offsets and optional styled text.
#[derive(Clone)]
pub struct ExtractedText {
    /// Full text or the text inside the reported partial range.
    pub text: Option<CharSequence>,
    /// Original editor hint, including formatting where present.
    pub hint: Option<CharSequence>,
    /// Offset of the extract in the original editor.
    pub start_offset: i32,
    /// Offset of a partial edit, or -1 for a full replacement.
    pub partial_start_offset: i32,
    /// End of the original range replaced by a partial edit.
    pub partial_end_offset: i32,
    /// Start of selection in the returned text.
    pub selection_start: i32,
    /// End of selection in the returned text.
    pub selection_end: i32,
    /// Original ExtractedText flags.
    pub flags: i32,
}

/// A snapshot of the text around the selected range and its UTF-16 positions.
#[derive(Clone)]
pub struct SurroundingText {
    text: CharSequence,
    selection_start: i32,
    selection_end: i32,
    offset: i32,
}

impl SurroundingText {
    /// The original plain or styled text received from the editor.
    pub fn text(&self) -> &CharSequence { &self.text }
    /// The first selection position relative to the returned text.
    pub fn selection_start(&self) -> i32 { self.selection_start }
    /// The last selection position relative to the returned text.
    pub fn selection_end(&self) -> i32 { self.selection_end }
    /// The offset into the editor's contents, or -1 if it is unavailable.
    pub fn offset(&self) -> i32 { self.offset }
}

impl InputConnection {
    /// Selects the editable's composing range without changing its text or selection.
    pub fn set_composing_region(&self, start: i32, end: i32) -> Result<bool, CallbackFailure> {
        let mut accepted = false;
        result(unsafe { (self.0.set_composing_region)(self.0.object.as_ptr(), start, end, &mut accepted) })?;
        Ok(accepted)
    }
    /// Gets selected and surrounding text in one query to the live editor.
    pub fn surrounding_text(&self, before: i32, after: i32, flags: i32) -> Result<Option<SurroundingText>, CallbackFailure> {
        let mut present = false;
        let mut output = std::mem::MaybeUninit::uninit();
        result(unsafe { (self.0.surrounding_text)(self.0.object.as_ptr(), before, after, flags,
            &mut present, output.as_mut_ptr()) })?;
        Ok(present.then(|| {
            let value = unsafe { output.assume_init() };
            SurroundingText { text: unsafe { CharSequence::from_reference(value.text) }, selection_start: value.selection_start,
                selection_end: value.selection_end, offset: value.offset }
        }))
    }
    /// Gets the original editor extract with optional monitoring of subsequent changes.
    pub fn extracted_text(&self, request: Option<&ExtractedTextRequest>, flags: i32)
        -> Result<Option<ExtractedText>, CallbackFailure> {
        let mut present = false;
        let mut output = std::mem::MaybeUninit::uninit();
        result(unsafe { (self.0.extracted_text)(self.0.object.as_ptr(),
            request.map_or(std::ptr::null(), |request| request), flags, &mut present, output.as_mut_ptr()) })?;
        Ok(present.then(|| {
            let value = unsafe { output.assume_init() };
            ExtractedText {
                text: value.text_available.then(|| unsafe { CharSequence::from_reference(value.text.assume_init()) }),
                hint: value.hint_available.then(|| unsafe { CharSequence::from_reference(value.hint.assume_init()) }),
                start_offset: value.start_offset, partial_start_offset: value.partial_start_offset,
                partial_end_offset: value.partial_end_offset, selection_start: value.selection_start,
                selection_end: value.selection_end, flags: value.flags,
            }
        }))
    }
    /// Delivers the original editor action to the active InputConnection.
    pub fn perform_editor_action(&self, action: i32) -> Result<bool, CallbackFailure> {
        let mut accepted = false;
        result(unsafe { (self.0.perform_editor_action)(self.0.object.as_ptr(), action, &mut accepted) })?;
        Ok(accepted)
    }

    /// Gets text before the current selection. The flags select styled or plain text.
    pub fn text_before_cursor(&self, length: i32, flags: i32) -> Result<Option<CharSequence>, CallbackFailure> {
        self.cursor_text(0, length, flags)
    }

    /// Gets text after the current selection with the requested style flags.
    pub fn text_after_cursor(&self, length: i32, flags: i32) -> Result<Option<CharSequence>, CallbackFailure> {
        self.cursor_text(1, length, flags)
    }

    /// Gets the selected text, preserving the original nullable result.
    pub fn selected_text(&self, flags: i32) -> Result<Option<CharSequence>, CallbackFailure> {
        self.cursor_text(2, 0, flags)
    }

    /// Gets capitalization flags from the original editor at its current cursor.
    pub fn cursor_caps_mode(&self, requested: i32) -> Result<i32, CallbackFailure> {
        let mut answer = 0;
        result(unsafe { (self.0.cursor_caps_mode)(self.0.object.as_ptr(), requested, &mut answer) })?;
        Ok(answer)
    }

    fn cursor_text(&self, operation: u8, length: i32, flags: i32) -> Result<Option<CharSequence>, CallbackFailure> {
        let mut present = false;
        let mut output = std::mem::MaybeUninit::uninit();
        result(unsafe { (self.0.cursor_text)(self.0.object.as_ptr(), operation, length, flags,
            &mut present, output.as_mut_ptr()) })?;
        Ok(present.then(|| unsafe { CharSequence::from_reference(output.assume_init()) }))
    }

    /// Commits plain CharSequence text and applies the original relative cursor position.
    pub fn commit_text(&self, text: Option<&[u16]>, cursor: i32) -> Result<bool, CallbackFailure> {
        let mut accepted = false;
        result(unsafe { (self.0.commit_text)(self.0.object.as_ptr(),
            text.map_or(std::ptr::null(), |text| text.as_ptr()), text.map_or(0, <[u16]>::len),
            cursor, &mut accepted) })?;
        Ok(accepted)
    }

    /// Starts a batch on the original editor connection.
    pub fn begin_batch_edit(&self) -> Result<bool, CallbackFailure> {
        self.batch_edit(true)
    }

    /// Ends a batch on the original editor connection.
    pub fn end_batch_edit(&self) -> Result<bool, CallbackFailure> {
        self.batch_edit(false)
    }

    fn batch_edit(&self, begin: bool) -> Result<bool, CallbackFailure> {
        let mut accepted = false;
        result(unsafe { (self.0.batch_edit)(self.0.object.as_ptr(), begin, &mut accepted) })?;
        Ok(accepted)
    }

    /// Deletes counts in UTF-16 units around the live selection.
    pub fn delete_surrounding_text(&self, before: i32, after: i32) -> Result<bool, CallbackFailure> {
        let mut accepted = false;
        result(unsafe { (self.0.delete_surrounding_text)(self.0.object.as_ptr(), before, after, false, &mut accepted) })?;
        Ok(accepted)
    }

    /// Deletes whole code points so a Backspace cannot split a surrogate pair.
    pub fn delete_surrounding_text_in_code_points(&self, before: i32, after: i32)
        -> Result<bool, CallbackFailure> {
        let mut accepted = false;
        result(unsafe { (self.0.delete_surrounding_text)(self.0.object.as_ptr(), before, after, true, &mut accepted) })?;
        Ok(accepted)
    }
}

fn result(error: *mut c_void) -> Result<(), CallbackFailure> {
    if error.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(error) }) }
}
impl InputMethodService {
    /// Selects the current started connection, or the original binding fallback.
    pub fn current_input_connection(&self) -> Result<Option<InputConnection>, CallbackFailure> {
        let mut connection = std::mem::MaybeUninit::uninit();
        let mut found = false;
        result(unsafe { (self.reference.current_input_connection)(
            self.reference.object.as_ptr(), connection.as_mut_ptr(), &mut found) })?;
        Ok(found.then(|| InputConnection(unsafe { connection.assume_init() })))
    }

    /// Original superclass body on the same InputMethodService and View.
    /// # Safety
    /// This call and all hierarchy changes run on the original Service main owner.
    pub unsafe fn set_input_view(&self, view: &native_view_client::View) -> Result<(), CallbackFailure> {
        result((self.reference.set_input_view)(self.reference.object.as_ptr(), view.as_reference()))
    }

    /// Original superclass onFinishInputView.
    /// # Safety
    /// Invoke on this Service's original main owner with its live input session.
    pub unsafe fn on_finish_input_view(&self, finishing: bool) -> Result<(), CallbackFailure> {
        result((self.reference.on_finish_input_view)(self.reference.object.as_ptr(), finishing))
    }

    /// Same InputMethodService.isInputViewShown field read.
    pub fn is_input_view_shown(&self) -> bool {
        unsafe { (self.reference.is_input_view_shown)(self.reference.object.as_ptr()) }
    }

    /// Updates the original IME Window height.
    /// # Safety
    /// Invoke on this Service's original main owner.
    pub unsafe fn set_window_height(&self, height: i32) -> Result<(), CallbackFailure> {
        result((self.reference.set_window_height)(self.reference.object.as_ptr(), height))
    }

    /// Original super.onConfigurationChanged on this same Service.
    pub fn on_configuration_changed(&self, configuration: &native_application_abi::Reference)
        -> Result<(), CallbackFailure> {
        result(unsafe { (self.reference.on_configuration_changed)(self.reference.object.as_ptr(), configuration) })
    }
    /// Original superclass decision for the current editor and display configuration.
    pub fn on_evaluate_fullscreen_mode(&self) -> Result<bool, CallbackFailure> {
        let mut value = false;
        result(unsafe { (self.reference.on_evaluate_fullscreen_mode)(self.reference.object.as_ptr(), &mut value) })?;
        Ok(value)
    }
    /// Original superclass updateFullscreenMode before the subclass adjusts the Window.
    pub fn update_fullscreen_mode(&self) -> Result<(), CallbackFailure> {
        result(unsafe { (self.reference.update_fullscreen_mode)(self.reference.object.as_ptr()) })
    }
    /// Evaluates the original base's hardware-keyboard setting and configuration.
    pub fn on_evaluate_input_view_shown(&self) -> Result<bool, CallbackFailure> {
        let mut shown = false;
        result(unsafe { (self.reference.on_evaluate_input_view_shown)(self.reference.object.as_ptr(), &mut shown) })?;
        Ok(shown)
    }

    /// Original setNavigationBarColor on this Service's Window.
    /// # Safety
    /// Invoke on the original main Looper with this actual Service rooted.
    pub unsafe fn set_navigation_bar_color(&self, color: i32) -> Result<(), CallbackFailure> {
        result((self.reference.navigation_bar_color)(self.reference.object.as_ptr(), color))
    }
    /// Inflates the requested original layout using the themed Service Context.
    /// # Safety
    /// Invoke from the original main Looper while retaining the Service and theme Context.
    pub unsafe fn inflate_input_layout(&self, context: &crate::native_context_theme_wrapper_sdk::ContextThemeWrapper,
        layout: u32) -> Result<native_view_client::ViewResult, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        result((self.reference.inflate_input_layout)(self.reference.object.as_ptr(), context, layout, output.as_mut_ptr()))?;
        Ok(native_view_client::ViewResult::from_owned(output.assume_init()))
    }
    /// Original superclass onFinishInput, not a duplicate RemoteInputConnection.
    /// # Safety
    /// Call on this Service's actual main owner with its complete image rooted.
    pub unsafe fn on_finish_input(&self) -> Result<(), CallbackFailure> {
        result((self.reference.on_finish_input)(self.reference.object.as_ptr()))
    }
    /// Original ContextThemeWrapper(this, themeResId), retaining this same base.
    /// # Safety
    /// Invoke on this attached Service's original main owner with its code/root live.
    pub unsafe fn theme_context(&self, resource: u32)
        -> Result<crate::native_context_theme_wrapper_sdk::ContextThemeWrapper, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        result((self.reference.theme_context)(self.reference.object.as_ptr(), resource, output.as_mut_ptr()))?;
        Ok(output.assume_init())
    }
    /// Original inherited registerReceiver, using this actual Service's outer
    /// Context and the same constructor-issued receiver across repeated filters.
    /// # Safety
    /// Invoke on this Service's original main owner. Keep the actual subclass
    /// and allocating image live through the synchronous registration/return.
    pub unsafe fn register_receiver(&self, receiver: &native_context_sdk::NativeBroadcastReceiverObject,
        registration: native_context_sdk_abi::ReceiverRegistrationSpec,
        handler: Option<&native_handler_runtime::Handler>)
        -> Result<Option<native_context_sdk_abi::Intent>, CallbackFailure> {
        use binder::{binder_impl::Parcel, unstable_api::AsNative};
        let mut parcel = Parcel::new();
        registration.write_to(&mut parcel.borrowed()).map_err(|error|
            native_binder_failure_sdk::status_to_callback_failure(error.into()))?;
        result((self.reference.register_receiver)(self.reference.object.as_ptr(), receiver.as_reference(),
            parcel.as_native_mut().cast(),
            handler.map_or(std::ptr::null(), |handler| handler.clone().into_owned_native_handle())))?;
        parcel.set_data_position(0).map_err(|error|
            native_binder_failure_sdk::status_to_callback_failure(error.into()))?;
        if parcel.read::<bool>().map_err(|error|
            native_binder_failure_sdk::status_to_callback_failure(error.into()))? {
            native_context_sdk_abi::Intent::read_from(&parcel.borrowed()).map(Some).map_err(|error|
                native_binder_failure_sdk::status_to_callback_failure(error.into()))
        } else { Ok(None) }
    }
    /// Same original explicit unregister; it does not retire accepted queued Args.
    /// # Safety
    /// Borrow this same Service/receiver on its original main owner until return.
    pub unsafe fn unregister_receiver(&self, receiver: &native_context_sdk::NativeBroadcastReceiverObject)
        -> Result<(), CallbackFailure> {
        result((self.reference.unregister_receiver)(self.reference.object.as_ptr(), receiver.as_reference()))
    }
    /// Same WindowProvider-managed manager; no inherited Context cache substitute.
    pub fn window_manager(&self) -> Result<Option<native_application_abi::Reference>, CallbackFailure> {
        // API: M:android.content.Context#getSystemService(Class<T>)
        unsafe extern "C" fn receive(output: *mut c_void, manager: *const native_application_abi::Reference) {
            *output.cast::<Option<Option<native_application_abi::Reference>>>() = Some(manager.as_ref().cloned());
        }
        let mut output: Option<Option<native_application_abi::Reference>> = None;
        result(unsafe { (self.reference.window_manager)(self.reference.object.as_ptr(),
            (&mut output as *mut Option<Option<native_application_abi::Reference>>).cast(), receive) })?;
        output.ok_or_else(|| CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
            "Context WindowManager omitted its synchronous result")))
    }
    /// Same inherited package name, without another PackageManager query.
    pub fn package_name(&self) -> Result<Vec<u16>, CallbackFailure> {
        // API: M:android.content.ContextWrapper#getPackageName()
        unsafe extern "C" fn receive(output: *mut c_void, data: *const u16, size: usize) {
            *output.cast::<Option<Vec<u16>>>() = Some(if size == 0 { Vec::new() }
                else { std::slice::from_raw_parts(data, size).to_vec() });
        }
        let mut output: Option<Vec<u16>> = None;
        result(unsafe { (self.reference.package_name)(self.reference.object.as_ptr(),
            (&mut output as *mut Option<Vec<u16>>).cast(), receive) })?;
        output.ok_or_else(|| CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
            "Context package name omitted its synchronous result")))
    }
    /// Context.getSystemService(INPUT_METHOD_SERVICE), retaining the same
    /// cached display instance rather than constructing another IMM in the APP.
    pub fn input_method_manager(&self)
        -> Result<Option<native_input_method_manager_client::InputMethodManager>, CallbackFailure> {
        // API: M:android.content.Context#getSystemService(String)
        unsafe extern "C" fn receive(output: *mut c_void,
            manager: *const native_input_method_manager_client::InputMethodManager) {
            *output.cast::<Option<Option<native_input_method_manager_client::InputMethodManager>>>() =
                Some(manager.as_ref().cloned().map(|manager|
                    native_input_method_manager_client::InputMethodManager::from_sdk_reference(manager)));
        }
        let mut output: Option<Option<native_input_method_manager_client::InputMethodManager>> = None;
        result(unsafe { (self.reference.input_method_manager)(self.reference.object.as_ptr(),
            (&mut output as *mut Option<Option<native_input_method_manager_client::InputMethodManager>>).cast(), receive) })?;
        output.ok_or_else(|| CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
            "Context InputMethodManager omitted its synchronous result")))
    }
    /// Original flags of this Context's already attached LoadedApk ApplicationInfo.
    pub fn application_flags(&self) -> Result<u32, CallbackFailure> {
        let mut flags = 0;
        result(unsafe { (self.reference.application_flags)(self.reference.object.as_ptr(), &mut flags) })?;
        Ok(flags)
    }
    /// Original Context.getPackageManager on this same attached Service.
    pub fn package_manager(&self) -> Result<Option<PackageManager>, CallbackFailure> {
        // API: M:android.content.ContextWrapper#getPackageManager()
        unsafe extern "C" fn receive(output: *mut c_void, manager: *const PackageManager) {
            *output.cast::<Option<Option<PackageManager>>>() = Some(manager.as_ref().cloned());
        }
        let mut output: Option<Option<PackageManager>> = None;
        result(unsafe { (self.reference.package_manager)(self.reference.object.as_ptr(),
            (&mut output as *mut Option<Option<PackageManager>>).cast(), receive) })?;
        output.ok_or_else(|| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other, "Context PackageManager omitted its synchronous result")))
    }
    /// Same original current editor, preserving its nullable mutable identity.
    pub fn current_input_editor_info(&self) -> Result<Option<EditorInfo>, CallbackFailure> {
        // API: M:android.inputmethodservice.InputMethodService#getCurrentInputEditorInfo()
        unsafe extern "C" fn receive(output: *mut c_void, info: *const EditorInfo) {
            *output.cast::<Option<Option<EditorInfo>>>() = Some(info.as_ref().cloned());
        }
        let mut output: Option<Option<EditorInfo>> = None;
        result(unsafe { (self.reference.current_input_editor_info)(self.reference.object.as_ptr(),
            (&mut output as *mut Option<Option<EditorInfo>>).cast(), receive) })?;
        output.ok_or_else(|| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other, "IMS current editor omitted its synchronous result")))
    }
    /// Original field read, not an implicit updateFullscreenMode call.
    pub fn is_fullscreen_mode(&self) -> bool {
        unsafe { (self.reference.is_fullscreen_mode)(self.reference.object.as_ptr()) }
    }
    /// Same Service Context's nullable UserManager and original unlock state.
    // API: M:android.content.Context#getSystemService(Class<T>), M:android.os.UserManager#isUserUnlocked()
    pub fn user_unlocked(&self) -> Result<Option<bool>, CallbackFailure> {
        let mut present = false;
        let mut unlocked = false;
        result(unsafe { (self.reference.user_unlocked)(self.reference.object.as_ptr(), &mut present, &mut unlocked) })?;
        Ok(present.then_some(unlocked))
    }
    /// Preserves this original Context receiver when an APP stores it in a
    /// strong field. The inward superclass binding itself remains weak.
    pub fn retained_context(&self) -> Result<native_application_abi::Reference, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        result(unsafe { (self.reference.retained_context)(self.reference.object.as_ptr(),
            output.as_mut_ptr()) })?;
        Ok(unsafe { output.assume_init() })
    }
    /// Queries this same attached Context's original AudioManager cache.
    pub fn audio_manager(&self) -> Result<Option<AudioManager>, CallbackFailure> {
        // API: M:android.content.Context#getSystemService(String)
        unsafe extern "C" fn receive(out: *mut c_void, manager: *const AudioManager) {
            *out.cast::<Option<Option<AudioManager>>>() = Some(manager.as_ref().cloned());
        }
        let mut output: Option<Option<AudioManager>> = None;
        result(unsafe { (self.reference.audio_manager)(self.reference.object.as_ptr(),
            (&mut output as *mut Option<Option<AudioManager>>).cast(), receive) })?;
        output.ok_or_else(|| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other, "Context AudioManager omitted its synchronous result")))
    }
    /// Queries this same attached Context's original SystemVibrator cache.
    pub fn vibrator(&self) -> Result<Option<Vibrator>, CallbackFailure> {
        // API: M:android.content.Context#getSystemService(String)
        unsafe extern "C" fn receive(out: *mut c_void, manager: *const Vibrator) {
            *out.cast::<Option<Option<Vibrator>>>() = Some(manager.as_ref().cloned());
        }
        let mut output: Option<Option<Vibrator>> = None;
        result(unsafe { (self.reference.vibrator)(self.reference.object.as_ptr(),
            (&mut output as *mut Option<Option<Vibrator>>).cast(), receive) })?;
        output.ok_or_else(|| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other, "Context Vibrator omitted its synchronous result")))
    }
    /// Queries the actual shared AccessibilityManager singleton; absence of its
    /// Binder is handled inside that original manager, not manufactured here.
    pub fn accessibility_manager(&self) -> Result<Option<AccessibilityManager>, CallbackFailure> {
        // API: M:android.content.Context#getSystemService(String)
        unsafe extern "C" fn receive(out: *mut c_void, manager: *const native_application_abi::Reference) {
            *out.cast::<Option<Option<AccessibilityManager>>>() =
                Some(manager.as_ref().map(|manager| AccessibilityManager::from_reference(manager.clone())));
        }
        let mut output: Option<Option<AccessibilityManager>> = None;
        result(unsafe { (self.reference.accessibility_manager)(self.reference.object.as_ptr(),
            (&mut output as *mut Option<Option<AccessibilityManager>>).cast(), receive) })?;
        output.ok_or_else(|| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other, "Context AccessibilityManager omitted its synchronous result")))
    }
    /// Executes the original Framework constructor; no Service/Context exists yet.
    pub fn new() -> Result<Self, CallbackFailure> {
        let mut reference = std::mem::MaybeUninit::uninit();
        result(unsafe { native_input_method_service_new(reference.as_mut_ptr()) })?;
        Ok(Self { reference: unsafe { reference.assume_init() } })
    }
    /// Constructor fact returned to ActivityThread through the existing V4 receipt.
    pub fn abstract_service(&self) -> &native_application_abi::Reference { self.reference.abstract_service.as_reference() }
    /// Original pre-onCreate API, including its real exception.
    pub fn enable_hardware_acceleration(&self) -> Result<bool, CallbackFailure> {
        let mut enabled = false;
        result(unsafe { (self.reference.enable_hardware_acceleration)(self.reference.object.as_ptr(), &mut enabled) })?;
        Ok(enabled)
    }
    /// Same Service ContextWrapper Resources, preserving an actual nullable result.
    pub fn resources(&self) -> Result<Option<native_system_resources_client::Resources>, CallbackFailure> {
        // API: M:android.content.ContextWrapper#getResources()
        unsafe extern "C" fn receive(output: *mut c_void,
            view: *const native_system_resources_client::ResourcesSdkView) {
            *output.cast::<Option<Option<native_system_resources_client::Resources>>>() =
                Some(view.as_ref().map(|view|
                    native_system_resources_client::Resources::from_sdk_view(view.clone())));
        }
        let mut output: Option<Option<native_system_resources_client::Resources>> = None;
        result(unsafe { (self.reference.resources)(self.reference.object.as_ptr(),
            (&mut output as *mut Option<Option<native_system_resources_client::Resources>>).cast(), receive) })?;
        output.ok_or_else(|| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other, "Service getResources omitted its synchronous result")))
    }
    /// PreferenceManager lookup, on this same attached Service mBase/cache.
    pub fn default_shared_preferences(&self)
        -> Result<native_shared_preferences_client::NativeSharedPreferences, CallbackFailure> {
        let mut output = std::ptr::null_mut();
        result(unsafe { (self.reference.default_shared_preferences)(self.reference.object.as_ptr(), &mut output) })?;
        if output.is_null() { return Err(CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other, "original preferences getter returned no handle"))); }
        Ok(unsafe { native_shared_preferences_client::NativeSharedPreferences::from_raw(output) })
    }
    /// Original inherited getContentResolver, on this same attached Service base.
    /// The result retains its existing provider maps and original user/attribution.
    pub fn content_resolver(&self)
        -> Result<native_content_resolver_sdk::ContentResolverClient, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        result(unsafe { (self.reference.content_resolver)(self.reference.object.as_ptr(),
            output.as_mut_ptr()) })?;
        Ok(unsafe { native_content_resolver_sdk::ContentResolverClient::from_owned(output.assume_init()) })
    }
    /// Original inherited named SharedPreferences lookup with its actual mode.
    /// No default-name lookup or independent APP cache is substituted.
    pub fn shared_preferences(&self, name: &[u16], mode: u32)
        -> Result<native_shared_preferences_client::NativeSharedPreferences, CallbackFailure> {
        let mut output = std::ptr::null_mut();
        result(unsafe { (self.reference.shared_preferences)(self.reference.object.as_ptr(),
            name.as_ptr(), name.len(), mode, &mut output) })?;
        if output.is_null() { return Err(CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other, "original named preferences getter returned no handle"))); }
        Ok(unsafe { native_shared_preferences_client::NativeSharedPreferences::from_raw(output) })
    }
    /// Original getFilesDir path read by the selected File(parent, child) constructor.
    pub fn files_directory_path(&self) -> Result<Vec<u16>, CallbackFailure> {
        // API: M:android.content.ContextWrapper#getFilesDir()
        unsafe extern "C" fn receive(output: *mut c_void, units: *const u16, length: usize) {
            *output.cast::<Option<Vec<u16>>>() = Some(if length == 0 { Vec::new() }
                else { std::slice::from_raw_parts(units, length).to_vec() });
        }
        let mut path = None;
        result(unsafe { (self.reference.files_directory_path)(self.reference.object.as_ptr(),
            (&mut path as *mut Option<Vec<u16>>).cast(), receive) })?;
        path.ok_or_else(|| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other, "Context files directory omitted its synchronous result")))
    }
    /// Original selected non-null permission check on this inherited Context receiver.
    pub fn check_self_permission(&self, permission: &str) -> Result<i32, CallbackFailure> {
        let mut output = 0;
        result(unsafe { (self.reference.check_self_permission)(self.reference.object.as_ptr(),
            permission.as_ptr(), permission.len(), &mut output) })?;
        Ok(output)
    }
    /// Original nullable ApplicationInfo.sourceDir field, not the APP's native ELF.
    pub fn application_source_directory(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        // API: F:android.content.pm.ApplicationInfo#sourceDir
        unsafe extern "C" fn receive(output: *mut c_void, units: *const u16, length: usize) {
            *output.cast::<Option<Option<Vec<u16>>>>() = Some(if units.is_null() { None }
                else if length == 0 { Some(Vec::new()) }
                else { Some(std::slice::from_raw_parts(units, length).to_vec()) });
        }
        let mut path = None;
        result(unsafe { (self.reference.application_source_directory)(self.reference.object.as_ptr(),
            (&mut path as *mut Option<Option<Vec<u16>>>).cast(), receive) })?;
        path.ok_or_else(|| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other, "ApplicationInfo sourceDir omitted its synchronous result")))
    }

    /// Original Context.getMainExecutor's same ActivityThread Handler. This
    /// opaque handle does not expose or duplicate Framework state in the APP.
    pub fn main_executor_handler(&self) -> Result<native_handler_runtime::Handler, CallbackFailure> {
        let mut output = std::ptr::null();
        result(unsafe { (self.reference.main_executor_handler)(self.reference.object.as_ptr(), &mut output) })?;
        if output.is_null() { return Err(CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other, "Context main executor omitted its Handler"))); }
        Ok(unsafe { native_handler_runtime::Handler::from_owned_native_handle(output) })
    }
    /// # Safety
    /// Original attached Service main owner, complete component/Application/image;
    /// no mutable image/Service storage borrow spans reentrant superclass calls.
    pub unsafe fn on_create(&self) -> Result<(), CallbackFailure> {
        result((self.reference.on_create)(self.reference.object.as_ptr()))
    }
    /// # Safety
    /// Same complete attached Service main owner and caller as on_create.
    pub unsafe fn on_bind(&self) -> Result<binder::SpIBinder, CallbackFailure> {
        let mut binder = std::ptr::null_mut();
        result((self.reference.on_bind)(self.reference.object.as_ptr(), &mut binder))?;
        new_spibinder(binder.cast()).ok_or_else(|| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other, "original IME onBind returned a null constructor wrapper")))
    }
    /// # Safety
    /// Same original main owner, full component/image and original failure prefixes.
    pub unsafe fn on_destroy(&self) -> Result<(), CallbackFailure> {
        result((self.reference.on_destroy)(self.reference.object.as_ptr()))
    }
    /// # Safety
    /// Same original synchronous virtual callback and mutable Insets object.
    pub unsafe fn on_compute_insets(&self, insets: &insets_abi::InsetsReference) -> Result<(), CallbackFailure> {
        result((self.reference.on_compute_insets)(self.reference.object.as_ptr(), insets))
    }
}
extern "C" {
    fn native_input_method_service_new(output: *mut InputMethodServiceReference) -> *mut c_void;
}
