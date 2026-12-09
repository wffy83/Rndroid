// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Owner-local bridge for the API-34 native `IAppOpsService` wire prefix.
//!
//! The platform BBinder owns this context and exposes the coarse Native AIDL Binder as its typed
//! extension. Both paths call the same `NativeAppOpsServiceInner`; no Binder hop, second service,
//! state copy, thread, or Looper is introduced.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{
    validate_mode_watcher_op, AidlResult, AidlTarget, AppOpsModeWatcherCallback,
    BinderTransactionContext, NativeAppOpsService, NativeAppOpsServiceInner, WatcherKind,
    APP_OPS_SERVICE_NAME,
};
use binder::unstable_api::{new_spibinder, AIBinder};
use binder::{ExceptionCode, SpIBinder, Status, Strong};
use native_appops_service_aidl::aidl::com::android::server::appop::nativeappops::INativeAppOps::INativeAppOps;
use std::ffi::{c_char, c_void, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr;
use std::slice;
use std::sync::Arc;

const ATTRIBUTION_FLAGS_NONE: i32 = 0;
const ATTRIBUTION_CHAIN_ID_NONE: i32 = -1;

#[repr(C)]
pub struct NativeAppOpsLegacyStatus {
    exception_code: i32,
    message: *mut c_char,
}

#[repr(C)]
pub struct NativeAppOpsLegacyIntResult {
    status: NativeAppOpsLegacyStatus,
    value: i32,
}

struct LegacyContext {
    service: NativeAppOpsService,
}

struct LegacyModeWatcherCallback {
    binder: SpIBinder,
}

impl AppOpsModeWatcherCallback for LegacyModeWatcherCallback {
    fn op_changed(&self, op: u32, uid: i32, package_name: Option<&str>) -> binder::Result<()> {
        // The original system_server IAppOpsCallback.Stub is a local Binder. Java
        // `asInterface` invokes it directly on AppOps' Handler thread; sending a oneway
        // transact here would incorrectly dispatch on a Binder pool thread instead.
        if let Some(local) = native_framework::native_framework_binder_client::LocalInterface::query(
            &self.binder, native_framework::native_appops_raw_abi::LEGACY_MODE_DESCRIPTOR)
        {
            unsafe extern "C" fn receive(output: *mut c_void, _: i32,
                status: native_framework::native_appops_raw_abi::StatusRef, _: u8) {
                *output.cast::<Option<binder::Result<()>>>() = Some(status.copy_result());
            }
            let event = native_framework::native_appops_raw_abi::ModeWatchEvent {
                code: op as i32, uid, user_id: 0,
                package: package_name.map_or(std::ptr::null(), str::as_ptr),
                package_len: package_name.map_or(0, str::len),
                has_package: package_name.is_some(),
                op_name: std::ptr::null(), op_name_len: 0,
            };
            let mut result = None;
            unsafe { (local.table::<native_framework::native_appops_raw_abi::ModeCallbackTable>().deliver)(
                local.context(), &event, receive,
                (&mut result as *mut Option<binder::Result<()>>).cast(),
            ); }
            return result.expect("synchronous local IAppOpsCallback delivery");
        }
        let op = op as i32;
        let package_name = package_name.map(|name| name.to_utf16_vec());
        // SAFETY: the callback binder is retained by `self`; the UTF-16 slice remains live for
        // the synchronous libbinder transact and the C++ bridge does not retain either pointer.
        let status = unsafe {
            native_appops_legacy_callback_op_changed(
                self.binder.as_raw(),
                op,
                uid,
                package_name.as_ref().map_or(std::ptr::null(), |name| name.as_ptr()),
                package_name.as_ref().map_or(0, |name| name.len()),
            )
        };
        if status == 0 {
            Ok(())
        } else {
            Err(binder::Status::from_raw_transaction_error(status, 0))
        }
    }
}

impl NativeAppOpsService {
    fn legacy_start_watching_mode(
        &self,
        op: i32,
        package_name: Option<&str>,
        flags: i32,
        callback_binder: SpIBinder,
    ) -> Result<(), Status> {
        let transaction = BinderTransactionContext::capture();
        let caller = self.caller(&transaction);
        validate_mode_watcher_op(op)?;
        let may_watch_package = self
            .inner
            .authority
            .prepare_watching_mode(caller, package_name)
            .map_err(super::authority_status)?;
        let callback: Arc<dyn AppOpsModeWatcherCallback> = Arc::new(LegacyModeWatcherCallback {
            binder: callback_binder.clone(),
        });
        let inner = self.inner.clone();
        let install_inner = inner.clone();
        NativeAppOpsServiceInner::register_watcher(
            &inner,
            WatcherKind::Mode,
            &callback_binder,
            None,
            false,
            move |watcher_id| {
                install_inner
                    .authority
                    .start_watching_mode_after_validation(
                        caller,
                        watcher_id,
                        op,
                        package_name,
                        may_watch_package,
                        flags as u32,
                        callback,
                    )
                    .map(|_| ())
                    .map_err(super::authority_status)
            },
        )?;
        Ok(())
    }

    fn legacy_stop_watching_mode(&self, callback_binder: &SpIBinder) -> Result<(), Status> {
        let _transaction = BinderTransactionContext::capture();
        self.inner
            .stop_registered_watcher(WatcherKind::Mode, callback_binder, |watcher_id| {
                self.inner.authority.stop_watching_mode(watcher_id);
            })
    }
}

pub(super) fn create_publication_binder(
    service: NativeAppOpsService,
    typed_extension: Strong<dyn INativeAppOps>,
) -> Result<SpIBinder, String> {
    let extension = typed_extension.as_binder();
    let context = Box::into_raw(Box::new(LegacyContext { service }));
    // SAFETY: `context` transfers to the returned C++ BBinder and is released by its destructor.
    // `as_raw` is a borrowed extension pointer; C++ immediately promotes it to a platform strong
    // reference before returning one owned AIBinder reference for Rust to consume.
    let binder = unsafe { native_appops_legacy_binder_create(context.cast(), extension.as_raw()) };
    if binder.is_null() {
        // SAFETY: C++ did not accept the context when it returned null.
        unsafe { drop(Box::from_raw(context)) };
        return Err(format!(
            "failed to construct legacy {APP_OPS_SERVICE_NAME} Binder facade"
        ));
    }
    // SAFETY: `native_appops_legacy_binder_create` returns one owned AIBinder strong reference.
    unsafe { new_spibinder(binder) }
        .ok_or_else(|| format!("legacy {APP_OPS_SERVICE_NAME} Binder was unexpectedly null"))
}

fn target(uid: i32, package_name: String, attribution_tag: Option<String>) -> AidlTarget {
    AidlTarget {
        r#uid,
        r#packageName: Some(package_name),
        r#attributionTag: attribution_tag,
    }
}

fn decode_utf16(pointer: *const u16, length: usize, field: &str) -> Result<String, Status> {
    if pointer.is_null() && length != 0 {
        return Err(illegal_argument(format!(
            "legacy AppOps {field} pointer is null"
        )));
    }
    let units = if length == 0 {
        &[]
    } else {
        // SAFETY: the C++ caller provides one live String16 buffer for the complete synchronous
        // FFI call and validates null/nonzero combinations before entering Rust.
        unsafe { slice::from_raw_parts(pointer, length) }
    };
    String::from_utf16(units)
        .map_err(|_| illegal_argument(format!("legacy AppOps {field} is invalid UTF-16")))
}

fn decode_optional_utf16(
    pointer: *const u16,
    length: usize,
    present: bool,
    field: &str,
) -> Result<Option<String>, Status> {
    if present {
        decode_utf16(pointer, length, field).map(Some)
    } else if pointer.is_null() && length == 0 {
        Ok(None)
    } else {
        Err(illegal_argument(format!(
            "legacy AppOps absent {field} carried data"
        )))
    }
}

fn take_binder(pointer: *mut AIBinder, field: &str) -> Result<SpIBinder, Status> {
    if pointer.is_null() {
        return Err(illegal_argument(format!("legacy AppOps {field} is null")));
    }
    // SAFETY: every Binder crossing this ABI is returned by AIBinder_fromPlatformBinder and
    // transfers exactly one owned strong reference to this call.
    unsafe { new_spibinder(pointer) }
        .ok_or_else(|| illegal_state(format!("legacy AppOps {field} conversion failed")))
}

fn with_context<T>(
    context: *mut c_void,
    call: impl FnOnce(&LegacyContext) -> Result<T, Status>,
) -> Result<T, Status> {
    let context = context.cast::<LegacyContext>();
    if context.is_null() {
        return Err(illegal_state("legacy AppOps context is null"));
    }
    catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: the C++ BBinder owns this context for its entire transaction lifetime.
        call(unsafe { &*context })
    }))
    .unwrap_or_else(|_| Err(illegal_state("legacy AppOps authority panicked")))
}

