// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original FontManagerService startup and FontManagerInternal bind-time map.
//! The restored-data path is verified empty; font update transactions and
//! nonempty update restoration remain explicit gaps, never fabricated success.


#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
#[cfg(not(native_services_image))]
extern crate self as native_graphics_fonts_service;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod restored_fonts;
use native_framework as f;
use f::native_context_impl::NativeApplicationContext;
use f::native_handler_runtime::CallbackFailure;
use f::native_shared_memory::{MemoryError, SharedMemory};
use crate::native_system_service::{SystemService, SystemServicePhaseFailure};
use std::{ffi::c_void, os::fd::FromRawFd, sync::{Arc, Mutex, Weak}};
type Result<T> = std::result::Result<T, CallbackFailure>;
const INTERNAL: &str = "com.android.server.graphics.fonts.FontManagerInternal";

struct FontManagerService {
    _context: NativeApplicationContext,
    _safe_mode: bool,
    // Original lock order: updatable directory may acquire serialized map,
    // never the reverse. No map state is moved into AMS or LocalServices.
    directory: Mutex<Option<restored_fonts::UpdatableFontDir>>,
    map: Mutex<Option<Arc<SharedMemory>>>,
}
fn pending(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message))
}
fn log_exception(error: &CallbackFailure, message: &str, priority: i32) -> Result<()> {
    let readout = f::native_throwable_sdk::borrowed_readout(error)
        .ok_or_else(|| pending("FontManager caught exception readout missing"))?;
    unsafe { f::native_log_output::write_exception_utf16(3, priority,
        &"FontManagerService".to_utf16_vec(),
        &message.to_utf16_vec(), readout) }
        .map(|_| ()).map_err(f::native_log_output::LogPrintFailure::into_callback_failure)
}
fn serialize_result(result: std::result::Result<Arc<SharedMemory>, MemoryError>,
    message: &str, priority: i32) -> Result<Option<Arc<SharedMemory>>> {
    match result {
        Ok(memory) => Ok(Some(memory)),
        Err(error) => {
            let errno = error.is_errno();
            let error = error.into_callback_failure();
            if !errno && f::native_throwable_sdk::catch_membership(&error)
                != Some(f::native_throwable_sdk::CatchMembership::IOException) { return Err(error); }
            log_exception(&error, message, priority)?;
            Ok(None)
        }
    }
}
impl FontManagerService {
    fn new(context: NativeApplicationContext, safe_mode: bool) -> Result<Arc<Self>> {
        if safe_mode { restored_fonts::delete_all_files()?; }
        let service = Arc::new(Self { _context: context.clone(), _safe_mode: safe_mode,
            directory: Mutex::new(None), map: Mutex::new(None) });
        let mut directory = service.directory.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut serialized = None;
        if !safe_mode && f::native_verity_utils::is_fsverity_supported()? {
            *directory = Some(restored_fonts::UpdatableFontDir::new(&context)?);
            directory.as_mut().unwrap().load_font_file_map()?;
            let config = directory.as_ref().unwrap().system_font_config()?;
            // Original buildSystemFallback/buildSystemTypefaces temporaries own
            // their mapped fonts. RAII releases them before leaving this block;
            // serialized output retains metadata, not those mmap owners.
            let result = (|| -> std::result::Result<Arc<SharedMemory>, MemoryError> {
                let fallback = f::native_system_fonts::build_system_fallback(&config)?;
                let faces = f::native_system_fonts::build_system_typefaces(&config, &fallback,
                    f::native_graphics_typeface::init_system_default_typefaces)?;
                f::native_graphics_typeface::serialize_font_map(&faces)
            })();
            serialized = serialize_result(result,
                "Failed to serialize updatable font map. Retrying with system image fonts.", 5)?;
        }
        if serialized.is_none() {
            serialized = serialize_result(f::native_graphics_typeface::serialize_system_font_map(),
                "Failed to serialize SystemServer system font map", 6)?;
        }
        let old = std::mem::replace(&mut *service.map.lock().unwrap_or_else(std::sync::PoisonError::into_inner), serialized);
        if let Some(old) = old { old.close()?; }
        drop(directory);
        Ok(service)
    }
}

