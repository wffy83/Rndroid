// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/inputmethodservice/InputMethodService.java
// Copyright (C) 2007-2008 The Android Open Source Project

//! Original InputMethodService SDK capability. No APP reads Framework Rust state.
use native_application_abi::{Reference, SharedReference};
use std::ffi::c_void;
use super::insets_abi::InsetsReference;

/// Original subclass onStartInput arguments, borrowed only during image dispatch.
/// The image envelope copies every byte: packed removes pointer/bool tail padding.
/// Both producer and reader use this same synchronous, unaligned value contract.
#[repr(C, packed)]
pub struct StartInputArguments {
    /// Nullable same EditorInfo SDK object; never private Rust owner layout.
    pub editor: *const crate::native_editor_info_client::EditorInfo,
    /// Original restarting argument.
    pub restarting: bool,
}
/// Actual subclass onStartInput image operation, following the existing IME virtuals.
pub const ON_START_INPUT: u32 = 23;
/// Actual subclass onStartInputView image operation.
pub const ON_START_INPUT_VIEW: u32 = 24;
/// Actual subclass onStartCandidatesView image operation.
pub const ON_START_CANDIDATES_VIEW: u32 = 25;
/// Original LatinIME onKeyDown/onKeyUp prefix. The framework dispatch retains
/// and tracks the same event. The detector only reads these KeyEvent properties.
pub const ON_KEY_BEFORE_SUPER: u32 = 26;
/// Original subclass onCreateInputView virtual.
pub const ON_CREATE_INPUT_VIEW: u32 = 27;
/// Original subclass onWindowShown and onWindowHidden virtuals.
pub const ON_WINDOW_VISIBILITY: u32 = 28;
/// Original subclass setInputView virtual, borrowing the same View result.
pub const SET_INPUT_VIEW: u32 = 29;
/// Original subclass onUpdateSelection virtual.
pub const ON_UPDATE_SELECTION: u32 = 30;
/// Original subclass decision about using the fullscreen input surface.
/// The payload is a synchronous writable `*mut u8` result slot, with 0 or 1 written on success.
pub const ON_EVALUATE_FULLSCREEN_MODE: u32 = 31;
/// Original subclass update of the input window and view layout.
pub const UPDATE_FULLSCREEN_MODE: u32 = 32;

/// The original six UTF-16 selection and composing endpoints.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct UpdateSelectionArguments {
    /// Selection before the editor update.
    pub old: [i32; 2],
    /// Selection after the editor update.
    pub new: [i32; 2],
    /// Active composing span, or [-1, -1] for no composition.
    pub composing: [i32; 2],
}

/// Synchronous nullable result for the original onCreateInputView virtual.
#[repr(C)]
pub struct CreateInputViewResult {
    /// Writable storage for an owning View reference when the callback returns a View.
    pub view: *mut Reference,
    /// Writable presence flag, set after transferring the View reference.
    pub present: *mut bool,
}

/// KeyEvent properties read synchronously by the concrete hardware-key hook.
#[repr(C, packed)]
pub struct KeyArguments {
    /// Logical key code from the original event.
    pub code: i32,
    /// Original modifier bitmask for the event.
    pub meta_state: i32,
    /// Whether DispatcherState canceled this key release.
    pub canceled: bool,
    /// True for onKeyDown, false for onKeyUp.
    pub down: bool,
}

