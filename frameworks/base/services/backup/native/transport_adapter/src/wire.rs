// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Generated Rust client for Backup's owner-specific Native transport Binder.

#[cfg(native_services_image)]
use native_framework::native_binder_process;

use super::{
    BackupTransportWireError, GeneratedIBackupTransportWire, GeneratedIBackupTransportWireFactory,
    PolicyCompletion, RegistrationCompletion, RestoreCatalogCompletion, RestoreDescriptionCompletion,
    ScheduleCompletion, StatusCompletion,
};
use binder::{
    BinderFeatures, Interface, ParcelFileDescriptor, SpIBinder, Status, StatusCode, Strong,
};
use native_backup::{
    BackupMonitorDataTypeResult, BackupRestoreCatalog, BackupRestoreDescription,
    BackupRestoreSet, BackupTransportCapabilities, BackupTransportMonitor,
    BackupTransportMonitorEvent, BackupTransportPackage, BackupTransportPolicy,
    BackupTransportRegistration, BackupTransportSchedule, BackupTransportUiTarget, TRANSPORT_ERROR,
};
use native_binder_process::BinderCallingIdentity;
use native_backup_transport_aidl::aidl::com::android::server::backup::nativetransport::INativeBackupTransport::{
    INativeBackupTransport,
};
use native_backup_transport_aidl::aidl::com::android::server::backup::nativetransport::INativeBackupTransportCallback::{
    BnNativeBackupTransportCallback, INativeBackupTransportCallback,
};
use native_backup_transport_aidl::aidl::com::android::server::backup::nativetransport::INativeBackupTransportMonitor::INativeBackupTransportMonitor;
use native_backup_transport_aidl::aidl::com::android::server::backup::nativetransport::NativeBackupMonitorDataTypeResult::NativeBackupMonitorDataTypeResult;
use native_backup_transport_aidl::aidl::com::android::server::backup::nativetransport::NativeBackupRestoreCatalog::NativeBackupRestoreCatalog;
use native_backup_transport_aidl::aidl::com::android::server::backup::nativetransport::NativeBackupRestoreDescription::NativeBackupRestoreDescription;
use native_backup_transport_aidl::aidl::com::android::server::backup::nativetransport::NativeBackupRestoreSet::NativeBackupRestoreSet;
use native_backup_transport_aidl::aidl::com::android::server::backup::nativetransport::NativeBackupTransportCertificate::NativeBackupTransportCertificate;
use native_backup_transport_aidl::aidl::com::android::server::backup::nativetransport::NativeBackupTransportConnection::NativeBackupTransportConnection;
use native_backup_transport_aidl::aidl::com::android::server::backup::nativetransport::NativeBackupTransportPackage::NativeBackupTransportPackage;
use native_backup_transport_aidl::aidl::com::android::server::backup::nativetransport::NativeBackupTransportPolicy::NativeBackupTransportPolicy;
use native_backup_transport_aidl::aidl::com::android::server::backup::nativetransport::NativeBackupTransportRegistration::NativeBackupTransportRegistration;
use native_backup_transport_aidl::aidl::com::android::server::backup::nativetransport::NativeBackupTransportSchedule::NativeBackupTransportSchedule;
use native_backup_transport_aidl::aidl::com::android::server::backup::nativetransport::NativeBackupTransportMonitorEvent::NativeBackupTransportMonitorEvent;
use native_backup_transport_aidl::aidl::com::android::server::backup::nativetransport::NativeBackupTransportUiTarget::NativeBackupTransportUiTarget;
use native_backup_transport_aidl::aidl::com::android::server::backup::nativetransport::NativeFullBackupRequest::NativeFullBackupRequest;
use native_backup_transport_aidl::aidl::com::android::server::backup::nativetransport::NativeKeyValueBackupRequest::NativeKeyValueBackupRequest;
use native_backup_transport_aidl::aidl::com::android::server::backup::nativetransport::NativeRestoreSessionRequest::NativeRestoreSessionRequest;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

const RESTORE_DESCRIPTION_NO_MORE: i32 = 0;
const RESTORE_DESCRIPTION_KEY_VALUE: i32 = 1;
const RESTORE_DESCRIPTION_FULL_STREAM: i32 = 2;

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn status_to_wire_error(status: Status) -> BackupTransportWireError {
    if status.transaction_error() == StatusCode::DEAD_OBJECT {
        BackupTransportWireError::DeadObject
    } else {
        BackupTransportWireError::Transaction(format!("{status:?}"))
    }
}

fn allocate_positive(counter: &AtomicU64, what: &str) -> Result<i64, BackupTransportWireError> {
    let value = counter.fetch_add(1, Ordering::Relaxed);
    if value == 0 || value > i64::MAX as u64 {
        return Err(BackupTransportWireError::Transaction(format!(
            "Native Backup transport {what} ID space exhausted"
        )));
    }
    Ok(value as i64)
}

