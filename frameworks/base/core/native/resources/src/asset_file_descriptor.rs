// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ResourcesImpl.openRawResourceFd's exact getValue/catch and the original
//! AssetManager -> FileDescriptor -> nonwrapped PFD -> AssetFileDescriptor.
#[cfg(native_framework_libcore)]
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
use native_framework_resources::{PackageResourcesError, ResourceAssets};
use native_handler_runtime::CallbackFailure;
use native_resources_read_abi::{AssetFileDescriptorReference, ReadFailure};
use native_throwable_print_abi::{caused, leaf, LocalExceptionReadout};
use std::{ffi::{c_char, c_void, CString}, sync::Arc};

extern "C" {
    fn native_resource_manager_open_non_asset_fd(manager: *const c_void,
        cookie: i32, path: *const c_char, descriptor: *mut i32,
        offset: *mut i64, length: *mut i64) -> i32;
    fn native_stack_trace_capture() -> *mut c_void;
}

// The raw-asset producer always has a declared nonnegative Asset::getLength().
// No public UNKNOWN_LENGTH constructor/stat-size branch is substituted here.
struct AssetFileDescriptor {
    descriptor: Arc<crate::native_parcel_file_descriptor::ParcelFileDescriptor>,
    start_offset: i64,
    declared_length: i64,
}
impl AssetFileDescriptor {
    fn from_asset(descriptor: Arc<crate::native_parcel_file_descriptor::ParcelFileDescriptor>,
        start_offset: i64, declared_length: i64) -> Result<Arc<Self>, CallbackFailure> {
        if declared_length < 0 && start_offset != 0 {
            return Err(native_throwable_sdk::illegal_argument_message(Some(&
                "startOffset must be 0 when using UNKNOWN_LENGTH".to_utf16_vec())));
        }
        // Asset::openFileDescriptor's actual length is nonnegative. If a future
        // provider issues UNKNOWN_LENGTH it must pair original PFD.getStatSize;
        // it cannot enter this constructor and receive a fixed length.
        if declared_length < 0 {
            return Err(native_failure("raw AssetFileDescriptor has no declared asset length"));
        }
        Ok(Arc::new(Self { descriptor, start_offset, declared_length }))
    }
    fn reference(self: &Arc<Self>) -> AssetFileDescriptorReference {
        // API: M:android.content.res.Resources#openRawResourceFd(int)
        unsafe extern "C" fn retain(raw: *const c_void) {
            Arc::increment_strong_count(raw.cast::<AssetFileDescriptor>());
        }
        // API: M:android.content.res.Resources#openRawResourceFd(int)
        unsafe extern "C" fn release(raw: *const c_void) {
            drop(Arc::from_raw(raw.cast::<AssetFileDescriptor>()));
        }
        unsafe {
            let reference = native_application_abi::Reference::from_raw_parts(
                Arc::into_raw(self.clone()).cast(), retain, release);
            AssetFileDescriptorReference::from_owner_parts(reference, start_offset, length, close)
        }
    }
}
// API: M:android.content.res.AssetFileDescriptor#getStartOffset()
unsafe extern "C" fn start_offset(raw: *const c_void) -> i64 {
    (*raw.cast::<AssetFileDescriptor>()).start_offset
}
// API: M:android.content.res.AssetFileDescriptor#getLength()
unsafe extern "C" fn length(raw: *const c_void) -> i64 {
    (*raw.cast::<AssetFileDescriptor>()).declared_length
}
// API: M:android.content.res.AssetFileDescriptor#close()
unsafe extern "C" fn close(raw: *const c_void) -> *mut c_void {
    (*raw.cast::<AssetFileDescriptor>()).descriptor.close()
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

fn native_failure(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
}
pub(crate) fn resource_failure(error: PackageResourcesError) -> CallbackFailure {
    if let PackageResourcesError::Original { failure, .. } = error { return failure; }
    let mut result = None;
    unsafe {
        super::package_resources::read_failure(error, &ReadFailure::receiver(&mut result));
    }
    result.expect("same Resources producer reported its failure").into_callback_failure()
}
pub(crate) fn package_failure(failure: CallbackFailure) -> PackageResourcesError {
    let is_exception = native_throwable_sdk::borrowed_readout(&failure)
        .map_or(false, |readout| !readout.operations.java_error && !readout.operations.thread_death);
    PackageResourcesError::Original { failure, not_found: false, is_exception }
}
pub(crate) fn file_not_found(message: &str) -> CallbackFailure {
    // These are the two reached native AssetManager FileNotFoundException
    // constructors, not an inference from errno, Native text or transport code.
    static READOUT: LocalExceptionReadout = LocalExceptionReadout { print_no_args: None,
        describe: Some(leaf::native_throwable_leaf_describe_utf8),
        print_stack: Some(leaf::native_throwable_leaf_print),
        leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None,
        get_cause: None, java_error: false, thread_death: false,
        runtime_exception: false, unknown_host: false, dead_system: false,
    };
    let object = unsafe { leaf::native_throwable_leaf_create(
        native_throwable_text_abi::Description::utf8("java.io.FileNotFoundException", Some(message))
            .with_catch_membership(native_throwable_text_abi::CatchMembership::IOException),
        native_stack_trace_capture()) };
    native_binder_failure_sdk::status_to_callback_failure(
        binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(unsafe {
            binder::LocalException::from_owned(object, (&READOUT as *const LocalExceptionReadout).cast(),
                leaf::native_throwable_leaf_retain, leaf::native_throwable_leaf_release)
        }))
}
fn not_found_with_cause(path: Option<&str>, id: u32,
    original: CallbackFailure) -> CallbackFailure {
    let Some(readout) = native_throwable_sdk::borrowed_readout(&original) else { return original; };
    if readout.operations.java_error || readout.operations.thread_death { return original; }
    // Original catch computes tempValue.string.toString again. A null String
    // throws here instead of constructing a NotFoundException with the NPE cause.
    let Some(path) = path else { return native_throwable_sdk::null_pointer_failure(); };
    let Some(cause) = native_throwable_sdk::retained_cause(&original) else { return original; };
    let message = format!("File {path} from resource ID #0x{id:x}");
    static READOUT: LocalExceptionReadout = LocalExceptionReadout { print_no_args: None,
        describe: Some(caused::native_throwable_caused_describe_utf8),
        print_stack: Some(caused::native_throwable_caused_print),
        leaf_view: None, root_view: Some(caused::native_throwable_caused_root_view),
        get_cause: Some(caused::native_throwable_caused_get_cause),
        java_error: false, thread_death: false, runtime_exception: true,
        unknown_host: false, dead_system: false,
    };
    let object = unsafe { caused::native_throwable_caused_create(
        native_throwable_text_abi::Description::utf8("android.content.res.Resources$NotFoundException", Some(&message))
            .with_catch_membership(native_throwable_text_abi::CatchMembership::ResourcesNotFound),
        native_stack_trace_capture(), cause) };
    native_binder_failure_sdk::status_to_callback_failure(
        binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(unsafe {
            binder::LocalException::from_owned(object, (&READOUT as *const LocalExceptionReadout).cast(),
                caused::native_throwable_caused_retain, caused::native_throwable_caused_release)
        }))
}
fn open(assets: &ResourceAssets, id: u32) -> Result<Arc<AssetFileDescriptor>, CallbackFailure> {
    // Original getValue(id, value, true) is outside the catch below.
    let value = assets.resolve_resource(id, 0, true).map_err(resource_failure)?;
    let path = value.string_value();
    let result = (|| {
        let path = path.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let native_path = CString::new(path).map_err(|_| native_failure("resource asset path contains NUL"))?;
        let cookie = value.with_native_value(|raw| unsafe { (*raw).cookie }).map_err(resource_failure)?;
        // Java's AssetManager monitor surrounds native open, PFD construction
        // AND AssetFileDescriptor construction. The JNI native manager borrow
        // remains only through this synchronous closure; no fd points to it.
        unsafe { assets.with_asset_manager_monitor(|manager| {
            let mut descriptor = -1; let mut offset = 0; let mut length = 0;
            let code = native_resource_manager_open_non_asset_fd(manager, cookie,
                native_path.as_ptr(), &mut descriptor, &mut offset, &mut length);
            match code {
                1 => return Err(package_failure(file_not_found(path))),
                2 => return Err(package_failure(file_not_found(
                    "This file can not be opened as a file descriptor; it is probably compressed"))),
                0 => {},
                _ => return Err(PackageResourcesError::Bridge("invalid native asset fd boundary".to_owned())),
            }
            // The PFD constructor takes close responsibility for the successful native open.
            let descriptor = crate::native_parcel_file_descriptor::ParcelFileDescriptor::
                adopt_raw_fd(descriptor).map_err(package_failure)?;
            AssetFileDescriptor::from_asset(descriptor, offset, length).map_err(package_failure)
        }) }.map_err(resource_failure)
    })();
    result.map_err(|original| not_found_with_cause(path, id, original))
}

/// # Safety
/// `handle` borrows this resident Resources owner (null denotes mSystem), and
/// `output` is writable uninitialized storage retained through this call.
// API: M:android.content.res.Resources#openRawResourceFd(int)
#[no_mangle]
pub unsafe extern "C" fn native_resources_open_raw_resource_fd(handle: *const c_void,
    id: u32, output: *mut AssetFileDescriptorReference) -> *mut c_void {
    (|| {
        // Resolve the current ResourcesImpl once, then preserve that source
        // for getValue and opening this asset rather than querying Resources twice.
        let assets = super::package_resources::source(handle)?;
        output.write(open(&assets, id)?.reference());
        Ok::<(), CallbackFailure>(())
    })().err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
