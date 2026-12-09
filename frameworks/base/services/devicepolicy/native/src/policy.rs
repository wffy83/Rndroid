// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 DevicePolicy policy-definition and persisted-property schemas.
//!
//! This module is deliberately owner-local.  It is a mechanical representation of
//! `PolicyDefinition`, `DevicePolicyIdentifiers`, `ActiveAdmin`, and `DevicePolicyData`; it does
//! not provide a shared settings framework.

use super::{
    DevicePolicyError, DevicePolicyPersistableBundle, DevicePolicyPersistableValue,
    DevicePolicyProperty, DevicePolicyPropertyValue, DevicePolicyTrustAgent,
};
use std::collections::BTreeSet;

pub(crate) const USER_RESTRICTION_PREFIX: &str = "userRestriction_";
pub(crate) const ENGINE_KEY_SEPARATOR: char = '\u{001f}';
/// Separates the two fields of Android's `PackagePermissionPolicyKey` inside the owner-local
/// Binder request.  It is never written to XML: persistence restores the real `package-name` and
/// `permission-name` attributes independently.
pub(crate) const PACKAGE_PERMISSION_ARGUMENT_SEPARATOR: char = '\u{001e}';
/// `DevicePolicyManagerService.MAX_POLICY_STRING_LENGTH`, measured in Java UTF-16 code units.
const MAX_POLICY_STRING_LENGTH: usize = 65_535;
/// `DevicePolicyManagerService.MAX_PACKAGE_NAME_LENGTH`.
const MAX_POLICY_PACKAGE_NAME_LENGTH: usize = 223;

pub(crate) const AUTO_TIMEZONE: &str = "autoTimezone";
pub(crate) const PERMISSION_GRANT: &str = "permissionGrant";
pub(crate) const LOCK_TASK: &str = "lockTask";
pub(crate) const USER_CONTROL_DISABLED_PACKAGES: &str = "userControlDisabledPackages";
pub(crate) const PERSISTENT_PREFERRED_ACTIVITY: &str = "persistentPreferredActivity";
pub(crate) const PACKAGE_UNINSTALL_BLOCKED: &str = "packageUninstallBlocked";
pub(crate) const APPLICATION_RESTRICTIONS: &str = "applicationRestrictions";
pub(crate) const RESET_PASSWORD_TOKEN: &str = "resetPasswordToken";
pub(crate) const KEYGUARD_DISABLED_FEATURES: &str = "keyguardDisabledFeatures";
pub(crate) const APPLICATION_HIDDEN: &str = "applicationHidden";
pub(crate) const ACCOUNT_MANAGEMENT_DISABLED: &str = "accountManagementDisabled";
pub(crate) const PERMITTED_INPUT_METHODS: &str = "permittedInputMethods";
pub(crate) const SCREEN_CAPTURE_DISABLED: &str = "screenCaptureDisabled";
pub(crate) const PERSONAL_APPS_SUSPENDED: &str = "personalAppsSuspended";

pub(crate) const FLAG_GLOBAL_ONLY: u32 = 1;
pub(crate) const FLAG_LOCAL_ONLY: u32 = 1 << 1;
pub(crate) const FLAG_INHERITABLE: u32 = 1 << 2;
pub(crate) const FLAG_NON_COEXISTABLE: u32 = 1 << 3;
pub(crate) const FLAG_USER_RESTRICTION: u32 = 1 << 4;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PropertyKind {
    Boolean,
    Integer,
    Long,
    String,
    Strings,
    Component,
    Bundle,
    Bundles,
    TrustAgents,
    PersistableBundle,
}

/// Exact `PolicyKey` shapes in Android 14.  The native request keeps its one opaque argument only
/// at the Binder edge; before persistence it is validated into one of these finite AOSP forms.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum EngineKeyArgumentKind {
    None,
    Package,
    AccountType,
    PackagePermission,
    IntentFilter,
}

