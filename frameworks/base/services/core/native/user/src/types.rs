// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 user, profile, restriction, and product-configuration value semantics.

#[cfg(target_os = "android")]
use native_framework::android_binary_xml;

use android_binary_xml::AttributeValue;
pub use native_framework::native_intent::IntentFilter;
use std::collections::{BTreeMap, BTreeSet};

pub const USER_SYSTEM: i32 = 0;
pub const USER_ALL: i32 = -1;
pub const USER_CURRENT: i32 = -2;
pub const USER_CURRENT_OR_SELF: i32 = -3;
pub const USER_NULL: i32 = -10_000;
pub const MIN_SECONDARY_USER_ID: i32 = 10;
pub const MAX_SECONDARY_USER_ID: i32 = 21_474;
pub const PER_USER_RANGE: i32 = 100_000;

pub const FLAG_PRIMARY: u32 = 0x0000_0001;
pub const FLAG_ADMIN: u32 = 0x0000_0002;
pub const FLAG_GUEST: u32 = 0x0000_0004;
pub const FLAG_RESTRICTED: u32 = 0x0000_0008;
pub const FLAG_INITIALIZED: u32 = 0x0000_0010;
pub const FLAG_MANAGED_PROFILE: u32 = 0x0000_0020;
pub const FLAG_DISABLED: u32 = 0x0000_0040;
pub const FLAG_QUIET_MODE: u32 = 0x0000_0080;
pub const FLAG_EPHEMERAL: u32 = 0x0000_0100;
pub const FLAG_DEMO: u32 = 0x0000_0200;
pub const FLAG_FULL: u32 = 0x0000_0400;
pub const FLAG_SYSTEM: u32 = 0x0000_0800;
pub const FLAG_PROFILE: u32 = 0x0000_1000;
pub const FLAG_EPHEMERAL_ON_CREATE: u32 = 0x0000_2000;
pub const FLAG_MAIN: u32 = 0x0000_4000;
pub const FLAG_FOR_TESTING: u32 = 0x0000_8000;

pub const USER_TYPE_PROFILE_MANAGED: &str = "android.os.usertype.profile.MANAGED";
pub const USER_TYPE_FULL_SYSTEM: &str = "android.os.usertype.full.SYSTEM";
pub const USER_TYPE_FULL_SECONDARY: &str = "android.os.usertype.full.SECONDARY";
pub const USER_TYPE_FULL_GUEST: &str = "android.os.usertype.full.GUEST";
pub const USER_TYPE_FULL_DEMO: &str = "android.os.usertype.full.DEMO";
pub const USER_TYPE_FULL_RESTRICTED: &str = "android.os.usertype.full.RESTRICTED";
pub const USER_TYPE_SYSTEM_HEADLESS: &str = "android.os.usertype.system.HEADLESS";
pub const USER_TYPE_PROFILE_CLONE: &str = "android.os.usertype.profile.CLONE";
pub const USER_TYPE_PROFILE_TEST: &str = "android.os.usertype.profile.TEST";

pub const USER_VERSION: i32 = 11;
pub const USER_TYPE_VERSION_AOSP: i32 = 0;
pub const WRITE_USER_DELAY_MILLIS: u64 = 2_000;
pub const MAX_RECENTLY_REMOVED_IDS_SIZE: usize = 100;

