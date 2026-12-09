// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 Restrictions owner state and narrow owner-boundary contracts.
//!
//! This crate deliberately contains no User, DevicePolicy, Package, ActivityManager, or
//! Framework resource state.  Those remain at their AOSP owners and are injected through the
//! small interfaces below.  In particular, per-package application-restrictions XML remains
//! UserManagerService state; Restrictions only reads it and routes the associated APIs.

#![allow(missing_docs)]

#[cfg(not(native_services_image))]
extern crate self as native_restrictions_state;

use native_framework::native_intent::ComponentName;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

pub const RESTRICTIONS_SERVICE: &str = "restrictions";
pub const PER_USER_RANGE: u32 = 100_000;

pub const ACTION_PERMISSION_RESPONSE_RECEIVED: &str =
    "android.content.action.PERMISSION_RESPONSE_RECEIVED";
pub const ACTION_REQUEST_PERMISSION: &str = "android.content.action.REQUEST_PERMISSION";
pub const ACTION_REQUEST_LOCAL_APPROVAL: &str = "android.content.action.REQUEST_LOCAL_APPROVAL";
pub const ACTION_APPLICATION_RESTRICTIONS_CHANGED: &str =
    "android.intent.action.APPLICATION_RESTRICTIONS_CHANGED";
pub const ACTION_GET_RESTRICTION_ENTRIES: &str = "android.intent.action.GET_RESTRICTION_ENTRIES";

pub const EXTRA_PACKAGE_NAME: &str = "android.content.extra.PACKAGE_NAME";
pub const EXTRA_REQUEST_TYPE: &str = "android.content.extra.REQUEST_TYPE";
pub const EXTRA_REQUEST_ID: &str = "android.content.extra.REQUEST_ID";
pub const EXTRA_REQUEST_BUNDLE: &str = "android.content.extra.REQUEST_BUNDLE";
pub const EXTRA_RESPONSE_BUNDLE: &str = "android.content.extra.RESPONSE_BUNDLE";
pub const EXTRA_RESTRICTIONS_LIST: &str = "android.intent.extra.restrictions_list";
pub const EXTRA_RESTRICTIONS_BUNDLE: &str = "android.intent.extra.restrictions_bundle";
pub const EXTRA_RESTRICTIONS_INTENT: &str = "android.intent.extra.restrictions_intent";
pub const META_DATA_APP_RESTRICTIONS: &str = "android.content.APP_RESTRICTIONS";

pub const REQUEST_TYPE_APPROVAL: &str = "android.request.type.approval";
pub const REQUEST_KEY_ID: &str = "android.request.id";
pub const REQUEST_KEY_DATA: &str = "android.request.data";
pub const REQUEST_KEY_TITLE: &str = "android.request.title";
pub const REQUEST_KEY_MESSAGE: &str = "android.request.mesg";
pub const REQUEST_KEY_ICON: &str = "android.request.icon";
pub const REQUEST_KEY_APPROVE_LABEL: &str = "android.request.approve_label";
pub const REQUEST_KEY_DENY_LABEL: &str = "android.request.deny_label";
pub const REQUEST_KEY_NEW_REQUEST: &str = "android.request.new_request";

pub const RESPONSE_KEY_RESULT: &str = "android.response.result";
pub const RESPONSE_KEY_ERROR_CODE: &str = "android.response.errorcode";
pub const RESPONSE_KEY_MESSAGE: &str = "android.response.msg";
pub const RESPONSE_KEY_RESPONSE_TIMESTAMP: &str = "android.response.timestamp";
pub const RESULT_APPROVED: i32 = 1;
pub const RESULT_DENIED: i32 = 2;
pub const RESULT_NO_RESPONSE: i32 = 3;
pub const RESULT_UNKNOWN_REQUEST: i32 = 4;
pub const RESULT_ERROR: i32 = 5;
pub const RESULT_ERROR_BAD_REQUEST: i32 = 1;
pub const RESULT_ERROR_NETWORK: i32 = 2;
pub const RESULT_ERROR_INTERNAL: i32 = 3;

/// Java `Intent.LOCAL_FLAG_FROM_SYSTEM`, set by the native framework client after the Binder
/// response for `createLocalApprovalIntent`.
pub const LOCAL_FLAG_FROM_SYSTEM: u32 = 1 << 5;

/// The six value shapes written by Android 14 UserManagerService application restrictions.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ApplicationRestrictionValue {
    Boolean(bool),
    Integer(i32),
    /// `Bundle.putString` permits a null string.
    String(Option<String>),
    /// `Bundle.putStringArray` permits a null array and null elements.
    StringArray(Option<Vec<Option<String>>>),
    Bundle(ApplicationRestrictions),
    BundleArray(Vec<ApplicationRestrictions>),
}

/// Typed equivalent of the application-restrictions Bundle.  User owns durable instances of this
/// shape; the Restrictions Binder only transmits a snapshot.
pub type ApplicationRestrictions = BTreeMap<String, ApplicationRestrictionValue>;