fn status_ok() -> NativeAppOpsLegacyStatus {
    NativeAppOpsLegacyStatus {
        exception_code: 0,
        message: ptr::null_mut(),
    }
}

fn status_error(status: Status) -> NativeAppOpsLegacyStatus {
    let mut exception_code = status.exception_code() as i32;
    if exception_code == ExceptionCode::NONE as i32
        || exception_code == ExceptionCode::TRANSACTION_FAILED as i32
    {
        exception_code = ExceptionCode::ILLEGAL_STATE as i32;
    }
    let description = status.get_description();
    let message = CString::new(description)
        .ok()
        .map(CString::into_raw)
        .unwrap_or(ptr::null_mut());
    NativeAppOpsLegacyStatus {
        exception_code,
        message,
    }
}

fn int_result(result: Result<i32, Status>) -> NativeAppOpsLegacyIntResult {
    match result {
        Ok(value) => NativeAppOpsLegacyIntResult {
            status: status_ok(),
            value,
        },
        Err(status) => NativeAppOpsLegacyIntResult {
            status: status_error(status),
            value: 0,
        },
    }
}

fn void_result(result: Result<(), Status>) -> NativeAppOpsLegacyStatus {
    result.map_or_else(status_error, |()| status_ok())
}

fn illegal_argument(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT, Some(message.into()))
}