fn require_positive(value: i64, what: &str) -> Result<(), BackupTransportWireError> {
    if value <= 0 {
        return Err(BackupTransportWireError::InvalidParcelable(format!(
            "Native Backup transport {what} ID must be positive"
        )));
    }
    Ok(())
}

fn require_distinct_backup_ids(
    backup_pass_id: i64,
    full_backup_session_id: i64,
) -> Result<(), BackupTransportWireError> {
    require_positive(backup_pass_id, "backup pass")?;
    require_positive(full_backup_session_id, "full backup session")?;
    if backup_pass_id == full_backup_session_id {
        return Err(BackupTransportWireError::InvalidParcelable(
            "Native Backup transport backup-pass and full-session IDs must be distinct".to_owned(),
        ));
    }
    Ok(())
}

enum ExpectedCompletion {
    Status(StatusCompletion),
    Registration(RegistrationCompletion),
    Schedule(ScheduleCompletion),
    Policy(PolicyCompletion),
    RestoreCatalog(RestoreCatalogCompletion),
    RestoreDescription(RestoreDescriptionCompletion),
}

struct ResultCallback {
    operation_id: i64,
    expected: Mutex<Option<ExpectedCompletion>>,
}

impl ResultCallback {
    fn new(operation_id: i64, expected: ExpectedCompletion) -> Self {
        Self {
            operation_id,
            expected: Mutex::new(Some(expected)),
        }
    }

    fn take(&self, operation_id: i64) -> Result<ExpectedCompletion, String> {
        if operation_id != self.operation_id {
            self.fail(format!(
                "transport callback operation {operation_id} does not match {}",
                self.operation_id
            ));
            return Err("transport callback operation ID mismatch".to_owned());
        }
        lock_unpoisoned(&self.expected)
            .take()
            .ok_or_else(|| "duplicate Native Backup transport callback".to_owned())
    }

    fn fail(&self, error: String) {
        let expected = lock_unpoisoned(&self.expected).take();
        match expected {
            Some(ExpectedCompletion::Status(completion)) => completion(TRANSPORT_ERROR),
            Some(ExpectedCompletion::Registration(completion)) => completion(Err(error)),
            Some(ExpectedCompletion::Schedule(completion)) => completion(Err(error)),
            Some(ExpectedCompletion::Policy(completion)) => completion(Err(error)),
            Some(ExpectedCompletion::RestoreCatalog(completion)) => completion(Err(error)),
            Some(ExpectedCompletion::RestoreDescription(completion)) => completion(Err(error)),
            None => {}
        }
    }
}

impl Interface for ResultCallback {}

impl INativeBackupTransportCallback for ResultCallback {
    fn r#onStatus(&self, operation_id: i64, status: i32) -> binder::Result<()> {
        match self.take(operation_id) {
            Ok(ExpectedCompletion::Status(completion)) => completion(status),
            Ok(other) => {
                complete_unexpected(other, "status");
            }
            Err(_) => {}
        }
        Ok(())
    }

    fn r#onRegistration(
        &self,
        operation_id: i64,
        registration: &NativeBackupTransportRegistration,
    ) -> binder::Result<()> {
        match self.take(operation_id) {
            Ok(ExpectedCompletion::Registration(completion)) => {
                completion(registration_from_wire(registration));
            }
            Ok(other) => complete_unexpected(other, "registration"),
            Err(_) => {}
        }
        Ok(())
    }

    fn r#onSchedule(
        &self,
        operation_id: i64,
        schedule: &NativeBackupTransportSchedule,
    ) -> binder::Result<()> {
        match self.take(operation_id) {
            Ok(ExpectedCompletion::Schedule(completion)) => {
                completion(schedule_from_wire(schedule))
            }
            Ok(other) => complete_unexpected(other, "schedule"),
            Err(_) => {}
        }
        Ok(())
    }

    fn r#onPolicy(
        &self,
        operation_id: i64,
        policy: &NativeBackupTransportPolicy,
    ) -> binder::Result<()> {
        match self.take(operation_id) {
            Ok(ExpectedCompletion::Policy(completion)) => completion(policy_from_wire(policy)),
            Ok(other) => complete_unexpected(other, "policy"),
            Err(_) => {}
        }
        Ok(())
    }

    fn r#onRestoreCatalog(
        &self,
        operation_id: i64,
        catalog: &NativeBackupRestoreCatalog,
    ) -> binder::Result<()> {
        match self.take(operation_id) {
            Ok(ExpectedCompletion::RestoreCatalog(completion)) => {
                completion(restore_catalog_from_wire(catalog));
            }
            Ok(other) => complete_unexpected(other, "restore catalog"),
            Err(_) => {}
        }
        Ok(())
    }

    fn r#onRestoreDescription(
        &self,
        operation_id: i64,
        description: &NativeBackupRestoreDescription,
    ) -> binder::Result<()> {
        match self.take(operation_id) {
            Ok(ExpectedCompletion::RestoreDescription(completion)) => {
                completion(restore_description_from_wire(description));
            }
            Ok(other) => complete_unexpected(other, "restore description"),
            Err(_) => {}
        }
        Ok(())
    }
}

