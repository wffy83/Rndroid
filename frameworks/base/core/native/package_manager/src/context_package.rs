// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ApplicationPackageManager's actual cached fields, independent of Context/View.
#![deny(missing_docs)]
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_package_client::NativePackageClient;
use std::sync::{Arc, Mutex};
use std::sync::atomic::AtomicBool;
use native_handler_runtime::CallbackFailure;
use crate::native_package_manager_property::Property;
use native_package_manager_reference::PackageManagerReference;

/// Original cached ApplicationPackageManager.hasSystemFeature. The defining
/// owner alone reads its fields; the original API caller retains responsibility
/// for the RemoteException-only rethrow at the Android API boundary.
pub fn has_system_feature_from_reference(reference:&PackageManagerReference,
    name:Option<&str>,version:i32)->binder::Result<bool>{
    let fields=reference.original_fields().downcast_ref::<PackageFields>()
        .expect("original ApplicationPackageManager cached fields");
    fields.client.has_system_feature(name,version)
}

fn rethrow_as_runtime_exception(failure: CallbackFailure) -> CallbackFailure {
    if !native_binder_death::is_remote_callback_failure(&failure) {
        return failure;
    }
    let Some(cause) = native_throwable_sdk::retained_cause(&failure) else { return failure; };
    // Original RemoteException.rethrowAsRuntimeException, not the distinct
    // rethrowFromSystemServer/DeadSystem replacement used by other APM methods.
    native_throwable_sdk::runtime_exception_cause(cause)
}

extern "C" {
    fn native_package_manager_name_not_found_exception_sdk_new_message(message: *const u16,
        length: usize) -> native_throwable_sdk::ConstructorResult;
}

/// Original public getProperty(name, package) on this Context's cached APM.
/// The application-only class argument is null; a null returned Property throws
/// the original checked NameNotFoundException, not a false Boolean projection.
pub fn get_application_property_from_reference(reference: &PackageManagerReference,
    property_name: Option<&[u16]>, package_name: Option<&[u16]>, user: i32)
    -> Result<Arc<Property>, CallbackFailure> {
    // APM's public overload checks packageName before propertyName.
    let package_name = package_name.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let property_name = property_name.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let fields = reference.original_fields().downcast_ref::<PackageFields>()
        .expect("original ApplicationPackageManager cached fields");
    let binder = fields.client.retained_binder();
    let result = if let Some(local) = native_framework_binder_client::LocalInterface::query(&binder,
        native_package_uid_abi::DESCRIPTOR) {
        let result = unsafe {
            let table = local.table::<native_package_uid_abi::LocalPackage>();
            (table.get_application_property)(local.context(), Some(property_name), Some(package_name), user)
        };
        *result.into_original_result().downcast::<Result<Option<Arc<Property>>, CallbackFailure>>()
            .expect("same-cohort original single Property result")
    } else { (|| {
        let descriptor: Vec<_> = native_package_uid_abi::DESCRIPTOR.to_utf16_vec();
        let transaction = native_binder_death::proxy::transact_with_descriptor_typed(&binder,
            &descriptor, native_package_uid_abi::GET_APPLICATION_PROPERTY, 0, true, |mut data| {
                native_binder_death::proxy::write_string16(&mut data, Some(property_name))?;
                native_binder_death::proxy::write_string16(&mut data, Some(package_name))?;
                native_binder_death::proxy::write_int(&mut data, user)
            }).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        let reply = transaction.parcel.expect("requested original PMS reply");
        crate::native_parcel_owner::read_original_sync_exception(reply.borrowed_ref())
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        if native_binder_death::proxy::read_int(reply.borrowed_ref()) == 0 { return Ok(None); }
        Property::read_from_parcel(reply.borrowed_ref()).map(|value| value.map(Arc::new))
    })() };
    result.map_err(rethrow_as_runtime_exception)?.ok_or_else(|| unsafe {
        // The original no-argument checked exception has the same null-message
        // shared leaf/capture as its nullable-message constructor.
        native_throwable_sdk::constructor_failure(
            native_package_manager_name_not_found_exception_sdk_new_message(std::ptr::null(), 0))
    })
}