/// Original InputConnection returned by the Service, retained for the selected API calls.
#[repr(C)]
#[derive(Clone)]
pub struct InputConnectionReference {
    /// Owns the same current editor connection through each call.
    pub object: Reference,
    /// The plain-text commit path through the live InputConnection.
    pub commit_text: unsafe extern "C" fn(*const c_void, *const u16, usize, i32, *mut bool) -> *mut c_void,
    /// Original beginBatchEdit or endBatchEdit on this connection.
    pub batch_edit: unsafe extern "C" fn(*const c_void, bool, *mut bool) -> *mut c_void,
    /// Original deletion in UTF-16 units around the current selection.
    pub delete_surrounding_text: unsafe extern "C" fn(*const c_void, i32, i32, bool, *mut bool) -> *mut c_void,
    /// Original EditorInfo action on the currently served editor.
    pub perform_editor_action: unsafe extern "C" fn(*const c_void, i32, *mut bool) -> *mut c_void,
    /// Original composing span range without committing new text.
    pub set_composing_region: unsafe extern "C" fn(*const c_void, i32, i32, *mut bool) -> *mut c_void,
    /// Original CharSequence snapshots before, after or within the selection.
    pub cursor_text: unsafe extern "C" fn(*const c_void, u8, i32, i32, *mut bool, *mut Reference) -> *mut c_void,
    /// Original capitalization flags for the current cursor position.
    pub cursor_caps_mode: unsafe extern "C" fn(*const c_void, i32, *mut i32) -> *mut c_void,
    /// Original text surrounding the editor's selection.
    pub surrounding_text: unsafe extern "C" fn(*const c_void, i32, i32, i32, *mut bool, *mut SurroundingTextValue) -> *mut c_void,
    /// Original editor extract, including nullable CharSequence and hint values.
    pub extracted_text: unsafe extern "C" fn(*const c_void, *const ExtractedTextRequest, i32,
        *mut bool, *mut ExtractedTextValue) -> *mut c_void,
}

/// Original ExtractedTextRequest fields passed through the SDK on the current InputConnection.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct ExtractedTextRequest {
    /// Value returned with future extracts for this request.
    pub token: i32,
    /// Original GET_TEXT_WITH_STYLES flags.
    pub flags: i32,
    /// Advisory maximum number of text lines.
    pub hint_max_lines: i32,
    /// Advisory maximum number of UTF-16 units.
    pub hint_max_chars: i32,
}

/// Caller-owned output slots of the original ExtractedText result.
#[repr(C)]
pub struct ExtractedTextValue {
    pub(crate) text_available: bool,
    pub(crate) hint_available: bool,
    pub(crate) text: std::mem::MaybeUninit<Reference>,
    pub(crate) hint: std::mem::MaybeUninit<Reference>,
    pub(crate) start_offset: i32,
    pub(crate) partial_start_offset: i32,
    pub(crate) partial_end_offset: i32,
    pub(crate) selection_start: i32,
    pub(crate) selection_end: i32,
    pub(crate) flags: i32,
}

/// Ownership transfer of the original surrounding text returned to the IME.
#[repr(C)]
pub struct SurroundingTextValue {
    /// Original plain or styled CharSequence.
    pub text: Reference,
    /// Start of selection relative to the returned text.
    pub selection_start: i32,
    /// End of selection relative to the returned text.
    pub selection_end: i32,
    /// Original offset into the editor, or -1 if it is unknown.
    pub offset: i32,
}