fn complete_unexpected(expected: ExpectedCompletion, actual: &str) {
    let error = format!("transport returned unexpected {actual} result kind");
    match expected {
        ExpectedCompletion::Status(completion) => completion(TRANSPORT_ERROR),
        ExpectedCompletion::Registration(completion) => completion(Err(error)),
        ExpectedCompletion::Schedule(completion) => completion(Err(error)),
        ExpectedCompletion::Policy(completion) => completion(Err(error)),
        ExpectedCompletion::RestoreCatalog(completion) => completion(Err(error)),
        ExpectedCompletion::RestoreDescription(completion) => completion(Err(error)),
    }
}

fn callback(
    operation_id: i64,
    expected: ExpectedCompletion,
) -> Strong<dyn INativeBackupTransportCallback> {
    BnNativeBackupTransportCallback::new_binder(
        ResultCallback::new(operation_id, expected),
        BinderFeatures::default(),
    )
}

struct GeneratedBackupTransportMonitor {
    endpoint: Strong<dyn INativeBackupTransportMonitor>,
}

impl BackupTransportMonitor for GeneratedBackupTransportMonitor {
    fn on_event(&self, event: BackupTransportMonitorEvent) -> Result<(), String> {
        let event = monitor_event_to_wire(event);
        let _identity = BinderCallingIdentity::clear();
        self.endpoint
            .r#onEvent(&event)
            .map_err(|status| status_to_wire_error(status).to_string())
    }
}

fn monitor_event_to_wire(event: BackupTransportMonitorEvent) -> NativeBackupTransportMonitorEvent {
    NativeBackupTransportMonitorEvent {
        r#eventId: event.event_id,
        r#category: event.category,
        r#operationType: event.operation_type,
        r#packageName: event.package_name,
        r#packageVersion: event.package_version,
        r#cancelAll: event.cancel_all,
        r#illegalKey: event.illegal_key,
        r#preflightError: event.preflight_error,
        r#exceptionText: event.exception_text,
        r#restoreVersion: event.restore_version,
        r#restoreAnyway: event.restore_anyway,
        r#policyAllowsApks: event.policy_allows_apks,
        r#manifestPackageName: event.manifest_package_name,
        r#widgetPackageName: event.widget_package_name,
        r#oldVersion: event.old_version,
        r#dataTypeResults: event
            .data_type_results
            .into_iter()
            .map(monitor_data_type_result_to_wire)
            .collect(),
    }
}

fn monitor_data_type_result_to_wire(
    result: BackupMonitorDataTypeResult,
) -> NativeBackupMonitorDataTypeResult {
    NativeBackupMonitorDataTypeResult {
        r#dataType: result.data_type,
        r#successCount: result.success_count,
        r#failCount: result.fail_count,
        r#totalSizeBytes: result.total_size_bytes,
        r#errors: result.errors,
    }
}

fn ui_target_from_wire(
    target: &NativeBackupTransportUiTarget,
) -> Result<BackupTransportUiTarget, String> {
    if target.r#packageName.is_empty()
        || target.r#className.is_empty()
        || target.r#packageName.as_bytes().contains(&0)
        || target.r#className.as_bytes().contains(&0)
    {
        return Err("Native Backup transport returned an invalid UI target".to_owned());
    }
    Ok(BackupTransportUiTarget {
        package_name: target.r#packageName.clone(),
        class_name: target.r#className.clone(),
        action: target.r#action.clone(),
        data_uri: target.r#dataUri.clone(),
        categories: target.r#categories.clone(),
        flags: target.r#flags,
    })
}

fn registration_from_wire(
    registration: &NativeBackupTransportRegistration,
) -> Result<BackupTransportRegistration, String> {
    if registration.r#transportName.is_empty()
        || registration.r#stateDirectoryName.is_empty()
        || registration.r#transportName.as_bytes().contains(&0)
        || registration.r#stateDirectoryName.as_bytes().contains(&0)
    {
        return Err("Native Backup transport returned invalid registration facts".to_owned());
    }
    let configuration_ui = registration
        .r#configurationUi
        .as_ref()
        .map(ui_target_from_wire)
        .transpose()?;
    let data_management_ui = registration
        .r#dataManagementUi
        .as_ref()
        .map(ui_target_from_wire)
        .transpose()?;
    let monitor = registration.r#monitor.as_ref().map(|endpoint| {
        Arc::new(GeneratedBackupTransportMonitor {
            endpoint: endpoint.clone(),
        }) as Arc<dyn BackupTransportMonitor>
    });
    Ok(BackupTransportRegistration {
        transport_name: registration.r#transportName.clone(),
        state_directory_name: registration.r#stateDirectoryName.clone(),
        current_destination: registration.r#currentDestination.clone(),
        configuration_ui,
        data_management_ui,
        data_management_label: registration.r#dataManagementLabel.clone(),
        capabilities: BackupTransportCapabilities(registration.r#transportFlags),
        monitor,
    })
}