/// The original Android owner which consumes one persisted DevicePolicy field family after the
/// DevicePolicy transaction commits.  This is deliberately a finite DevicePolicy-local routing
/// table, not a cross-service property bus.  Keeping the grouping here makes every accepted XML
/// field account for its original authority before a Binder adapter can hand it off.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum PropertyDomain {
    PasswordAndKeyguard,
    CertificateState,
    Permission,
    Logging,
    Networking,
    PackageAndUser,
    Provisioning,
    StatusBar,
    Organization,
    OwnerRecords,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Resolution {
    MostRecent,
    TrueMoreRestrictive,
    /// `MostRestrictive(DENIED, GRANTED, DEFAULT)` used only by permissionGrant.
    PermissionGrantMostRestrictive,
    FlagUnion,
    StringSetUnion,
    TopPriority,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct EngineDefinition {
    pub(crate) value_kind: PropertyKind,
    pub(crate) resolution: Resolution,
    pub(crate) flags: u32,
    pub(crate) key_argument_kind: EngineKeyArgumentKind,
}

impl EngineDefinition {
    pub(crate) fn global_only(self) -> bool {
        self.flags & FLAG_GLOBAL_ONLY != 0
    }

    pub(crate) fn local_only(self) -> bool {
        self.flags & FLAG_LOCAL_ONLY != 0
    }

    pub(crate) fn inheritable(self) -> bool {
        self.flags & FLAG_INHERITABLE != 0
    }

    pub(crate) fn non_coexistable(self) -> bool {
        self.flags & FLAG_NON_COEXISTABLE != 0
    }

    pub(crate) fn user_restriction(self) -> bool {
        self.flags & FLAG_USER_RESTRICTION != 0
    }
}

/// The Android 14 `PolicyDefinition` set.  Parameterised definitions retain their canonical
/// identifier and receive the parameter in `DevicePolicyEngineRequest::key_argument`.
pub(crate) fn engine_definition(identifier: &str) -> Option<EngineDefinition> {
    if identifier.starts_with(USER_RESTRICTION_PREFIX) {
        let restriction = identifier.trim_start_matches(USER_RESTRICTION_PREFIX);
        if restriction.is_empty() || !supported_user_restriction(restriction) {
            return None;
        }
        return Some(EngineDefinition {
            value_kind: PropertyKind::Boolean,
            resolution: Resolution::TrueMoreRestrictive,
            flags: user_restriction_flags(restriction) | FLAG_USER_RESTRICTION | FLAG_INHERITABLE,
            key_argument_kind: EngineKeyArgumentKind::None,
        });
    }
    let definition = match identifier {
        AUTO_TIMEZONE => EngineDefinition {
            value_kind: PropertyKind::Boolean,
            resolution: Resolution::TrueMoreRestrictive,
            flags: FLAG_GLOBAL_ONLY,
            key_argument_kind: EngineKeyArgumentKind::None,
        },
        PERMISSION_GRANT => EngineDefinition {
            value_kind: PropertyKind::Integer,
            resolution: Resolution::PermissionGrantMostRestrictive,
            flags: FLAG_LOCAL_ONLY,
            key_argument_kind: EngineKeyArgumentKind::PackagePermission,
        },
        LOCK_TASK => EngineDefinition {
            value_kind: PropertyKind::Bundle,
            resolution: Resolution::TopPriority,
            flags: FLAG_LOCAL_ONLY,
            key_argument_kind: EngineKeyArgumentKind::None,
        },
        USER_CONTROL_DISABLED_PACKAGES => EngineDefinition {
            value_kind: PropertyKind::Strings,
            resolution: Resolution::StringSetUnion,
            flags: 0,
            key_argument_kind: EngineKeyArgumentKind::None,
        },
        PERSISTENT_PREFERRED_ACTIVITY => EngineDefinition {
            value_kind: PropertyKind::Component,
            resolution: Resolution::TopPriority,
            flags: FLAG_LOCAL_ONLY,
            key_argument_kind: EngineKeyArgumentKind::IntentFilter,
        },
        PACKAGE_UNINSTALL_BLOCKED => EngineDefinition {
            value_kind: PropertyKind::Boolean,
            resolution: Resolution::TrueMoreRestrictive,
            flags: FLAG_LOCAL_ONLY,
            key_argument_kind: EngineKeyArgumentKind::Package,
        },
        APPLICATION_RESTRICTIONS => EngineDefinition {
            value_kind: PropertyKind::Bundle,
            resolution: Resolution::MostRecent,
            flags: FLAG_LOCAL_ONLY | FLAG_NON_COEXISTABLE,
            key_argument_kind: EngineKeyArgumentKind::Package,
        },
        RESET_PASSWORD_TOKEN => EngineDefinition {
            value_kind: PropertyKind::Long,
            resolution: Resolution::MostRecent,
            flags: FLAG_LOCAL_ONLY | FLAG_NON_COEXISTABLE,
            key_argument_kind: EngineKeyArgumentKind::None,
        },
        KEYGUARD_DISABLED_FEATURES => EngineDefinition {
            value_kind: PropertyKind::Integer,
            resolution: Resolution::FlagUnion,
            flags: FLAG_LOCAL_ONLY,
            key_argument_kind: EngineKeyArgumentKind::None,
        },
        APPLICATION_HIDDEN => EngineDefinition {
            value_kind: PropertyKind::Boolean,
            resolution: Resolution::TrueMoreRestrictive,
            flags: FLAG_LOCAL_ONLY | FLAG_INHERITABLE,
            key_argument_kind: EngineKeyArgumentKind::Package,
        },
        ACCOUNT_MANAGEMENT_DISABLED => EngineDefinition {
            value_kind: PropertyKind::Boolean,
            resolution: Resolution::TrueMoreRestrictive,
            flags: FLAG_LOCAL_ONLY | FLAG_INHERITABLE,
            key_argument_kind: EngineKeyArgumentKind::AccountType,
        },
        PERMITTED_INPUT_METHODS => EngineDefinition {
            value_kind: PropertyKind::Strings,
            resolution: Resolution::MostRecent,
            flags: FLAG_LOCAL_ONLY | FLAG_INHERITABLE,
            key_argument_kind: EngineKeyArgumentKind::None,
        },
        SCREEN_CAPTURE_DISABLED => EngineDefinition {
            value_kind: PropertyKind::Boolean,
            resolution: Resolution::TrueMoreRestrictive,
            flags: FLAG_INHERITABLE,
            key_argument_kind: EngineKeyArgumentKind::None,
        },
        PERSONAL_APPS_SUSPENDED => EngineDefinition {
            value_kind: PropertyKind::Boolean,
            resolution: Resolution::MostRecent,
            flags: FLAG_LOCAL_ONLY | FLAG_INHERITABLE,
            key_argument_kind: EngineKeyArgumentKind::None,
        },
        _ => return None,
    };
    Some(definition)
}

pub(crate) fn property_kind(value: &DevicePolicyPropertyValue) -> PropertyKind {
    match value {
        DevicePolicyPropertyValue::Boolean(_) => PropertyKind::Boolean,
        DevicePolicyPropertyValue::Integer(_) => PropertyKind::Integer,
        DevicePolicyPropertyValue::Long(_) => PropertyKind::Long,
        DevicePolicyPropertyValue::String(_) => PropertyKind::String,
        DevicePolicyPropertyValue::Strings(_) => PropertyKind::Strings,
        DevicePolicyPropertyValue::Component(_) => PropertyKind::Component,
        DevicePolicyPropertyValue::Bundle(_) => PropertyKind::Bundle,
        DevicePolicyPropertyValue::Bundles(_) => PropertyKind::Bundles,
        DevicePolicyPropertyValue::TrustAgents(_) => PropertyKind::TrustAgents,
        DevicePolicyPropertyValue::PersistableBundle(_) => PropertyKind::PersistableBundle,
    }
}

pub(crate) fn engine_storage_key(identifier: &str, key_argument: Option<&str>) -> String {
    match key_argument {
        Some(argument) => format!("{identifier}{ENGINE_KEY_SEPARATOR}{argument}"),
        None => identifier.to_owned(),
    }
}

pub(crate) fn split_engine_storage_key(key: &str) -> (String, Option<String>) {
    match key.split_once(ENGINE_KEY_SEPARATOR) {
        Some((identifier, argument)) => (identifier.to_owned(), Some(argument.to_owned())),
        None => (key.to_owned(), None),
    }
}

pub(crate) fn validate_engine_value(
    definition: EngineDefinition,
    key_argument: Option<&str>,
    value: Option<&DevicePolicyPropertyValue>,
) -> Result<(), DevicePolicyError> {
    validate_engine_key_argument(definition.key_argument_kind, key_argument)?;
    validate_engine_value_shape(definition, value)
}

/// Validates only the serializer shape of a policy value.  XML readers have already restored the
/// corresponding `PolicyKey` before they decode its value, so requiring the key argument a
/// second time would incorrectly reject every parameterised Android policy during recovery.
pub(crate) fn validate_engine_value_shape(
    definition: EngineDefinition,
    value: Option<&DevicePolicyPropertyValue>,
) -> Result<(), DevicePolicyError> {
    if let Some(value) = value {
        if property_kind(value) != definition.value_kind {
            return Err(DevicePolicyError::IllegalArgument(
                "DevicePolicy policy value has the wrong Android 14 serializer type".to_owned(),
            ));
        }
    }
    Ok(())
}

fn validate_engine_key_argument(
    kind: EngineKeyArgumentKind,
    argument: Option<&str>,
) -> Result<(), DevicePolicyError> {
    let invalid = |message: &str| DevicePolicyError::IllegalArgument(message.to_owned());
    match kind {
        EngineKeyArgumentKind::None => {
            if argument.is_some() {
                return Err(invalid(
                    "this Android policy definition has no policy-key argument",
                ));
            }
        }
        EngineKeyArgumentKind::Package
        | EngineKeyArgumentKind::AccountType
        | EngineKeyArgumentKind::IntentFilter => {
            let argument = argument
                .filter(|argument| !argument.is_empty())
                .ok_or_else(|| {
                    invalid("DevicePolicy parameterized policy lacks its key argument")
                })?;
            if argument.contains(ENGINE_KEY_SEPARATOR)
                || argument.contains(PACKAGE_PERMISSION_ARGUMENT_SEPARATOR)
            {
                return Err(invalid(
                    "DevicePolicy policy key argument contains a reserved separator",
                ));
            }
        }
        EngineKeyArgumentKind::PackagePermission => {
            let argument = argument
                .filter(|argument| !argument.is_empty())
                .ok_or_else(|| invalid("permission-grant policy lacks package and permission"))?;
            let Some((package, permission)) = argument.split_once(PACKAGE_PERMISSION_ARGUMENT_SEPARATOR) else {
                return Err(invalid(
                    "permission-grant policy key must contain package and permission",
                ));
            };
            if package.is_empty()
                || permission.is_empty()
                || package.contains(ENGINE_KEY_SEPARATOR)
                || permission.contains(ENGINE_KEY_SEPARATOR)
                || permission.contains(PACKAGE_PERMISSION_ARGUMENT_SEPARATOR)
            {
                return Err(invalid("invalid permission-grant policy key"));
            }
        }
    }
    Ok(())
}

pub(crate) fn package_permission_key_argument(package: &str, permission: &str) -> String {
    format!("{package}{PACKAGE_PERMISSION_ARGUMENT_SEPARATOR}{permission}")
}

pub(crate) fn split_package_permission_key_argument(argument: &str) -> Option<(&str, &str)> {
    let (package, permission) = argument.split_once(PACKAGE_PERMISSION_ARGUMENT_SEPARATOR)?;
    (!package.is_empty() && !permission.is_empty()).then_some((package, permission))
}

pub(crate) fn validate_admin_properties(
    properties: &[DevicePolicyProperty],
) -> Result<(), DevicePolicyError> {
    validate_properties(properties, admin_property_kind, "ActiveAdmin")?;
    for property in properties {
        if property.name == "managed_subscriptions_policy" {
            if let Some(DevicePolicyPropertyValue::Bundle(bundle)) = &property.value {
                if !matches!(bundle.get("policy_type"), Some(super::DevicePolicyValue::Integer(0 | 1))) {
                    return Err(DevicePolicyError::IllegalArgument("Invalid policy type".to_owned()));
                }
            }
        }
    }
    Ok(())
}

pub(crate) fn validate_data_properties(
    properties: &[DevicePolicyProperty],
) -> Result<(), DevicePolicyError> {
    validate_properties(properties, data_property_kind, "DevicePolicyData")
}

pub(crate) fn validate_owner_properties(
    properties: &[DevicePolicyProperty],
) -> Result<(), DevicePolicyError> {
    validate_properties(properties, owner_property_kind, "OwnersData")
}

fn validate_properties(
    properties: &[DevicePolicyProperty],
    schema: fn(&str) -> Option<PropertyKind>,
    record: &str,
) -> Result<(), DevicePolicyError> {
    let mut names = BTreeSet::new();
    for property in properties {
        if property.name.is_empty() || !names.insert(&property.name) {
            return Err(DevicePolicyError::IllegalArgument(format!(
                "{record} property names must be non-empty and unique"
            )));
        }
        let expected = schema(&property.name).ok_or_else(|| {
            DevicePolicyError::IllegalArgument(format!(
                "{property_name:?} is not an Android 14 {record} property",
                property_name = property.name
            ))
        })?;
        if let Some(value) = property.value.as_ref() {
            if property_kind(value) != expected {
                return Err(DevicePolicyError::IllegalArgument(format!(
                    "{} has the wrong Android 14 XML value type",
                    property.name
                )));
            }
            validate_property_contents(value)?;
        }
    }
    Ok(())
}

fn validate_property_contents(value: &DevicePolicyPropertyValue) -> Result<(), DevicePolicyError> {
    match value {
        DevicePolicyPropertyValue::PersistableBundle(bundle) => {
            validate_persistable_bundle(bundle, "PersistableBundle")
        }
        DevicePolicyPropertyValue::TrustAgents(agents) => validate_trust_agents(agents),
        _ => Ok(()),
    }
}

fn validate_trust_agents(agents: &[DevicePolicyTrustAgent]) -> Result<(), DevicePolicyError> {
    let mut components = BTreeSet::new();
    for agent in agents {
        let flattened = agent.component.flatten_to_string();
        if agent.component.package_name().encode_utf16().count() > MAX_POLICY_PACKAGE_NAME_LENGTH {
            return Err(DevicePolicyError::IllegalArgument(
                "trust-agent package name exceeds Android's policy limit".to_owned(),
            ));
        }
        validate_persistable_string(&flattened, "trust-agent name")?;
        if !components.insert(flattened) {
            return Err(DevicePolicyError::IllegalArgument(
                "trust-agent configuration contains a duplicate component".to_owned(),
            ));
        }
        if let Some(options) = agent.options.as_ref() {
            validate_persistable_bundle(options, "trust-agent options")?;
        }
    }
    Ok(())
}

/// Mirrors DPMS's pre-persistence `enforceMaxStringLength(PersistableBundle, ...)` walk.  The
/// typed parcel decoder has already constrained value shapes; this validates the observable
/// length failure before an AtomicFile write is attempted.
pub(crate) fn validate_persistable_bundle(
    bundle: &DevicePolicyPersistableBundle,
    argument: &str,
) -> Result<(), DevicePolicyError> {
    for (key, value) in bundle {
        if key.is_empty() {
            return Err(DevicePolicyError::IllegalArgument(format!(
                "{argument} contains an empty PersistableBundle key"
            )));
        }
        validate_persistable_string(key, argument)?;
        match value {
            DevicePolicyPersistableValue::String(value) => {
                validate_persistable_string(value, argument)?
            }
            DevicePolicyPersistableValue::StringArray(values) => {
                for value in values {
                    validate_persistable_string(value, argument)?;
                }
            }
            DevicePolicyPersistableValue::PersistableBundle(values) => {
                validate_persistable_bundle(values, argument)?
            }
            DevicePolicyPersistableValue::Null
            | DevicePolicyPersistableValue::Boolean(_)
            | DevicePolicyPersistableValue::Integer(_)
            | DevicePolicyPersistableValue::Long(_)
            | DevicePolicyPersistableValue::Double(_)
            | DevicePolicyPersistableValue::BooleanArray(_)
            | DevicePolicyPersistableValue::IntegerArray(_)
            | DevicePolicyPersistableValue::LongArray(_)
            | DevicePolicyPersistableValue::DoubleArray(_) => {}
        }
    }
    Ok(())
}

fn validate_persistable_string(value: &str, argument: &str) -> Result<(), DevicePolicyError> {
    if value.encode_utf16().count() > MAX_POLICY_STRING_LENGTH {
        return Err(DevicePolicyError::IllegalArgument(format!(
            "{argument} contains a string longer than Android's policy limit"
        )));
    }
    Ok(())
}

/// Every `ActiveAdmin.writeToXml` field in Android 14.  Fields represented by a nested Android
/// framework parcelable use a DevicePolicy Bundle/Bundles value rather than a copied framework
/// model.  These spellings intentionally include long-standing AOSP XML typos such as
/// `permitted-accessiblity-services`: disk compatibility is part of the authority contract.
pub(crate) fn admin_property_kind(name: &str) -> Option<PropertyKind> {
    let kind = match name {
        "password-quality"
        | "min-password-length"
        | "min-password-uppercase"
        | "min-password-lowercase"
        | "min-password-letters"
        | "min-password-numeric"
        | "min-password-symbols"
        | "min-password-nonletter"
        | "password-history-length"
        | "max-failed-password-wipe"
        | "disable-keyguard-features"
        | "organization-color"
        | "password-complexity"
        | "nearby-notification-streaming-policy"
        | "nearby-app-streaming-policy"
        | "wifi-min-security"
        | "mte-policy" => PropertyKind::Integer,
        "max-time-to-unlock"
        | "strong-auth-unlock-timeout"
        | "password-expiration-timeout"
        | "password-expiration-date"
        | "profile-max-time-off"
        | "profile-off-deadline"
        | "last-network-logging-notification" => PropertyKind::Long,
        "specifies-global-proxy"
        | "encryption-requested"
        | "disable-camera"
        | "disable-caller-id"
        | "disable-contacts-search"
        | "disable-bt-contacts-sharing"
        | "disable-screen-capture"
        | "require_auto_time"
        | "force_ephemeral_users"
        | "is_logout_enabled"
        | "suspend-personal-apps"
        | "vpn-lockdown"
        | "common-criteria-mode"
        | "admin-can-grant-sensors-permissions"
        | "usb-data-signaling"
        // Retained solely to restore the Android 13 migration record.  Android 14 writes the
        // structured `preferential_network_service_configs` form instead.
        | "preferential-network-service-enabled" => PropertyKind::Boolean,
        "global-proxy-spec"
        | "global-proxy-exclusion-list"
        | "vpn-package"
        | "dialer_package"
        | "sms_package"
        | "cert-installer-package" => PropertyKind::String,
        "short-support-message"
        | "long-support-message"
        | "organization-name"
        | "start_user_session_message"
        | "end_user_session_message"
        | "organization-id"
        | "enrollment-specific-id" => PropertyKind::String,
        "disable-account-management"
        | "cross-profile-widget-providers"
        | "permitted-accessiblity-services"
        | "permitted-imes"
        | "permitted-notification-listeners"
        | "keep-uninstalled-packages"
        | "metered_data_disabled_packages"
        | "protected_packages"
        | "suspended-packages"
        | "default-enabled-user-restrictions"
        | "cross-profile-calendar-packages"
        | "cross-profile-packages"
        | "ssid-allowlist"
        | "ssid-denylist"
        | "always-on-vpn-lockdown-allowlist" => PropertyKind::Strings,
        "user-restrictions"
        | "factory_reset_protection_policy"
        | "caller-id-policy"
        | "contacts-policy"
        | "credential-manager-policy"
        | "managed_subscriptions_policy"
        | "is_network_logging_enabled" => PropertyKind::Bundle,
        "manage-trust-agent-features" => PropertyKind::TrustAgents,
        "preferential_network_service_configs" => PropertyKind::Bundles,
        _ => return None,
    };
    Some(kind)
}

/// `DevicePolicyData.store` fields not already represented by its structural owner/admin maps.
pub(crate) fn data_property_kind(name: &str) -> Option<PropertyKind> {
    let kind = match name {
        "provisioning-state"
        | "permission-policy"
        | "factory-reset-flags"
        | "lock-task-features" => PropertyKind::Integer,
        "last-security-log-retrieval"
        | "last-bug-report-request"
        | "last-network-log-retrieval"
        | "password-token" => PropertyKind::Long,
        "setup-complete"
        | "device-paired"
        | "device-provisioning-config-applied"
        | "statusbar"
        | "secondary-lock-screen"
        | "do-not-ask-credentials-on-boot"
        | "admin-broadcast-pending"
        | "current-ime-set"
        | "apps-suspended"
        | "keep-profiles-running" => PropertyKind::Boolean,
        "permission-provider"
        | "factory-reset-reason"
        | "new-user-disclaimer"
        | "bypass-role-qualifications" => PropertyKind::String,
        "accepted-ca-certificate"
        | "lock-task-component"
        | "affiliation-id"
        | "owner-installed-ca-cert"
        | "protected-packages" => PropertyKind::Strings,
        "initialization-bundle" => PropertyKind::PersistableBundle,
        _ => return None,
    };
    Some(kind)
}

/// Device-wide `OwnersData` XML records.  They are intentionally not folded into ActiveAdmin:
/// Android owns these in `device_owner_2.xml` with a separate AtomicFile lifetime.
pub(crate) fn owner_property_kind(name: &str) -> Option<PropertyKind> {
    match name {
        "system-update-policy" | "pending-ota-info" | "freeze-record" => Some(PropertyKind::Bundle),
        "device-owner-protected-packages" => Some(PropertyKind::Bundles),
        _ => None,
    }
}

/// Android 14 `ActiveAdmin` fields routed to the authority which already owns their observable
/// side effect.  The caller validates the field against `admin_property_kind` first, so the
/// fallback is an internal-invariant failure rather than a remotely reachable policy choice.
pub(crate) fn admin_property_domain(name: &str) -> PropertyDomain {
    match name {
        "password-quality"
        | "min-password-length"
        | "min-password-uppercase"
        | "min-password-lowercase"
        | "min-password-letters"
        | "min-password-numeric"
        | "min-password-symbols"
        | "min-password-nonletter"
        | "password-history-length"
        | "max-failed-password-wipe"
        | "max-time-to-unlock"
        | "strong-auth-unlock-timeout"
        | "password-expiration-timeout"
        | "password-expiration-date"
        | "disable-keyguard-features"
        | "encryption-requested"
        | "password-complexity"
        | "usb-data-signaling" => PropertyDomain::PasswordAndKeyguard,

        "cert-installer-package" | "manage-trust-agent-features" | "credential-manager-policy" => {
            PropertyDomain::CertificateState
        }

        "is_network_logging_enabled" | "last-network-logging-notification" => {
            PropertyDomain::Logging
        }

        "specifies-global-proxy"
        | "global-proxy-spec"
        | "global-proxy-exclusion-list"
        | "vpn-package"
        | "vpn-lockdown"
        | "always-on-vpn-lockdown-allowlist"
        | "common-criteria-mode"
        | "preferential-network-service-enabled"
        | "preferential_network_service_configs"
        | "wifi-min-security"
        | "ssid-allowlist"
        | "ssid-denylist"
        | "metered_data_disabled_packages"
        | "require_auto_time"
        | "disable-bt-contacts-sharing" => PropertyDomain::Networking,

        "factory_reset_protection_policy"
        | "suspend-personal-apps"
        | "profile-max-time-off"
        | "profile-off-deadline"
        | "force_ephemeral_users"
        | "mte-policy"
        | "managed_subscriptions_policy"
        | "dialer_package"
        | "sms_package" => PropertyDomain::Provisioning,

        "organization-color"
        | "organization-name"
        | "organization-id"
        | "enrollment-specific-id"
        | "short-support-message"
        | "long-support-message"
        | "start_user_session_message"
        | "end_user_session_message"
        | "nearby-notification-streaming-policy"
        | "nearby-app-streaming-policy"
        | "caller-id-policy"
        | "contacts-policy" => PropertyDomain::Organization,

        "disable-camera"
        | "disable-caller-id"
        | "disable-contacts-search"
        | "disable-screen-capture"
        | "disable-account-management"
        | "permitted-accessiblity-services"
        | "permitted-imes"
        | "permitted-notification-listeners"
        | "keep-uninstalled-packages"
        | "protected_packages"
        | "suspended-packages"
        | "user-restrictions"
        | "default-enabled-user-restrictions"
        | "cross-profile-widget-providers"
        | "cross-profile-calendar-packages"
        | "cross-profile-packages"
        | "is_logout_enabled"
        | "admin-can-grant-sensors-permissions" => PropertyDomain::PackageAndUser,

        _ => unreachable!("validated ActiveAdmin property lacks an Android owner"),
    }
}

/// Android 14 `DevicePolicyData` fields have the same strict post-commit routing contract.
pub(crate) fn data_property_domain(name: &str) -> PropertyDomain {
    match name {
        "accepted-ca-certificate" | "owner-installed-ca-cert" => PropertyDomain::CertificateState,

        "last-security-log-retrieval"
        | "last-bug-report-request"
        | "last-network-log-retrieval" => PropertyDomain::Logging,

        "permission-policy" => PropertyDomain::Permission,

        "permission-provider"
        | "lock-task-component"
        | "lock-task-features"
        | "apps-suspended"
        | "affiliation-id"
        | "protected-packages"
        | "bypass-role-qualifications"
        | "keep-profiles-running" => PropertyDomain::PackageAndUser,

        "password-token" | "secondary-lock-screen" | "do-not-ask-credentials-on-boot" => {
            PropertyDomain::PasswordAndKeyguard
        }

        "statusbar" => PropertyDomain::StatusBar,

        "provisioning-state"
        | "setup-complete"
        | "device-paired"
        | "device-provisioning-config-applied"
        | "factory-reset-flags"
        | "factory-reset-reason"
        | "new-user-disclaimer"
        | "initialization-bundle"
        | "admin-broadcast-pending"
        | "current-ime-set" => PropertyDomain::Provisioning,

        _ => unreachable!("validated DevicePolicyData property lacks an Android owner"),
    }
}

pub(crate) fn owner_property_domain(name: &str) -> PropertyDomain {
    match name {
        "system-update-policy"
        | "pending-ota-info"
        | "freeze-record"
        | "device-owner-protected-packages" => PropertyDomain::OwnerRecords,
        _ => unreachable!("validated OwnersData property lacks an Android owner"),
    }
}

/// Tags whose Android serializer stores a String as element text rather than a `value`
/// attribute.  This only covers actual `ActiveAdmin` XML and stays deliberately owner-local.
pub(crate) fn property_uses_text(name: &str) -> bool {
    matches!(
        name,
        "short-support-message"
            | "long-support-message"
            | "organization-name"
            | "start_user_session_message"
            | "end_user_session_message"
            | "organization-id"
            | "enrollment-specific-id"
    )
}

/// Repeated `DevicePolicyData` values are individual sibling tags, unlike `ActiveAdmin` package
/// lists whose enclosing tag carries `<item value=.../>` children.
pub(crate) fn data_property_is_repeated(name: &str) -> bool {
    matches!(
        name,
        "accepted-ca-certificate"
            | "lock-task-component"
            | "affiliation-id"
            | "owner-installed-ca-cert"
            | "protected-packages"
    )
}

/// The matching AOSP attributes for repeated `DevicePolicyData` tags.
pub(crate) fn repeated_data_attribute(name: &str) -> &'static str {
    match name {
        "accepted-ca-certificate" | "lock-task-component" | "protected-packages" => "name",
        "affiliation-id" => "id",
        "owner-installed-ca-cert" => "alias",
        _ => "value",
    }
}