/// Android 14 `PersistableBundle` values supported by `BaseBundle`.
#[derive(Clone, Debug, PartialEq)]
pub enum PersistableValue {
    Null,
    Boolean(bool),
    Integer(i32),
    Long(i64),
    Double(f64),
    String(Option<String>),
    /// `BaseBundle` permits null primitive arrays as distinct values.
    BooleanArray(Option<Vec<bool>>),
    IntegerArray(Option<Vec<i32>>),
    LongArray(Option<Vec<i64>>),
    DoubleArray(Option<Vec<f64>>),
    StringArray(Option<Vec<Option<String>>>),
    Bundle(PersistableRestrictions),
}

/// A `PersistableBundle` retains its nullable key behavior for wire fidelity.
pub type PersistableRestrictions = BTreeMap<Option<String>, PersistableValue>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RestrictionsCaller {
    pub uid: u32,
    pub pid: i32,
}

impl RestrictionsCaller {
    pub fn user_id(self) -> u32 {
        self.uid / PER_USER_RANGE
    }

    pub fn app_id(self) -> u32 {
        self.uid % PER_USER_RANGE
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RestrictionsError {
    Security(String),
    IllegalArgument(String),
    IllegalState(String),
    Environment(String),
    /// Original same-process authority failure, retained to the actual Binder exit.
    Original(native_handler_runtime::CallbackFailure),
}

impl fmt::Display for RestrictionsError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Security(message)
            | Self::IllegalArgument(message)
            | Self::IllegalState(message)
            | Self::Environment(message) => formatter.write_str(message),
            Self::Original(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for RestrictionsError {}

/// Native representation of the public `RestrictionEntry` value.  Java collection and
/// Parcelable shapes fold into this owner-local value, while its fields and conversion semantics
/// remain API-34 compatible.
#[derive(Clone, Debug)]
pub struct RestrictionEntry {
    restriction_type: i32,
    key: Option<String>,
    title: Option<String>,
    description: Option<String>,
    choice_entries: Option<Vec<Option<String>>>,
    choice_values: Option<Vec<Option<String>>>,
    current_value: Option<String>,
    current_values: Option<Vec<Option<String>>>,
    restrictions: Option<Vec<RestrictionEntry>>,
}

pub const TYPE_NULL: i32 = 0;
pub const TYPE_BOOLEAN: i32 = 1;
pub const TYPE_CHOICE: i32 = 2;
pub const TYPE_CHOICE_LEVEL: i32 = 3;
pub const TYPE_MULTI_SELECT: i32 = 4;
pub const TYPE_INTEGER: i32 = 5;
pub const TYPE_STRING: i32 = 6;
pub const TYPE_BUNDLE: i32 = 7;
pub const TYPE_BUNDLE_ARRAY: i32 = 8;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RestrictionEntryError {
    NullEntry,
    NullKey,
    MissingNestedRestrictions,
    InvalidBundleArrayChild,
    UnsupportedType(i32),
    InvalidInteger(String),
}

impl fmt::Display for RestrictionEntryError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NullEntry => formatter.write_str("restriction entry cannot be null"),
            Self::NullKey => formatter.write_str("restriction entry key cannot be null"),
            Self::MissingNestedRestrictions => {
                formatter.write_str("bundle restriction has no nested restrictions")
            }
            Self::InvalidBundleArrayChild => {
                formatter.write_str("bundle_array restriction can only have nested bundle entries")
            }
            Self::UnsupportedType(kind) => {
                write!(formatter, "Unsupported restrictionEntry type: {kind}")
            }
            Self::InvalidInteger(value) => {
                write!(formatter, "invalid restriction integer {value:?}")
            }
        }
    }
}

impl std::error::Error for RestrictionEntryError {}

impl RestrictionEntry {
    pub fn new(restriction_type: i32, key: Option<String>) -> Self {
        Self {
            restriction_type,
            key,
            title: None,
            description: None,
            choice_entries: None,
            choice_values: None,
            current_value: None,
            current_values: None,
            restrictions: None,
        }
    }

    pub fn choice(key: Option<String>, selected: Option<String>) -> Self {
        let mut entry = Self::new(TYPE_CHOICE, key);
        entry.current_value = selected;
        entry
    }

    pub fn boolean(key: Option<String>, selected: bool) -> Self {
        let mut entry = Self::new(TYPE_BOOLEAN, key);
        entry.set_selected_state(selected);
        entry
    }

    pub fn multi_select(key: Option<String>, selected: Option<Vec<Option<String>>>) -> Self {
        let mut entry = Self::new(TYPE_MULTI_SELECT, key);
        entry.current_values = selected;
        entry
    }

    pub fn integer(key: Option<String>, selected: i32) -> Self {
        let mut entry = Self::new(TYPE_INTEGER, key);
        entry.set_int_value(selected);
        entry
    }

    pub fn create_bundle_entry(
        key: Option<String>,
        restrictions: Option<Vec<RestrictionEntry>>,
    ) -> Self {
        let mut entry = Self::new(TYPE_BUNDLE, key);
        entry.restrictions = restrictions;
        entry
    }