pub type RestrictionSet = BTreeSet<String>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CrossProfileDirection {
    ToParent,
    ToProfile,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DefaultCrossProfileIntentFilter {
    pub filter: IntentFilter,
    pub flags: u32,
    pub direction: CrossProfileDirection,
    pub lets_personal_data_into_profile: bool,
}

/// Lossless subtree retained for the PersistableBundle shapes that User owns on disk.
#[derive(Clone, Debug, PartialEq)]
pub struct PersistedNode {
    pub name: String,
    pub attributes: BTreeMap<String, AttributeValue>,
    pub children: Vec<PersistedContent>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PersistedContent {
    Element(PersistedNode),
    Text(String),
}

impl PersistedNode {
    pub fn empty(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            attributes: BTreeMap::new(),
            children: Vec::new(),
        }
    }
}

/// `UserManagerService.UserData` facts plus the public `UserInfo` projection.
#[derive(Clone, Debug, PartialEq)]
pub struct UserRecord {
    pub id: i32,
    pub serial_number: i32,
    pub name: Option<String>,
    pub icon_path: Option<String>,
    pub flags: u32,
    pub user_type: String,
    pub creation_time_millis: i64,
    pub last_logged_in_time_millis: i64,
    pub last_logged_in_fingerprint: Option<String>,
    pub last_entered_foreground_time_millis: i64,
    /// Volatile UserData.startRealtime; it is never read from or written to user XML.
    pub start_realtime_millis: i64,
    /// Volatile UserData.unlockRealtime, written by LifeCycle.onUserUnlocking only.
    pub unlock_realtime_millis: i64,
    pub profile_group_id: i32,
    pub profile_badge: i32,
    pub restricted_profile_parent_id: i32,
    pub partial: bool,
    pub pre_created: bool,
    pub converted_from_pre_created: bool,
    pub guest_to_remove: bool,
    pub account: Option<String>,
    pub seed_account_name: Option<String>,
    pub seed_account_type: Option<String>,
    pub seed_account_options: Option<PersistedNode>,
    pub persist_seed_data: bool,
    /// Only explicitly overridden properties are persisted.  Missing properties inherit the
    /// referenced `UserTypeDetails` defaults, matching `UserProperties`.
    pub user_properties: BTreeMap<String, AttributeValue>,
    pub last_quiet_mode_request_millis: i64,
    pub ignore_prepare_storage_errors: bool,
    pub base_restrictions: RestrictionSet,
    pub device_policy_local_restrictions: RestrictionSet,
    pub device_policy_global_restrictions: RestrictionSet,
    /// Parse-only presence facts for API-34's current restriction XML tags.  The writer emits
    /// legacy tags, but the reader must let an explicitly empty current tag override a legacy
    /// value encountered in the same user XML.
    pub device_policy_local_restrictions_present: bool,
    pub device_policy_global_restrictions_present: bool,
}

impl UserRecord {
    pub fn is_admin(&self) -> bool {
        self.flags & FLAG_ADMIN != 0
    }

    pub fn is_guest(&self) -> bool {
        self.user_type == USER_TYPE_FULL_GUEST
    }

    pub fn is_profile(&self) -> bool {
        self.flags & FLAG_PROFILE != 0
    }

    pub fn is_managed_profile(&self) -> bool {
        self.user_type == USER_TYPE_PROFILE_MANAGED
    }

    pub fn is_clone_profile(&self) -> bool {
        self.user_type == USER_TYPE_PROFILE_CLONE
    }

    pub fn is_demo(&self) -> bool {
        self.user_type == USER_TYPE_FULL_DEMO || self.flags & FLAG_DEMO != 0
    }

    pub fn is_restricted(&self) -> bool {
        self.user_type == USER_TYPE_FULL_RESTRICTED
    }

    pub fn is_ephemeral(&self) -> bool {
        self.flags & FLAG_EPHEMERAL != 0
    }

    pub fn is_enabled(&self) -> bool {
        self.flags & FLAG_DISABLED == 0
    }

    pub fn is_full(&self) -> bool {
        self.flags & FLAG_FULL != 0
    }

    pub fn is_main(&self) -> bool {
        self.flags & FLAG_MAIN != 0
    }

    pub fn is_initialized(&self) -> bool {
        self.flags & FLAG_INITIALIZED != 0
    }

    pub fn supports_switch_to(&self, can_switch_to_headless_system_user: bool) -> bool {
        !self.partial
            && self.is_enabled()
            && !self.pre_created
            && (self.is_full()
                || (can_switch_to_headless_system_user
                    && self.user_type == USER_TYPE_SYSTEM_HEADLESS))
    }

    /// Mechanical `UserInfo.canHaveProfile()` semantics from API 34.
    pub fn can_have_profile(&self) -> bool {
        !self.is_profile() && !self.is_guest() && !self.is_restricted() && self.is_main()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct UserTypeDetails {
    pub name: String,
    pub base_flags: u32,
    pub default_property_flags: u32,
    pub enabled: bool,
    /// The raw API-34 `UserTypeDetails.Builder` maximum. `-1` means unlimited; other negative
    /// values remain observable in dumps even though their normalized creation limit is zero.
    pub max_allowed_raw: i32,
    pub max_allowed: Option<usize>,
    /// The raw API-34 per-parent maximum. See [`Self::max_allowed_raw`].
    pub max_allowed_per_parent_raw: i32,
    pub max_allowed_per_parent: Option<usize>,
    pub default_restrictions: RestrictionSet,
    pub default_user_properties: BTreeMap<String, AttributeValue>,
    /// `UserTypeDetails.getLabel()`. Android 14 leaves this unset for all built-ins, but it is
    /// part of the owner state and must not be discarded when a product supplies it.
    pub label_res_id: i32,
    /// Resource identity for profile badging. D04 supplies the active idmap order; User resolves
    /// these framework IDs through that snapshot and owns their association with a user type and
    /// the API-34 last-item fallback rules.
    pub badge_resources: UserTypeBadgeResources,
    pub badge_count: usize,
    /// Insertion-ordered Settings writes performed immediately after Package's new-user callback.
    pub default_system_settings: Vec<(String, String)>,
    pub default_secure_settings: Vec<(String, String)>,
    pub default_cross_profile_intent_filters: Vec<DefaultCrossProfileIntentFilter>,
}

impl UserTypeDetails {
    pub fn default_flags(&self) -> u32 {
        self.base_flags | self.default_property_flags
    }

    pub fn is_profile(&self) -> bool {
        self.base_flags & FLAG_PROFILE != 0
    }

    pub fn is_full(&self) -> bool {
        self.base_flags & FLAG_FULL != 0
    }

    pub fn has_badge(&self) -> bool {
        self.badge_resources.icon_badge_res_id != 0
    }

    pub(crate) fn set_max_allowed_from_aosp(&mut self, value: i32) {
        self.max_allowed_raw = value;
        self.max_allowed = normalized_user_limit(value);
    }

    pub(crate) fn set_max_allowed_per_parent_from_aosp(&mut self, value: i32) {
        self.max_allowed_per_parent_raw = value;
        self.max_allowed_per_parent = normalized_user_limit(value);
    }

    pub(crate) fn refresh_badge_count(&mut self) {
        self.badge_count = if self.has_badge() {
            self.badge_resources.badge_labels_res_ids.len()
        } else {
            0
        };
    }
}

/// Resource IDs retained by `UserTypeDetails` for API-34 profile-badge queries. They are IDs in
/// the RRO-resolved framework asset set, not copied drawables or colors.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct UserTypeBadgeResources {
    pub icon_badge_res_id: i32,
    pub badge_plain_res_id: i32,
    pub badge_no_background_res_id: i32,
    pub badge_labels_res_ids: Vec<i32>,
    pub badge_colors_res_ids: Vec<i32>,
    pub dark_theme_badge_colors_res_ids: Vec<i32>,
}

impl UserTypeBadgeResources {
    pub fn badge_label_res_id(&self, badge_index: i32) -> i32 {
        last_badge_resource(&self.badge_labels_res_ids, badge_index)
    }

    pub fn badge_color_res_id(&self, badge_index: i32) -> i32 {
        last_badge_resource(&self.badge_colors_res_ids, badge_index)
    }

    pub fn dark_theme_badge_color_res_id(&self, badge_index: i32) -> i32 {
        let values = if self.dark_theme_badge_colors_res_ids.is_empty() {
            &self.badge_colors_res_ids
        } else {
            &self.dark_theme_badge_colors_res_ids
        };
        last_badge_resource(values, badge_index)
    }
}

fn last_badge_resource(values: &[i32], badge_index: i32) -> i32 {
    if badge_index < 0 || values.is_empty() {
        return 0;
    }
    values[usize::try_from(badge_index)
        .unwrap_or(usize::MAX)
        .min(values.len() - 1)]
}

/// One `config_user_types.xml` `change-user-type` operation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UserTypeUpgrade {
    /// XmlPullParser String; absent and TYPE_NULL remain null until the real upgrade consumer.
    pub from_type: Option<String>,
    /// Unknown/null destinations fail only after a matching source user is encountered.
    pub to_type: Option<String>,
    pub when_version_leq: i32,
}

/// The two mutable debug properties owned by UserManagerService's creation paths. This is not a
/// general property abstraction: production uses the actual property service at each matching
/// AOSP call site, while explicit framework-facts construction and the sealed fixture retain an
/// injected value for host tests.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum UserCreationPropertySource {
    Injected {
        creation_override: bool,
        managed_profile_max_per_parent: Option<i32>,
    },
    #[cfg(target_os = "android")]
    Device,
}