/// Tags whose truth is represented by their presence.  They intentionally do not carry a
/// `value` attribute in Android 14's `DevicePolicyData` XML.
pub(crate) fn data_property_is_presence_boolean(name: &str) -> bool {
    matches!(name, "do-not-ask-credentials-on-boot" | "current-ime-set")
}

/// The legacy `DeviceAdminInfo` declaration required by the corresponding ActiveAdmin fields.
/// `None` means the API is owner/profile-owner only in Android 14.
pub(crate) fn legacy_admin_policy_for_property(name: &str) -> Option<i32> {
    match name {
        "password-quality"
        | "min-password-length"
        | "min-password-uppercase"
        | "min-password-lowercase"
        | "min-password-letters"
        | "min-password-numeric"
        | "min-password-symbols"
        | "min-password-nonletter"
        | "password-history-length" => Some(0), // USES_POLICY_LIMIT_PASSWORD
        "max-failed-password-wipe" => Some(1), // USES_POLICY_WATCH_LOGIN
        "max-time-to-unlock" => Some(3),       // USES_POLICY_FORCE_LOCK
        "specifies-global-proxy" | "global-proxy-spec" | "global-proxy-exclusion-list" => {
            Some(5) // USES_POLICY_SETS_GLOBAL_PROXY
        }
        "password-expiration-timeout" | "password-expiration-date" => Some(6),
        "encryption-requested" => Some(7),
        "disable-camera" => Some(8),
        "disable-keyguard-features" => Some(9),
        _ => None,
    }
}