    pub fn create_bundle_array_entry(
        key: Option<String>,
        restrictions: Option<Vec<RestrictionEntry>>,
    ) -> Result<Self, RestrictionEntryError> {
        if let Some(children) = restrictions.as_deref() {
            if children
                .iter()
                .any(|child| child.restriction_type != TYPE_BUNDLE)
            {
                return Err(RestrictionEntryError::InvalidBundleArrayChild);
            }
        }
        let mut entry = Self::new(TYPE_BUNDLE_ARRAY, key);
        entry.restrictions = restrictions;
        Ok(entry)
    }

    pub fn restriction_type(&self) -> i32 {
        self.restriction_type
    }

    pub fn set_type(&mut self, restriction_type: i32) {
        self.restriction_type = restriction_type;
    }

    pub fn key(&self) -> Option<&str> {
        self.key.as_deref()
    }

    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    pub fn set_title(&mut self, title: Option<String>) {
        self.title = title;
    }

    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }

    pub fn set_description(&mut self, description: Option<String>) {
        self.description = description;
    }

    pub fn choice_entries(&self) -> Option<&[Option<String>]> {
        self.choice_entries.as_deref()
    }

    pub fn set_choice_entries(&mut self, entries: Option<Vec<Option<String>>>) {
        self.choice_entries = entries;
    }

    pub fn choice_values(&self) -> Option<&[Option<String>]> {
        self.choice_values.as_deref()
    }

    pub fn set_choice_values(&mut self, values: Option<Vec<Option<String>>>) {
        self.choice_values = values;
    }

    pub fn selected_string(&self) -> Option<&str> {
        self.current_value.as_deref()
    }

    pub fn set_selected_string(&mut self, value: Option<String>) {
        self.current_value = value;
    }

    pub fn all_selected_strings(&self) -> Option<&[Option<String>]> {
        self.current_values.as_deref()
    }

    pub fn set_all_selected_strings(&mut self, values: Option<Vec<Option<String>>>) {
        self.current_values = values;
    }

    pub fn selected_state(&self) -> bool {
        self.current_value
            .as_deref()
            .map(|value| value.eq_ignore_ascii_case("true"))
            .unwrap_or(false)
    }

    pub fn set_selected_state(&mut self, state: bool) {
        self.current_value = Some(state.to_string());
    }

    pub fn int_value(&self) -> Result<i32, RestrictionEntryError> {
        let value = self.current_value.clone().unwrap_or_default();
        value
            .parse()
            .map_err(|_| RestrictionEntryError::InvalidInteger(value))
    }

    pub fn set_int_value(&mut self, value: i32) {
        self.current_value = Some(value.to_string());
    }

    pub fn restrictions(&self) -> Option<&[RestrictionEntry]> {
        self.restrictions.as_deref()
    }

    pub fn set_restrictions(&mut self, restrictions: Option<Vec<RestrictionEntry>>) {
        self.restrictions = restrictions;
    }
}

// RestrictionEntry's Java implementation intentionally ignores title, description, and choice
// lists.  It also contains the historical duplicated current-value null check in the third arm;
// retain that externally observable equality shape rather than replacing it with a derived one.
impl PartialEq for RestrictionEntry {
    fn eq(&self, other: &Self) -> bool {
        if self.restriction_type != other.restriction_type || self.key != other.key {
            return false;
        }
        if self.current_values.is_none()
            && other.current_values.is_none()
            && self.restrictions.is_none()
            && other.restrictions.is_none()
            && self.current_value == other.current_value
        {
            return true;
        }
        if self.current_value.is_none()
            && other.current_value.is_none()
            && self.restrictions.is_none()
            && other.restrictions.is_none()
            && self.current_values == other.current_values
        {
            return true;
        }
        self.current_value.is_none()
            && other.current_value.is_none()
            && self.restrictions == other.restrictions
    }
}

impl Eq for RestrictionEntry {}

/// Native replacement for the Android 14 resource-resolved `<restriction>` element.  Resource
/// and overlay lookup remains in the Package/Resources owner; this owner applies exactly the
/// RestrictionsManager typed-array and nested-entry rules once those values are supplied.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RestrictionManifestEntry {
    pub restriction_type: Option<i32>,
    pub key: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
    pub choice_entries: Option<Vec<Option<String>>>,
    pub choice_values: Option<Vec<Option<String>>>,
    pub string_default: Option<String>,
    pub integer_default: Option<i32>,
    pub boolean_default: Option<bool>,
    pub multi_select_default: Option<Vec<Option<String>>>,
    pub children: Vec<RestrictionManifestEntry>,
}

