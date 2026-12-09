// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LatinIME's own image allocation and existing ActivityThread Service V4 boundary.
//! Class construction is completed by the typed constructor receipt, before attach.
use std::{ffi::c_void, mem::size_of, ptr, sync::Arc};
use native_handler_runtime::CallbackFailure;
use crate::latin_ime::{LatinIME, invariant};
mod dictionary_facilitator;
mod word_composer;
mod input_logic;
mod input_view;
mod suggestion_strip;
mod singletons;
mod ui_handler;
mod latin_ime;
mod audio_feedback;
mod accessibility;
mod resource_ids;
mod subtype_locale;
mod input_attributes;
mod spacing;
mod settings_values;
mod resource_utils;
mod async_result;
mod target_package;
mod run_in_locale;
mod stats_utils;
mod rich_imm;
mod rich_subtype;
mod additional_subtypes;
mod keyboard_state;
mod keyboard_theme;
mod keyboard_layout_set;
mod keyboard_text;
mod keyboard_builder;
mod keyboard_view;
mod debug_flags;
mod receivers;
mod boot_image;
mod startup_provider;
mod system_broadcast_receiver;
mod dictionary_provider_image;
mod dictionary_pack_provider;
mod dictionary_pack_context;
mod dictionary_pack_updates;
mod metadata_db_helper;
mod word_list_metadata;
mod binary_dictionary;
mod read_only_binary_dictionary;
mod dictionary_header;
mod asset_file_address;
mod dictionary_collection;
mod dictionary_factory;
mod dictionary_info;
mod binary_dictionary_getter;
mod binary_dictionary_file_dumper;
mod expandable_dictionary;
mod user_dictionary;
mod user_history_dictionary;
mod executor_utils;
mod emoji_alt_physical_key_detector;

#[repr(C)]
struct Utf8View { data: *const u8, size: usize }
#[repr(C)]
struct FactoryRequest {
    struct_size: u32, reserved: u32, class_name: Utf8View,
    payload: *const u8, payload_size: u64, host_context: *const c_void,
    host_dispatch: Option<unsafe extern "C" fn(*const c_void, *const LifecycleRequest,
        *mut LifecycleResponse)->i32>,
    original_failure: *mut *mut c_void,
}
use native_application_abi::image::Component;
#[repr(C)]
struct LifecycleRequest {
    struct_size: u32, operation: u32, payload: *const u8, payload_size: u64,
    host_context: *const c_void,
    host_dispatch: Option<unsafe extern "C" fn(*const c_void, *const LifecycleRequest,
        *mut LifecycleResponse)->i32>,
    outer_application_reference: *const native_application_abi::Reference,
    receiver_context: *const native_application_abi::Context,
    source_binding: *const native_application_abi::SourceBinding,
}
#[repr(C)]
struct LifecycleResponse {
    struct_size: u32, reserved: u32, payload: *mut u8, payload_capacity: u64, payload_size: u64,
    error_buffer: *mut u8, error_capacity: u32, error_size: u32, binder: *mut c_void,
}
#[repr(C)]
struct Operations {
    struct_size: u32, reserved: u32, domain: u64,
    dispatch: Option<unsafe extern "C" fn(*mut c_void,*const LifecycleRequest,
        *mut LifecycleResponse)->i32>,
    dispatch_typed: Option<unsafe extern "C" fn(*mut c_void,*const LifecycleRequest,
        *mut LifecycleResponse,*mut i32)->*mut c_void>,
}
static OPERATIONS: Operations = Operations {
    struct_size: size_of::<Operations>() as u32, reserved: 0, domain: 0x5345_5256_4943_4520,
    dispatch: Some(dispatch), dispatch_typed: Some(dispatch_typed),
};
struct Instance { service: Arc<LatinIME> }
const PACKAGE: &str = "com.android.inputmethod.latin";
const CLASS: &str = "com.android.inputmethod.latin.LatinIME";

