// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original PackageManagerInternalImpl / PackageManagerInternalBase local queries.
//! The constructor registers this before settings recovery/scan, like PMS. The resource query
//! only uses Context; UID queries use the same live Computer authority as the Package owner.
#[cfg(target_os = "android")]
use native_framework::native_package_manager_internal_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_framework::native_intent::Utf16ComponentName;
use native_package_manager_internal_client::{
    AttributionString, AttributionView, AttributionsResult,
};
use native_package_manager_internal_client::{
    ComponentResult, PackageManagerInternalTable, StatusRef, UidResult,
};
use native_package_manager_internal_client::{
    PackageForUidResult, PackageNameView, PackageNamesResult,
};
use native_package_manager_internal_client::{PackagePermissionsResult, PackagePermissionsView};
use native_package_manager_internal_client::{InstalledPackageDone, InstalledPackageVisit};
use native_package_manager_internal_client::ResolvedActivity;
use native_framework::native_resources_read_abi::ReadFailure;
use native_framework::native_system_resources_client::{ResourceReadError, Resources};
use std::{
    ffi::c_void,
    sync::{Arc, RwLock},
};

/// The same PMS Context.getResources, evaluated on every original call, not a boot snapshot.
pub type ContextResources = Arc<dyn Fn() -> Result<Option<Resources>, ResourceReadError> + Send + Sync>;
use super::resource_ids as ids;
/// The original PMS local-service object, published before User/Permission/Settings construction.
/// Its Computer field is installed on this same instance; no alternate Package state is created.
pub struct PackageManagerInternalImpl {
    context_resources: ContextResources,
    // Retains the actual PMS Computer authority as its constructor installs it. This is not
    // a second snapshot, a readiness wait, or a prerequisite for the Context-only query.
    computer: RwLock<Option<super::PackageSnapshotAuthority>>,
    // Java's non-static PackageManagerInternalImpl reads its outer PMS final field. Retain the
    // same constructor-selected name when the live PMS Computer is installed, not a per-call
    // snapshot lookup or a caller-provided substitute.
    required_sdk_sandbox_package: RwLock<Option<String>>,
    metadata: RwLock<Option<super::package_binder::MetadataSources>>,
    callbacks: RwLock<Option<Arc<super::PackageSystemDataLoaderRemovalPackageCallbacksEndpoint>>>,
}
impl PackageManagerInternalImpl {
    pub(crate) fn install_callbacks(
        &self,
        callbacks: Arc<super::PackageSystemDataLoaderRemovalPackageCallbacksEndpoint>,
    ) {
        *self.callbacks.write().expect("PMS callback field") = Some(callbacks);
    }
    pub(crate) fn install_metadata(&self, metadata: super::package_binder::MetadataSources) {
        *self.metadata.write().expect("PMS metadata source field") = Some(metadata);
    }
    pub(crate) fn install_computer(&self, computer: super::PackageSnapshotAuthority) {
        let sdk_sandbox_package = computer
            .snapshot
            .read()
            .expect("PMS snapshot field")
            .uid_owners
            .sdk_sandbox_package_name()
            .map(str::to_owned);
        *self
            .required_sdk_sandbox_package
            .write()
            .expect("PMS sandbox package field") = sdk_sandbox_package;
        *self.computer.write().expect("PMS Computer field") = Some(computer);
    }
    fn computer_snapshot(&self) -> binder::Result<Arc<super::computer::Computer>> {
        let authority = self.computer.read().expect("PMS Computer field").clone()
            .ok_or_else(|| binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                Some("PackageManagerService Computer is null")))?;
        authority.computer_snapshots.unfiltered(&authority)
            .map_err(|error| super::remote_error(&error))
    }

    fn is_same_app(&self, package: &[u16], flags: i64, calling_uid: i32, user: i32)
        -> binder::Result<bool> {
        let Ok(name) = String::from_utf16(package) else { return Ok(false); };
        if crate::native_package_state::uid_state::is_sdk_sandbox_uid(calling_uid) {
            return Ok(self.required_sdk_sandbox_package.read().expect("PMS sandbox package field")
                .as_deref() == Some(name.as_str()));
        }
        let computer = self.computer_snapshot()?;
        let metadata = self.metadata.read().expect("PMS metadata source field").clone()
            .ok_or_else(|| binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE,
                Some("Package metadata sources missing before publication")))?;
        let uid = super::package_binder::get_package_uid_flags(
            &computer, &metadata, Some(&name), user, flags)?;
        Ok(uid % 100_000 == calling_uid % 100_000)
    }

    fn system_ui_service_component(&self) -> Result<Option<Utf16ComponentName>, ResourceReadError> {
        let resources = (self.context_resources)()?.ok_or_else(|| {
            let original = native_throwable_sdk::null_pointer_failure();
            let message = original.to_string();
            let status = native_binder_failure_sdk::callback_failure_to_status(original);
            ResourceReadError { not_found: false, message,
                original: status.local_exception().cloned() }
        })?;
        let value = resources.string(ids::CONFIG_SYSTEMUISERVICECOMPONENT)?;
        Ok(Utf16ComponentName::unflatten_utf16(
            &value.to_utf16_vec(),
        ))
    }
}

/// Same captured PackageManagerInternalImpl, used for original Rust-only local queries.
#[derive(Clone)]
pub struct PackageManagerLocalServiceLease(native_package_manager_internal_client::PackageManagerInternal);

/// The original producer's catch classification, not a Status/class-name guess in Sync.
pub enum WasPackageEverLaunchedError {
    /// PackageManagerInternalBase throws this when the selected package no longer exists.
    IllegalArgument(native_framework::native_handler_runtime::CallbackFailure),
    /// Other original Package/Computer failures escape SyncManager's IAE-only catch.
    Original(native_framework::native_handler_runtime::CallbackFailure),
}
impl WasPackageEverLaunchedError {
    pub fn is_illegal_argument(&self) -> bool { matches!(self, Self::IllegalArgument(_)) }
    pub fn into_callback_failure(self) -> native_framework::native_handler_runtime::CallbackFailure {
        match self { Self::IllegalArgument(failure) | Self::Original(failure) => failure }
    }
}
impl PackageManagerLocalServiceLease {
    /// Validate the publisher table without a second LocalServices lookup or new C operation.
    pub fn from_internal(internal: &native_package_manager_internal_client::PackageManagerInternal) -> Self {
        assert!(std::ptr::eq(unsafe { internal.original_local_service()
            .table::<PackageManagerInternalTable>() }, &TABLE), "PackageManagerInternal owner changed");
        Self(internal.clone())
    }