/// Applies `RestrictionsManager.loadRestriction` to one resource-resolved manifest element.
/// Missing `restrictionType` or `key` has the Java implementation's skip behavior.
pub fn restriction_entry_from_manifest(
    manifest: &RestrictionManifestEntry,
) -> Option<RestrictionEntry> {
    let restriction_type = manifest.restriction_type?;
    let key = manifest.key.clone()?;
    let mut restriction = RestrictionEntry::new(restriction_type, Some(key));
    restriction.set_title(manifest.title.clone());
    restriction.set_description(manifest.description.clone());
    restriction.set_choice_entries(manifest.choice_entries.clone());
    restriction.set_choice_values(manifest.choice_values.clone());
    match restriction_type {
        TYPE_NULL | TYPE_STRING | TYPE_CHOICE => {
            restriction.set_selected_string(manifest.string_default.clone());
        }
        TYPE_INTEGER => restriction.set_int_value(manifest.integer_default.unwrap_or(0)),
        TYPE_MULTI_SELECT => {
            restriction.set_all_selected_strings(manifest.multi_select_default.clone());
        }
        TYPE_BOOLEAN => restriction.set_selected_state(manifest.boolean_default.unwrap_or(false)),
        TYPE_BUNDLE | TYPE_BUNDLE_ARRAY => {
            let children = manifest
                .children
                .iter()
                .filter_map(restriction_entry_from_manifest)
                .collect();
            restriction.set_restrictions(Some(children));
        }
        _ => {}
    }
    Some(restriction)
}

/// Converts API-34 `RestrictionEntry` values to the application-restrictions Bundle mapping.
pub fn convert_restrictions_to_bundle(
    entries: &[RestrictionEntry],
) -> Result<ApplicationRestrictions, RestrictionEntryError> {
    let mut bundle = ApplicationRestrictions::new();
    for entry in entries {
        add_restriction_to_bundle(&mut bundle, entry)?;
    }
    Ok(bundle)
}

fn add_restriction_to_bundle(
    bundle: &mut ApplicationRestrictions,
    entry: &RestrictionEntry,
) -> Result<(), RestrictionEntryError> {
    let key = entry.key.clone().ok_or(RestrictionEntryError::NullKey)?;
    let value = match entry.restriction_type {
        TYPE_BOOLEAN => ApplicationRestrictionValue::Boolean(entry.selected_state()),
        TYPE_CHOICE | TYPE_CHOICE_LEVEL | TYPE_MULTI_SELECT => {
            ApplicationRestrictionValue::StringArray(entry.current_values.clone())
        }
        TYPE_INTEGER => ApplicationRestrictionValue::Integer(entry.int_value()?),
        TYPE_STRING | TYPE_NULL => ApplicationRestrictionValue::String(entry.current_value.clone()),
        TYPE_BUNDLE => {
            let children = entry
                .restrictions
                .as_deref()
                .ok_or(RestrictionEntryError::MissingNestedRestrictions)?;
            ApplicationRestrictionValue::Bundle(convert_restrictions_to_bundle(children)?)
        }
        TYPE_BUNDLE_ARRAY => {
            let children = entry
                .restrictions
                .as_deref()
                .ok_or(RestrictionEntryError::MissingNestedRestrictions)?;
            let mut values = Vec::with_capacity(children.len());
            for child in children {
                // Android logs and places an empty Bundle for non-bundle children rather than
                // rejecting the containing Bundle array.
                let child_bundle = child
                    .restrictions
                    .as_deref()
                    .map(convert_restrictions_to_bundle)
                    .transpose()?
                    .unwrap_or_default();
                values.push(child_bundle);
            }
            ApplicationRestrictionValue::BundleArray(values)
        }
        unknown => return Err(RestrictionEntryError::UnsupportedType(unknown)),
    };
    bundle.insert(key, value);
    Ok(())
}

/// Result supplied by the Package/Resources owner for the local
/// `RestrictionsManager.getManifestRestrictions` client call.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ManifestRestrictionsLoad {
    MissingMetaData,
    PackageNotFound,
    /// XML/resource I/O or parsing failed.  Java logs and returns null to the caller.
    Unreadable,
    Loaded(Vec<RestrictionManifestEntry>),
}

pub trait RestrictionsManifestSource: Send + Sync + 'static {
    fn load_manifest_restrictions(
        &self,
        package_name: &str,
    ) -> Result<ManifestRestrictionsLoad, String>;
}

pub fn get_manifest_restrictions(
    source: &dyn RestrictionsManifestSource,
    package_name: &str,
) -> Result<Option<Vec<RestrictionEntry>>, RestrictionsError> {
    match source
        .load_manifest_restrictions(package_name)
        .map_err(RestrictionsError::Environment)?
    {
        ManifestRestrictionsLoad::MissingMetaData | ManifestRestrictionsLoad::Unreadable => {
            Ok(None)
        }
        ManifestRestrictionsLoad::PackageNotFound => Err(RestrictionsError::IllegalArgument(
            format!("No such package {package_name}"),
        )),
        ManifestRestrictionsLoad::Loaded(entries) => Ok(Some(
            entries
                .iter()
                .filter_map(restriction_entry_from_manifest)
                .collect(),
        )),
    }
}

/// UserManagerService's authority over durable per-package app restrictions.  It receives the
/// original Binder caller because `RestrictionsManagerService.getApplicationRestrictions` does
/// not clear identity before delegating to `IUserManager`.
pub trait RestrictionsUserSource: Send + Sync + 'static {
    /// This is called under the original Binder identity.  The User owner must retain
    /// `UserManagerService.getApplicationRestrictionsForUser`'s same-user/same-app check;
    /// Restrictions must not turn this into a system-identity read.
    fn get_application_restrictions(
        &self,
        caller: RestrictionsCaller,
        package_name: &str,
    ) -> Result<ApplicationRestrictions, RestrictionsError>;
}