impl UserCreationPropertySource {
    pub(crate) fn injected(
        creation_override: bool,
        managed_profile_max_per_parent: Option<i32>,
    ) -> Self {
        Self::Injected {
            creation_override,
            managed_profile_max_per_parent,
        }
    }
}

/// Product/resource facts read at the User owner construction boundary.
#[derive(Clone, Debug, PartialEq)]
pub struct UserProductConfig {
    pub device_initial_sdk: i32,
    pub max_supported_users: usize,
    /// Construction-time result of `UserSystemPackageInstaller.getWhitelistMode()`: the mutable
    /// debug property is sampled once and otherwise falls back to the RRO-resolved framework
    /// integer.
    pub package_whitelist_mode: i32,
    pub managed_users_feature: bool,
    pub guest_users_ephemeral: bool,
    pub main_user_permanent_admin: bool,
    pub headless_system_user_mode: bool,
    pub can_switch_to_headless_system_user: bool,
    pub force_ephemeral_users: bool,
    // `Build.IS_DEBUGGABLE` is fixed for the process; the mutable properties themselves are
    // read through `creation_property_source` at their AOSP call sites.
    pub(crate) build_debuggable: bool,
    pub(crate) creation_property_source: UserCreationPropertySource,
    pub default_first_user_restrictions: RestrictionSet,
    // Production reopens Resources at UserManager's version/upgrade call sites. The public
    // version and rule fields below remain injected facts for explicit configuration fixtures.
    pub(crate) system_user_type_resources: bool,
    pub user_type_version: i32,
    pub user_type_upgrades: Vec<UserTypeUpgrade>,
    pub user_types: BTreeMap<String, UserTypeDetails>,
}