    #[cfg(native_services_image)]
    pub(crate) fn filter_app_access(&self, package: &str, caller: i32, user: i32) -> binder::Result<bool> {
        let owner = unsafe { &*self.0.original_local_service().context()
            .cast::<PackageManagerInternalImpl>() };
        filter_app_access_in_computer(owner, package, caller, user)
    }

    #[cfg(native_services_image)]
    pub(crate) fn is_same_app(&self, package: &[u16], flags: i64, uid: i32, user: i32)
        -> binder::Result<bool> {
        let owner = unsafe { &*self.0.original_local_service().context()
            .cast::<PackageManagerInternalImpl>() };
        owner.is_same_app(package, flags, uid, user)
    }

    #[cfg(native_services_image)]
    pub(crate) fn first_package_for_reported_uid(&self, uid: i32, calling_uid: i32)
        -> binder::Result<Option<String>> {
        self.reported_uid_packages(uid, calling_uid).map(|names| names.into_iter().next())
    }

    #[cfg(native_services_image)]
    pub(crate) fn reported_uid_packages(&self, uid: i32, calling_uid: i32)
        -> binder::Result<Vec<String>> {
        let owner = unsafe { &*self.0.original_local_service().context()
            .cast::<PackageManagerInternalImpl>() };
        let computer = owner.computer_snapshot()?;
        super::package_binder::original_package_names_for_uid(&computer.state, uid, calling_uid)
            .map(|names| names.into_iter().flatten().flatten().collect())
    }

    /// Same captured PMI allocation, resolved only when its real caller performs a read.
    /// The constructor does not sample Computer/metadata or add a readiness prerequisite.
    pub fn launcher_apps_read_adapter(&self)
        -> Result<super::launcher_apps_consumer::NativeLauncherAppsPackageAdapter,
            native_framework::native_handler_runtime::CallbackFailure> {
        let owner = unsafe { &*self.0.original_local_service().context()
            .cast::<PackageManagerInternalImpl>() };
        let authority = owner.computer.read().expect("PMS Computer field").clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let metadata = owner.metadata.read().expect("PMS metadata field").clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(super::launcher_apps_consumer::NativeLauncherAppsPackageAdapter::from_captured(
            authority, metadata))
    }

    /// Same captured PackageManagerInternalImpl and a fresh unfiltered Computer at call time.
    /// No stopped-state heuristic, per-Sync Package mirror, or second LocalServices lookup.
    #[cfg(target_os = "android")]
    pub fn was_package_ever_launched(&self, package: &str, user: i32)
        -> Result<bool, WasPackageEverLaunchedError> {
        use native_binder_failure_sdk::status_to_callback_failure;
        use WasPackageEverLaunchedError as E;
        let owner = unsafe { &*self.0.original_local_service().context()
            .cast::<PackageManagerInternalImpl>() };
        let authority = owner.computer.read().expect("PMS Computer field").clone()
            .ok_or_else(|| E::Original(native_throwable_sdk::null_pointer_failure()))?;
        let computer = authority.computer_snapshots.unfiltered(&authority)
            .map_err(|error| E::Original(status_to_callback_failure(super::remote_error(&error))))?;
        let name = computer.state.resolve_internal_package_name(package, None,
            binder::ThreadState::get_calling_uid() as i32)
            .map_err(|error| E::Original(status_to_callback_failure(super::remote_error(&error))))?;
        if computer.state.settings.package(&name).is_none() {
            let message: Vec<u16> = format!("Unknown package: {package}").to_utf16_vec();
            return Err(E::IllegalArgument(native_throwable_sdk::illegal_argument_message(Some(&message))));
        }
        Ok(!u32::try_from(user).ok().and_then(|user| computer.state.user_states.registry(user))
            .map_or(false, |registry| registry.is_not_launched(&name)))
    }

