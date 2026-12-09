// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Settings-owned production handoff for the ContentProvider and raw owner Binders.
//!
//! APP business callbacks, raw `settings`/DeviceConfig shell Binders and typed read
//! extension use the same in-process `NativeSettingsProvider` authority. The same
//! ContentProvider superclass/Transport/BulkCursor/Parcel remain in Framework;
//! publication stays with real ActivityThread/AMS and ServiceManager call sites.

mod content_provider;
mod legacy_device_config;
mod legacy_settings;
mod system_process_host;
pub use system_process_host::startup_boundary as settings_provider_startup_boundary;

pub use content_provider::{
    DeviceConfigPackageAuthority as SettingsProviderPackageAuthority,
    DeviceConfigPermissionAuthority as SettingsProviderPermissionAuthority,
    DeviceConfigWriteAllowlistAuthority, NativeSettingsContentDependencies,
    SettingsIncomingUserAuthority, SettingsMutationEffect, SettingsMutationOperation,
    SettingsMutationPolicyAuthority, SettingsMutationPublicationAuthority,
    SettingsPublicationTable,
};
pub use legacy_settings::{
    NativeSettingsServiceDependencies, SettingsShellCurrentUserAuthority,
    SettingsShellUserAuthority,
};
pub use system_process_host::{
    NativeSettingsProviderSystemProcessDependencies, NativeSettingsProviderSystemProcessHost,
    SettingsRegistryStartup, SettingsUserRestrictionsListener, SettingsStartupBroadcastListener,
};

use binder::{BinderFeatures, ExceptionCode, Interface, SpIBinder, Status, Strong};
use native_binder_process::BinderTransactionContext;
use native_settings_provider::{
    NativeSettingsProvider, NativeSettingsProviderPublishedProjections, SettingValue,
};
use native_settings_provider_read_aidl::aidl::com::android::providers::settings::nativesettings::INativeDeviceConfigRead::{
    BnNativeDeviceConfigRead, INativeDeviceConfigRead,
};
use native_settings_provider_read_aidl::aidl::com::android::providers::settings::nativesettings::NativeDeviceConfigProperties::NativeDeviceConfigProperties;
use native_settings_provider_read_aidl::aidl::com::android::providers::settings::nativesettings::NativeDeviceConfigProperty::NativeDeviceConfigProperty;
use native_settings_provider_read_aidl::aidl::com::android::providers::settings::nativesettings::NativeDeviceConfigValue::NativeDeviceConfigValue;
use std::sync::Arc;

pub use content_provider::NativeSettingsContentProvider;
use legacy_device_config::NativeLegacyDeviceConfigService;
use legacy_settings::NativeLegacySettingsService;

/// AOSP ServiceManager name of SettingsProvider's raw System/Global/Secure shell/dump Binder.
pub const SETTINGS_SERVICE_NAME: &str = "settings";
/// AOSP ServiceManager name of SettingsProvider's raw DeviceConfig shell Binder.
pub const DEVICE_CONFIG_SERVICE_NAME: &str = "device_config";
/// Permission required to read a non-public DeviceConfig namespace.
pub const READ_DEVICE_CONFIG_PERMISSION: &str = "android.permission.READ_DEVICE_CONFIG";
const PER_USER_RANGE: u32 = 100_000;
const ROOT_APP_ID: u32 = 0;
const SYSTEM_APP_ID: u32 = 1_000;
const SHELL_APP_ID: u32 = 2_000;
const ROOT_PACKAGE: &str = "root";
const SHELL_PACKAGE: &str = "com.android.shell";
const PUBLIC_NAMESPACES: [&str; 8] = [
    "textclassifier",
    "runtime",
    "statsd_java",
    "statsd_java_boot",
    "selection_toolbar",
    "autofill",
    "device_policy_manager",
    "content_capture",
];

extern "C" {
    fn native_settings_provider_set_binder_extension(
        binder: *mut binder::unstable_api::AIBinder,
        extension: *mut binder::unstable_api::AIBinder,
    ) -> i32;
}

/// Real READ_DEVICE_CONFIG/public-namespace decision supplied by the Permission and
/// ConfigInfrastructure owners at system_server composition.
pub trait DeviceConfigReadAuthorizer: Send + Sync + 'static {
    /// Returns true for a permitted caller, false for Android's SecurityException path, and an
    /// error only when the real permission/config authority itself is unavailable.
    fn can_read(
        &self,
        calling_pid: i32,
        calling_uid: u32,
        calling_package: &str,
        namespace: &str,
    ) -> Result<bool, String>;
}