impl UserProductConfig {
    /// Exact built-in API-34 types plus the Cuttlefish phone overlay used by the sealed baseline.
    /// The production host obtains these values from the compiled framework resources; this
    /// constructor is the reference-product conformance fixture, not a runtime fallback.
    pub fn aosp_cf_phone_userdebug() -> Self {
        Self {
            device_initial_sdk: 34,
            max_supported_users: 4,
            package_whitelist_mode: 13,
            managed_users_feature: true,
            guest_users_ephemeral: false,
            main_user_permanent_admin: true,
            headless_system_user_mode: false,
            can_switch_to_headless_system_user: false,
            force_ephemeral_users: false,
            build_debuggable: true,
            creation_property_source: UserCreationPropertySource::injected(false, None),
            default_first_user_restrictions: RestrictionSet::new(),
            system_user_type_resources: false,
            user_type_version: USER_TYPE_VERSION_AOSP,
            user_type_upgrades: Vec::new(),
            user_types: aosp_default_user_types(
                false,
                true,
                &AospUserTypeBadgeResources::fixture(),
            ),
        }
    }
}

/// Built-in resource associations passed by the framework-resource loader. They remain local to
/// UserTypeFactory construction; D04 owns the resource resolver itself.
#[derive(Clone, Debug)]
pub(crate) struct AospUserTypeBadgeResources {
    pub managed: UserTypeBadgeResources,
    pub clone_profile: UserTypeBadgeResources,
    pub test: UserTypeBadgeResources,
}