    /// Original PackageManagerInternalBase.getDistractingPackageRestrictions. It resolves
    /// names on a fresh Computer using the live Binder identity, before reading per-user flags.
    pub fn distracting_package_restrictions(&self, package: &str, user: i32) -> binder::Result<i32> {
        let owner = unsafe { &*self.0.original_local_service().context().cast::<PackageManagerInternalImpl>() };
        let authority = owner.computer.read().expect("PMS Computer field").clone()
            .ok_or_else(|| binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                Some("PackageManagerService Computer is null")))?;
        let computer = authority.computer_snapshots.unfiltered(&authority)
            .map_err(|error| super::remote_error(&error))?;
        let name = computer.state.resolve_internal_package_name(package, None,
            binder::ThreadState::get_calling_uid() as i32)
            .map_err(|error| super::remote_error(&error))?;
        if computer.state.settings.package(&name).is_none() { return Ok(0); }
        Ok(u32::try_from(user).ok().and_then(|user| computer.state.user_states.registry(user))
            .map_or(0, |registry| registry.distraction_flags(&name)))
    }
}
unsafe extern "C" fn package_uid(
    context: *mut c_void,
    package: *const u16,
    count: usize,
    flags: i64,
    user: i32,
    receive: UidResult,
    output: *mut c_void,
) {
    let owner = &*context.cast::<PackageManagerInternalImpl>();
    let computer = owner.computer.read().expect("PMS Computer field").clone();
    let result = match computer {
        Some(computer) => {
            let name = if count == 0 {
                &[]
            } else {
                std::slice::from_raw_parts(package, count)
            };
            // Existing Package inventory contains decoded manifest names. An unpaired UTF16
            // surrogate cannot equal one; never replace it with U+FFFD and match another name.
            match String::from_utf16(name) {
                Ok(name) => computer.internal_package_uid(&name, flags, user),
                Err(_) => Ok(-1),
            }
        }
        None => Err(binder::Status::new_exception_str(
            binder::ExceptionCode::NULL_POINTER,
            Some("PackageManagerService Computer is null"),
        )),
    };
    match result {
        Ok(uid) => receive(output, uid, StatusRef::OK),
        Err(error) => receive(output, 0, StatusRef::borrow(&error)),
    }
}
unsafe extern "C" fn is_same_app(
    context: *mut c_void,
    package: *const u16,
    count: usize,
    calling_uid: i32,
    user: i32,
    receive: UidResult,
    output: *mut c_void,
) {
    let owner = &*context.cast::<PackageManagerInternalImpl>();
    if package.is_null() {
        receive(output, 0, StatusRef::OK);
        return;
    }
    let name = if count == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(package, count)
    };
    match owner.is_same_app(name, 0, calling_uid, user) {
        Ok(same) => receive(output, i32::from(same), StatusRef::OK),
        Err(error) => receive(output, 0, StatusRef::borrow(&error)),
    }
}
unsafe extern "C" fn package_for_uid(
    context: *mut c_void,
    uid: i32,
    receive: PackageForUidResult,
    output: *mut c_void,
) {
    let owner = &*context.cast::<PackageManagerInternalImpl>();
    let authority = owner.computer.read().expect("PMS Computer field").clone();
    let result = authority
        .ok_or_else(|| {
            binder::Status::new_exception_str(
                binder::ExceptionCode::NULL_POINTER,
                Some("PackageManagerService Computer is null"),
            )
        })
        .and_then(|authority| {
            let computer = authority
                .computer_snapshots
                .unfiltered(&authority)
                .map_err(|error| super::remote_error(&error))?;
            computer.package_for_uid_internal(uid)
        });
    match result {
        Ok(Some(name)) => {
            let view = PackageNameView {
                data: name.as_ptr(),
                len: name.len(),
            };
            receive(output, &view, StatusRef::OK);
        }
        Ok(None) => receive(output, std::ptr::null(), StatusRef::OK),
        Err(error) => receive(output, std::ptr::null(), StatusRef::borrow(&error)),
    }
}
unsafe extern "C" fn component(
    context: *mut c_void,
    receive: ComponentResult,
    output: *mut c_void,
    failure: *const ReadFailure,
) -> bool {
    match (*context.cast::<PackageManagerInternalImpl>()).system_ui_service_component() {
        Ok(Some(value)) => {
            receive(
                output,
                true,
                value.package_utf16().as_ptr(),
                value.package_utf16().len(),
                value.class_utf16().as_ptr(),
                value.class_utf16().len(),
            );
            true
        }
        Ok(None) => {
            receive(output, false, std::ptr::null(), 0, std::ptr::null(), 0);
            true
        }
        Err(error) => {
            // Keep the original readout/printing operations, not an opaque Runtime wrapper
            // retaining only a cause plus formatted text.
            let failure = &*failure;
            (failure.report)(
                failure.context,
                if error.not_found { 1 } else { 2 },
                error.message.as_ptr(),
                error.message.len(),
                error
                    .original
                    .as_ref()
                    .map_or(std::ptr::null(), |original| original),
            );
            false
        }
    }
}
unsafe extern "C" fn package_attributions(
    context: *mut c_void,
    package: *const u16,
    count: usize,
    receive: AttributionsResult,
    output: *mut c_void,
) {
    let owner = &*context.cast::<PackageManagerInternalImpl>();
    let authority = owner.computer.read().expect("PMS Computer field").clone();
    let result = (|| -> binder::Result<_> {
        let authority = authority.ok_or_else(|| {
            binder::Status::new_exception_str(
                binder::ExceptionCode::NULL_POINTER,
                Some("PackageManagerService Computer is null"),
            )
        })?;
        // PackageManagerInternalBase.snapshot() precedes Computer.getPackage/name resolution.
        let computer = authority
            .computer_snapshots
            .unfiltered(&authority)
            .map_err(|error| super::remote_error(&error))?;
        let name = if count == 0 {
            &[]
        } else {
            std::slice::from_raw_parts(package, count)
        };
        let Ok(name) = String::from_utf16(name) else { return Ok(None); };
        let name = computer
            .state
            .resolve_internal_package_name(
                &name,
                None,
                binder::ThreadState::get_calling_uid() as i32,
            )
            .map_err(|error| super::remote_error(&error))?;
        Ok(computer
            .state
            .manifests
            .as_ref()
            .and_then(|manifests| manifests.package(&name))
            .map(|package| package.attributions.clone()))
    })();
    match result {
        Ok(Some(values)) => {
            let string = |value: &str| AttributionString {
                data: value.as_ptr(),
                len: value.len(),
            };
            let inherited: Vec<Vec<AttributionString>> = values
                .iter()
                .map(|value| {
                    value
                        .inherit_from
                        .iter()
                        .map(|tag| {
                            tag.as_deref().map_or(
                                AttributionString {
                                    data: std::ptr::null(),
                                    len: 0,
                                },
                                string,
                            )
                        })
                        .collect()
                })
                .collect();
            let views: Vec<_> = values
                .iter()
                .zip(&inherited)
                .map(|(value, inherited)| AttributionView {
                    tag: string(&value.tag),
                    label: value.label,
                    inherited: inherited.as_ptr(),
                    inherited_len: inherited.len(),
                })
                .collect();
            receive(output, true, views.as_ptr(), views.len(), StatusRef::OK);
        }
        Ok(None) => receive(output, false, std::ptr::null(), 0, StatusRef::OK),
        Err(error) => receive(
            output,
            false,
            std::ptr::null(),
            0,
            StatusRef::borrow(&error),
        ),
    }
}
unsafe extern "C" fn release(context: *mut c_void) {
    drop(Arc::from_raw(context.cast::<PackageManagerInternalImpl>()));
}
unsafe extern "C" fn package_names(
    context: *mut c_void,
    receive: PackageNamesResult,
    output: *mut c_void,
) {
    let owner = &*context.cast::<PackageManagerInternalImpl>();
    let computer = owner.computer.read().expect("PMS Computer field").clone();
    let result = computer
        .ok_or_else(|| {
            binder::Status::new_exception_str(
                binder::ExceptionCode::NULL_POINTER,
                Some("PackageManagerService Computer is null"),
            )
        })
        .and_then(|computer| {
            computer
                .package_list_names()
                .map_err(|error| super::remote_error(&error))
        });
    match result {
        Ok(list) => {
            let names: Vec<_> = list
                .iter()
                .map(|name| PackageNameView {
                    data: name.as_ptr(),
                    len: name.len(),
                })
                .collect();
            receive(output, names.as_ptr(), names.len(), StatusRef::OK);
        }
        Err(error) => receive(output, std::ptr::null(), 0, StatusRef::borrow(&error)),
    }
}
unsafe extern "C" fn package_permissions(
    context: *mut c_void,
    package: *const u8,
    count: usize,
    filter_uid: i32,
    user: i32,
    receive: PackagePermissionsResult,
    output: *mut c_void,
) {
    let owner = &*context.cast::<PackageManagerInternalImpl>();
    let computer = owner.computer.read().expect("PMS Computer field").clone();
    let metadata = owner
        .metadata
        .read()
        .expect("PMS metadata source field")
        .clone();
    let result = (|| -> binder::Result<_> {
        let computer = computer.ok_or_else(|| {
            binder::Status::new_exception_str(
                binder::ExceptionCode::NULL_POINTER,
                Some("PackageManagerService Computer is null"),
            )
        })?;
        let metadata = metadata.ok_or_else(|| {
            binder::Status::new_exception_str(
                binder::ExceptionCode::NULL_POINTER,
                Some("PackageManagerService metadata is null"),
            )
        })?;
        let bytes = if count == 0 {
            &[]
        } else {
            std::slice::from_raw_parts(package, count)
        };
        let name = std::str::from_utf8(bytes).map_err(|_| {
            binder::Status::new_exception_str(
                binder::ExceptionCode::ILLEGAL_ARGUMENT,
                Some("Invalid internal package name encoding"),
            )
        })?;
        super::package_binder::query_declared_permissions(
            &computer,
            &metadata,
            name,
            Some(filter_uid),
            user,
        )
    })();
    match result {
        Ok(Some(info)) => {
            let view = |name: &str| PackageNameView {
                data: name.as_ptr(),
                len: name.len(),
            };
            let requested: Vec<_> = info
                .requested_permissions
                .iter()
                .flatten()
                .map(|name| view(name))
                .collect();
            let value = PackagePermissionsView {
                name: view(&info.package_name),
                requested: requested.as_ptr(),
                count: requested.len(),
                present: info.requested_permissions.is_some(),
            };
            receive(output, &value, StatusRef::OK);
        }
        Ok(None) => receive(output, std::ptr::null(), StatusRef::OK),
        Err(error) => receive(output, std::ptr::null(), StatusRef::borrow(&error)),
    }
}
struct ObserverAdapter(native_package_manager_internal_client::PackageObserver);
// The paired facade accepts only Send + Sync callbacks and transfers one owned allocation.
unsafe impl Send for ObserverAdapter {}
unsafe impl Sync for ObserverAdapter {}
impl Drop for ObserverAdapter {
    fn drop(&mut self) {
        unsafe {
            (self.0.release)(self.0.context);
        }
    }
}
impl ObserverAdapter {
    fn notify(&self, event: u32, name: &str, uid: i32) -> Result<(), String> {
        unsafe extern "C" fn error(output: *mut c_void, bytes: *const u8, length: usize) {
            let bytes = if length == 0 {
                &[]
            } else {
                std::slice::from_raw_parts(bytes, length)
            };
            *output.cast::<Option<String>>() = Some(
                std::str::from_utf8(bytes)
                    .expect("paired Package observer error UTF-8")
                    .to_owned(),
            );
        }
        let mut failure: Option<String> = None;
        let success = unsafe {
            (self.0.notify)(
                self.0.context,
                event,
                name.as_ptr(),
                name.len(),
                uid,
                error,
                (&mut failure as *mut Option<String>).cast(),
            )
        };
        if success {
            Ok(())
        } else {
            Err(failure.expect("paired Package observer failure"))
        }
    }
}
impl super::PackageListObserver for ObserverAdapter {
    fn on_package_added(&self, name: &str, uid: i32) -> Result<(), String> {
        self.notify(0, name, uid)
    }
    fn on_package_changed(&self, name: &str, uid: i32) -> Result<(), String> {
        self.notify(1, name, uid)
    }
    fn on_package_removed(&self, name: &str, uid: i32) -> Result<(), String> {
        self.notify(2, name, uid)
    }
}
unsafe extern "C" fn observe_packages(
    context: *mut c_void,
    observer: native_package_manager_internal_client::PackageObserver,
    receive: unsafe extern "C" fn(*mut c_void, StatusRef),
    output: *mut c_void,
) {
    let observer = Arc::new(ObserverAdapter(observer));
    let owner = &*context.cast::<PackageManagerInternalImpl>();
    let callbacks = owner.callbacks.read().expect("PMS callback field").clone();
    let result = callbacks
        .ok_or_else(|| {
            binder::Status::new_exception_str(
                binder::ExceptionCode::NULL_POINTER,
                Some("PackageObserverHelper is null"),
            )
        })
        .and_then(|callbacks| {
            callbacks
                .get_package_list(Some(observer))
                .map(|_| ())
                .map_err(|error| super::remote_error(&error))
        });
    match result {
        Ok(()) => receive(output, StatusRef::OK),
        Err(error) => receive(output, StatusRef::borrow(&error)),
    }
}
unsafe extern "C" fn set_external_sources_policy(
    context: *mut c_void,
    policy: *const native_package_manager_internal_client::ExternalSourcesPolicy,
    receive: unsafe extern "C" fn(*mut c_void, StatusRef),
    output: *mut c_void,
) {
    if policy.is_null() {
        receive(output, StatusRef::OK);
        return;
    }
    let owner = &*context.cast::<PackageManagerInternalImpl>();
    let computer = owner.computer.read().expect("PMS Computer field").clone();
    let Some(computer) = computer else {
        let error = binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
            Some("PackageManagerService is unavailable"));
        receive(output, StatusRef::borrow(&error)); return;
    };
    let policy = native_package_manager_internal_client::ExternalSourcesPolicyRef::retain(*policy);
    // Original setter is a reference assignment, not mLock or snapshot invalidation. Use a
    // short storage lock only, and release the previous reference outside it for reentrancy.
    let previous = computer
        .external_sources_policy
        .write()
        .expect("PMS policy field")
        .replace(policy);
    drop(previous);
    receive(output, StatusRef::OK);
}
unsafe extern "C" fn package_state(
    context: *mut c_void,
    name: *const u8,
    length: usize,
    user: i32,
    receive: native_package_manager_internal_client::PackageStateResult,
    output: *mut c_void,
) {
    let owner = &*context.cast::<PackageManagerInternalImpl>();
    let authority = owner.computer.read().expect("PMS Computer field").clone();
    let result = (|| -> binder::Result<_> {
        let authority = authority.ok_or_else(|| {
            binder::Status::new_exception_str(
                binder::ExceptionCode::NULL_POINTER,
                Some("PackageManagerService Computer is null"),
            )
        })?;
        let computer = authority
            .computer_snapshots
            .unfiltered(&authority)
            .map_err(|error| super::remote_error(&error))?;
        let name = std::str::from_utf8(std::slice::from_raw_parts(name, length))
            .expect("paired Package UTF-8");
        let name = computer
            .state
            .resolve_internal_package_name(
                name,
                None,
                binder::ThreadState::get_calling_uid() as i32,
            )
            .map_err(|error| super::remote_error(&error))?;
        let Some(setting) = computer.state.settings.package(&name) else { return Ok(None); };
        let tags = computer
            .state
            .manifests
            .as_ref()
            .and_then(|manifests| manifests.package(&name))
            .map(|package| package.attribution_tags.iter().cloned().collect::<Vec<_>>());
        let suspended = computer
            .state
            .user_states
            .state(user as u32, &name)
            .map(|state| state.suspended)
            .unwrap_or(false);
        Ok(Some((
            setting.app_id(),
            setting.is_privileged(),
            suspended,
            tags,
        )))
    })();
    match result {
        Ok(Some((app_id, privileged, suspended, tags))) => {
            let views: Vec<_> = tags
                .iter()
                .flatten()
                .map(|tag| PackageNameView {
                    data: tag.as_ptr(),
                    len: tag.len(),
                })
                .collect();
            let view = native_package_manager_internal_client::PackageStateView {
                app_id,
                privileged,
                suspended,
                has_package: tags.is_some(),
                tags: views.as_ptr(),
                count: views.len(),
            };
            receive(output, &view, StatusRef::OK);
        }
        Ok(None) => receive(output, std::ptr::null(), StatusRef::OK),
        Err(error) => receive(output, std::ptr::null(), StatusRef::borrow(&error)),
    }
}
unsafe extern "C" fn package_target_sdk_version(
    context: *mut c_void,
    name: *const u8,
    length: usize,
    receive: UidResult,
    output: *mut c_void,
) {
    const CUR_DEVELOPMENT: i32 = 10_000;
    let owner = &*context.cast::<PackageManagerInternalImpl>();
    let authority = owner.computer.read().expect("PMS Computer field").clone();
    let result = (|| -> binder::Result<i32> {
        let authority = authority.ok_or_else(|| binder::Status::new_exception_str(
            binder::ExceptionCode::NULL_POINTER, Some("PackageManagerService Computer is null")))?;
        // PackageManagerInternalBase.snapshot() occurs at the call, before resolving an
        // internal package name with the existing Binder caller identity.
        let computer = authority.computer_snapshots.unfiltered(&authority)
            .map_err(|error| super::remote_error(&error))?;
        let name = std::str::from_utf8(if length == 0 { &[] } else {
            std::slice::from_raw_parts(name, length)
        }).expect("paired Package UTF-8");
        let name = computer.state.resolve_internal_package_name(name, None,
            binder::ThreadState::get_calling_uid() as i32)
            .map_err(|error| super::remote_error(&error))?;
        if computer.state.settings.package(&name).is_none() {
            return Ok(CUR_DEVELOPMENT);
        }
        Ok(computer.state.manifests.as_ref()
            .and_then(|manifests| manifests.package(&name))
            .or_else(|| computer.state.active_apex_manifests.as_ref()
                .and_then(|manifests| manifests.package(&name)))
            .map_or(CUR_DEVELOPMENT, |package| package.target_sdk_version))
    })();
    match result {
        Ok(version) => receive(output, version, StatusRef::OK),
        Err(error) => receive(output, 0, StatusRef::borrow(&error)),
    }
}
unsafe extern "C" fn filter_app_access(
    context: *mut c_void,
    name: *const u8,
    length: usize,
    caller: i32,
    user: i32,
    receive: UidResult,
    output: *mut c_void,
) {
    let owner = &*context.cast::<PackageManagerInternalImpl>();
    let name = std::str::from_utf8(std::slice::from_raw_parts(name, length)).expect("paired Package UTF-8");
    let result = filter_app_access_in_computer(owner, name, caller, user);
    match result {
        Ok(value) => receive(output, i32::from(value), StatusRef::OK),
        Err(error) => receive(output, 0, StatusRef::borrow(&error)),
    }
}
fn filter_app_access_in_computer(
    owner: &PackageManagerInternalImpl, name: &str, caller: i32, user: i32,
) -> binder::Result<bool> {
    let authority = owner.computer.read().expect("PMS Computer field").clone();
    let authority = authority.ok_or_else(|| {
        binder::Status::new_exception_str(
            binder::ExceptionCode::NULL_POINTER,
            Some("PackageManagerService Computer is null"),
        )
    })?;
    let computer = authority
        .computer_snapshots
        .unfiltered(&authority)
        .map_err(|error| super::remote_error(&error))?;
    // Computer.filterAppAccess first calls getPackageStateInternal with the incoming
    // Binder identity; visibility itself uses the explicit callingUid argument.
    let name = computer
        .state
        .resolve_internal_package_name(
            name,
            None,
            binder::ThreadState::get_calling_uid() as i32,
        )
        .map_err(|error| super::remote_error(&error))?;
    computer
        .state
        .visibility()?
        .filter_app_access(&name, caller, user as u32, true)
        .map_err(|error| super::remote_error(&error.to_string()))
}
unsafe extern "C" fn is_package_ephemeral(
    context: *mut c_void,
    user: i32,
    name: *const u8,
    length: usize,
    receive: UidResult,
    output: *mut c_void,
) {
    let owner = &*context.cast::<PackageManagerInternalImpl>();
    let authority = owner.computer.read().expect("PMS Computer field").clone();
    let result = (|| -> binder::Result<bool> {
        let authority = authority.ok_or_else(|| {
            binder::Status::new_exception_str(
                binder::ExceptionCode::NULL_POINTER,
                Some("PackageManagerService Computer is null"),
            )
        })?;
        let computer = authority
            .computer_snapshots
            .unfiltered(&authority)
            .map_err(|error| super::remote_error(&error))?;
        let name = std::str::from_utf8(std::slice::from_raw_parts(name, length))
            .expect("paired Package UTF-8");
        let name = computer
            .state
            .resolve_internal_package_name(
                name,
                None,
                binder::ThreadState::get_calling_uid() as i32,
            )
            .map_err(|error| super::remote_error(&error))?;
        Ok(computer.state.settings.package(&name).is_some()
            && computer
                .state
                .user_states
                .state(user as u32, &name)
                .map(|state| state.instant_app)
                .unwrap_or(false))
    })();
    match result {
        Ok(value) => receive(output, i32::from(value), StatusRef::OK),
        Err(error) => receive(output, 0, StatusRef::borrow(&error)),
    }
}
unsafe extern "C" fn installed_applications(
    context: *mut c_void, flags: i64, user_id: i32, calling_uid: i32,
    receive: native_package_manager_internal_client::InstalledApplicationsResult,
    output: *mut c_void,
) {
    use native_package_manager_internal_client::InstalledApplicationView;
    let owner = &*context.cast::<PackageManagerInternalImpl>();
    let result = (|| {
        let authority = owner.computer.read().expect("PMS Computer field").clone()
            .ok_or_else(|| binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                Some("PackageManagerService Computer is null")))?;
        // PackageManagerInternalBase selects snapshot() before invoking the Computer method.
        let computer = authority.computer_snapshots.unfiltered(&authority)
            .map_err(|error| super::remote_error(&error))?;
        let metadata = owner.metadata.read().expect("PMS metadata source field").clone()
            .ok_or_else(|| binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                Some("PackageManagerService metadata is null")))?;
        computer.installed_applications(&metadata, flags, user_id, calling_uid)
    })();
    match result {
        Ok(rows) => {
            let views: Vec<_> = rows.iter().map(|row| InstalledApplicationView {
                uid: row.uid,
                package_name: PackageNameView { data: row.package_name.as_ptr(), len: row.package_name.len() },
            }).collect();
            receive(output, views.as_ptr(), views.len(), StatusRef::OK);
        }
        Err(error) => receive(output, std::ptr::null(), 0, StatusRef::borrow(&error)),
    }
}
unsafe extern "C" fn for_each_installed_package(
    context: *mut c_void,
    user_id: i32,
    visitor_context: *mut c_void,
    visit: InstalledPackageVisit,
    done: InstalledPackageDone,
    output: *mut c_void,
) {
    let owner = &*context.cast::<PackageManagerInternalImpl>();
    let authority = owner.computer.read().expect("PMS Computer field").clone();
    let computer = authority
        .ok_or_else(|| {
            binder::Status::new_exception_str(
                binder::ExceptionCode::NULL_POINTER,
                Some("PackageManagerService Computer is null"),
            )
        })
        .and_then(|authority| {
            authority
                .computer_snapshots
                .unfiltered(&authority)
                .map_err(|error| super::remote_error(&error))
        });
    match computer {
        Ok(computer) => match computer.for_each_installed_package(user_id, |app_id, shared| {
            let failure = visit(visitor_context, app_id, shared);
            if failure.is_null() { Ok(()) } else { Err(failure) }
        }) {
            Ok(()) => done(output, std::ptr::null_mut(), StatusRef::OK),
            Err(failure) => done(output, failure, StatusRef::OK),
        },
        Err(error) => done(output, std::ptr::null_mut(), StatusRef::borrow(&error)),
    }
}
#[allow(clippy::too_many_arguments)] // Original LocalServices query/identity arguments.
unsafe fn resolve_intent_exported(
    context: *mut c_void,
    intent: &native_framework::native_intent::Intent,
    resolved_type: Option<&str>,
    flags: i64,
    private_flags: i64,
    user_id: i32,
    resolve_for_start: bool,
    filter_calling_uid: i32,
    _calling_pid: i32,
) -> binder::Result<Option<ResolvedActivity>> {
    fn illegal(message: &str) -> binder::Status {
        binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE, Some(message))
    }
    let owner = &*context.cast::<PackageManagerInternalImpl>();
    if !resolve_for_start {
        return Err(illegal("Package resolveIntentExported non-start filtering is not paired"));
    }
    let user = u32::try_from(user_id).map_err(|_| binder::Status::new_exception_str(
        binder::ExceptionCode::ILLEGAL_ARGUMENT, Some("negative resolve user")))?;
    // PMI selects its Computer before ResolveIntentHelper's live User/flag prefix.
    // Retain the same immutable generation, with no Package data lock across callbacks.
    let computer = owner.computer.read().map_err(|_| illegal("Package Computer field poisoned"))?
        .clone().ok_or_else(|| illegal("Package Computer is null"))?;
    let snapshot = computer.computer_snapshots.unfiltered(&computer)
        .map_err(|error| illegal(&error))?;
    let sources = owner.metadata.read().map_err(|_| illegal("Package metadata field poisoned"))?
        .clone().ok_or_else(|| illegal("Package metadata source is null"))?;
    let sources = sources.lock().map_err(|_| illegal("Package metadata source poisoned"))?
        .clone().ok_or_else(|| illegal("Package metadata callbacks are missing"))?;
    if !sources.users.exists(user).map_err(|error| illegal(&error))? { return Ok(None); }
    let flags = u32::try_from(flags).map_err(|_| binder::Status::new_exception_str(
        binder::ExceptionCode::ILLEGAL_ARGUMENT, Some("invalid activity resolve flags")))?;
    let mut query = intent.query();
    query.data.mime_type = resolved_type.map(str::to_owned);
    let Some(selected) = computer.resolve_intent_exported_activity(&snapshot, query, flags,
        private_flags, user, filter_calling_uid, sources.user_is_unlocking_or_unlocked.as_ref(),
        sources.device_provisioned.as_ref())?
        else { return Ok(None); };
    let component = selected.component;
    let uid = i32::try_from(component.uid)
        .map_err(|_| illegal("resolved activity UID exceeds Android range"))?;
    // PackageInfoUtils assigns the original WindowLayout; no C view or local snapshot
    // intervenes. Only the later actual Launch Parcel write copies its scalar value.
    Ok(Some(ResolvedActivity {
        application_info: component.application_info.ok_or_else(|| illegal(
            "PMI ActivityInfo lost its original ApplicationInfo allocation"))?.retain(),
        package_name: component.package_name,
        class_name: component.class_name,
        activity_split_name: component.activity_split_name,
        activity_attribution_tags: component.activity_attribution_tags,
        process_name: component.process_name,
        uid, flags: component.component_flags,
        application_flags: component.application_flags,
        application_private_flags: component.application_private_flags,
        application_long_version_code: component.application_long_version_code,
        application_compile_sdk_version: component.application_compile_sdk_version,
        application_compile_sdk_codename: component.application_compile_sdk_codename,
        application_requires_smallest_width_dp: component.application_requires_smallest_width_dp,
        application_primary_cpu_abi: component.application_primary_cpu_abi,
        application_secondary_cpu_abi: component.application_secondary_cpu_abi,
        application_cpu_abi_override: component.application_cpu_abi_override,
        application_code_path: component.application_code_path,
        activity_launch_token: None,
        activity_label_resource_id: component.activity_label_resource_id,
        activity_non_localized_label: component.activity_non_localized_label,
        application_label_resource_id: component.application_label_resource_id,
        application_non_localized_label: component.application_non_localized_label,
        application_icon_resource_id: component.application_icon_resource_id,
        activity_theme_resource_id: component.activity_theme_resource_id,
        application_theme_resource_id: component.application_theme_resource_id,
        target_sdk_version: component.target_sdk_version,
        activity_launch_mode: component.activity_launch_mode,
        activity_soft_input_mode: component.activity_soft_input_mode,
        activity_config_changes: component.activity_config_changes,
        activity_color_mode: component.activity_color_mode,
        activity_ui_options: component.activity_ui_options,
        activity_required_display_category: component.activity_required_display_category,
        activity_document_launch_mode: component.activity_document_launch_mode,
        activity_max_recents: component.activity_max_recents,
        activity_persistable_mode: component.activity_persistable_mode,
        activity_screen_orientation: component.activity_screen_orientation,
        activity_resize_mode: component.activity_resize_mode,
        activity_lock_task_launch_mode: component.activity_lock_task_launch_mode,
        activity_requested_vr_component: component.activity_requested_vr_component,
        activity_task_affinity: component.activity_task_affinity,
        activity_target_activity: component.activity_target_activity,
        activity_rotation_animation: component.activity_rotation_animation,
        activity_private_flags: component.activity_private_flags,
        activity_icon_resource_id: component.activity_icon_resource_id,
        activity_window_layout: component.activity_window_layout,
        activity_parent_activity_name: component.activity_parent_activity_name,
        permission: component.permission,
        exported: component.exported,
        direct_boot_aware: component.direct_boot_aware,
        activity_max_aspect_ratio: f32::from_bits(component.activity_max_aspect_ratio_bits),
        activity_min_aspect_ratio: f32::from_bits(component.activity_min_aspect_ratio_bits),
        activity_supports_size_changes: component.activity_supports_size_changes,
        package_generation: selected.package_generation,
        application_resources: selected.application_resources,
    }))
}
unsafe extern "C" fn is_permissions_review_required(
    context: *mut c_void, name: *const u8, length: usize, user_id: i32,
    receive: UidResult, output: *mut c_void,
) {
    fn illegal(message: &str) -> binder::Status {
        binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE, Some(message))
    }
    let owner = &*context.cast::<PackageManagerInternalImpl>();
    let result = (|| -> binder::Result<bool> {
        let package = std::str::from_utf8(if length == 0 { &[] } else {
            std::slice::from_raw_parts(name, length)
        }).expect("paired Package UTF-8");
        let user = u32::try_from(user_id).map_err(|_| binder::Status::new_exception_str(
            binder::ExceptionCode::ILLEGAL_ARGUMENT,
            Some("negative permissions-review user")))?;
        let metadata = owner.metadata.read().map_err(|_|
            illegal("Package metadata field poisoned"))?.clone()
            .ok_or_else(|| illegal("Package metadata source is null"))?;
        let sources = metadata.lock().map_err(|_|
            illegal("Package metadata source poisoned"))?.clone()
            .ok_or_else(|| illegal("Package metadata callbacks are missing"))?;
        sources.permissions.is_permissions_review_required(package, user)
            .map_err(|error| illegal(&error))
    })();
    match result {
        Ok(required) => receive(output, i32::from(required), StatusRef::OK),
        Err(error) => receive(output, 0, StatusRef::borrow(&error)),
    }
}
unsafe fn grant_implicit_access_null_intent(
    context: *mut c_void,
    user_id: i32,
    recipient_app_id: i32,
    visible_uid: i32,
    direct: bool,
    retain_on_update: bool,
) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
    let owner = &*context.cast::<PackageManagerInternalImpl>();
    owner.computer.read().map_err(|_| {
        binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE,
            Some("Package Computer field poisoned"))
    }).and_then(|field| field.clone().ok_or_else(|| {
        binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
            Some("PackageManagerService Computer is null"))
    })).map_err(native_framework::native_binder_death::failure::status_to_callback_failure)
        .and_then(|authority| authority.grant_implicit_access_null_intent(
            user_id, recipient_app_id, visible_uid, direct, retain_on_update))
}
/// PackageManagerInternalBase -> SuspendPackageHelper on the same fresh Computer.
/// getPackageStateInternal resolves renamed/static-library names using the actual
/// Binder caller, but does not impose the public method's cross-user/filter checks.
unsafe fn is_package_suspended(context: *mut c_void, package: Option<&[u16]>, user: i32)
    -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
    let owner = &*context.cast::<PackageManagerInternalImpl>();
    let authority = owner.computer.read().expect("PMS Computer field").clone()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let computer = authority.computer_snapshots.unfiltered(&authority)
        .map_err(|error| native_binder_failure_sdk::status_to_callback_failure(
            super::remote_error(&error)))?;
    // Parsed Package/renamed/library keys are scalar strings. Null or an unpaired
    // UTF16 surrogate has no matching key; do not substitute U+FFFD and match a
    // different registered package.
    let Some(package) = package else { return Ok(false); };
    let Ok(package) = String::from_utf16(package) else { return Ok(false); };
    let package = computer.state.resolve_internal_package_name(&package, None,
        binder::ThreadState::get_calling_uid() as i32)
        .map_err(|error| native_binder_failure_sdk::status_to_callback_failure(
            super::remote_error(&error)))?;
    if computer.state.settings.package(&package).is_none() { return Ok(false); }
    Ok(computer.state.user_states.state(user as u32, &package)
        .map_or(false, |state| state.suspended))
}