/// Constructor-issued superclass allocation and its real public/protected APIs.
#[repr(C)]
#[derive(Clone)]
pub struct InputMethodServiceReference {
    /// SAME concrete Framework constructor allocation.
    pub object: SharedReference,
    /// SAME AbstractInputMethodService superclass, reported by the actual factory.
    pub abstract_service: SharedReference,
    /// Original enableHardwareAcceleration, before onCreate.
    pub enable_hardware_acceleration: unsafe extern "C" fn(*const c_void, *mut bool) -> *mut c_void,
    /// Original super.onCreate on the actual attached Service.
    pub on_create: unsafe extern "C" fn(*const c_void) -> *mut c_void,
    /// Original final AbstractInputMethodService.onBind; transfers one AIBinder.
    pub on_bind: unsafe extern "C" fn(*const c_void, *mut *mut c_void) -> *mut c_void,
    /// Original super.onDestroy.
    pub on_destroy: unsafe extern "C" fn(*const c_void) -> *mut c_void,
    /// Original super.onComputeInsets with the SAME output object.
    pub on_compute_insets: unsafe extern "C" fn(*const c_void, *const InsetsReference) -> *mut c_void,
    /// ContextWrapper.getResources on the actual attached Service receiver.
    pub resources: unsafe extern "C" fn(*const c_void, *mut c_void,
        unsafe extern "C" fn(*mut c_void,
            *const native_system_resources_client::ResourcesSdkView)) -> *mut c_void,
    /// PreferenceManager.getDefaultSharedPreferences(this); one owned existing
    /// SharedPreferencesImpl handle is written only on success.
    pub default_shared_preferences: unsafe extern "C" fn(*const c_void,
        *mut *mut c_void) -> *mut c_void,
    /// Context.getMainExecutor; the implementation wraps this Context's same AT H.
    pub main_executor_handler: unsafe extern "C" fn(*const c_void,
        *mut *const c_void) -> *mut c_void,
    /// Context.getSystemService(AUDIO_SERVICE), borrowing the real SDK object.
    pub audio_manager: unsafe extern "C" fn(*const c_void, *mut c_void,
        unsafe extern "C" fn(*mut c_void, *const crate::native_audio_manager_client::AudioManagerReference)) -> *mut c_void,
    /// Context.getSystemService(VIBRATOR_SERVICE), borrowing the real SDK object.
    pub vibrator: unsafe extern "C" fn(*const c_void, *mut c_void,
        unsafe extern "C" fn(*mut c_void, *const native_vibrator_reference::VibratorReference)) -> *mut c_void,
    /// Context.getSystemService(ACCESSIBILITY_SERVICE), nullable same singleton.
    pub accessibility_manager: unsafe extern "C" fn(*const c_void, *mut c_void,
        unsafe extern "C" fn(*mut c_void, *const Reference)) -> *mut c_void,
    /// Promotes this constructor-issued Context receiver when it escapes into
    /// an original strong Context field. Retains the SAME complete Service.
    pub retained_context: unsafe extern "C" fn(*const c_void, *mut Reference) -> *mut c_void,
    /// Original nullable mInputEditorInfo, retaining the same original object.
    pub current_input_editor_info: unsafe extern "C" fn(*const c_void, *mut c_void,
        unsafe extern "C" fn(*mut c_void, *const crate::native_editor_info_client::EditorInfo)) -> *mut c_void,
    /// Original isFullscreenMode field read.
    pub is_fullscreen_mode: unsafe extern "C" fn(*const c_void) -> bool,
    /// Context.getPackageManager, from this Service's same cached mBase.
    pub package_manager: unsafe extern "C" fn(*const c_void, *mut c_void,
        unsafe extern "C" fn(*mut c_void, *const super::package_manager_client::PackageManager)) -> *mut c_void,
    /// Original Context.getApplicationInfo().flags, not a new Package query.
    pub application_flags: unsafe extern "C" fn(*const c_void, *mut u32) -> *mut c_void,
    /// Same display Context-cached IMM published as its public SDK capability.
    pub input_method_manager: unsafe extern "C" fn(*const c_void, *mut c_void,
        unsafe extern "C" fn(*mut c_void, *const native_input_method_manager_client::InputMethodManager)) -> *mut c_void,
    /// Inherited ContextWrapper.getPackageName on this same attached base.
    pub package_name: unsafe extern "C" fn(*const c_void, *mut c_void,
        unsafe extern "C" fn(*mut c_void, *const u16, usize)) -> *mut c_void,
    /// Original WindowProvider override's Context.getSystemService(WindowManager).
    pub window_manager: unsafe extern "C" fn(*const c_void, *mut c_void,
        unsafe extern "C" fn(*mut c_void, *const Reference)) -> *mut c_void,
    /// Inherited ContextWrapper.getContentResolver on this same Service mBase;
    /// transfers one owned capability to the original resolver, not a new one.
    pub content_resolver: unsafe extern "C" fn(*const c_void,
        *mut native_content_resolver_abi::Resolver) -> *mut c_void,
    /// Inherited Context.getSharedPreferences(name, mode) on the same attached
    /// base. The UTF-16 name is borrowed synchronously; success transfers the
    /// original shared instance's existing SDK handle.
    pub shared_preferences: unsafe extern "C" fn(*const c_void, *const u16, usize,
        u32, *mut *mut c_void) -> *mut c_void,
    /// Original getFilesDir path read by File(parent, child); no APP reads Context state.
    pub files_directory_path: unsafe extern "C" fn(*const c_void, *mut c_void,
        unsafe extern "C" fn(*mut c_void, *const u16, usize)) -> *mut c_void,
    /// Selected non-null manifest permission String, on this same Context receiver.
    pub check_self_permission: unsafe extern "C" fn(*const c_void, *const u8,
        usize, *mut i32) -> *mut c_void,
    /// Original nullable ApplicationInfo.sourceDir field. Null data denotes null,
    /// while a non-null zero-length span denotes the original empty String.
    pub application_source_directory: unsafe extern "C" fn(*const c_void, *mut c_void,
        unsafe extern "C" fn(*mut c_void, *const u16, usize)) -> *mut c_void,
    /// Inherited ContextWrapper.registerReceiver on the same attached Service.
    /// Input/sticky output use one synchronous Parcel; a non-null Handler transfers
    /// one existing Handler lease, never another queue or identity.
    pub register_receiver: unsafe extern "C" fn(*const c_void, *const Reference,
        *mut c_void, *const c_void) -> *mut c_void,
    /// Same constructor-issued receiver and Service; dropping does not unregister.
    pub unregister_receiver: unsafe extern "C" fn(*const c_void, *const Reference) -> *mut c_void,
    /// Original ContextThemeWrapper(this, resource); writes one owning wrapper.
    pub theme_context: unsafe extern "C" fn(*const c_void, u32,
        *mut crate::native_context_theme_wrapper_sdk::ContextThemeWrapper) -> *mut c_void,
    /// Original superclass onFinishInput on this SAME allocation.
    pub on_finish_input: unsafe extern "C" fn(*const c_void) -> *mut c_void,
    /// LayoutInflater.from on the original themed Service Context, with a null parent.
    pub inflate_input_layout: unsafe extern "C" fn(*const c_void,
        *const crate::native_context_theme_wrapper_sdk::ContextThemeWrapper, u32,
        *mut native_view_client::ViewObjectResult) -> *mut c_void,
    /// Sets navigation bar color on this Service's Window.
    pub navigation_bar_color: unsafe extern "C" fn(*const c_void, i32) -> *mut c_void,
    /// Original Context.getSystemService followed by UserManager.isUserUnlocked.
    pub user_unlocked: unsafe extern "C" fn(*const c_void, *mut bool, *mut bool) -> *mut c_void,
    /// Original superclass setInputView, attaching this exact View to mInputFrame.
    pub set_input_view: unsafe extern "C" fn(*const c_void, *const Reference) -> *mut c_void,
    /// Original superclass onFinishInputView for the current editor connection.
    pub on_finish_input_view: unsafe extern "C" fn(*const c_void, bool) -> *mut c_void,
    /// InputMethodService.isInputViewShown on the same Service window.
    pub is_input_view_shown: unsafe extern "C" fn(*const c_void) -> bool,
    /// Same IME Window's original height update.
    pub set_window_height: unsafe extern "C" fn(*const c_void, i32) -> *mut c_void,
    /// Original base onEvaluateInputViewShown on this Service and input configuration.
    pub on_evaluate_input_view_shown: unsafe extern "C" fn(*const c_void, *mut bool) -> *mut c_void,
    /// Original getCurrentInputConnection, writing an owned result only when present.
    pub current_input_connection: unsafe extern "C" fn(*const c_void,
        *mut InputConnectionReference, *mut bool) -> *mut c_void,
    /// Original super.onConfigurationChanged with the borrowed delivered Configuration.
    pub on_configuration_changed: unsafe extern "C" fn(*const c_void, *const Reference) -> *mut c_void,
    /// Original superclass onEvaluateFullscreenMode on the same live Service.
    pub on_evaluate_fullscreen_mode: unsafe extern "C" fn(*const c_void, *mut bool) -> *mut c_void,
    /// Original superclass updateFullscreenMode on the same live Service.
    pub update_fullscreen_mode: unsafe extern "C" fn(*const c_void) -> *mut c_void,
}