impl AospUserTypeBadgeResources {
    fn fixture() -> Self {
        // The fixture is never a product resource source. Non-zero placeholders preserve the
        // built-in badge cardinality in host state tests without claiming a framework resource ID.
        Self {
            managed: UserTypeBadgeResources {
                icon_badge_res_id: 1,
                badge_plain_res_id: 2,
                badge_no_background_res_id: 3,
                badge_labels_res_ids: vec![4, 5, 6],
                badge_colors_res_ids: vec![7, 8, 9],
                dark_theme_badge_colors_res_ids: vec![10, 11, 12],
            },
            clone_profile: UserTypeBadgeResources {
                icon_badge_res_id: 13,
                badge_plain_res_id: 14,
                badge_no_background_res_id: 14,
                badge_labels_res_ids: vec![15],
                badge_colors_res_ids: vec![16],
                dark_theme_badge_colors_res_ids: vec![17],
            },
            test: UserTypeBadgeResources {
                icon_badge_res_id: 18,
                badge_plain_res_id: 19,
                badge_no_background_res_id: 20,
                badge_labels_res_ids: vec![4, 5, 6],
                badge_colors_res_ids: vec![7, 8, 9],
                dark_theme_badge_colors_res_ids: vec![10, 11, 12],
            },
        }
    }
}