unsafe fn notify_package_use(context: *mut c_void, package: &str, reason: usize)
    -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
    use native_framework::native_handler_runtime::CallbackFailure;
    let native_failure = |message: String| CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::Other, message));
    let owner = &*context.cast::<PackageManagerInternalImpl>();
    let computer = owner.computer.read()
        .map_err(|_| native_failure("Package Computer field poisoned".to_owned()))?
        .clone().ok_or_else(|| native_failure("Package Computer is null".to_owned()))?;
    // PMS.LocalService6685 holds the same mLock before notifyPackageUseInternal
    // reads wall time. The existing public method still retains its own ordering;
    // its inner monitor acquisition is recursive on this original PMS monitor.
    computer.mutation_lock.with_lock(|| computer.notify_package_use(package, reason)
        .map(|_| ())).map_err(native_failure)
}

unsafe fn can_access_component(context: *mut c_void, calling_uid: i32,
    component: &native_framework::native_intent::ComponentName, user: i32)
    -> Result<bool,native_framework::native_handler_runtime::CallbackFailure> {
    let owner = &*context.cast::<PackageManagerInternalImpl>();
    let authority = owner.computer.read().expect("PMS Computer field").clone()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let computer = authority.computer_snapshots.unfiltered(&authority).map_err(|error|
        native_binder_failure_sdk::status_to_callback_failure(super::remote_error(&error)))?;
    let caller = binder::ThreadState::get_calling_uid() as i32;
    let name = computer.state.resolve_internal_package_name(component.package_name(),None,caller)
        .map_err(|error|native_binder_failure_sdk::status_to_callback_failure(super::remote_error(&error)))?;
    computer.state.visibility().map_err(native_binder_failure_sdk::status_to_callback_failure)?
        .can_access_component(&name,component.class_name(),calling_uid,user as u32)
        .map_err(native_framework::native_handler_runtime::CallbackFailure::new)
}