/// Existing image constructor entry. The loader owns all borrowed input/output storage.
/// Only the same LatinIME allocation is made here; Android constructors run in typed op13.
// Allocation/result support for the original instantiateService call. The Native
// class-image layout replaces its language mechanism, not another Android API.
// API: M:android.app.AppComponentFactory#instantiateService(ClassLoader,String,android.content.Intent)
#[no_mangle]
unsafe extern "C" fn native_latinime_instantiate_service_v2(
    request: *const FactoryRequest, output: *mut Component) -> i32 {
    let Some(output) = output.as_mut() else { return 1; };
    *output = Component { struct_size: 0, interface_abi_version: 0, interface_struct_size: 0,
        reserved: 0, instance: ptr::null_mut(), operations: ptr::null(), destroy_instance: None,
        application_base: native_application_abi::ReferenceTransfer::empty() };
    let Some(request) = request.as_ref() else { return 1; };
    if request.struct_size != size_of::<FactoryRequest>() as u32 || request.reserved != 0
        || request.original_failure.is_null()
        || request.host_context.is_null() || request.host_dispatch.is_none()
        || request.class_name.size != CLASS.len() || request.class_name.data.is_null() {
        return 1;
    }
    *request.original_failure = ptr::null_mut();
    if std::slice::from_raw_parts(request.class_name.data, request.class_name.size) != CLASS.as_bytes()
        || payload(request.payload, request.payload_size).and_then(validate_service_facts).is_err() {
        return 1;
    }
    *output = Component { struct_size: size_of::<Component>() as u32,
        interface_abi_version: 4, interface_struct_size: size_of::<Operations>() as u32,
        reserved: 0, instance: Box::into_raw(Box::new(Instance { service: LatinIME::allocate() })).cast(),
        operations: ptr::addr_of!(OPERATIONS).cast(), destroy_instance: Some(destroy),
        application_base: native_application_abi::ReferenceTransfer::empty() };
    0
}
// Final retirement of that same factory result; this is NOT Service.onDestroy.
// API: M:android.app.AppComponentFactory#instantiateService(ClassLoader,String,android.content.Intent)
unsafe extern "C" fn destroy(instance: *mut c_void) {
    if !instance.is_null() { drop(Box::from_raw(instance.cast::<Instance>())); }
}
// Actual constructor, inherited Service/IME entries and original diagnostics.
// Positive View/handwriting and other concrete entries remain unpaired below.
// API: C:android.inputmethodservice.InputMethodService#<init>(), M:android.app.Service#onCreate(), M:android.app.Service#onDestroy(), M:android.app.Service#onRebind(android.content.Intent), M:android.app.Service#onUnbind(android.content.Intent), M:android.inputmethodservice.AbstractInputMethodService#onBind(android.content.Intent), M:android.inputmethodservice.InputMethodService#onInitializeInterface(), M:android.inputmethodservice.InputMethodService#onBindInput(), M:android.inputmethodservice.InputMethodService#onUnbindInput(), M:android.inputmethodservice.InputMethodService#onStartInput(android.view.inputmethod.EditorInfo,boolean), M:android.inputmethodservice.InputMethodService#onStartInputView(android.view.inputmethod.EditorInfo,boolean), M:android.inputmethodservice.InputMethodService#onStartCandidatesView(android.view.inputmethod.EditorInfo,boolean), M:android.inputmethodservice.InputMethodService#onFinishInput(), M:java.lang.Object#toString(), M:java.lang.System#identityHashCode(Object)
unsafe extern "C" fn dispatch(instance: *mut c_void, request: *const LifecycleRequest,
    response: *mut LifecycleResponse) -> i32 {
    let mut status = 1;
    let error = dispatch_typed(instance, request, response, &mut status);
    // V4 ActivityThread consumes dispatch_typed. The historical scalar callback
    // does not invent a printable Throwable or replace an owned exception class.
    if !error.is_null() { drop(CallbackFailure::from_owned_handle(error)); }
    status
}
// API: C:android.inputmethodservice.InputMethodService#<init>(), M:android.app.Service#onCreate(), M:android.app.Service#onDestroy(), M:android.app.Service#onRebind(android.content.Intent), M:android.app.Service#onUnbind(android.content.Intent), M:android.inputmethodservice.AbstractInputMethodService#onBind(android.content.Intent), M:android.inputmethodservice.InputMethodService#onInitializeInterface(), M:android.inputmethodservice.InputMethodService#onBindInput(), M:android.inputmethodservice.InputMethodService#onUnbindInput(), M:android.inputmethodservice.InputMethodService#onStartInput(android.view.inputmethod.EditorInfo,boolean), M:android.inputmethodservice.InputMethodService#onStartInputView(android.view.inputmethod.EditorInfo,boolean), M:android.inputmethodservice.InputMethodService#onStartCandidatesView(android.view.inputmethod.EditorInfo,boolean), M:android.inputmethodservice.InputMethodService#onFinishInput(), M:java.lang.Object#toString(), M:java.lang.System#identityHashCode(Object)
unsafe extern "C" fn dispatch_typed(instance: *mut c_void, request: *const LifecycleRequest,
    response: *mut LifecycleResponse, status: *mut i32) -> *mut c_void {
    let Some(status) = status.as_mut() else {
        return invariant("LatinIME Service callback lacks status storage").into_owned_handle();
    };
    *status = 1;
    let result = (|| -> Result<(), CallbackFailure> {
        // No mutable image/Service borrow crosses a superclass call which can
        // reenter this image through the actual IME wrapper.
        let instance = instance.cast::<Instance>().as_ref()
            .ok_or_else(|| invariant("LatinIME Service allocation is absent"))?;
        let request = request.as_ref().ok_or_else(|| invariant("missing LatinIME Service request"))?;
        let response = response.as_mut().ok_or_else(|| invariant("missing LatinIME Service response"))?;
        if request.struct_size != size_of::<LifecycleRequest>() as u32
            || request.host_context.is_null() || request.host_dispatch.is_none()
            || response.struct_size != size_of::<LifecycleResponse>() as u32
            || response.reserved != 0 {
            return Err(invariant("invalid LatinIME Service V4 request/response"));
        }
        response.payload_size = 0; response.error_size = 0; response.binder = ptr::null_mut();
        let payload = payload(request.payload, request.payload_size)
            .map_err(|_| invariant("invalid LatinIME Service payload"))?;
        match request.operation {
            1 => {
                require_empty(payload)?;
                instance.service.on_create()?;
            }
            4 => {
                // LatinIME inherits AbstractInputMethodService's final onBind;
                // that original method does not inspect its Intent argument.
                use binder::unstable_api::AsNative;
                let mut binder = instance.service.base()?.on_bind()?;
                let raw = binder.as_native_mut();
                AIBinder_incStrong(raw.cast());
                response.binder = raw.cast();
            }
            5 => {
                // Actual inherited Service.onRebind has an empty body and does
                // not inspect its original Intent parameter.
            }
            6 => {
                // Actual inherited Service.onUnbind returns false; encode the
                // same boolean expected by the existing V4 Service reader.
                write_payload(response, &[0])?;
            }
            7 => {
                require_empty(payload)?;
                instance.service.on_destroy()?;
            }
            15 => {
                require_empty(payload)?;
                instance.service.on_initialize_interface()?;
            }
            16 | 17 => {
                require_empty(payload)?;
                // Latin inherits the original IMS empty onBindInput/onUnbindInput.
            }
            18 => {
                require_empty(payload)?;
                instance.service.on_finish_input()?;
            }
            native_service_context_client::SERVICE_ON_FINISH_INPUT_VIEW => {
                let finishing = match payload {
                    [0] => false,
                    [1] => true,
                    _ => return Err(invariant("invalid LatinIME onFinishInputView arguments")),
                };
                instance.service.on_finish_input_view(finishing)?;
            }
            native_input_method_service_client::ON_CREATE_INPUT_VIEW => {
                use native_input_method_service_client::CreateInputViewResult;
                if payload.len() != size_of::<CreateInputViewResult>() {
                    return Err(invariant("invalid LatinIME onCreateInputView arguments"));
                }
                let output = ptr::read_unaligned(payload.as_ptr().cast::<CreateInputViewResult>());
                if output.view.is_null() || output.present.is_null() {
                    return Err(invariant("missing LatinIME onCreateInputView result slots"));
                }
                output.view.write(instance.service.on_create_input_view()?);
                output.present.write(true);
            }
            native_input_method_service_client::ON_WINDOW_VISIBILITY => {
                let visible = match payload {
                    [0] => false,
                    [1] => true,
                    _ => return Err(invariant("invalid LatinIME window visibility arguments")),
                };
                instance.service.on_window_visibility(visible)?;
            }
            native_input_method_service_client::ON_UPDATE_SELECTION => {
                use native_input_method_service_client::UpdateSelectionArguments;
                if payload.len() != size_of::<UpdateSelectionArguments>() {
                    return Err(invariant("invalid LatinIME onUpdateSelection arguments"));
                }
                let arguments = ptr::read_unaligned(payload.as_ptr().cast::<UpdateSelectionArguments>());
                instance.service.on_update_selection(arguments)?;
            }
            native_input_method_service_client::ON_EVALUATE_FULLSCREEN_MODE => {
                if payload.len() != size_of::<*mut u8>() {
                    return Err(invariant("invalid LatinIME onEvaluateFullscreenMode result"));
                }
                let output = ptr::read_unaligned(payload.as_ptr().cast::<*mut u8>());
                if output.is_null() { return Err(native_throwable_sdk::null_pointer_failure()); }
                output.write(u8::from(instance.service.on_evaluate_fullscreen_mode()?));
            }
            native_input_method_service_client::UPDATE_FULLSCREEN_MODE => {
                require_empty(payload)?;
                instance.service.update_fullscreen_mode()?;
            }
            native_input_method_service_client::SET_INPUT_VIEW => {
                type ViewArgument = *const native_view_client::ViewObjectResult;
                if payload.len() != size_of::<ViewArgument>() {
                    return Err(invariant("invalid LatinIME setInputView arguments"));
                }
                let view = ptr::read_unaligned(payload.as_ptr().cast::<ViewArgument>());
                let view = view.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                instance.service.set_input_view(native_view_client::ScopedViewResult::borrowed(view))?;
            }
            native_service_context_client::SERVICE_ON_COMPUTE_INSETS => {
                use native_input_method_service_client::insets_abi::{Insets, InsetsReference};
                if payload.len() != size_of::<InsetsReference>() {
                    return Err(invariant("invalid LatinIME onComputeInsets callback arguments"));
                }
                // AT borrows this SAME public capability, not a private Insets
                // layout or Parcel. Bytes may be unaligned and carry no owned
                // retain: never drop this borrowed copy as an owning Reference.
                let borrowed = std::mem::ManuallyDrop::new(ptr::read_unaligned(
                    payload.as_ptr().cast::<InsetsReference>()));
                let insets = Insets::from_borrowed(&borrowed);
                instance.service.on_compute_insets(&insets)?;
            }
            native_input_method_service_client::ON_KEY_BEFORE_SUPER => {
                use native_input_method_service_client::KeyArguments;
                if payload.len() != size_of::<KeyArguments>() {
                    return Err(invariant("invalid LatinIME onKeyDown/onKeyUp arguments"));
                }
                let arguments = ptr::read_unaligned(payload.as_ptr().cast::<KeyArguments>());
                instance.service.on_key_before_super(arguments)?;
            }
            native_input_method_service_client::ON_START_INPUT
            | native_input_method_service_client::ON_START_INPUT_VIEW
            | native_input_method_service_client::ON_START_CANDIDATES_VIEW => {
                use native_input_method_service_client::StartInputArguments;
                if payload.len() != size_of::<StartInputArguments>() {
                    return Err(invariant("invalid LatinIME start-input callback arguments"));
                }
                let arguments = ptr::read_unaligned(payload.as_ptr().cast::<StartInputArguments>());
                // Copy the packed pointer value before dereferencing it; never
                // borrow an unaligned field or reconstruct the EditorInfo owner.
                let editor = arguments.editor;
                let info = editor.as_ref().cloned();
                match request.operation {
                    native_input_method_service_client::ON_START_INPUT =>
                        instance.service.on_start_input(info, arguments.restarting)?,
                    native_input_method_service_client::ON_START_INPUT_VIEW =>
                        instance.service.on_start_input_view(info, arguments.restarting)?,
                    _ => {} // Actual inherited IMS onStartCandidatesView is empty.
                }
            }
            11 => {
                require_empty(payload)?;
                let text = instance.service.object_text();
                let mut bytes = Vec::with_capacity(4 + text.len() * 2);
                bytes.extend_from_slice(&(text.len() as u32).to_le_bytes());
                for unit in text { bytes.extend_from_slice(&unit.to_le_bytes()); }
                write_payload(response, &bytes)?;
            }
            12 => {
                require_empty(payload)?;
                write_payload(response, &instance.service.identity_hash_code().to_le_bytes())?;
            }
            native_service_context_client::SERVICE_CONSTRUCTOR_FIELDS => {
                if payload.len() != size_of::<native_service_context_client::ServiceConstructorRequest>() {
                    return Err(invariant("invalid LatinIME constructor receipt"));
                }
                let query = &*payload.as_ptr().cast::<native_service_context_client::ServiceConstructorRequest>();
                let receive = query.receive.ok_or_else(|| invariant("missing LatinIME constructor receiver"))?;
                let application = request.outer_application_reference.as_ref()
                    .ok_or_else(|| invariant("LatinIME constructor lost its published Application"))?;
                let source_binding = request.source_binding.as_ref()
                    .ok_or_else(|| invariant("LatinIME constructor lost its published Application binding"))?;
                if source_binding.reference().as_ptr().is_null() || source_binding.allocation_identity() == 0 {
                    return Err(invariant("LatinIME constructor has an invalid Application binding"));
                }
                instance.service.construct(application, source_binding)?;
                let name: Vec<u16> = CLASS.encode_utf16().collect();
                let simple: Vec<u16> = "LatinIME".encode_utf16().collect();
                let fields = native_service_context_client::ServiceConstructorFields {
                    struct_size: size_of::<native_service_context_client::ServiceConstructorFields>() as u32,
                    reserved: 0,
                    class_name: name.as_ptr(), class_name_size: name.len(),
                    simple_class_name: simple.as_ptr(), simple_class_name_size: simple.len(),
                    abstract_input_method_service: instance.service.base()?.abstract_service(),
                    wallpaper_service: ptr::null(),
                    wallpaper_virtual: ptr::null(),
                    identity_hash_code: instance.service.identity_hash_code(),
                };
                receive(query.output, &fields);
            }
            native_service_context_client::SERVICE_INPUT_METHOD_SESSION_FACTORY_OVERRIDDEN => {
                require_empty(payload)?;
                write_payload(response, &[u8::from(instance.service.session_factory_overridden())])?;
            }
            // Concrete lifecycle bodies are supplied by this same LatinIME owner.
            // Until paired, no base-only onCreate or successful null binding is returned.
            _ => instance.service.dispatch_lifecycle(request.operation, payload, response)?,
        }
        Ok(())
    })();
    match result {
        Ok(()) => { *status = 0; ptr::null_mut() }
        Err(error) => error.into_owned_handle(),
    }
}