/// Mechanical `UserTypeFactory.getDefaultBuilders()` translation. Product configuration only
/// customizes these builders through `config_user_types.xml`; it never uses the fixture above.
pub(crate) fn aosp_default_user_types(
    guest_users_ephemeral: bool,
    build_debuggable: bool,
    badges: &AospUserTypeBadgeResources,
) -> BTreeMap<String, UserTypeDetails> {
    let mut user_types = BTreeMap::new();
    let ordinary_properties = default_user_properties();

    let mut managed_properties = ordinary_properties.clone();
    managed_properties.insert("startWithParent".into(), AttributeValue::Boolean(true));
    managed_properties.insert("showInLauncher".into(), AttributeValue::Int(1));
    managed_properties.insert("showInSettings".into(), AttributeValue::Int(1));
    managed_properties.insert(
        "credentialShareableWithParent".into(),
        AttributeValue::Boolean(true),
    );
    let mut managed = details(
        USER_TYPE_PROFILE_MANAGED,
        FLAG_PROFILE,
        FLAG_MANAGED_PROFILE,
        None,
        Some(1),
        restrictions(&["no_wallpaper"]),
        managed_properties,
        badges.managed.clone(),
    );
    managed.default_secure_settings = vec![
        ("managed_profile_contact_remote_search".into(), "1".into()),
        ("cross_profile_calendar_enabled".into(), "1".into()),
    ];
    managed.default_cross_profile_intent_filters =
        super::defaults::managed_profile_intent_filters();
    user_types.insert(USER_TYPE_PROFILE_MANAGED.into(), managed);

    user_types.insert(
        USER_TYPE_FULL_SYSTEM.into(),
        details(
            USER_TYPE_FULL_SYSTEM,
            FLAG_SYSTEM | FLAG_FULL,
            FLAG_PRIMARY | FLAG_ADMIN | FLAG_MAIN,
            Some(1),
            None,
            RestrictionSet::new(),
            ordinary_properties.clone(),
            UserTypeBadgeResources::default(),
        ),
    );
    user_types.insert(
        USER_TYPE_FULL_SECONDARY.into(),
        details(
            USER_TYPE_FULL_SECONDARY,
            FLAG_FULL,
            0,
            None,
            None,
            restrictions(&["no_outgoing_calls", "no_sms"]),
            ordinary_properties.clone(),
            UserTypeBadgeResources::default(),
        ),
    );
    user_types.insert(
        USER_TYPE_FULL_GUEST.into(),
        details(
            USER_TYPE_FULL_GUEST,
            FLAG_FULL,
            FLAG_GUEST
                | if guest_users_ephemeral {
                    FLAG_EPHEMERAL
                } else {
                    0
                },
            Some(1),
            None,
            restrictions(&[
                "no_outgoing_calls",
                "no_sms",
                "no_config_wifi",
                "no_install_unknown_sources",
                "no_config_credentials",
            ]),
            ordinary_properties.clone(),
            UserTypeBadgeResources::default(),
        ),
    );
    user_types.insert(
        USER_TYPE_FULL_DEMO.into(),
        details(
            USER_TYPE_FULL_DEMO,
            FLAG_FULL,
            FLAG_DEMO,
            None,
            None,
            RestrictionSet::new(),
            ordinary_properties.clone(),
            UserTypeBadgeResources::default(),
        ),
    );
    user_types.insert(
        USER_TYPE_FULL_RESTRICTED.into(),
        details(
            USER_TYPE_FULL_RESTRICTED,
            FLAG_FULL,
            FLAG_RESTRICTED,
            None,
            None,
            RestrictionSet::new(),
            ordinary_properties.clone(),
            UserTypeBadgeResources::default(),
        ),
    );
    user_types.insert(
        USER_TYPE_SYSTEM_HEADLESS.into(),
        details(
            USER_TYPE_SYSTEM_HEADLESS,
            FLAG_SYSTEM,
            FLAG_PRIMARY | FLAG_ADMIN,
            Some(1),
            None,
            RestrictionSet::new(),
            ordinary_properties.clone(),
            UserTypeBadgeResources::default(),
        ),
    );

    let mut clone_properties = ordinary_properties.clone();
    clone_properties.insert("startWithParent".into(), AttributeValue::Boolean(true));
    clone_properties.insert("showInLauncher".into(), AttributeValue::Int(0));
    clone_properties.insert("showInSettings".into(), AttributeValue::Int(0));
    clone_properties.insert("inheritDevicePolicy".into(), AttributeValue::Int(1));
    clone_properties.insert("useParentsContacts".into(), AttributeValue::Boolean(true));
    clone_properties.insert(
        "updateCrossProfileIntentFiltersOnOTA".into(),
        AttributeValue::Boolean(true),
    );
    clone_properties.insert(
        "crossProfileIntentFilterAccessControl".into(),
        AttributeValue::Int(10),
    );
    clone_properties.insert(
        "crossProfileIntentResolutionStrategy".into(),
        AttributeValue::Int(1),
    );
    clone_properties.insert(
        "mediaSharedWithParent".into(),
        AttributeValue::Boolean(true),
    );
    clone_properties.insert(
        "credentialShareableWithParent".into(),
        AttributeValue::Boolean(true),
    );
    clone_properties.insert("deleteAppWithParent".into(), AttributeValue::Boolean(true));
    let mut clone = details(
        USER_TYPE_PROFILE_CLONE,
        FLAG_PROFILE,
        0,
        None,
        Some(1),
        RestrictionSet::new(),
        clone_properties,
        badges.clone_profile.clone(),
    );
    clone.default_secure_settings = vec![("user_setup_complete".into(), "1".into())];
    clone.default_cross_profile_intent_filters = super::defaults::clone_profile_intent_filters();
    user_types.insert(USER_TYPE_PROFILE_CLONE.into(), clone);

    if build_debuggable {
        let mut test_profile = details(
            USER_TYPE_PROFILE_TEST,
            FLAG_PROFILE,
            0,
            None,
            Some(2),
            restrictions(&["no_fun"]),
            ordinary_properties,
            badges.test.clone(),
        );
        test_profile.default_secure_settings = vec![("user_setup_complete".into(), "1".into())];
        user_types.insert(USER_TYPE_PROFILE_TEST.into(), test_profile);
    }

    user_types
}