/// The `IDevicePolicyManager` facts cached by `RestrictionsManagerService` at construction.
///
/// Provider reads run with Binder identity cleared.  The service does not obtain this Binder on
/// demand: a normal SystemServer has already published DevicePolicy before
/// `StartRestrictionManager`, while the low-level factory-test topology intentionally has no
/// DevicePolicy Binder at all.
pub trait RestrictionsDevicePolicyManagerSource: Send + Sync + 'static {
    fn restrictions_provider(&self, user_id: u32) -> Result<Option<ComponentName>, String>;
}

/// The `DevicePolicyManagerInternal` facts cached separately at service construction.
///
/// This LocalService is distinct from the public `IDevicePolicyManager` Binder.  The per-admin
/// query deliberately retains the original Restrictions Binder caller.  The DevicePolicy owner
/// must perform API-34's same-user/same-app (or system/root) gate before reading policy; the
/// Restrictions host must never convert it into a system-identity lookup.
pub trait RestrictionsDevicePolicyInternalSource: Send + Sync + 'static {
    fn application_restrictions_per_admin(
        &self,
        caller: RestrictionsCaller,
        user_id: i32,
        package_name: &str,
    ) -> Result<Vec<ApplicationRestrictions>, RestrictionsError>;
}

/// Exact `mDpm` lookup result cached by `RestrictionsManagerService`.
#[derive(Clone)]
pub enum RestrictionsDevicePolicyManagerBinding {
    Present(Arc<dyn RestrictionsDevicePolicyManagerSource>),
    AbsentForLowLevelFactoryTest,
}

/// Exact `mDpmInternal` lookup result cached by `RestrictionsManagerService`.
///
/// A null LocalService produces an empty per-admin result; it must reflect the actual one-time
/// lookup, never an unfinished Native DevicePolicy owner substituted as a convenient fallback.
#[derive(Clone)]
pub enum RestrictionsDevicePolicyInternalBinding {
    Present(Arc<dyn RestrictionsDevicePolicyInternalSource>),
    AbsentAtServiceConstruction,
}

/// The two independent DevicePolicy handles captured by API-34 service construction.
///
/// Keeping these handles separate is material: `hasRestrictionsProvider`, requests, local
/// approval, and responses use `mDpm`, whereas only the per-admin API uses `mDpmInternal`.
#[derive(Clone)]
pub struct RestrictionsDevicePolicyBindings {
    manager: RestrictionsDevicePolicyManagerBinding,
    internal: RestrictionsDevicePolicyInternalBinding,
}

impl RestrictionsDevicePolicyBindings {
    pub fn new(
        manager: RestrictionsDevicePolicyManagerBinding,
        internal: RestrictionsDevicePolicyInternalBinding,
    ) -> Self {
        Self { manager, internal }
    }

    /// The only production topology in which the Java service's `mDpm` Binder is absent.
    pub fn low_level_factory_test() -> Self {
        Self {
            manager: RestrictionsDevicePolicyManagerBinding::AbsentForLowLevelFactoryTest,
            internal: RestrictionsDevicePolicyInternalBinding::AbsentAtServiceConstruction,
        }
    }

    /// Rejects the one test-only missing-DPM shape at the production publication boundary.
    ///
    /// API-34's normal `StartRestrictionManager` path obtains `IDevicePolicyManager` from the
    /// already-published DevicePolicy service.  `AbsentForLowLevelFactoryTest` exists only to
    /// preserve the historical low-level factory-test construction, where the Java service's
    /// nullable `mDpm` produces no-op/false/null outcomes.  Letting that test shape reach a
    /// normal native system-server publication would silently make provider lookup and the
    /// request/response authority unavailable, so production must stop before registration.
    ///
    /// A missing `DevicePolicyManagerInternal` remains valid here: API-34 explicitly returns an
    /// empty per-admin list when that independently captured LocalService is null.
    pub fn ensure_manager_attached_for_production(&self) -> Result<(), String> {
        match &self.manager {
            RestrictionsDevicePolicyManagerBinding::Present(_) => Ok(()),
            RestrictionsDevicePolicyManagerBinding::AbsentForLowLevelFactoryTest => Err(
                "Restrictions production composition requires the published DevicePolicy \
                 manager projection; the low-level-factory-test binding cannot be published"
                    .to_owned(),
            ),
        }
    }
}

/// Exact outcome shape of `IPackageManager.getPackagesForUid` in the two Restrictions service
/// call sites that run after `Binder.clearCallingIdentity`.
///
/// Android distinguishes a null package array from an empty package array: null (including the
/// caught `RemoteException` path) does not reject the call, whereas a present empty array does.
/// Retaining that distinction avoids replacing the original, narrow caller-package gate with a
/// different Native policy.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RestrictionsPackagesForUid {
    /// The Package owner returned a non-null String array.  It may intentionally be empty.
    Packages(Vec<String>),
    /// The Package owner returned a null String array.
    NoPackages,
    /// The Package lookup failed like the Java service's caught `RemoteException` path.
    Unavailable,
}