/// Original queryApplicationProperty on this cached ApplicationPackageManager.
/// The local branch returns the actual Property objects and the original owned
/// failure; it has no Binder header/identity clear or query-time reconstruction.
pub fn query_application_property_from_reference(reference: &PackageManagerReference,
    name: &[u16]) -> Result<Vec<Arc<Property>>, CallbackFailure> {
    let fields = reference.original_fields().downcast_ref::<PackageFields>()
        .expect("original ApplicationPackageManager cached fields");
    let binder = fields.client.retained_binder();
    if let Some(local) = native_framework_binder_client::LocalInterface::query(&binder,
        native_package_uid_abi::DESCRIPTOR) {
        let result = unsafe {
            let table = local.table::<native_package_uid_abi::LocalPackage>();
            (table.query_application_property)(local.context(), Some(name))
        };
        return (*result.into_original_result()
            .downcast::<Result<Vec<Arc<Property>>, CallbackFailure>>()
            .expect("same-cohort original Property query result"))
            .map_err(rethrow_as_runtime_exception);
    }
    let result = (|| {
        let descriptor: Vec<_> = native_package_uid_abi::DESCRIPTOR.to_utf16_vec();
        let transaction = native_binder_death::proxy::transact_with_descriptor_typed(
            &binder, &descriptor, native_package_uid_abi::QUERY_APPLICATION_PROPERTY, 0, true,
            |mut data| native_binder_death::proxy::write_string16(&mut data, Some(name)))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        // Original IPackageManager proxy ignores the transact boolean. The reply
        // remains owned through readException, Parcelable read and any continuation.
        let reply = transaction.parcel.expect("requested original PMS reply");
        crate::native_parcel_owner::read_original_sync_exception(reply.borrowed_ref())
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        if native_binder_death::proxy::read_int(reply.borrowed_ref()) == 0 {
            return Ok(Vec::new()); // Original null slice -> Collections.emptyList().
        }
        crate::native_package_manager_property::read_list_from_parcel(reply.borrowed_ref())
    })();
    result.map_err(rethrow_as_runtime_exception)
}

/// Same original mPM/mInstaller/mUserUnlocked allocation cached by ContextImpl.
/// Context-specific argument evaluation remains at ContextImpl's original callers.
pub struct PackageFields {
    /// Original retained mPM; not another ActivityThread service cache.
    pub client: NativePackageClient,
    /// Original volatile mInstaller slot.
    pub installer: Mutex<Option<Arc<NativeContextPackageInstaller>>>,
    /// Original permissions-controller name cache.
    pub permissions_controller_package_name: Mutex<Option<String>>,
    /// Original volatile mUserManager, held through its resident typed member lease.
    pub(crate) user_manager: Mutex<Option<Arc<crate::native_context_impl::NativeContextUserManager>>>,
    /// Original volatile mUserUnlocked; only successful process-user queries set it.
    pub user_unlocked: AtomicBool,
    /// Original ApplicationPackageManager volatile mCachedSafeMode, initially -1.
    pub cached_safe_mode: std::sync::atomic::AtomicI32,
}

impl PackageFields {
    /// Original ApplicationPackageManager.isSafeMode. Only a successful Binder
    /// result writes the volatile cache; RemoteException alone is rethrown.
    pub fn is_safe_mode(&self) -> Result<bool, CallbackFailure> {
        use std::sync::atomic::Ordering;
        if self.cached_safe_mode.load(Ordering::SeqCst) < 0 {
            let value = self.client.is_safe_mode().map_err(|error|
                native_binder_death::failure::status_to_callback_failure(
                    if native_binder_death::is_remote_aidl_exception_status(&error) {
                        native_binder_death::remote_exception::rethrow_from_system_server(error)
                    } else { error }))?;
            self.cached_safe_mode.store(i32::from(value), Ordering::SeqCst);
        }
        Ok(self.cached_safe_mode.load(Ordering::SeqCst) != 0)
    }
}

/// PackageInstaller constructed by this same ApplicationPackageManager.
/// Its original Context arguments are retained without a Context backreference.
pub struct NativeContextPackageInstaller {
    /// Same PackageInstaller Binder returned by this cached mPM.
    pub client: crate::native_package_installer_client::NativePackageInstallerClient,
    /// Original installer package argument.
    pub _installer_package_name: String,
    /// Original nullable attribution argument.
    pub _attribution_tag: Option<String>,
    /// Original Context user argument.
    pub _user_id: i32,
    /// This PackageInstaller's own original mDelegates, not LauncherApps' list.
    pub session_delegates: Arc<crate::native_package_installer_client::session_callback_delegate::SessionDelegates>,
}
impl NativeContextPackageInstaller {
    /// Original synchronized unregister. In particular, an LA-only callback
    /// is absent here and therefore causes NO unregisterCallback Binder call.
    pub fn unregister_session_callback(&self, identity: Option<usize>) -> Result<(), CallbackFailure> {
        self.session_delegates.unregister(identity, |delegate| {
            self.client.unregister_callback(&delegate.binder()?)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)
                .map_err(native_binder_death::remote_exception::rethrow_callback_failure_from_system_server)
        })
    }
    /// Original staged-session order and parent filter, with RemoteException-only rethrow.
    pub fn active_staged_sessions(&self)
        -> binder::Result<Vec<crate::native_package_installer_client::NativeInstallSessionInfo>> {
        let sessions = self.client.staged_sessions().map_err(|error|
            if native_binder_death::is_remote_aidl_exception_status(&error) {
                native_binder_death::remote_exception::rethrow_from_system_server(error)
            } else { error })?;
        Ok(sessions.into_iter().filter(|session| session.staged && session.committed
            && !session.sessionApplied && !session.sessionFailed
            && session.parentSessionId == -1).collect())
    }
}