unsafe fn is_uid_privileged(context: *mut c_void, uid: i32)
    -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
    let owner = &*context.cast::<PackageManagerInternalImpl>();
    let authority = owner.computer.read().expect("PMS Computer field").clone()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let computer = authority.computer_snapshots.unfiltered(&authority)
        .map_err(|error| native_binder_failure_sdk::status_to_callback_failure(
            super::remote_error(&error)))?;
    let state = &computer.state;
    let caller = binder::ThreadState::get_calling_uid() as i32;
    let caller = state.uid_owners.normalize_calling_uid(caller).map_err(|_| {
        let message = format!("No owner UID found for isolated UID {caller}").to_utf16_vec();
        native_throwable_sdk::illegal_state_message(Some(&message))
    })?;
    if let Ok(app_id) = u32::try_from(caller % 100_000) {
        if state.settings.shared_user_name(app_id).is_none()
            && state.settings.active_package_names_for_app_id_in_membership_order(app_id)
                .any(|name| state.user_states.state((caller / 100_000) as u32, &name)
                    .is_some_and(|user| user.instant_app)) {
            return Ok(false);
        }
    }
    let uid = if crate::native_package_state::uid_state::is_sdk_sandbox_uid(uid) {
        state.uid_owners.base_sdk_sandbox_uid().map_err(|error| {
            native_throwable_sdk::illegal_state_message(Some(&error.to_string().to_utf16_vec()))
        })?
    } else {
        uid
    };
    let Ok(app_id) = u32::try_from(uid % 100_000) else { return Ok(false); };
    let privileged = state.settings.active_package_names_for_app_id_in_membership_order(app_id)
        .filter_map(|name| state.settings.package(&name))
        .any(|setting| setting.is_privileged());
    Ok(privileged)
}