/// Original Lifecycle constructor runs before SystemServiceManager registration.
pub struct Lifecycle { service: Arc<FontManagerService>, this: Weak<Self> }
impl Lifecycle {
    /// Original declared class name.
    pub const CLASS_NAME: &'static str = "com.android.server.graphics.fonts.FontManagerService$Lifecycle";
    /// Same original Context and WMS-derived safeMode input.
    pub fn new(context: NativeApplicationContext, safe_mode: bool) -> Result<Arc<Self>> {
        let service = FontManagerService::new(context, safe_mode)?;
        Ok(Arc::new_cyclic(|this| Self { service, this: this.clone() }))
    }
    fn start(&self) -> Result<()> {
        let owner = self.this.upgrade().expect("SystemServiceManager retains FontManager Lifecycle");
        if unsafe { f::native_local_services::add_service_owned(INTERNAL, owner,
            (&OPERATIONS as *const Operations).cast()) } != 0 {
            return Err(f::native_throwable_sdk::illegal_state_message(Some(
                &"Overriding service registration".to_utf16_vec())));
        }
        let binder = BnFontManager::new_binder(FontStub { _owner: self.service.clone() },
            binder::BinderFeatures::default()).as_binder();
        f::native_framework_service_manager::add_service_original(&"font".to_utf16_vec(), &binder)
    }
}
impl SystemService for Lifecycle {
    fn name(&self) -> &'static str { Self::CLASS_NAME }
    fn on_start(&self) -> std::result::Result<(), String> { self.start().map_err(|e|e.to_string()) }
    fn on_start_typed(&self) -> std::result::Result<(), SystemServicePhaseFailure> {
        self.start().map_err(SystemServicePhaseFailure::Original)
    }
}
// Original anonymous Internal captures Lifecycle. Same-platform Rust call table,
// using the existing LocalServices record; not a new C ABI or second registry.
struct Operations { get: unsafe fn(*mut c_void) -> Option<Arc<SharedMemory>> }
unsafe fn current(context: *mut c_void) -> Option<Arc<SharedMemory>> {
    (&*context.cast::<Lifecycle>()).service.map.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
}
static OPERATIONS: Operations = Operations { get: current };
/// AMS's real nullable LocalServices read, followed by the original FD parcel
/// transfer. The copied descriptor is owned only by that transaction value.
pub fn font_map_for_bind() -> Result<Option<binder::ParcelFileDescriptor>> {
    let Some(local) = f::native_local_services::LocalService::get(INTERNAL) else { return Ok(None); };
    let Some(map) = (unsafe { (local.table::<Operations>().get)(local.context()) }) else { return Ok(None); };
    let fd = unsafe { native_core_libart::native_block_guard_os::fcntl_int_descriptor(
        map.file_descriptor(), libc::F_DUPFD_CLOEXEC, 0) }
        .map_err(|error| MemoryError::Map(error).into_callback_failure())?;
    Ok(Some(binder::ParcelFileDescriptor::new(unsafe { std::fs::File::from_raw_fd(fd) })))
}

use binder::{binder_impl::{Binder, BorrowedParcel, TransactionCode}, declare_binder_interface, Interface};
const DESCRIPTOR: &str = "com.android.internal.graphics.fonts.IFontManager";
/// Original Binder identity; update/query transactions remain outside this startup batch.
pub trait IFontManager: Interface {}
declare_binder_interface! { IFontManager[DESCRIPTOR]{native:BnFontManager(on_transact),proxy:BpFontManager{},
    stability:binder::binder_impl::Stability::default(),} }
struct FontStub { _owner: Arc<FontManagerService> }
impl Interface for FontStub {}
impl IFontManager for FontStub {}
impl IFontManager for Binder<BnFontManager> {}
impl IFontManager for BpFontManager {}
fn on_transact(_: &dyn IFontManager, _: TransactionCode, _: &BorrowedParcel<'_>,
    _: &mut BorrowedParcel<'_>) -> std::result::Result<(), binder::StatusCode> {
    // No current boot caller invokes update/query Binder transactions. Keep
    // them explicitly unimplemented, not successful no-op font management.
    Err(binder::StatusCode::UNKNOWN_TRANSACTION)
}