fn schedule_from_wire(
    schedule: &NativeBackupTransportSchedule,
) -> Result<BackupTransportSchedule, String> {
    Ok(BackupTransportSchedule {
        key_value_backup_delay_millis: schedule.r#keyValueBackupDelayMillis,
        full_backup_delay_millis: schedule.r#fullBackupDelayMillis,
    })
}

fn policy_from_wire(policy: &NativeBackupTransportPolicy) -> Result<BackupTransportPolicy, String> {
    Ok(BackupTransportPolicy {
        eligible: policy.r#eligible,
        quota_bytes: policy.r#quotaBytes,
    })
}

fn restore_set_from_wire(set: &NativeBackupRestoreSet) -> Result<BackupRestoreSet, String> {
    let token = u64::try_from(set.r#token)
        .map_err(|_| "Native Backup transport returned a negative restore-set token".to_owned())?;
    Ok(BackupRestoreSet {
        name: set.r#name.clone(),
        device: set.r#device.clone(),
        token,
        transport_flags: BackupTransportCapabilities(set.r#transportFlags),
    })
}

fn restore_catalog_from_wire(
    catalog: &NativeBackupRestoreCatalog,
) -> Result<BackupRestoreCatalog, String> {
    let current_restore_set_token =
        u64::try_from(catalog.r#currentRestoreSetToken).map_err(|_| {
            "Native Backup transport returned a negative current restore-set token".to_owned()
        })?;
    let available_restore_sets = catalog
        .r#availableRestoreSets
        .iter()
        .map(restore_set_from_wire)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(BackupRestoreCatalog {
        available_restore_sets,
        current_restore_set_token,
    })
}

fn restore_description_from_wire(
    description: &NativeBackupRestoreDescription,
) -> Result<Option<BackupRestoreDescription>, String> {
    match description.r#dataType {
        RESTORE_DESCRIPTION_NO_MORE => Ok(Some(BackupRestoreDescription::NoMorePackages)),
        data_type @ (RESTORE_DESCRIPTION_KEY_VALUE | RESTORE_DESCRIPTION_FULL_STREAM) => {
            let package_name = description
                .r#packageName
                .as_ref()
                .filter(|name| !name.is_empty() && !name.as_bytes().contains(&0))
                .cloned()
                .ok_or_else(|| {
                    "Native Backup transport returned a package result without a package".to_owned()
                })?;
            Ok(Some(BackupRestoreDescription::Package {
                package_name,
                data_type,
            }))
        }
        value => Err(format!(
            "Native Backup transport returned unknown restore data type {value}"
        )),
    }
}

fn package_to_wire(
    package: &BackupTransportPackage,
) -> Result<NativeBackupTransportPackage, BackupTransportWireError> {
    if package.package_name.is_empty() || package.package_name.as_bytes().contains(&0) {
        return Err(BackupTransportWireError::InvalidParcelable(
            "Backup transport package name is invalid".to_owned(),
        ));
    }
    let version_code = i64::try_from(package.version_code).map_err(|_| {
        BackupTransportWireError::InvalidParcelable(format!(
            "Backup transport package {} version does not fit the wire",
            package.package_name
        ))
    })?;
    let uid = i32::try_from(package.uid).map_err(|_| {
        BackupTransportWireError::InvalidParcelable(format!(
            "Backup transport package {} UID does not fit the wire",
            package.package_name
        ))
    })?;
    Ok(NativeBackupTransportPackage {
        r#packageName: package.package_name.clone(),
        r#versionCode: version_code,
        r#uid,
        r#signerCertificates: package
            .signer_certificates
            .iter()
            .map(|certificate| NativeBackupTransportCertificate {
                r#encodedCertificate: certificate.clone(),
            })
            .collect(),
    })
}

/// Generated typed-AIDL proxy state for one Native Backup transport Binder connection.
///
/// Operation and restore-session IDs are positive and generation-scoped. Backup-pass and
/// full-stream IDs are supplied by the Backup core and are checked by the owning client state
/// machine before reaching this proxy. Its callbacks enforce the AIDL exactly-once result shape,
/// while borrowed PFD arguments are passed to Binder without taking ownership from the caller.
pub struct GeneratedNativeBackupTransportWire {
    proxy: Strong<dyn INativeBackupTransport>,
    connection: NativeBackupTransportConnection,
    next_operation_id: AtomicU64,
    next_restore_session_id: AtomicU64,
    restore_session: Arc<Mutex<Option<i64>>>,
}

impl GeneratedNativeBackupTransportWire {
    fn new(
        proxy: Strong<dyn INativeBackupTransport>,
        connection: NativeBackupTransportConnection,
    ) -> Self {
        Self {
            proxy,
            connection,
            next_operation_id: AtomicU64::new(1),
            next_restore_session_id: AtomicU64::new(1),
            restore_session: Arc::new(Mutex::new(None)),
        }
    }

    fn operation_id(&self) -> Result<i64, BackupTransportWireError> {
        allocate_positive(&self.next_operation_id, "operation")
    }