/// API-34 permits OEM-defined profile types but not OEM-defined full or system user types.
pub(crate) fn new_oem_profile_type(name: String) -> UserTypeDetails {
    details(
        &name,
        FLAG_PROFILE,
        0,
        None,
        None,
        RestrictionSet::new(),
        default_user_properties(),
        UserTypeBadgeResources::default(),
    )
}

#[allow(clippy::too_many_arguments)]
fn details(
    name: &str,
    base_flags: u32,
    default_property_flags: u32,
    max_allowed: Option<usize>,
    max_allowed_per_parent: Option<usize>,
    default_restrictions: RestrictionSet,
    default_user_properties: BTreeMap<String, AttributeValue>,
    badge_resources: UserTypeBadgeResources,
) -> UserTypeDetails {
    let mut details = UserTypeDetails {
        name: name.into(),
        base_flags,
        default_property_flags,
        enabled: true,
        max_allowed_raw: aosp_limit_raw(max_allowed),
        max_allowed,
        max_allowed_per_parent_raw: aosp_limit_raw(max_allowed_per_parent),
        max_allowed_per_parent,
        default_restrictions,
        default_user_properties,
        label_res_id: 0,
        badge_resources,
        badge_count: 0,
        default_system_settings: Vec::new(),
        default_secure_settings: Vec::new(),
        default_cross_profile_intent_filters: Vec::new(),
    };
    details.refresh_badge_count();
    details
}

fn aosp_limit_raw(limit: Option<usize>) -> i32 {
    limit
        .map(|value| i32::try_from(value).unwrap_or(i32::MAX))
        .unwrap_or(-1)
}

pub(crate) fn normalized_user_limit(value: i32) -> Option<usize> {
    match value {
        -1 => None,
        value if value < 0 => Some(0),
        value => Some(value as usize),
    }
}

pub(crate) fn default_user_properties() -> BTreeMap<String, AttributeValue> {
    BTreeMap::from([
        ("showInLauncher".into(), AttributeValue::Int(0)),
        ("startWithParent".into(), AttributeValue::Boolean(false)),
        ("showInSettings".into(), AttributeValue::Int(0)),
        ("inheritDevicePolicy".into(), AttributeValue::Int(0)),
        ("useParentsContacts".into(), AttributeValue::Boolean(false)),
        (
            "updateCrossProfileIntentFiltersOnOTA".into(),
            AttributeValue::Boolean(false),
        ),
        (
            "crossProfileIntentFilterAccessControl".into(),
            AttributeValue::Int(0),
        ),
        (
            "crossProfileIntentResolutionStrategy".into(),
            AttributeValue::Int(0),
        ),
        (
            "mediaSharedWithParent".into(),
            AttributeValue::Boolean(false),
        ),
        (
            "credentialShareableWithParent".into(),
            AttributeValue::Boolean(false),
        ),
        ("deleteAppWithParent".into(), AttributeValue::Boolean(false)),
    ])
}

pub fn restrictions(values: &[&str]) -> RestrictionSet {
    values.iter().map(|value| (*value).to_owned()).collect()
}

pub fn is_valid_restriction(value: &str) -> bool {
    USER_RESTRICTIONS.binary_search(&value).is_ok()
}