extern "C" {
    fn AIBinder_incStrong(binder: *mut c_void);
}
fn require_empty(payload: &[u8]) -> Result<(), CallbackFailure> {
    if payload.is_empty() { Ok(()) } else { Err(invariant("unexpected LatinIME Service payload")) }
}
fn write_payload(response: &mut LifecycleResponse, bytes: &[u8]) -> Result<(), CallbackFailure> {
    if bytes.len() as u64 > response.payload_capacity || (!bytes.is_empty() && response.payload.is_null()) {
        return Err(invariant("LatinIME Service response storage is too small"));
    }
    if !bytes.is_empty() { unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), response.payload, bytes.len()); } }
    response.payload_size = bytes.len() as u64;
    Ok(())
}
unsafe fn payload<'a>(data: *const u8, size: u64) -> Result<&'a [u8], ()> {
    let size = usize::try_from(size).map_err(|_| ())?;
    if size > 1024 * 1024 || (size != 0 && data.is_null()) { return Err(()); }
    if size == 0 { Ok(&[]) } else { Ok(std::slice::from_raw_parts(data, size)) }
}
struct Decoder<'a> { bytes: &'a [u8], offset: usize }
impl<'a> Decoder<'a> {
    fn take(&mut self, length: usize) -> Result<&'a [u8], ()> {
        let end = self.offset.checked_add(length).ok_or(())?;
        let result = self.bytes.get(self.offset..end).ok_or(())?;
        self.offset = end; Ok(result)
    }
    fn u32(&mut self) -> Result<u32, ()> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().map_err(|_| ())?))
    }
    fn bool(&mut self) -> Result<bool, ()> {
        match self.take(1)?[0] { 0 => Ok(false), 1 => Ok(true), _ => Err(()) }
    }
    fn string(&mut self) -> Result<&'a str, ()> {
        let length = self.u32()? as usize;
        let bytes = self.take(length)?;
        if bytes.contains(&0) { return Err(()); }
        std::str::from_utf8(bytes).map_err(|_| ())
    }
    fn optional_string(&mut self) -> Result<Option<&'a str>, ()> {
        if self.bool()? { self.string().map(Some) } else { Ok(None) }
    }
}
fn validate_service_facts(payload: &[u8]) -> Result<(), ()> {
    let mut reader = Decoder { bytes: payload, offset: 0 };
    if reader.u32()? != 2 { return Err(()); }
    let component_package = reader.string()?;
    let class = reader.string()?;
    let package = reader.string()?;
    reader.u32()?; // Real defining UID checked by ActivityThread/PMS, not fabricated here.
    let process = reader.string()?;
    let target_sdk = reader.u32()?;
    reader.u32()?; reader.u32()?;
    let permission = reader.optional_string()?;
    let exported = reader.bool()?;
    reader.bool()?; reader.bool()?;
    if reader.offset != payload.len() || component_package != PACKAGE || package != PACKAGE
        || class != CLASS || process != PACKAGE || target_sdk != 30
        || permission != Some("android.permission.BIND_INPUT_METHOD") || !exported { return Err(()); }
    Ok(())
}