    fn active_restore_session(&self) -> Result<i64, BackupTransportWireError> {
        (*lock_unpoisoned(&self.restore_session)).ok_or_else(|| {
            BackupTransportWireError::LocalState(
                "Native Backup transport has no active restore session".to_owned(),
            )
        })
    }
}

impl GeneratedIBackupTransportWire for GeneratedNativeBackupTransportWire {
    fn retire_transport_connection(&self) -> Result<(), BackupTransportWireError> {
        self.proxy
            .r#retireTransportConnection(&self.connection)
            .map_err(status_to_wire_error)
    }

    fn registration(
        &self,
        completion: RegistrationCompletion,
    ) -> Result<(), BackupTransportWireError> {
        let operation_id = self.operation_id()?;
        let callback = callback(operation_id, ExpectedCompletion::Registration(completion));
        self.proxy
            .r#getRegistration(operation_id, &callback)
            .map_err(status_to_wire_error)
    }

    fn schedule(&self, completion: ScheduleCompletion) -> Result<(), BackupTransportWireError> {
        let operation_id = self.operation_id()?;
        let callback = callback(operation_id, ExpectedCompletion::Schedule(completion));
        self.proxy
            .r#getSchedule(operation_id, &callback)
            .map_err(status_to_wire_error)
    }

    fn restore_catalog(
        &self,
        completion: RestoreCatalogCompletion,
    ) -> Result<(), BackupTransportWireError> {
        let operation_id = self.operation_id()?;
        let callback = callback(operation_id, ExpectedCompletion::RestoreCatalog(completion));
        self.proxy
            .r#getRestoreCatalog(operation_id, &callback)
            .map_err(status_to_wire_error)
    }

    fn backup_policy(
        &self,
        package: &BackupTransportPackage,
        is_full_backup: bool,
        completion: PolicyCompletion,
    ) -> Result<(), BackupTransportWireError> {
        let operation_id = self.operation_id()?;
        let package = package_to_wire(package)?;
        let callback = callback(operation_id, ExpectedCompletion::Policy(completion));
        self.proxy
            .r#getBackupPolicy(operation_id, &package, is_full_backup, &callback)
            .map_err(status_to_wire_error)
    }

    fn initialize_device(
        &self,
        backup_pass_id: i64,
        completion: StatusCompletion,
    ) -> Result<(), BackupTransportWireError> {
        require_positive(backup_pass_id, "backup pass")?;
        let operation_id = self.operation_id()?;
        let callback = callback(operation_id, ExpectedCompletion::Status(completion));
        self.proxy
            .r#initializeDevice(operation_id, &self.connection, backup_pass_id, &callback)
            .map_err(status_to_wire_error)
    }

    fn start_key_value_backup(
        &self,
        backup_pass_id: i64,
        package: &BackupTransportPackage,
        flags: i32,
        data: &ParcelFileDescriptor,
        completion: StatusCompletion,
    ) -> Result<(), BackupTransportWireError> {
        require_positive(backup_pass_id, "backup pass")?;
        let operation_id = self.operation_id()?;
        let request = NativeKeyValueBackupRequest {
            r#backupPassId: backup_pass_id,
            r#packageInfo: package_to_wire(package)?,
            r#flags,
        };
        let callback = callback(operation_id, ExpectedCompletion::Status(completion));
        self.proxy
            .r#startKeyValueBackup(operation_id, &self.connection, &request, data, &callback)
            .map_err(status_to_wire_error)
    }