/// AMS/Permission's live component-permission decision used by Context permission checks.
pub trait DeviceConfigPermissionAuthority: Send + Sync + 'static {
    /// Mirrors `Context.checkPermission(permission, pid, uid)`.
    fn check_permission(
        &self,
        permission: &str,
        calling_pid: i32,
        calling_uid: u32,
    ) -> Result<bool, String>;
}

/// Package's live UID ownership decision for the ContentProvider attribution package.
pub trait DeviceConfigPackageAuthority: Send + Sync + 'static {
    /// Returns whether this installed package is a current member of the exact Android UID.
    fn package_belongs_to_uid(&self, package_name: &str, calling_uid: u32) -> Result<bool, String>;
}

/// Production API-34 DeviceConfig read authorizer.
///
/// Package attribution is validated before permission/public-namespace evaluation, matching the
/// ContentProvider transport boundary. Root and shell use the exact package names synthesized by
/// `SettingsProvider.resolveCallingPackage`; every installed/shared UID, including system UID,
/// is delegated to Package without retaining a package snapshot.
pub struct NativeDeviceConfigReadAuthorizer {
    permissions: Arc<dyn DeviceConfigPermissionAuthority>,
    packages: Arc<dyn DeviceConfigPackageAuthority>,
}

impl NativeDeviceConfigReadAuthorizer {
    /// Creates a live read decision from the Permission and Package owner projections.
    pub fn new(
        permissions: Arc<dyn DeviceConfigPermissionAuthority>,
        packages: Arc<dyn DeviceConfigPackageAuthority>,
    ) -> Self {
        Self {
            permissions,
            packages,
        }
    }

    fn package_matches_uid(&self, calling_package: &str, calling_uid: u32) -> Result<bool, String> {
        match calling_uid % PER_USER_RANGE {
            ROOT_APP_ID => Ok(calling_package == ROOT_PACKAGE),
            SHELL_APP_ID => Ok(calling_package == SHELL_PACKAGE),
            _ => self
                .packages
                .package_belongs_to_uid(calling_package, calling_uid),
        }
    }
}

impl DeviceConfigReadAuthorizer for NativeDeviceConfigReadAuthorizer {
    fn can_read(
        &self,
        calling_pid: i32,
        calling_uid: u32,
        calling_package: &str,
        namespace: &str,
    ) -> Result<bool, String> {
        if !self.package_matches_uid(calling_package, calling_uid)? {
            return Ok(false);
        }
        let app_id = calling_uid % PER_USER_RANGE;
        if app_id == ROOT_APP_ID || app_id == SYSTEM_APP_ID {
            return Ok(true);
        }
        let has_permission = self.permissions.check_permission(
            READ_DEVICE_CONFIG_PERMISSION,
            calling_pid,
            calling_uid,
        )?;
        Ok(has_permission || PUBLIC_NAMESPACES.contains(&namespace))
    }
}

struct NativeDeviceConfigReadService {
    endpoint_id: u64,
    authority: NativeSettingsProvider,
    authorizer: Arc<dyn DeviceConfigReadAuthorizer>,
}

impl Interface for NativeDeviceConfigReadService {}

impl NativeDeviceConfigReadService {
    fn enforce_read(&self, namespace: &str, calling_package: &str) -> binder::Result<()> {
        self.authority
            .require_initialized_provider_endpoint(self.endpoint_id)
            .map_err(|error| illegal_state(error.to_string()))?;
        let transaction = BinderTransactionContext::capture();
        match self.authorizer.can_read(
            transaction.calling_pid(),
            transaction.calling_uid(),
            calling_package,
            namespace,
        ) {
            Ok(true) => Ok(()),
            Ok(false) => Err(Status::new_exception_str(
                ExceptionCode::SECURITY,
                Some(format!(
                    "Permission denial: package {calling_package:?} cannot read DeviceConfig namespace {namespace:?}; attribution must match its Binder UID and non-public namespaces require READ_DEVICE_CONFIG"
                )),
            )),
            Err(error) => Err(illegal_state(format!(
                "DeviceConfig read authorization failed: {error}"
            ))),
        }
    }
}

