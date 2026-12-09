// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original StorageManagerService.mount anonymous IVoldMountCallback.Stub.
//! The source label is proven by the reference services.jar's mount constructor and
//! EnclosingMethod/line table (StorageManagerService$7), not inferred from a descriptor.
//! Mature Binder owns synchronous exception serialization and its independent Error path.
#[cfg(target_os = "android")]
use super::*;
use super::super::storage_session_controller::StorageSessionCallFailure;
use binder::{binder_impl::BorrowedParcel, SpIBinder, Status};
use native_binder_constructor_abi::{Bytes, Implementation, Method};
use native_framework::{native_application_abi::Reference, native_handler_runtime::CallbackFailure,
    native_throwable_sdk as throwable};

const DESCRIPTOR: &str = "android.os.IVoldMountCallback";
const CLASS: &str = "com.android.server.StorageManagerService$7";

/// The logical holder contains only immutable resident metadata and the original
/// weak native-peer cache. Its operations do not move the captured Storage state.
struct Logical(Reference);
unsafe impl Send for Logical {}
unsafe impl Sync for Logical {}

/// | Field | Target / relationship / purpose / retirement |
/// |---|---|---|---|
/// | volume | same VolumeInfo / independent queued+callback reference / publish paths before session call / last callback or registry reference |
/// | session_sink | original controller / weak inward edge / mount-session operation / callback retirement |
/// | users | original UserManager facts owner / independent operation source / original profile query / callback retirement |
/// | commands | original Storage Handler / retained reference / original reset message / callback retirement |
/// | bridge | same vold observer / weak / reject replaced-generation callbacks / never extends observer lifetime |
/// | logical | same Framework Binder holder / owned weak-peer cache / this Stub's original dispatch / last source or native peer |
/// | Metadata.source | this complete callback / weak inward edge / acquire whole outward root / metadata retirement |
///
/// A native peer roots this complete source, which in turn holds the weak-peer
/// logical holder. No peer->metadata->strong source cycle is introduced.
/// Raw input FD duplicates not yet admitted by PFD close on decode failure in
/// Native; Java's unowned FileDescriptor could await collection instead. Once
/// admitted, both original finally blocks close the same canonical PFD/FD.
pub(super) struct VolumeMountCallback {
    volume_id: String,
    volume: VolumeReference,
    session_sink: StorageSessionControllerResetSessionSink,
    users: Arc<dyn UserStorageResetFactsSource>,
    commands: TypedHandler<StorageVoldCommand>,
    bridge: Weak<VoldObserverBridge>,
    generation: u64,
    logical: Logical,
}
struct Metadata { source: Weak<VolumeMountCallback> }