fn illegal_state(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message.into()))
}

#[no_mangle]
pub unsafe extern "C" fn native_appops_legacy_context_destroy(context: *mut c_void) {
    if !context.is_null() {
        // SAFETY: the C++ BBinder transfers the unique allocation back exactly once at destroy.
        drop(Box::from_raw(context.cast::<LegacyContext>()));
    }
}

#[no_mangle]
pub unsafe extern "C" fn native_appops_legacy_status_message_destroy(message: *mut c_char) {
    if !message.is_null() {
        // SAFETY: error messages are allocated only with CString::into_raw in `status_error`.
        drop(CString::from_raw(message));
    }
}

#[no_mangle]
pub extern "C" fn native_appops_legacy_check_operation(
    context: *mut c_void,
    code: i32,
    uid: i32,
    package_name: *const u16,
    package_name_length: usize,
) -> NativeAppOpsLegacyIntResult {
    int_result(with_context(context, |context| {
        let package_name = decode_utf16(package_name, package_name_length, "package name")?;
        context
            .service
            .r#checkOperation(code, &target(uid, package_name, None), false)
    }))
}

#[no_mangle]
pub extern "C" fn native_appops_legacy_note_operation(
    context: *mut c_void,
    code: i32,
    uid: i32,
    package_name: *const u16,
    package_name_length: usize,
    attribution_tag: *const u16,
    attribution_tag_length: usize,
    has_attribution_tag: bool,
    should_collect_async_noted_op: bool,
    message: *const u16,
    message_length: usize,
    should_collect_message: bool,
) -> NativeAppOpsLegacyIntResult {
    int_result(with_context(context, |context| {
        let package_name = decode_utf16(package_name, package_name_length, "package name")?;
        let attribution_tag = decode_optional_utf16(
            attribution_tag,
            attribution_tag_length,
            has_attribution_tag,
            "attribution tag",
        )?;
        let message = decode_utf16(message, message_length, "message")?;
        context
            .service
            .r#noteOperation(
                code,
                &target(uid, package_name, attribution_tag),
                should_collect_async_noted_op,
                Some(message.as_str()),
                should_collect_message,
            )
            .map(|result: AidlResult| result.r#mode)
    }))
}

#[no_mangle]
pub extern "C" fn native_appops_legacy_start_operation(
    context: *mut c_void,
    client_token: *mut AIBinder,
    code: i32,
    uid: i32,
    package_name: *const u16,
    package_name_length: usize,
    attribution_tag: *const u16,
    attribution_tag_length: usize,
    has_attribution_tag: bool,
    start_if_mode_default: bool,
    should_collect_async_noted_op: bool,
    message: *const u16,
    message_length: usize,
    has_message: bool,
    should_collect_message: bool,
) -> NativeAppOpsLegacyIntResult {
    let client_token = take_binder(client_token, "client token");
    int_result(client_token.and_then(|client_token| {
        with_context(context, |context| {
            let package_name = decode_utf16(package_name, package_name_length, "package name")?;
            let attribution_tag = decode_optional_utf16(
                attribution_tag,
                attribution_tag_length,
                has_attribution_tag,
                "attribution tag",
            )?;
            let message = decode_optional_utf16(message, message_length, has_message, "message")?;
            context
                .service
                .r#startOperation(
                    &client_token,
                    code,
                    &target(uid, package_name, attribution_tag),
                    start_if_mode_default,
                    should_collect_async_noted_op,
                    message.as_deref(),
                    should_collect_message,
                    ATTRIBUTION_FLAGS_NONE,
                    ATTRIBUTION_CHAIN_ID_NONE,
                )
                .map(|result: AidlResult| result.r#mode)
        })
    }))
}