impl INativeDeviceConfigRead for NativeDeviceConfigReadService {
    fn r#readProperty(
        &self,
        namespace: &str,
        name: &str,
        calling_package: &str,
    ) -> binder::Result<NativeDeviceConfigValue> {
        self.enforce_read(namespace, calling_package)?;
        let snapshot = self
            .authority
            .device_config_read_snapshot(namespace, name)
            .map_err(|error| illegal_state(error.to_string()))?;
        let generation = i64::try_from(snapshot.generation()).map_err(|_| {
            illegal_state("DeviceConfig namespace generation exceeded signed Binder range")
        })?;
        Ok(match snapshot.into_value() {
            SettingValue::Absent => NativeDeviceConfigValue {
                r#generation,
                r#present: false,
                r#value: None,
            },
            SettingValue::Present(value) => NativeDeviceConfigValue {
                r#generation,
                r#present: true,
                r#value,
            },
        })
    }

    fn r#getLong(
        &self,
        namespace: &str,
        name: &str,
        default_value: i64,
        calling_package: &str,
    ) -> binder::Result<i64> {
        self.enforce_read(namespace, calling_package)?;
        self.authority
            .device_config_get_long(namespace, name, default_value)
            .map_err(|error| illegal_state(error.to_string()))
    }

    fn r#readProperties(
        &self,
        namespace: &str,
        names: &[String],
        calling_package: &str,
    ) -> binder::Result<NativeDeviceConfigProperties> {
        self.enforce_read(namespace, calling_package)?;
        let names = names.iter().map(String::as_str).collect::<Vec<_>>();
        let properties = self
            .authority
            .device_config_get_properties(namespace, &names)
            .map_err(|error| illegal_state(error.to_string()))?;
        device_config_properties_to_wire(properties)
    }


}

fn device_config_properties_to_wire(
    properties: native_settings_provider::DeviceConfigProperties,
) -> binder::Result<NativeDeviceConfigProperties> {
    let generation = i64::try_from(properties.generation()).map_err(|_| {
        illegal_state("DeviceConfig namespace generation exceeded signed Binder range")
    })?;
    Ok(NativeDeviceConfigProperties {
        r#namespace: properties.namespace().to_owned(),
        r#generation,
        r#properties: properties
            .values()
            .iter()
            .map(|(name, value)| NativeDeviceConfigProperty {
                r#name: name.clone(),
                r#value: value.clone(),
            })
            .collect(),
    })
}

/// Strong lifetime for the typed extension retained by the legacy raw Binder.
#[must_use = "system_server must retain this with the published device_config Binder"]
pub struct NativeDeviceConfigReadExtension {
    /// Typed local endpoint also retained by `AIBinder_setExtension`.
    pub interface: Strong<dyn INativeDeviceConfigRead>,
}

struct SettingsProviderReadAuthorizer {
    permissions: Arc<dyn content_provider::DeviceConfigPermissionAuthority>,
    packages: Arc<dyn content_provider::DeviceConfigPackageAuthority>,
}

impl DeviceConfigReadAuthorizer for SettingsProviderReadAuthorizer {
    fn can_read(
        &self,
        calling_pid: i32,
        calling_uid: u32,
        calling_package: &str,
        namespace: &str,
    ) -> Result<bool, String> {
        let app_id = calling_uid % PER_USER_RANGE;
        let package_matches = match app_id {
            ROOT_APP_ID => calling_package == ROOT_PACKAGE,
            SHELL_APP_ID => calling_package == SHELL_PACKAGE,
            _ => self
                .packages
                .package_belongs_to_uid(calling_package, calling_uid)?,
        };
        if !package_matches {
            return Ok(false);
        }
        if app_id == ROOT_APP_ID || app_id == SYSTEM_APP_ID {
            return Ok(true);
        }
        let has_permission = self.permissions.check_permission(
            READ_DEVICE_CONFIG_PERMISSION,
            calling_pid,
            calling_uid,
        )?;
        Ok(has_permission || PUBLIC_NAMESPACES.contains(&namespace))
    }
}

/// Owner-local handles constructed before ActivityThread/AMS publish SettingsProvider.
///
/// All handles share the supplied, already-open [`NativeSettingsProvider`] authority. The host
/// must retain this object for the lifetime of all publications and call
/// [`UnpublishedNativeSettingsProviderEndpoint::detach`] before AMS removes the provider record.
#[must_use = "the SettingsProvider host must retain the unpublished endpoint handoff"]
pub struct UnpublishedNativeSettingsProviderEndpoint {
    endpoint_id: u64,
    authority: NativeSettingsProvider,
    content_provider: Arc<NativeSettingsContentProvider>,
    settings_binder: SpIBinder,
    device_config_binder: SpIBinder,
    _legacy_settings: NativeLegacySettingsService,
    _legacy_device_config: NativeLegacyDeviceConfigService,
    _device_config_read_extension: NativeDeviceConfigReadExtension,
}