    fn clear_backup_package(
        &self,
        backup_pass_id: i64,
        package: &BackupTransportPackage,
        completion: StatusCompletion,
    ) -> Result<(), BackupTransportWireError> {
        require_positive(backup_pass_id, "backup pass")?;
        let operation_id = self.operation_id()?;
        let package = package_to_wire(package)?;
        let callback = callback(operation_id, ExpectedCompletion::Status(completion));
        self.proxy
            .r#clearBackupPackage(
                operation_id,
                &self.connection,
                backup_pass_id,
                &package,
                &callback,
            )
            .map_err(status_to_wire_error)
    }

    fn finish_backup_pass(
        &self,
        backup_pass_id: i64,
        completion: StatusCompletion,
    ) -> Result<(), BackupTransportWireError> {
        require_positive(backup_pass_id, "backup pass")?;
        let operation_id = self.operation_id()?;
        let callback = callback(operation_id, ExpectedCompletion::Status(completion));
        self.proxy
            .r#finishBackupPass(operation_id, &self.connection, backup_pass_id, &callback)
            .map_err(status_to_wire_error)
    }

    fn start_full_backup(
        &self,
        backup_pass_id: i64,
        full_backup_session_id: i64,
        package: &BackupTransportPackage,
        flags: i32,
        socket: &ParcelFileDescriptor,
        completion: StatusCompletion,
    ) -> Result<(), BackupTransportWireError> {
        require_distinct_backup_ids(backup_pass_id, full_backup_session_id)?;
        let operation_id = self.operation_id()?;
        let request = NativeFullBackupRequest {
            r#backupPassId: backup_pass_id,
            r#fullBackupSessionId: full_backup_session_id,
            r#packageInfo: package_to_wire(package)?,
            r#flags,
        };
        let callback = callback(operation_id, ExpectedCompletion::Status(completion));
        self.proxy
            .r#startFullBackup(operation_id, &self.connection, &request, socket, &callback)
            .map_err(status_to_wire_error)
    }

    fn check_full_backup_size(
        &self,
        full_backup_session_id: i64,
        size_bytes: i64,
        completion: StatusCompletion,
    ) -> Result<(), BackupTransportWireError> {
        require_positive(full_backup_session_id, "full backup session")?;
        let operation_id = self.operation_id()?;
        let callback = callback(operation_id, ExpectedCompletion::Status(completion));
        self.proxy
            .r#checkFullBackupSize(
                operation_id,
                &self.connection,
                full_backup_session_id,
                size_bytes,
                &callback,
            )
            .map_err(status_to_wire_error)
    }

    fn send_full_backup_data(
        &self,
        full_backup_session_id: i64,
        byte_count: i32,
        completion: StatusCompletion,
    ) -> Result<(), BackupTransportWireError> {
        require_positive(full_backup_session_id, "full backup session")?;
        let operation_id = self.operation_id()?;
        let callback = callback(operation_id, ExpectedCompletion::Status(completion));
        self.proxy
            .r#sendFullBackupData(
                operation_id,
                &self.connection,
                full_backup_session_id,
                byte_count,
                &callback,
            )
            .map_err(status_to_wire_error)
    }

    fn cancel_full_backup(
        &self,
        full_backup_session_id: i64,
        completion: StatusCompletion,
    ) -> Result<(), BackupTransportWireError> {
        require_positive(full_backup_session_id, "full backup session")?;
        let operation_id = self.operation_id()?;
        let callback = callback(operation_id, ExpectedCompletion::Status(completion));
        self.proxy
            .r#cancelFullBackup(
                operation_id,
                &self.connection,
                full_backup_session_id,
                &callback,
            )
            .map_err(status_to_wire_error)
    }

    fn start_restore(
        &self,
        restore_set_token: u64,
        packages: &[BackupTransportPackage],
        completion: StatusCompletion,
    ) -> Result<(), BackupTransportWireError> {
        let operation_id = self.operation_id()?;
        let session_id = allocate_positive(&self.next_restore_session_id, "restore session")?;
        let restore_set_token = i64::try_from(restore_set_token).map_err(|_| {
            BackupTransportWireError::InvalidParcelable(
                "Backup transport restore-set token does not fit the wire".to_owned(),
            )
        })?;
        let packages = packages
            .iter()
            .map(package_to_wire)
            .collect::<Result<Vec<_>, _>>()?;
        {
            let mut session = lock_unpoisoned(&self.restore_session);
            if session.is_some() {
                return Err(BackupTransportWireError::LocalState(
                    "Native Backup transport restore session started twice".to_owned(),
                ));
            }
            *session = Some(session_id);
        }
        let session_state = Arc::clone(&self.restore_session);
        let guarded_completion: StatusCompletion = Arc::new(move |status| {
            if status != 0 {
                let mut session = lock_unpoisoned(&session_state);
                if *session == Some(session_id) {
                    *session = None;
                }
            }
            completion(status);
        });
        let request = NativeRestoreSessionRequest {
            r#restoreSessionId: session_id,
            r#restoreSetToken: restore_set_token,
            r#packages,
        };
        let callback = callback(operation_id, ExpectedCompletion::Status(guarded_completion));
        let result = self
            .proxy
            .r#startRestoreSession(operation_id, &self.connection, &request, &callback)
            .map_err(status_to_wire_error);
        if result.is_err() {
            let mut session = lock_unpoisoned(&self.restore_session);
            if *session == Some(session_id) {
                *session = None;
            }
        }
        result
    }

    fn next_restore_package(
        &self,
        completion: RestoreDescriptionCompletion,
    ) -> Result<(), BackupTransportWireError> {
        let operation_id = self.operation_id()?;
        let session_id = self.active_restore_session()?;
        let callback = callback(
            operation_id,
            ExpectedCompletion::RestoreDescription(completion),
        );
        self.proxy
            .r#nextRestorePackage(operation_id, &self.connection, session_id, &callback)
            .map_err(status_to_wire_error)
    }

    fn get_restore_data(
        &self,
        output: &ParcelFileDescriptor,
        completion: StatusCompletion,
    ) -> Result<(), BackupTransportWireError> {
        let operation_id = self.operation_id()?;
        let session_id = self.active_restore_session()?;
        let callback = callback(operation_id, ExpectedCompletion::Status(completion));
        self.proxy
            .r#writeRestoreData(
                operation_id,
                &self.connection,
                session_id,
                output,
                &callback,
            )
            .map_err(status_to_wire_error)
    }

    fn get_next_full_restore_data_chunk(
        &self,
        output: &ParcelFileDescriptor,
        completion: StatusCompletion,
    ) -> Result<(), BackupTransportWireError> {
        let operation_id = self.operation_id()?;
        let session_id = self.active_restore_session()?;
        let callback = callback(operation_id, ExpectedCompletion::Status(completion));
        self.proxy
            .r#writeNextFullRestoreChunk(
                operation_id,
                &self.connection,
                session_id,
                output,
                &callback,
            )
            .map_err(status_to_wire_error)
    }

    fn abort_full_restore(
        &self,
        completion: StatusCompletion,
    ) -> Result<(), BackupTransportWireError> {
        let operation_id = self.operation_id()?;
        let session_id = self.active_restore_session()?;
        let callback = callback(operation_id, ExpectedCompletion::Status(completion));
        self.proxy
            .r#abortFullRestore(operation_id, &self.connection, session_id, &callback)
            .map_err(status_to_wire_error)
    }

    fn finish_restore(&self, completion: StatusCompletion) -> Result<(), BackupTransportWireError> {
        let operation_id = self.operation_id()?;
        let session_id = lock_unpoisoned(&self.restore_session)
            .take()
            .ok_or_else(|| {
                BackupTransportWireError::LocalState(
                    "Native Backup transport has no restore session to finish".to_owned(),
                )
            })?;
        let callback = callback(operation_id, ExpectedCompletion::Status(completion));
        self.proxy
            .r#finishRestoreSession(operation_id, &self.connection, session_id, &callback)
            .map_err(status_to_wire_error)
    }
}