pub(crate) fn admin_property_requires_owner(name: &str) -> bool {
    legacy_admin_policy_for_property(name).is_none()
}

fn user_restriction_flags(restriction: &str) -> u32 {
    match restriction {
        "no_change_wifi_state"
        | "no_wifi_tethering"
        | "no_wifi_direct"
        | "no_add_wifi_config"
        | "no_airplane_mode"
        | "no_install_unknown_sources_globally"
        | "ensure_verify_apps"
        | "no_user_switch"
        | "no_config_private_dns"
        | "no_cellular_2g"
        | "no_ultra_wideband_radio" => FLAG_GLOBAL_ONLY,
        _ => 0,
    }
}

/// Android 14's `PolicyDefinition.USER_RESTRICTION_FLAGS` whitelist.  The User owner still
/// validates applicability/feature flags; DevicePolicy rejects names outside the DPMS registry.
fn supported_user_restriction(restriction: &str) -> bool {
    matches!(
        restriction,
        "no_modify_accounts"
            | "no_config_wifi"
            | "no_change_wifi_state"
            | "no_wifi_tethering"
            | "no_grant_admin"
            | "no_sharing_admin_configured_wifi"
            | "no_wifi_direct"
            | "no_add_wifi_config"
            | "no_config_locale"
            | "no_install_apps"
            | "no_uninstall_apps"
            | "no_share_location"
            | "no_airplane_mode"
            | "no_config_brightness"
            | "no_ambient_display"
            | "no_config_screen_timeout"
            | "no_install_unknown_sources"
            | "no_install_unknown_sources_globally"
            | "no_config_bluetooth"
            | "no_bluetooth"
            | "no_bluetooth_sharing"
            | "no_usb_file_transfer"
            | "no_config_credentials"
            | "no_remove_user"
            | "no_remove_managed_profile"
            | "no_debugging_features"
            | "no_config_vpn"
            | "no_config_location"
            | "no_config_date_time"
            | "no_config_tethering"
            | "no_network_reset"
            | "no_factory_reset"
            | "no_add_user"
            | "no_add_managed_profile"
            | "no_add_clone_profile"
            | "ensure_verify_apps"
            | "no_config_cell_broadcasts"
            | "no_config_mobile_networks"
            | "no_control_apps"
            | "no_mount_physical_media"
            | "no_unmute_microphone"
            | "no_adjust_volume"
            | "no_outgoing_calls"
            | "no_sms"
            | "no_fun"
            | "no_create_windows"
            | "no_system_error_dialogs"
            | "no_cross_profile_copy_paste"
            | "no_outgoing_beam"
            | "no_wallpaper"
            | "no_set_wallpaper"
            | "no_safe_boot"
            | "no_record_audio"
            | "no_run_in_background"
            | "no_camera"
            | "no_unmute_device"
            | "no_data_roaming"
            | "no_set_user_icon"
            | "no_oem_unlock"
            | "no_unified_password"
            | "allow_parent_profile_app_linking"
            | "no_autofill"
            | "no_content_capture"
            | "no_content_suggestions"
            | "no_user_switch"
            | "no_share_into_managed_profile"
            | "no_printing"
            | "no_config_private_dns"
            | "no_microphone_toggle"
            | "no_camera_toggle"
            | "no_biometric"
            | "no_config_default_apps"
            | "no_cellular_2g"
            | "no_ultra_wideband_radio"
    )
}