impl VolumeMountCallback {
    pub(super) fn new(volume_id: String, volume: VolumeReference,
        session_sink: StorageSessionControllerResetSessionSink,
        users: Arc<dyn UserStorageResetFactsSource>, commands: TypedHandler<StorageVoldCommand>,
        bridge: Weak<VoldObserverBridge>, generation: u64) -> Arc<Self> {
        Arc::new_cyclic(|source| {
            let metadata = Arc::new(Metadata { source: source.clone() });
            let object = unsafe { Reference::from_raw_parts( Arc::into_raw(metadata.clone()).cast(),
                retain_metadata, release_metadata ) };
            let implementation = Implementation {
                context: Box::into_raw(Box::new(metadata)).cast(),
                release: release_implementation, on_transact: transact,
            };
            let methods = [Method { code: 1, name: bytes("onVolumeChecking"),
                trace: bytes("AIDL::java::IVoldMountCallback::onVolumeChecking::server") }];
            let logical = unsafe { native_framework::native_framework_binder::new_attached_logical_resident(
                implementation, &object, root, DESCRIPTOR.as_bytes(), CLASS.as_bytes(), &methods, false) };
            Self { volume_id, volume, session_sink, users, commands, bridge, generation,
                logical: Logical(logical) }
        })
    }
    pub(super) fn as_binder(&self) -> Result<SpIBinder, CallbackFailure> {
        native_framework::native_framework_binder::binder_from_logical(&self.logical.0)
    }
    fn on_checking(&self, descriptor: RawDescriptor, path: Option<Vec<u16>>,
        internal_path: Option<Vec<u16>>) -> Result<bool, CallbackFailure> {
        // Match the old original wp promotion: keep this one observer strong for the
        // entire invocation, but never root it from a stored/remote callback.
        let Some(bridge) = self.bridge.upgrade() else { return Ok(false); };
        if !bridge.is_current_generation(self.generation).unwrap_or(false) { return Ok(false); }
        // VolumeInfo's existing Native fields are UTF-8 path values; real vold's std::string
        // producer supplies valid UTF-8. Null remains null until the original getPath call.
        let path = path.map(|value| String::from_utf16_lossy(&value));
        let internal_path = internal_path.map(|value| String::from_utf16_lossy(&value));
        let facts = {
            let mut facts = lock_unpoisoned(&self.volume.0);
            facts.path = path.clone(); facts.internal_path = internal_path.clone();
            facts.clone()
        };
        // Original new ParcelFileDescriptor(fd) is outside the try/finally below.
        let pfd = descriptor.into_pfd()?;
        let result = (|| -> Result<bool, StorageSessionCallFailure> {
            let volume_type = facts.volume_type.ok_or("VolumeInfo type is unavailable".to_owned())?;
            let mount_user_id = facts.mount_user_id.ok_or("VolumeInfo mount user is unavailable".to_owned())?;
            if self.session_sink.defer_external_volume_mount(mount_user_id, volume_type,
                facts.mount_flags, &self.volume_id, "IVoldMountCallback declined") { return Ok(false); }
            self.session_sink.on_volume_mount(self.users.as_ref(), StorageSessionVolumeMount {
                volume_type, mount_flags: facts.mount_flags, mount_user_id,
                session_id: self.volume_id.clone(), device_fd: pfd.clone(),
                upper_path: path, lower_path: internal_path,
            })?;
            Ok(true)
        })();
        let result = match result {
            Err(StorageSessionCallFailure::ExternalStorage(original)) => (|| {
                log_exception(&format!("Failed to mount volume {}", self.volume_id), &original)?;
                self.schedule_reset()?;
                Ok(false)
            })(),
            Err(StorageSessionCallFailure::Original(original)) => Err(original),
            Err(StorageSessionCallFailure::Native(diagnostic)) => {
                // Preserve the existing Native diagnostic/reset outcome without assigning
                // a Throwable class. Only the separate concrete producer arm is a Java catch.
                log::error!("Failed to mount volume {}: {diagnostic}", self.volume_id);
                self.schedule_reset().map(|_| false)
            }
            Ok(accepted) => Ok(accepted),
        };
        // Original outer finally catches Exception only. Its logging/close failure can
        // replace a pending primary failure, while Error bypasses that catch unchanged.
        if let Err(original) = pfd.close() {
            if !throwable::is_exception(&original) { return Err(original); }
            log_exception("Failed to close FUSE device fd", &original)?;
        }
        result.map(|accepted| accepted && bridge.is_current_generation(self.generation).unwrap_or(false))
    }
    fn schedule_reset(&self) -> Result<(), CallbackFailure> {
        native_framework::native_log_output::info_nullable(
            native_framework::native_log_output::SYSTEM,
            Some(&"StorageManagerService".to_utf16_vec()),
            Some(&format!("Scheduling reset in {}s", FAILED_MOUNT_RESET_DELAY_MILLIS / 1_000).to_utf16_vec()))?;
        self.commands.handler().remove_messages(H_RESET);
        // Original false is ignored, but a real enqueue Throwable is not false.
        match self.commands.send_delayed(StorageVoldCommand::MountFailureReset,
            FAILED_MOUNT_RESET_DELAY_MILLIS,
            MessageOptions { what: H_RESET, ..MessageOptions::default() }) {
            Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(native_framework::native_handler_runtime::HandlerError::CallbackFailed(original)) => Err(original),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
}
fn log_exception(message: &str, original: &CallbackFailure) -> Result<(), CallbackFailure> {
    let readout = throwable::borrowed_readout(original).unwrap_or(
        native_throwable_print_abi::BorrowedException::UNAVAILABLE);
    unsafe { native_framework::native_log_output::write_exception_utf16(
        native_framework::native_log_output::SYSTEM, 6,
        &"StorageManagerService".to_utf16_vec(), &message.to_utf16_vec(), readout) }
        .map(|_| ()).map_err(throwable::callback_failure_from_print_completion)
}

/// Exclusively owns only the untagged raw duplicate returned by Parcel.readRawFD.
/// It never closes the borrowed fd in the incoming Parcel or another PFD's fd.
struct RawDescriptor(Option<native_framework::native_parcel_owner::binder_fd::FileDescriptor>);
impl RawDescriptor {
    fn into_pfd(mut self) -> Result<Arc<native_framework::native_parcel_file_descriptor::ParcelFileDescriptor>, CallbackFailure> {
        self.0.take().ok_or_else(throwable::null_pointer_failure)?.into_parcel_file_descriptor()
    }
}
impl Drop for RawDescriptor {
    fn drop(&mut self) {
        use std::os::fd::{FromRawFd, OwnedFd};
        if let Some(value) = self.0.take() {
            let fd = value.get_int();
            if fd >= 0 {
                value.set_int(-1);
                // Only this just-read CLOEXEC duplicate, still with ownerId zero, is owned here.
                drop(unsafe { OwnedFd::from_raw_fd(fd) });
            }
        }
    }
}
fn bytes(text: &'static str) -> Bytes { Bytes { data: text.as_ptr(), length: text.len() } }
fn metadata_source(metadata: &Metadata) -> Result<Arc<VolumeMountCallback>, CallbackFailure> {
    metadata.source.upgrade().ok_or_else(|| CallbackFailure::new(
        std::io::Error::new(std::io::ErrorKind::BrokenPipe, "Storage mount callback source retired")))
}
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn retain_metadata(data: *const c_void) { Arc::increment_strong_count(data.cast::<Metadata>()); }
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn release_metadata(data: *const c_void) { drop(Arc::from_raw(data.cast::<Metadata>())); }
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn release_implementation(data: *mut c_void) { drop(Box::from_raw(data.cast::<Arc<Metadata>>())); }
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn retain_source(data: *const c_void) { Arc::increment_strong_count(data.cast::<VolumeMountCallback>()); }
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn release_source(data: *const c_void) { drop(Arc::from_raw(data.cast::<VolumeMountCallback>())); }
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn root(data: *const c_void, output: *mut Reference) -> *mut c_void {
    match metadata_source(&*data.cast::<Metadata>()) {
        Ok(source) => { output.write(unsafe { Reference::from_raw_parts( Arc::into_raw(source).cast(),
            retain_source, release_source ) }); ptr::null_mut() }
        Err(original) => original.into_owned_handle(),
    }
}
// API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
unsafe extern "C" fn transact(data: *mut c_void, code: u32, input: *const c_void,
    reply: *mut c_void, status: *mut i32) -> *mut c_void {
    if code != 1 { status.write(binder::StatusCode::UNKNOWN_TRANSACTION as i32); return ptr::null_mut(); }
    let result = (|| {
        let source = metadata_source(&**data.cast::<Arc<Metadata>>())?;
        let mut input = BorrowedParcel::from_raw(input.cast_mut().cast())
            .ok_or_else(throwable::null_pointer_failure)?;
        let (descriptor, path, internal_path) = {
            let mut parcel = native_framework::native_parcel_owner::parcel::Parcel::obtain_holder(&mut input)?;
            let descriptor = RawDescriptor(parcel.read_raw_file_descriptor());
            let path = parcel.read_string()?;
            let internal_path = parcel.read_string()?;
            (descriptor, path, internal_path)
        };
        native_framework::native_parcel_owner::enforce_no_data_avail(&input)?;
        let accepted = source.on_checking(descriptor, path, internal_path)?;
        let mut reply = BorrowedParcel::from_raw(reply.cast())
            .ok_or_else(throwable::null_pointer_failure)?;
        native_framework::native_binder_death::proxy::write_no_exception(&mut reply)
            .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)?;
        reply.write(&accepted).map_err(|error| native_framework::native_binder_failure_sdk::status_to_callback_failure(Status::from(error)))?;
        Ok::<(), CallbackFailure>(())
    })();
    status.write(0);
    result.err().map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}