/// Sorted exact `UserRestrictionsUtils.USER_RESTRICTIONS` set for API 34.
pub const USER_RESTRICTIONS: &[&str] = &[
    "allow_parent_profile_app_linking",
    "disallow_camera_toggle",
    "disallow_config_default_apps",
    "disallow_config_private_dns",
    "disallow_microphone_toggle",
    "disallow_unmute_device",
    "ensure_verify_apps",
    "no_add_clone_profile",
    "no_add_managed_profile",
    "no_add_user",
    "no_add_wifi_config",
    "no_adjust_volume",
    "no_airplane_mode",
    "no_ambient_display",
    "no_autofill",
    "no_bluetooth",
    "no_bluetooth_sharing",
    "no_camera",
    "no_cellular_2g",
    "no_change_wifi_state",
    "no_config_bluetooth",
    "no_config_brightness",
    "no_config_cell_broadcasts",
    "no_config_credentials",
    "no_config_date_time",
    "no_config_locale",
    "no_config_location",
    "no_config_mobile_networks",
    "no_config_screen_timeout",
    "no_config_tethering",
    "no_config_vpn",
    "no_config_wifi",
    "no_content_capture",
    "no_content_suggestions",
    "no_control_apps",
    "no_create_windows",
    "no_cross_profile_copy_paste",
    "no_data_roaming",
    "no_debugging_features",
    "no_factory_reset",
    "no_fun",
    "no_grant_admin",
    "no_install_apps",
    "no_install_unknown_sources",
    "no_install_unknown_sources_globally",
    "no_modify_accounts",
    "no_network_reset",
    "no_oem_unlock",
    "no_outgoing_beam",
    "no_outgoing_calls",
    "no_physical_media",
    "no_printing",
    "no_record_audio",
    "no_remove_managed_profile",
    "no_remove_user",
    "no_run_in_background",
    "no_safe_boot",
    "no_set_user_icon",
    "no_set_wallpaper",
    "no_share_location",
    "no_sharing_admin_configured_wifi",
    "no_sharing_into_profile",
    "no_sms",
    "no_system_error_dialogs",
    "no_ultra_wideband_radio",
    "no_unified_password",
    "no_uninstall_apps",
    "no_unmute_microphone",
    "no_usb_file_transfer",
    "no_user_switch",
    "no_wallpaper",
    "no_wifi_direct",
    "no_wifi_tethering",
];

pub fn user_id(uid: i32) -> i32 {
    uid / PER_USER_RANGE
}

pub fn app_id(uid: i32) -> i32 {
    uid % PER_USER_RANGE
}

pub fn uid(user_id: i32, app_id: i32) -> i32 {
    user_id * PER_USER_RANGE + app_id % PER_USER_RANGE
}

pub fn check_user_type_consistency(flags: u32) -> bool {
    at_most_one(flags & (FLAG_GUEST | FLAG_DEMO | FLAG_RESTRICTED | FLAG_PROFILE))
        && at_most_one(flags & (FLAG_PROFILE | FLAG_FULL))
        && at_most_one(flags & (FLAG_PROFILE | FLAG_SYSTEM))
}

fn at_most_one(flags: u32) -> bool {
    flags & flags.wrapping_sub(1) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_handle_arithmetic_matches_android() {
        assert_eq!(user_id(1_012_345), 10);
        assert_eq!(app_id(1_012_345), 12_345);
        assert_eq!(uid(10, 112_345), 1_012_345);
    }

    #[test]
    fn system_fallback_flags_match_reference_user_zero() {
        let config = UserProductConfig::aosp_cf_phone_userdebug();
        let system = &config.user_types[USER_TYPE_FULL_SYSTEM];
        assert_eq!(system.default_flags() | FLAG_INITIALIZED, 0x4c13);
        assert_eq!(config.max_supported_users, 4);
    }

    #[test]
    fn restriction_catalog_is_sorted_unique_and_exact_size() {
        assert!(USER_RESTRICTIONS.windows(2).all(|pair| pair[0] < pair[1]));
        assert_eq!(USER_RESTRICTIONS.len(), 73);
        assert!(is_valid_restriction("no_add_user"));
        assert!(!is_valid_restriction("no_made_up_native_restriction"));
    }

    #[test]
    fn user_type_consistency_matches_aosp_bit_rules() {
        assert!(check_user_type_consistency(FLAG_FULL | FLAG_GUEST));
        assert!(check_user_type_consistency(
            FLAG_PROFILE | FLAG_MANAGED_PROFILE
        ));
        assert!(!check_user_type_consistency(FLAG_FULL | FLAG_PROFILE));
        assert!(!check_user_type_consistency(FLAG_GUEST | FLAG_DEMO));
        assert!(!check_user_type_consistency(FLAG_SYSTEM | FLAG_PROFILE));
    }
}