/// Package owner facts required by the Restrictions service after it clears Binder identity.
pub trait RestrictionsPackageSource: Send + Sync + 'static {
    /// `AppGlobals.getPackageManager().getPackagesForUid(uid)` after identity has been cleared.
    ///
    /// The implementation observes PackageManager as system_server, not as the original app.
    /// It must retain `ComputerEngine.getPackagesForUid` identity rules: ordinary isolated UIDs
    /// remain unresolvable, while SDK-sandbox UIDs use its base-sandbox rewrite.  Do not use a
    /// generic caller-visibility helper that normalizes an isolated UID to its AMS owner.
    /// A Package-authority failure is not the historical caught-`RemoteException` allow path.
    /// The latter is represented explicitly by [`RestrictionsPackagesForUid::Unavailable`]; an
    /// incomplete Native Package owner must return an error so a caller cannot turn a boot or
    /// lock failure into a package-ownership bypass.
    fn packages_for_uid_after_identity_clear(
        &self,
        uid: u32,
    ) -> Result<RestrictionsPackagesForUid, RestrictionsError>;

    /// Resolves ACTION_REQUEST_LOCAL_APPROVAL after `Intent.setPackage(providerPackageName)`
    /// with flags zero and cleared system-server identity.  The Package source owns that exact
    /// package-scoped resolution (including its chosen Activity); Restrictions applies only the
    /// final `ActivityInfo.exported` gate.
    fn resolve_local_approval_activity(
        &self,
        provider_package_name: &str,
        user_id: u32,
    ) -> Result<Option<RestrictionsResolvedActivity>, String>;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RestrictionsResolvedActivity {
    pub component: ComponentName,
    pub exported: bool,
}

/// Owner-specific payload handed to the D03 broadcast queue.  D03 retains receiver resolution,
/// permission checking, asynchronous process/callback lifecycle, and receiver-death handling;
/// Restrictions owns only these action/extras/identity facts and never creates a callback thread.
#[derive(Clone, Debug, PartialEq)]
pub enum RestrictionsBroadcast {
    PermissionRequest {
        provider: ComponentName,
        target_package: String,
        request_type: String,
        request_id: String,
        request_data: PersistableRestrictions,
        user_id: u32,
    },
    PermissionResponse {
        target_package: String,
        response: PersistableRestrictions,
        user_id: u32,
    },
    /// UserManager/DevicePolicy has already committed an app-restrictions mutation.  The
    /// persistence owner remains responsible for deciding when to emit this; Restrictions only
    /// carries the API-owned action through the one ActivityManager broadcast authority.
    ApplicationRestrictionsChanged {
        target_package: String,
        user_id: u32,
    },
}

pub trait RestrictionsBroadcastSource: Send + Sync + 'static {
    /// Enqueues the broadcast under cleared system-server identity.  A request has an explicit
    /// provider component; a response is package-scoped; an application-restrictions change is
    /// package-scoped and registered-receiver-only.  The adapter must preserve Android's
    /// asynchronous receiver/death behavior and must not synthesize a synchronous callback.
    fn enqueue_restrictions_broadcast(
        &self,
        broadcast: RestrictionsBroadcast,
    ) -> Result<(), String>;
}

/// Dedicated Restrictions authority composed only from its real AOSP owners.
pub struct RestrictionsAuthority {
    user: Arc<dyn RestrictionsUserSource>,
    device_policy: RestrictionsDevicePolicyBindings,
    package: Arc<dyn RestrictionsPackageSource>,
    broadcasts: Arc<dyn RestrictionsBroadcastSource>,
}

impl RestrictionsAuthority {
    pub fn new(
        user: Arc<dyn RestrictionsUserSource>,
        device_policy: RestrictionsDevicePolicyBindings,
        package: Arc<dyn RestrictionsPackageSource>,
        broadcasts: Arc<dyn RestrictionsBroadcastSource>,
    ) -> Self {
        Self {
            user,
            device_policy,
            package,
            broadcasts,
        }
    }

    pub fn get_application_restrictions(
        &self,
        caller: RestrictionsCaller,
        package_name: &str,
    ) -> Result<ApplicationRestrictions, RestrictionsError> {
        self.user.get_application_restrictions(caller, package_name)
    }

    pub fn get_application_restrictions_per_admin_for_user(
        &self,
        caller: RestrictionsCaller,
        user_id: i32,
        package_name: &str,
    ) -> Result<Vec<ApplicationRestrictions>, RestrictionsError> {
        match &self.device_policy.internal {
            RestrictionsDevicePolicyInternalBinding::Present(device_policy) => {
                device_policy.application_restrictions_per_admin(caller, user_id, package_name)
            }
            RestrictionsDevicePolicyInternalBinding::AbsentAtServiceConstruction => Ok(Vec::new()),
        }
    }