static TABLE: PackageManagerInternalTable = PackageManagerInternalTable {
    get_default_home_activity,
    set_external_sources_policy,
    observe_packages,
    system_ui_service_component: component,
    package_uid,
    package_for_uid,
    is_same_app,
    package_attributions,
    package_names,
    package_permissions,
    package_state,
    filter_app_access,
    is_package_ephemeral,
    installed_applications,
    for_each_installed_package,
    resolve_intent_exported,
    package_target_sdk_version,
    is_permissions_review_required,
    grant_implicit_access_null_intent,
    is_package_suspended,
    is_uid_privileged,
    notify_package_use,
    can_access_component,
};
pub(crate) fn publish(
    context_resources: ContextResources,
) -> Result<Arc<PackageManagerInternalImpl>, native_package_manager_internal_client::DuplicateService>
{
    let owner = Arc::new(PackageManagerInternalImpl {
        context_resources,
        computer: RwLock::new(None),
        required_sdk_sandbox_package: RwLock::new(None),
        metadata: RwLock::new(None),
        callbacks: RwLock::new(None),
    });
    let context = Arc::into_raw(owner.clone()).cast_mut().cast();
    unsafe {
        native_package_manager_internal_client::publish(context, &TABLE, release)?;
    }
    Ok(owner)
}