impl UnpublishedNativeSettingsProviderEndpoint {
    /// Returns the exact nonzero identity allocated for this local provider transport.
    pub fn endpoint_id(&self) -> u64 {
        self.endpoint_id
    }

    /// Returns the one typed ContentProvider endpoint for ActivityThread/AMS publication.
    pub fn content_provider(&self) -> Arc<NativeSettingsContentProvider> {
        self.content_provider.clone()
    }

    /// Returns a strong reference to the local raw Binder for the `settings` service name.
    pub fn settings_binder(&self) -> SpIBinder {
        self.settings_binder.clone()
    }

    /// Returns a strong reference to the local raw Binder for the `device_config` service name.
    ///
    /// Its typed read extension is already attached. This method neither calls ServiceManager nor
    /// acknowledges the incomplete SettingsProvider publication.
    pub fn device_config_binder(&self) -> SpIBinder {
        self.device_config_binder.clone()
    }

    /// Returns whether the provider endpoint remains attached to this authority generation.
    pub fn is_alive(&self) -> bool {
        self.content_provider.is_alive()
    }

    /// Acknowledges the complete API-34 publication only after Integration has published the
    /// ContentProvider plus both raw owner Binders under `settings` and `device_config`.
    ///
    /// This is one-shot in the underlying authority. Calling it early is a host lifecycle error;
    /// callers must not expose the returned Role/Package projections before all three handles are
    /// visible through their real ActivityThread/AMS and ServiceManager paths.
    pub fn acknowledge_publication(
        &self,
    ) -> Result<
        NativeSettingsProviderPublishedProjections,
        native_settings_provider::SettingsReadError,
    > {
        self.authority
            .complete_provider_publication(self.endpoint_id)
    }

    /// Marks the exact local provider endpoint dead before AMS removes its provider record.
    ///
    /// Existing ContentProvider handles subsequently fail with `ProviderDead`; Settings-owned
    /// projections also fail closed if this endpoint had previously reached full publication.
    pub fn detach(&self) {
        self.content_provider.detach();
    }
}

/// Composes the API-34 ContentProvider and raw `settings`/`device_config` endpoints from one live
/// Settings authority without publishing any handle.
///
/// `endpoint_id` must be the nonzero Binder-object identity that AMS will associate with the
/// ContentProvider. `dependencies` are live adapters to their
/// original owners; this function does not snapshot Package, Permission, User, AppOps, or
/// notification state and creates no thread. The component's `onCreate` attaches the original
/// background and main schedulers to this same authority before initialization and publication.
pub fn compose_unpublished_settings_provider_endpoint(
    endpoint_id: u64,
    authority: NativeSettingsProvider,
    dependencies: NativeSettingsContentDependencies,
    settings_service_dependencies: NativeSettingsServiceDependencies,
) -> binder::Result<UnpublishedNativeSettingsProviderEndpoint> {
    let debuggable = authority.is_debuggable();
    let settings_permissions = dependencies.permissions.clone();
    let read_authorizer: Arc<dyn DeviceConfigReadAuthorizer> =
        Arc::new(SettingsProviderReadAuthorizer {
            permissions: dependencies.permissions.clone(),
            packages: dependencies.packages.clone(),
        });
    let content_provider = Arc::new(
        NativeSettingsContentProvider::new(
            endpoint_id,
            authority.clone(),
            dependencies,
            debuggable,
        )
        .map_err(|error| illegal_state(error.to_string()))?,
    );
    let device_config_provider = content_provider.device_config_provider();
    let legacy_settings = NativeLegacySettingsService::new(
        content_provider.clone(),
        settings_permissions,
        settings_service_dependencies.current_user,
        settings_service_dependencies.users,
    )
    .map_err(illegal_state)?;
    let settings_binder = legacy_settings.acquire_binder().map_err(illegal_state)?;
    let legacy_device_config =
        NativeLegacyDeviceConfigService::new(device_config_provider).map_err(illegal_state)?;
    let device_config_binder = legacy_device_config
        .acquire_binder()
        .map_err(illegal_state)?;
    let device_config_read_extension = attach_device_config_read_extension(
        &device_config_binder,
        endpoint_id,
        authority.clone(),
        read_authorizer,
    )?;
    Ok(UnpublishedNativeSettingsProviderEndpoint {
        endpoint_id,
        authority,
        content_provider,
        settings_binder,
        device_config_binder,
        _legacy_settings: legacy_settings,
        _legacy_device_config: legacy_device_config,
        _device_config_read_extension: device_config_read_extension,
    })
}