/// Stateless production decoder for one published Native Backup transport Binder endpoint.
///
/// It validates the owner-specific AIDL descriptor and returns a fresh per-connection proxy; it
/// neither caches an endpoint nor owns the connection adapter's Binder death recipient.
pub struct GeneratedNativeBackupTransportWireFactory;

impl GeneratedIBackupTransportWireFactory for GeneratedNativeBackupTransportWireFactory {
    fn decode_binder(
        &self,
        endpoint: &SpIBinder,
        connection: NativeBackupTransportConnection,
    ) -> Result<Arc<dyn GeneratedIBackupTransportWire>, BackupTransportWireError> {
        let proxy = endpoint
            .clone()
            .into_interface::<dyn INativeBackupTransport>()
            .map_err(|status| {
                BackupTransportWireError::InvalidParcelable(format!(
                    "Native Backup transport descriptor mismatch: {status:?}"
                ))
            })?;
        Ok(Arc::new(GeneratedNativeBackupTransportWire::new(
            proxy, connection,
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registration_projection_retains_ui_destination_flags_and_monitor_slot() {
        let registration = NativeBackupTransportRegistration {
            r#transportName: "transport.example".to_owned(),
            r#stateDirectoryName: "transport-state".to_owned(),
            r#currentDestination: "example destination".to_owned(),
            r#configurationUi: Some(NativeBackupTransportUiTarget {
                r#packageName: "com.example.transport".to_owned(),
                r#className: "com.example.transport.Configure".to_owned(),
                r#action: Some("android.intent.action.VIEW".to_owned()),
                r#dataUri: Some("content://example/config".to_owned()),
                r#categories: vec!["android.intent.category.DEFAULT".to_owned()],
                r#flags: i32::MIN,
            }),
            r#dataManagementUi: Some(NativeBackupTransportUiTarget {
                r#packageName: "com.example.transport".to_owned(),
                r#className: "com.example.transport.Manage".to_owned(),
                r#action: None,
                r#dataUri: None,
                r#categories: Vec::new(),
                r#flags: 17,
            }),
            r#dataManagementLabel: Some("Manage example backups".to_owned()),
            r#transportFlags: i32::MIN | 2,
            r#monitor: None,
        };

        let projected = registration_from_wire(&registration).unwrap();
        assert_eq!(projected.transport_name, "transport.example");
        assert_eq!(projected.state_directory_name, "transport-state");
        assert_eq!(projected.current_destination, "example destination");
        assert_eq!(
            projected.capabilities,
            BackupTransportCapabilities(i32::MIN | 2)
        );
        assert_eq!(
            projected.data_management_label.as_deref(),
            Some("Manage example backups")
        );
        assert!(projected.monitor.is_none());

        let configuration = projected.configuration_ui.unwrap();
        assert_eq!(configuration.package_name, "com.example.transport");
        assert_eq!(configuration.class_name, "com.example.transport.Configure");
        assert_eq!(
            configuration.action.as_deref(),
            Some("android.intent.action.VIEW")
        );
        assert_eq!(
            configuration.data_uri.as_deref(),
            Some("content://example/config")
        );
        assert_eq!(
            configuration.categories,
            vec!["android.intent.category.DEFAULT"]
        );
        assert_eq!(configuration.flags, i32::MIN);
        assert_eq!(
            projected.data_management_ui.unwrap().class_name,
            "com.example.transport.Manage"
        );
    }