#[no_mangle]
pub extern "C" fn native_appops_legacy_finish_operation(
    context: *mut c_void,
    client_token: *mut AIBinder,
    code: i32,
    uid: i32,
    package_name: *const u16,
    package_name_length: usize,
    attribution_tag: *const u16,
    attribution_tag_length: usize,
    has_attribution_tag: bool,
) -> NativeAppOpsLegacyStatus {
    let client_token = take_binder(client_token, "client token");
    void_result(client_token.and_then(|client_token| {
        with_context(context, |context| {
            let package_name = decode_utf16(package_name, package_name_length, "package name")?;
            let attribution_tag = decode_optional_utf16(
                attribution_tag,
                attribution_tag_length,
                has_attribution_tag,
                "attribution tag",
            )?;
            context.service.r#finishOperation(
                &client_token,
                code,
                &target(uid, package_name, attribution_tag),
            )
        })
    }))
}

#[no_mangle]
pub extern "C" fn native_appops_legacy_start_watching_mode(
    context: *mut c_void,
    op: i32,
    package_name: *const u16,
    package_name_length: usize,
    has_package_name: bool,
    flags: i32,
    callback: *mut AIBinder,
) -> NativeAppOpsLegacyStatus {
    void_result(with_context(context, |context| {
        // C++ transferred one strong reference for a non-null callback. Take ownership before
        // validating so the error path releases it, while keeping the observable validation
        // order below identical to AppOpsService.
        let callback = if callback.is_null() {
            None
        } else {
            Some(take_binder(callback, "mode callback")?)
        };
        // AppOpsService checks the operation range before its null-callback no-op.
        validate_mode_watcher_op(op)?;
        let Some(callback) = callback else {
            return Ok(());
        };
        let package_name = decode_optional_utf16(
            package_name,
            package_name_length,
            has_package_name,
            "package name",
        )?;
        context
            .service
            .legacy_start_watching_mode(op, package_name.as_deref(), flags, callback)
    }))
}

#[no_mangle]
pub extern "C" fn native_appops_legacy_stop_watching_mode(
    context: *mut c_void,
    callback: *mut AIBinder,
) -> NativeAppOpsLegacyStatus {
    let callback = take_binder(callback, "mode callback");
    void_result(callback.and_then(|callback| {
        with_context(context, |context| {
            context.service.legacy_stop_watching_mode(&callback)
        })
    }))
}

#[no_mangle]
pub extern "C" fn native_appops_legacy_permission_to_op_code(
    context: *mut c_void,
    permission: *const u16,
    permission_length: usize,
) -> NativeAppOpsLegacyIntResult {
    int_result(with_context(context, |context| {
        let permission = decode_utf16(permission, permission_length, "permission")?;
        context.service.r#permissionToOpCode(Some(&permission))
    }))
}

#[no_mangle]
pub extern "C" fn native_appops_legacy_check_audio_operation(
    context: *mut c_void,
    code: i32,
    usage: i32,
    uid: i32,
    package_name: *const u16,
    package_name_length: usize,
) -> NativeAppOpsLegacyIntResult {
    int_result(with_context(context, |context| {
        let package_name = decode_utf16(package_name, package_name_length, "package name")?;
        context
            .service
            .r#checkAudioOperation(code, usage, &target(uid, package_name, None))
    }))
}

#[no_mangle]
pub extern "C" fn native_appops_legacy_should_collect_notes(
    context: *mut c_void,
    op_code: i32,
) -> NativeAppOpsLegacyIntResult {
    int_result(with_context(context, |context| {
        context.service.r#shouldCollectNotes(op_code).map(i32::from)
    }))
}

#[no_mangle]
pub extern "C" fn native_appops_legacy_set_camera_audio_restriction(
    context: *mut c_void,
    mode: i32,
) -> NativeAppOpsLegacyStatus {
    void_result(with_context(context, |context| {
        context.service.r#setCameraAudioRestriction(mode)
    }))
}

extern "C" {
    fn native_appops_legacy_binder_create(
        context: *mut c_void,
        typed_extension: *mut AIBinder,
    ) -> *mut AIBinder;

    fn native_appops_legacy_callback_op_changed(
        callback: *mut AIBinder,
        op: i32,
        uid: i32,
        package_name: *const u16,
        package_name_length: usize,
    ) -> i32;
}