/// Attaches the typed read endpoint to the real local legacy `device_config` Binder.
///
/// The supplied Binder must be the Settings owner object that system_server will publish under
/// `device_config`, and `endpoint_id` must be the same nonzero ContentProvider identity that
/// ActivityThread will publish. This function neither constructs a no-op legacy facade nor calls
/// ServiceManager itself.
pub fn attach_device_config_read_extension(
    legacy_device_config: &SpIBinder,
    endpoint_id: u64,
    authority: NativeSettingsProvider,
    authorizer: Arc<dyn DeviceConfigReadAuthorizer>,
) -> binder::Result<NativeDeviceConfigReadExtension> {
    if endpoint_id == 0 {
        return Err(illegal_state(
            "device_config extension requires the nonzero SettingsProvider endpoint identity",
        ));
    }
    if legacy_device_config.is_remote() {
        return Err(illegal_state(
            "device_config extension must be attached before publishing its local legacy Binder",
        ));
    }
    let extension = BnNativeDeviceConfigRead::new_binder(
        NativeDeviceConfigReadService {
            endpoint_id,
            authority,
            authorizer,
        },
        BinderFeatures::default(),
    );
    let extension_binder = extension.as_binder();
    let status = unsafe {
        // Both wrappers retain live local strong references. AIBinder_setExtension borrows the
        // pointers and retains the extension without consuming either Rust handle.
        native_settings_provider_set_binder_extension(
            legacy_device_config.as_raw(),
            extension_binder.as_raw(),
        )
    };
    if status == 0 {
        Ok(NativeDeviceConfigReadExtension {
            interface: extension,
        })
    } else {
        Err(Status::from(status))
    }
}

fn illegal_state(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message.into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    struct Permissions(Result<bool, &'static str>);

    impl DeviceConfigPermissionAuthority for Permissions {
        fn check_permission(
            &self,
            permission: &str,
            _calling_pid: i32,
            _calling_uid: u32,
        ) -> Result<bool, String> {
            assert_eq!(permission, READ_DEVICE_CONFIG_PERMISSION);
            self.0.map_err(str::to_owned)
        }
    }

    struct Packages(BTreeSet<(String, u32)>);

    impl DeviceConfigPackageAuthority for Packages {
        fn cache_system_packages(&self) -> Result<(), String> { Ok(()) }
        fn package_belongs_to_uid(
            &self,
            package_name: &str,
            calling_uid: u32,
        ) -> Result<bool, String> {
            Ok(self.0.contains(&(package_name.to_owned(), calling_uid)))
        }
    }

    fn authorizer(permission: Result<bool, &'static str>) -> NativeDeviceConfigReadAuthorizer {
        NativeDeviceConfigReadAuthorizer::new(
            Arc::new(Permissions(permission)),
            Arc::new(Packages(BTreeSet::from([
                ("android".to_owned(), 1_000),
                ("com.example.reader".to_owned(), 10_123),
            ]))),
        )
    }

    #[test]
    fn authorizer_matches_api34_identity_permission_and_public_namespace_order() {
        let denied = authorizer(Ok(false));
        assert!(denied.can_read(31, 0, "root", "privacy").unwrap());
        assert!(denied.can_read(31, 1_000, "android", "privacy").unwrap());
        assert!(!denied
            .can_read(31, 1_000, "com.example.reader", "privacy")
            .unwrap());
        assert!(denied
            .can_read(31, 10_123, "com.example.reader", "runtime")
            .unwrap());
        assert!(!denied
            .can_read(31, 10_123, "com.example.reader", "privacy")
            .unwrap());
        assert!(!denied
            .can_read(31, 10_123, "spoofed.package", "runtime")
            .unwrap());

        let granted = authorizer(Ok(true));
        assert!(granted
            .can_read(31, 10_123, "com.example.reader", "privacy")
            .unwrap());
        assert!(granted
            .can_read(31, 2_000, "com.android.shell", "privacy")
            .unwrap());
    }

    #[test]
    fn public_namespace_still_fails_closed_when_permission_authority_dies() {
        let unavailable = authorizer(Err("permission owner unavailable"));
        assert_eq!(
            unavailable.can_read(31, 10_123, "com.example.reader", "runtime"),
            Err("permission owner unavailable".to_owned())
        );
    }
}