    #[test]
    fn catalog_schedule_policy_and_monitor_event_keep_transport_values() {
        let catalog = NativeBackupRestoreCatalog {
            r#availableRestoreSets: vec![NativeBackupRestoreSet {
                r#name: Some("daily".to_owned()),
                r#device: Some("device".to_owned()),
                r#token: 42,
                r#transportFlags: i32::MIN | 1,
            }],
            r#currentRestoreSetToken: 42,
        };
        let projected_catalog = restore_catalog_from_wire(&catalog).unwrap();
        assert_eq!(projected_catalog.current_restore_set_token, 42);
        assert_eq!(projected_catalog.available_restore_sets.len(), 1);
        assert_eq!(
            projected_catalog.available_restore_sets[0].name.as_deref(),
            Some("daily")
        );
        assert_eq!(
            projected_catalog.available_restore_sets[0].transport_flags,
            BackupTransportCapabilities(i32::MIN | 1)
        );

        let schedule = schedule_from_wire(&NativeBackupTransportSchedule {
            r#keyValueBackupDelayMillis: -7,
            r#fullBackupDelayMillis: i64::MAX,
        })
        .unwrap();
        assert_eq!(schedule.key_value_backup_delay_millis, -7);
        assert_eq!(schedule.full_backup_delay_millis, i64::MAX);

        let policy = policy_from_wire(&NativeBackupTransportPolicy {
            r#eligible: true,
            r#quotaBytes: -1005,
        })
        .unwrap();
        assert!(policy.eligible);
        assert_eq!(policy.quota_bytes, -1005);

        let event = monitor_event_to_wire(BackupTransportMonitorEvent {
            event_id: 3,
            category: 4,
            operation_type: 5,
            package_name: Some("com.example.app".to_owned()),
            package_version: 6,
            cancel_all: true,
            illegal_key: Some("bad-key".to_owned()),
            preflight_error: -1005,
            exception_text: Some("quota".to_owned()),
            restore_version: 7,
            restore_anyway: true,
            policy_allows_apks: false,
            manifest_package_name: Some("com.example.manifest".to_owned()),
            widget_package_name: Some("com.example.widget".to_owned()),
            old_version: 8,
            data_type_results: vec![BackupMonitorDataTypeResult {
                data_type: "images".to_owned(),
                success_count: 9,
                fail_count: 10,
                total_size_bytes: 11,
                errors: vec!["bad image".to_owned()],
            }],
        });
        assert_eq!(event.r#eventId, 3);
        assert_eq!(event.r#packageName.as_deref(), Some("com.example.app"));
        assert_eq!(event.r#preflightError, -1005);
        assert_eq!(event.r#dataTypeResults[0].r#dataType, "images");
        assert_eq!(event.r#dataTypeResults[0].r#errors, vec!["bad image"]);
    }

    #[test]
    fn restore_catalog_rejects_negative_wire_tokens() {
        let catalog = NativeBackupRestoreCatalog {
            r#availableRestoreSets: Vec::new(),
            r#currentRestoreSetToken: -1,
        };
        assert!(restore_catalog_from_wire(&catalog).is_err());
    }

    #[test]
    fn restore_description_rejects_missing_package_and_unknown_type() {
        let mut description = NativeBackupRestoreDescription::default();
        description.r#dataType = RESTORE_DESCRIPTION_KEY_VALUE;
        assert!(restore_description_from_wire(&description).is_err());
        description.r#dataType = 99;
        assert!(restore_description_from_wire(&description).is_err());
    }

    #[test]
    fn restore_description_has_explicit_end_of_catalog_value() {
        let mut description = NativeBackupRestoreDescription::default();
        description.r#dataType = RESTORE_DESCRIPTION_NO_MORE;
        assert_eq!(
            restore_description_from_wire(&description),
            Ok(Some(BackupRestoreDescription::NoMorePackages))
        );
    }

    #[test]
    fn package_projection_rejects_lossy_native_integers() {
        let mut package = BackupTransportPackage {
            package_name: "com.example.backup".to_owned(),
            version_code: i64::MAX as u64 + 1,
            uid: 10_000,
            signer_certificates: Vec::new(),
        };
        assert!(package_to_wire(&package).is_err());

        package.version_code = 1;
        package.uid = i32::MAX as u32 + 1;
        assert!(package_to_wire(&package).is_err());
    }

    #[test]
    fn positive_wire_ids_fail_closed_at_exhaustion() {
        let counter = AtomicU64::new(i64::MAX as u64 + 1);
        assert!(allocate_positive(&counter, "test").is_err());
    }

    #[test]
    fn backup_pass_and_full_session_ids_are_positive_and_independent() {
        assert!(require_positive(0, "backup pass").is_err());
        assert!(require_positive(-1, "full backup session").is_err());
        assert!(require_distinct_backup_ids(101, 101).is_err());
        assert!(require_distinct_backup_ids(101, 202).is_ok());
    }
}