    pub fn has_restrictions_provider(
        &self,
        calling_user_id: u32,
    ) -> Result<bool, RestrictionsError> {
        match &self.device_policy.manager {
            RestrictionsDevicePolicyManagerBinding::Present(device_policy) => device_policy
                .restrictions_provider(calling_user_id)
                .map(|provider| provider.is_some())
                .map_err(RestrictionsError::Environment),
            RestrictionsDevicePolicyManagerBinding::AbsentForLowLevelFactoryTest => Ok(false),
        }
    }

    pub fn request_permission(
        &self,
        caller: RestrictionsCaller,
        package_name: &str,
        request_type: &str,
        request_id: &str,
        request_data: PersistableRestrictions,
    ) -> Result<(), RestrictionsError> {
        let device_policy = match &self.device_policy.manager {
            RestrictionsDevicePolicyManagerBinding::Present(device_policy) => device_policy,
            // API-34 service behavior when IDevicePolicyManager is unavailable in the one
            // low-level factory-test SystemServer topology.
            RestrictionsDevicePolicyManagerBinding::AbsentForLowLevelFactoryTest => return Ok(()),
        };
        let user_id = caller.user_id();
        let provider = device_policy
            .restrictions_provider(user_id)
            .map_err(RestrictionsError::Environment)?
            .ok_or_else(|| {
                RestrictionsError::IllegalState(
                    "Cannot request permission without a restrictions provider registered".into(),
                )
            })?;
        self.enforce_caller_matches_package(
            caller.uid,
            package_name,
            "Package name does not match caller ",
        )?;
        self.broadcasts
            .enqueue_restrictions_broadcast(RestrictionsBroadcast::PermissionRequest {
                provider,
                target_package: package_name.to_owned(),
                request_type: request_type.to_owned(),
                request_id: request_id.to_owned(),
                request_data,
                user_id,
            })
            .map_err(RestrictionsError::Environment)
    }

    pub fn create_local_approval_intent(
        &self,
        calling_user_id: u32,
    ) -> Result<Option<RestrictionsLocalApprovalIntent>, RestrictionsError> {
        let device_policy = match &self.device_policy.manager {
            RestrictionsDevicePolicyManagerBinding::Present(device_policy) => device_policy,
            RestrictionsDevicePolicyManagerBinding::AbsentForLowLevelFactoryTest => {
                return Ok(None)
            }
        };
        let provider = device_policy
            .restrictions_provider(calling_user_id)
            .map_err(RestrictionsError::Environment)?
            .ok_or_else(|| {
                RestrictionsError::IllegalState(
                    "Cannot request permission without a restrictions provider registered".into(),
                )
            })?;
        let Some(activity) = self
            .package
            .resolve_local_approval_activity(provider.package_name(), calling_user_id)
            .map_err(RestrictionsError::Environment)?
        else {
            return Ok(None);
        };
        // `RestrictionsManagerService` resolves an Intent with `setPackage(providerPackageName)`.
        // Package therefore cannot legitimately return an Activity from another package.  Keep
        // that structural constraint at this narrow owner boundary as well: a stale or wrongly
        // attached Package projection must fail closed instead of turning a local-approval
        // request into an explicit launch of an unrelated exported Activity.
        if activity.component.package_name() != provider.package_name() {
            return Err(RestrictionsError::Environment(format!(
                "Package resolved local approval for provider {:?} to component {:?}",
                provider.package_name(),
                activity.component
            )));
        }
        if !activity.exported {
            return Ok(None);
        }
        Ok(Some(RestrictionsLocalApprovalIntent {
            action: ACTION_REQUEST_LOCAL_APPROVAL.to_owned(),
            package_name: provider.package_name().to_owned(),
            component: activity.component,
        }))
    }

    pub fn notify_permission_response(
        &self,
        caller: RestrictionsCaller,
        target_package_name: &str,
        response: PersistableRestrictions,
    ) -> Result<(), RestrictionsError> {
        let device_policy = match &self.device_policy.manager {
            RestrictionsDevicePolicyManagerBinding::Present(device_policy) => device_policy,
            // API-34 service behavior when IDevicePolicyManager is unavailable in the one
            // low-level factory-test SystemServer topology.
            RestrictionsDevicePolicyManagerBinding::AbsentForLowLevelFactoryTest => return Ok(()),
        };
        let user_id = caller.user_id();
        let provider = device_policy
            .restrictions_provider(user_id)
            .map_err(RestrictionsError::Environment)?
            .ok_or_else(|| {
                RestrictionsError::Security("No restrictions provider registered for user".into())
            })?;
        self.enforce_caller_matches_package(
            caller.uid,
            provider.package_name(),
            "Restrictions provider does not match caller ",
        )?;
        self.broadcasts
            .enqueue_restrictions_broadcast(RestrictionsBroadcast::PermissionResponse {
                target_package: target_package_name.to_owned(),
                response,
                user_id,
            })
            .map_err(RestrictionsError::Environment)
    }