// Ordinary Rust platform method of the original PMI table; no C operation/bridge.
unsafe fn get_default_home_activity(context:*mut c_void,user:i32)
    ->binder::Result<Option<native_framework::native_intent::ComponentName>>{
    let owner=&*context.cast::<PackageManagerInternalImpl>();
    let authority=owner.computer.read().expect("PMS Computer field").clone()
        .ok_or_else(||binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,Some("PackageManagerService Computer is null")))?;
    let computer=authority.computer_snapshots.unfiltered(&authority).map_err(|error|super::remote_error(&error))?;
    let metadata=owner.metadata.read().expect("PMS metadata field").clone()
        .ok_or_else(||binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,Some("PackageManagerService metadata is null")))?;
    let sources=metadata.lock().map_err(|_|super::remote_error("Package metadata source lock poisoned"))?
        .clone().ok_or_else(||super::remote_error("Package metadata sources missing before publication"))?;
    let caller=binder::ThreadState::get_calling_uid() as i32;
    let (home,candidates)=super::package_binder::NativePackageManagerService::home_activities_from_computer(
        &authority,&computer,&sources,caller,user,&mut |_|Ok(()))?;
    if home.is_some(){return Ok(home);}
    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,"PackageManager",
        "Default package for ROLE_HOME is not set in RoleManager");
    let mut priority=i32::MIN;let mut component=None;
    for candidate in candidates {
        match candidate.priority.cmp(&priority) {
            std::cmp::Ordering::Greater => {
                component=Some(native_framework::native_intent::ComponentName::new(candidate.package_name,candidate.class_name));
                priority=candidate.priority;
            }
            std::cmp::Ordering::Equal => component=None,
            std::cmp::Ordering::Less => {}
        }
    }
    Ok(component)
}