    fn enforce_caller_matches_package(
        &self,
        calling_uid: u32,
        package_name: &str,
        message: &str,
    ) -> Result<(), RestrictionsError> {
        match self
            .package
            .packages_for_uid_after_identity_clear(calling_uid)?
        {
            RestrictionsPackagesForUid::Packages(packages)
                if !packages.iter().any(|candidate| candidate == package_name) =>
            {
                return Err(RestrictionsError::Security(format!(
                    "{message}{calling_uid}"
                )));
            }
            // `RestrictionsManagerService` deliberately ignores a null array and catches its
            // PackageManager RemoteException.  Preserve both historical allow paths exactly.
            RestrictionsPackagesForUid::Packages(_)
            | RestrictionsPackagesForUid::NoPackages
            | RestrictionsPackagesForUid::Unavailable => {}
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RestrictionsLocalApprovalIntent {
    pub action: String,
    pub package_name: String,
    pub component: ComponentName,
}

/// The distinct set of packages in an app-restrictions snapshot.  This helper deliberately does
/// not mutate User data and is useful to host adapters checking a compact delivery batch.
pub fn application_restriction_keys(restrictions: &ApplicationRestrictions) -> BTreeSet<&str> {
    restrictions.keys().map(String::as_str).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestUser;

    impl RestrictionsUserSource for TestUser {
        fn get_application_restrictions(
            &self,
            _caller: RestrictionsCaller,
            _package_name: &str,
        ) -> Result<ApplicationRestrictions, RestrictionsError> {
            Ok(ApplicationRestrictions::new())
        }
    }

    struct TestDevicePolicy {
        provider: Option<ComponentName>,
    }

    impl RestrictionsDevicePolicyManagerSource for TestDevicePolicy {
        fn restrictions_provider(&self, _user_id: u32) -> Result<Option<ComponentName>, String> {
            Ok(self.provider.clone())
        }
    }

    struct TestPackage {
        activity: Option<RestrictionsResolvedActivity>,
    }

    impl RestrictionsPackageSource for TestPackage {
        fn packages_for_uid_after_identity_clear(
            &self,
            _uid: u32,
        ) -> Result<RestrictionsPackagesForUid, RestrictionsError> {
            Ok(RestrictionsPackagesForUid::NoPackages)
        }

        fn resolve_local_approval_activity(
            &self,
            _provider_package_name: &str,
            _user_id: u32,
        ) -> Result<Option<RestrictionsResolvedActivity>, String> {
            Ok(self.activity.clone())
        }
    }

    struct TestBroadcasts;

    impl RestrictionsBroadcastSource for TestBroadcasts {
        fn enqueue_restrictions_broadcast(
            &self,
            _broadcast: RestrictionsBroadcast,
        ) -> Result<(), String> {
            Ok(())
        }
    }

    fn authority_with_local_approval_activity(
        provider_package: &str,
        activity: Option<RestrictionsResolvedActivity>,
    ) -> RestrictionsAuthority {
        RestrictionsAuthority::new(
            Arc::new(TestUser),
            RestrictionsDevicePolicyBindings::new(
                RestrictionsDevicePolicyManagerBinding::Present(Arc::new(TestDevicePolicy {
                    provider: Some(ComponentName::new(provider_package, "ProviderReceiver")),
                })),
                RestrictionsDevicePolicyInternalBinding::AbsentAtServiceConstruction,
            ),
            Arc::new(TestPackage { activity }),
            Arc::new(TestBroadcasts),
        )
    }

    #[test]
    fn local_approval_rejects_component_outside_provider_package() {
        let authority = authority_with_local_approval_activity(
            "com.android.provider",
            Some(RestrictionsResolvedActivity {
                component: ComponentName::new("com.android.other", "ApprovalActivity"),
                exported: true,
            }),
        );

        let error = authority.create_local_approval_intent(10).unwrap_err();
        assert!(matches!(
            error,
            RestrictionsError::Environment(message)
                if message.contains("com.android.provider") && message.contains("com.android.other")
        ));
    }

    #[test]
    fn local_approval_keeps_provider_package_and_explicit_component() {
        let authority = authority_with_local_approval_activity(
            "com.android.provider",
            Some(RestrictionsResolvedActivity {
                component: ComponentName::new("com.android.provider", "ApprovalActivity"),
                exported: true,
            }),
        );

        let intent = authority
            .create_local_approval_intent(10)
            .unwrap()
            .expect("exported provider activity should be returned");
        assert_eq!(intent.action, ACTION_REQUEST_LOCAL_APPROVAL);
        assert_eq!(intent.package_name, "com.android.provider");
        assert_eq!(
            intent.component,
            ComponentName::new("com.android.provider", "ApprovalActivity")
        );
    }

    #[test]
    fn local_approval_returns_none_for_non_exported_provider_activity() {
        let authority = authority_with_local_approval_activity(
            "com.android.provider",
            Some(RestrictionsResolvedActivity {
                component: ComponentName::new("com.android.provider", "ApprovalActivity"),
                exported: false,
            }),
        );

        assert_eq!(authority.create_local_approval_intent(10).unwrap(), None);
    }
}
