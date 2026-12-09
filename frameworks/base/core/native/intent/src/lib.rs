// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Shared Native value and matching semantics for Android 14 components and intents.
//!
//! This is the process-local equivalent of the shared `ComponentName`, `IntentFilter`, and
//! `PatternMatcher` values used by Package, ActivityManager, User, and Framework clients. It does
//! not provide a generic extras container: capability payloads remain owner-specific Rust/AIDL
//! types.

#[cfg(not(native_framework_libcore))]
extern crate self as native_intent;
#[cfg(not(native_framework_libcore))]
extern crate native_bundle;
#[cfg(not(native_framework_libcore))]
extern crate native_rect;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod parcel;

/// Native stack budget for recursively inlined Intent Parcel bodies.
pub const PARCEL_NESTING_LIMIT: usize = 64;
pub use parcel::{ParcelledIntent, ProcessEntryError};
#[cfg(native_framework_libcore)]
pub(crate) mod clip_data;
#[cfg(native_framework_libcore)]
pub use clip_data::{ClipData, ClipItem};
mod pattern;
mod xml_match_fields;
mod activity_uri;
pub use activity_uri::{main_activity_to_uri, main_selector_activity_to_uri};
pub use activity_uri::intent_without_extras_to_uri;

pub use pattern::{advanced_glob_matches, simple_glob_matches, validate_advanced_glob};
use std::collections::BTreeSet;
use std::fmt;
use std::slice;

/// `IntentFilter` insertion-ordered, duplicate-suppressing string collection.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OrderedStringSet<Text = String>(Vec<Text>);

impl<Text> Default for OrderedStringSet<Text> {
    fn default() -> Self { Self(Vec::new()) }
}

impl<Text: PartialEq> OrderedStringSet<Text> {
    /// Adds a value if absent and returns whether the set changed.
    pub fn insert(&mut self, value: Text) -> bool {
        if self.contains(&value) {
            false
        } else {
            self.0.push(value);
            true
        }
    }

    /// Tests exact string membership.
    pub fn contains<Q: ?Sized + PartialEq>(&self, value: &Q) -> bool
        where Text: std::borrow::Borrow<Q> {
        self.0.iter().any(|candidate| candidate.borrow() == value)
    }

    /// Iterates in Android insertion order.
    pub fn iter(&self) -> slice::Iter<'_, Text> {
        self.0.iter()
    }

    /// Returns the ordered values.
    pub fn as_slice(&self) -> &[Text] {
        &self.0
    }

    /// Removes all entries.
    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// Number of unique entries.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether no entries are present.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl<Text: PartialEq> FromIterator<Text> for OrderedStringSet<Text> {
    fn from_iter<T: IntoIterator<Item = Text>>(values: T) -> Self {
        let mut result = Self(Vec::new());
        for value in values {
            result.insert(value);
        }
        result
    }
}

impl<Text: PartialEq, const N: usize> From<[Text; N]> for OrderedStringSet<Text> {
    fn from(values: [Text; N]) -> Self {
        values.into_iter().collect()
    }
}

impl<'a, Text: PartialEq> IntoIterator for &'a OrderedStringSet<Text> {
    type Item = &'a Text;
    type IntoIter = slice::Iter<'a, Text>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// Exact package/class identity of an Android component.
#[derive(Clone, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ComponentName<Text = String> {
    fields:std::sync::Arc<ComponentNameFields<Text>>,
}
/// The original ComponentName's immutable final fields. Language field copies
/// retain this SAME allocation; equality/order/hash still compare its values.
/// package_name,class_name / members / same immutable native text fields / object end.
/// object_token / scalar / existing constructor-issued component identity / object end.
#[repr(C)]
pub struct ComponentNameFields<Text>{
    package_name: Text,
    class_name: Text,
    object_token: native_handler_runtime::ObjectToken,
}
// Constructor identity is not part of ComponentName's original value equality,
// ordering, hash or diagnostics. Language reference clones retain the same fields.
impl<Text:PartialEq> PartialEq for ComponentNameFields<Text>{
    fn eq(&self,other:&Self)->bool{self.package_name==other.package_name&&self.class_name==other.class_name}
}
impl<Text:Eq> Eq for ComponentNameFields<Text>{}
impl<Text:PartialOrd> PartialOrd for ComponentNameFields<Text>{
    fn partial_cmp(&self,other:&Self)->Option<std::cmp::Ordering>{
        match self.package_name.partial_cmp(&other.package_name){
            Some(std::cmp::Ordering::Equal)=>self.class_name.partial_cmp(&other.class_name),
            order=>order,
        }
    }
}
impl<Text:Ord> Ord for ComponentNameFields<Text>{
    fn cmp(&self,other:&Self)->std::cmp::Ordering{
        self.package_name.cmp(&other.package_name).then_with(||self.class_name.cmp(&other.class_name))
    }
}
impl<Text:std::hash::Hash> std::hash::Hash for ComponentNameFields<Text>{
    fn hash<H:std::hash::Hasher>(&self,state:&mut H){
        self.package_name.hash(state);self.class_name.hash(state);
    }
}
impl<Text:fmt::Debug> fmt::Debug for ComponentNameFields<Text>{
    fn fmt(&self,output:&mut fmt::Formatter<'_>)->fmt::Result{
        output.debug_struct("ComponentNameFields").field("package_name",&self.package_name)
            .field("class_name",&self.class_name).finish()
    }
}
impl<Text> std::ops::Deref for ComponentName<Text>{
    type Target=ComponentNameFields<Text>;
    fn deref(&self)->&Self::Target{&self.fields}
}
impl<Text:fmt::Debug> fmt::Debug for ComponentName<Text>{
    fn fmt(&self,output:&mut fmt::Formatter<'_>)->fmt::Result{
        output.debug_struct("ComponentName").field("package_name",&self.package_name)
            .field("class_name",&self.class_name).finish()
    }
}
impl<Text:Clone> ComponentName<Text>{
    /// Explicit original Java ComponentName.clone(), distinct from retaining
    /// a field/reference. No current field-copy caller is turned into clone().
    pub fn clone_object(&self)->Self{Self{fields:std::sync::Arc::new(ComponentNameFields{
        package_name:self.package_name.clone(),class_name:self.class_name.clone(),
        object_token:native_handler_runtime::ObjectToken::new()})}}
}
impl ComponentNameFields<Vec<u16>>{
    /// Borrow the same final package String units for this issuer's API loan.
    pub fn package_utf16(&self)->&[u16]{&self.package_name}
    /// Borrow the same final class String units for this issuer's API loan.
    pub fn class_utf16(&self)->&[u16]{&self.class_name}
}

/// The same ComponentName value with lossless String units for persistence consumers.
/// It does not replace non-scalar input or impose package/class-name validity checks.
pub type Utf16ComponentName = ComponentName<Vec<u16>>;

/// Same immutable ComponentName allocation and original Parcelable loans.
pub mod component_reference;

fn component_split<T: PartialEq>(value: &[T], slash: T, dot: T) -> Option<(usize, bool)> {
    let separator = value.iter().position(|unit| *unit == slash)?;
    let first = value.get(separator + 1)?;
    Some((separator, *first == dot))
}

impl ComponentName<Vec<u16>> {
    /// Original `ComponentName.toString()` with exact Java UTF-16 code units, including
    /// isolated surrogates retained by XML and Binder inputs.
    pub fn java_to_string_utf16(&self) -> Vec<u16> {
        let mut value: Vec<u16> = "ComponentInfo{".to_utf16_vec();
        value.extend_from_slice(&self.package_name);
        value.push(u16::from(b'/'));
        value.extend_from_slice(&self.class_name);
        value.push(u16::from(b'}'));
        value
    }
    /// Original non-null two-string constructor, without relative expansion or validation.
    pub fn from_utf16(package_name: Vec<u16>, class_name: Vec<u16>) -> Self {
        Self { fields:std::sync::Arc::new(ComponentNameFields{package_name,class_name,
            object_token:native_handler_runtime::ObjectToken::new()}) }
    }
    /// Original package String units.
    pub fn package_utf16(&self) -> &[u16] { &self.package_name }
    /// Original class String units, expanded by unflatten when necessary.
    pub fn class_utf16(&self) -> &[u16] { &self.class_name }
    /// Uses the same first-slash and leading-dot rules as the scalar input path.
    pub fn unflatten_utf16(value: &[u16]) -> Option<Self> {
        let (separator, relative) = component_split(value, u16::from(b'/'), u16::from(b'.'))?;
        let package = &value[..separator];
        let class = &value[separator + 1..];
        let mut expanded = if relative { package.to_vec() } else { Vec::new() };
        expanded.extend_from_slice(class);
        Some(Self::from_utf16(package.to_vec(), expanded))
    }
    /// Persistent package/class representation, without dropping isolated surrogates.
    pub fn flatten_utf16(&self) -> Vec<u16> {
        let mut result = self.package_name.clone();
        result.push(u16::from(b'/'));
        result.extend_from_slice(&self.class_name);
        result
    }
    /// Original flattenToShortString, preserving exact UTF-16 units and only
    /// abbreviating a class when the package prefix ends at its following dot.
    pub fn flatten_to_short_utf16(&self) -> Vec<u16> {
        let class = if self.class_name.starts_with(&self.package_name)
            && self.class_name.get(self.package_name.len()) == Some(&u16::from(b'.')) {
            &self.class_name[self.package_name.len()..]
        } else { &self.class_name };
        let mut result = self.package_name.clone();
        result.push(u16::from(b'/'));
        result.extend_from_slice(class);
        result
    }
}

impl ComponentName {
    /// Creates the explicit package/class identity used by Android's two-string constructor.
    pub fn new(package_name: impl Into<String>, class_name: impl Into<String>) -> Self {
        Self { fields:std::sync::Arc::new(ComponentNameFields{
            package_name: package_name.into(),
            class_name: class_name.into(),
            object_token:native_handler_runtime::ObjectToken::new(),
        }) }
    }

    /// Creates a relative class identity, applying Android's dot-expansion rules.
    pub fn create_relative(
        package_name: impl Into<String>,
        class_name: impl Into<String>,
    ) -> Result<Self, ComponentNameError> {
        let package_name = package_name.into();
        let mut class_name = class_name.into();
        if class_name.is_empty() {
            return Err(ComponentNameError::EmptyClassName);
        }
        if class_name.starts_with('.') {
            class_name.insert_str(0, &package_name);
        }
        Ok(Self::new(package_name, class_name))
    }

    /// Package name.
    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    /// Fully expanded class name.
    pub fn class_name(&self) -> &str {
        &self.class_name
    }

    /// Original `ComponentName.getShortClassName`, without changing the stored identity.
    pub fn short_class_name(&self) -> &str {
        self.class_name.strip_prefix(&self.package_name)
            .filter(|suffix| suffix.starts_with('.')).unwrap_or(&self.class_name)
    }

    /// `package/class` persistent representation.
    pub fn flatten_to_string(&self) -> String {
        format!("{}/{}", self.package_name, self.class_name)
    }

    /// Short persistent representation using a leading dot when the class belongs to package.
    pub fn flatten_to_short_string(&self) -> String {
        if let Some(relative) = self.class_name.strip_prefix(&self.package_name) {
            if relative.starts_with('.') {
                return format!("{}/{}", self.package_name, relative);
            }
        }
        self.flatten_to_string()
    }

    /// Debug representation used by `ComponentName.toShortString()`.
    pub fn to_short_string(&self) -> String {
        format!("{{{}/{}}}", self.package_name, self.class_name)
    }

    /// Java `ComponentName.hashCode()`, kept separate from Rust's map hasher.
    pub fn java_hash_code(&self) -> i32 {
        java_string_hash_code(&self.package_name)
            .wrapping_add(java_string_hash_code(&self.class_name))
    }

    /// Parses Android's flattened `package/class` representation.
    pub fn unflatten(value: &str) -> Option<Self> {
        let (slash, relative) = component_split(value.as_bytes(), b'/', b'.')?;
        let package_name = &value[..slash];
        let class_name = &value[slash + 1..];
        let class_name = if relative {
            format!("{package_name}{class_name}")
        } else {
            class_name.to_owned()
        };
        Some(Self::new(package_name, class_name))
    }
}

impl fmt::Display for ComponentName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "ComponentInfo{{{}/{}}}",
            self.package_name, self.class_name
        )
    }
}

/// Invalid relative component construction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ComponentNameError {
    /// Empty class names are rejected by `createRelative`.
    EmptyClassName,
}

impl fmt::Display for ComponentNameError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyClassName => formatter.write_str("component class name is empty"),
        }
    }
}

impl std::error::Error for ComponentNameError {}

/// Component families resolved by Package and launched by ActivityManager/ATMS.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ComponentKind {
    /// Activity or activity alias.
    Activity,
    /// Manifest or registered broadcast receiver.
    Receiver,
    /// Started or bound service.
    Service,
    /// Content provider.
    Provider,
}

/// `Intent.FLAG_FROM_BACKGROUND`.
pub const FLAG_FROM_BACKGROUND: u32 = 0x0000_0004;
/// `Intent.FLAG_EXCLUDE_STOPPED_PACKAGES`.
pub const FLAG_EXCLUDE_STOPPED_PACKAGES: u32 = 0x0000_0010;
/// `Intent.FLAG_INCLUDE_STOPPED_PACKAGES`.
pub const FLAG_INCLUDE_STOPPED_PACKAGES: u32 = 0x0000_0020;
/// `Intent.FLAG_RECEIVER_REGISTERED_ONLY`: deliver only to dynamically registered receivers.
pub const FLAG_RECEIVER_REGISTERED_ONLY: u32 = 0x4000_0000;
/// `Intent.FLAG_RECEIVER_REGISTERED_ONLY_BEFORE_BOOT` for the HDMI sticky broadcast.
pub const FLAG_RECEIVER_REGISTERED_ONLY_BEFORE_BOOT: u32 = 0x0400_0000;
/// Flags whose URI-grant authority cannot be changed by a PendingIntent sender.
pub const IMMUTABLE_FLAGS: u32 = 0x0000_00c3;

/// `Intent.FILL_IN_ACTION`.
pub const FILL_IN_ACTION: u32 = 1 << 0;
/// `Intent.FILL_IN_DATA`, covering both URI and MIME type as one field.
pub const FILL_IN_DATA: u32 = 1 << 1;
/// `Intent.FILL_IN_CATEGORIES`.
pub const FILL_IN_CATEGORIES: u32 = 1 << 2;
/// `Intent.FILL_IN_COMPONENT`.
pub const FILL_IN_COMPONENT: u32 = 1 << 3;
/// `Intent.FILL_IN_PACKAGE`.
pub const FILL_IN_PACKAGE: u32 = 1 << 4;
/// `Intent.FILL_IN_IDENTIFIER`.
pub const FILL_IN_IDENTIFIER: u32 = 1 << 8;

/// Android Intent fields that participate in component resolution and `filterEquals`.
///
/// Only extras consumed by existing shared Framework operations live here. Other owner-specific
/// payloads remain typed by their component operation; this is not a generic Bundle substitute.
#[derive(Debug)]
pub struct Intent<Text = String, UriValue = Text, ComponentValue = ComponentName<Text>,
    Categories = OrderedStringSet<Text>> {
    /// Action name.
    pub action: Option<Text>,
    /// Exact URI spelling/identity used by `Uri.equals` and `Intent.filterEquals`.
    pub data_uri: Option<UriValue>,
    /// Resolved MIME type.
    pub mime_type: Option<Text>,
    /// Optional identity included by `filterEquals` but ignored by `IntentFilter.match`.
    pub identifier: Option<Text>,
    /// Explicit package restriction.
    pub package_name: Option<Text>,
    /// Explicit component identity.
    pub component: Option<ComponentValue>,
    /// Original category collection. The Android API specialization uses the
    /// shared ArraySet's signed String-hash/collision iteration order. The
    /// existing scalar resolver projection retains its prior matching carrier.
    pub categories: Categories,
    /// Public Intent flags.
    pub flags: u32,
    /// Decomposed URI facts used by `IntentFilter.matchData`.
    pub data: IntentData,
    /// Intent.EXTRA_CLIENT_LABEL, including absent versus explicitly zero.
    pub client_label: Option<i32>,
    /// Intent.EXTRA_CLIENT_INTENT: the original PendingIntent Binder, never a copied record.
    pub client_intent: Option<binder::SpIBinder>,
    /// Intent.EXTRA_ALARM_COUNT, retaining absent versus an explicitly supplied zero.
    pub alarm_count: Option<i32>,
    /// Watchdog's ACTION_REBOOT "nowait" integer extra; absent is getIntExtra's zero default.
    pub reboot_nowait: Option<i32>,
    /// Intent.EXTRA_TIMEZONE on ACTION_TIMEZONE_CHANGED.
    pub time_zone: Option<String>,
    /// Intent.EXTRA_UID, retaining absent versus explicitly negative/zero.
    pub extra_uid: Option<i32>,
    /// Intent.EXTRA_USER_HANDLE.
    pub extra_user_handle: Option<i32>,
    /// Intent.EXTRA_USER Parcelable UserHandle identifier, distinct from EXTRA_USER_HANDLE.
    /// Outer None means absent; Some(None) retains an explicitly null Parcelable.
    pub extra_user: Option<Option<i32>>,
    /// Intent.EXTRA_REPLACING, including explicit false.
    pub extra_replacing: Option<bool>,
    /// Intent.EXTRA_REMOVED_FOR_ALL_USERS, present even when PackageRemovedInfo writes false.
    pub extra_removed_for_all_users: Option<bool>,
    /// Intent.EXTRA_DOCK_STATE, preserving an absent extra versus explicit UNDOCKED (zero).
    pub extra_dock_state: Option<i32>,
    /// WindowManagerPolicyConstants.EXTRA_HDMI_PLUGGED_STATE (`state`), including explicit false.
    pub extra_hdmi_plugged_state: Option<bool>,
    /// TelephonyManager.EXTRA_STATE (`state`) String: absent / explicit null / value.
    /// Shares its Bundle key with HDMI's boolean projection; at most one may be present.
    pub extra_phone_state: Option<Option<String>>,
    /// Intent.EXTRA_DISTRACTION_RESTRICTIONS; getIntExtra applies its caller's default.
    pub extra_distraction_restrictions: Option<i32>,
    /// Intent.EXTRA_SETTING_NAME (`setting_name`), including explicitly null String.
    pub extra_setting_name: Option<Option<String>>,
    /// Intent.EXTRA_SETTING_NEW_VALUE (`new_value`), including explicitly null String.
    pub extra_setting_new_value: Option<Option<String>>,
    /// Intent.EXTRA_SETTING_RESTORED_FROM_SDK_INT (`restored_from_sdk_int`).
    pub extra_setting_restored_from_sdk_int: Option<i32>,
    /// DevicePolicyManager.EXTRA_RESOURCE_TYPE, preserving absence for the
    /// original receiver's getIntExtra(key,-1) default at its actual call site.
    pub extra_resource_type: Option<i32>,
    /// SubscriptionManager.EXTRA_SUBSCRIPTION_INDEX, preserving absence and signed IDs.
    pub extra_subscription_index: Option<i32>,
    /// SubscriptionManager.EXTRA_SLOT_INDEX; independent of the subscription ID.
    pub extra_slot_index: Option<i32>,
    /// ConnectivityManager.EXTRA_DEVICE_TYPE ("deviceType"), including an explicit -1.
    pub extra_device_type: Option<i32>,
    /// ConnectivityManager.EXTRA_IS_ACTIVE ("isActive"), including explicit false.
    pub extra_is_active: Option<bool>,
    /// ConnectivityManager.EXTRA_REALTIME_NS ("tsNanos"), Android long without narrowing.
    pub extra_realtime_ns: Option<i64>,
    /// WindowManagerPolicy.EXTRA_START_REASON on the original Home launch Intent.
    pub extra_start_reason: Option<String>,
    /// WindowManagerPolicy.EXTRA_FROM_HOME_KEY on a Home launch.
    pub extra_from_home_key: Option<bool>,
    /// Intent.EXTRA_TEXT String on the original extras Bundle (PRE_BOOT HelpTrampoline).
    pub extra_text: Option<String>,
    /// Zen schedule provider's `time` long extra, distinct from AlarmManager's own trigger.
    pub extra_time: Option<i64>,
    /// Countdown provider's `condition_id` Uri Parcelable, retained in its original spelling.
    pub extra_condition_id: Option<String>,
    /// Original Uri Parcelable type 1/2/3 for `condition_id`; zero selects `Uri.parse`'s
    /// StringUri when constructing a new Intent and remains zero when the extra is absent.
    pub extra_condition_id_uri_type: i32,
    /// SnoozeHelper's `key` String extra, separate from its repost data URI.
    pub extra_key: Option<String>,
    /// SnoozeHelper's `userId` int extra; absence selects USER_SYSTEM in its receiver.
    pub extra_user_id: Option<i32>,
    /// NotificationManager.EXTRA_AUTOMATIC_ZEN_RULE_ID in the rule-status broadcast.
    pub extra_automatic_zen_rule_id: Option<String>,
    /// NotificationManager.EXTRA_AUTOMATIC_ZEN_RULE_STATUS, retaining an explicit zero.
    pub extra_automatic_zen_rule_status: Option<i32>,
    /// ACTION_INPUT_METHOD_CHANGED's original `input_method_id` String extra.
    pub extra_input_method_id: Option<String>,
    /// AccountManager.KEY_ACCOUNT_NAME on ACTION_ACCOUNT_REMOVED: absent/null/String.
    pub extra_account_name: Option<Option<String>>,
    /// AccountManager.KEY_ACCOUNT_TYPE on ACTION_ACCOUNT_REMOVED: absent/null/String.
    pub extra_account_type: Option<Option<String>>,
    /// EXTRA_PACKAGES: absent / null array / array with nullable elements. These broadcast
    /// consumers only read arrays; Intent copies retain the same array rather than deep-copy it.
    pub extra_packages: Option<Option<std::sync::Arc<Vec<Option<String>>>>>,
    /// EXTRA_CHANGED_PACKAGE_LIST, with the same presence and element-null semantics.
    pub extra_changed_package_list: Option<Option<std::sync::Arc<Vec<Option<String>>>>>,
    /// EXTRA_CHANGED_COMPONENT_NAME_LIST; distinct from the changed-package array.
    pub extra_changed_component_name_list: Option<Option<std::sync::Arc<Vec<Option<String>>>>>,
    /// EXTRA_CHANGED_COMPONENT_NAME: absent / explicitly null / String.
    pub extra_changed_component_name: Option<Option<String>>,
    /// EXTRA_DONT_KILL_APP, retaining the original explicit false.
    pub extra_dont_kill_app: Option<bool>,
    /// WallpaperManager.EXTRA_FROM_FOREGROUND_APP, retaining explicit false.
    pub extra_from_foreground_app: Option<bool>,
    /// EXTRA_REASON: absent / explicitly null / String.
    pub extra_reason: Option<Option<String>>,
    /// EXTRA_CHANGED_UID_LIST: absent / null / shared signed integer array.
    pub extra_changed_uid_list: Option<Option<std::sync::Arc<Vec<i32>>>>,
    /// AppWidgetManager.EXTRA_APPWIDGET_IDS ("appWidgetIds"), retaining absent,
    /// explicit null and the actual Binder-copied signed integer array.
    pub extra_app_widget_ids: Option<Option<std::sync::Arc<Vec<i32>>>>,
    /// AppWidgetManager.EXTRA_APPWIDGET_ID ("appWidgetId"), preserving absence
    /// independently of every signed identifier, including zero and negative values.
    pub extra_app_widget_id: Option<i32>,
}

// Keep the complete value copy at this owner instead of inlining all fields
// into every service/client. Field order and each field's Clone semantics stay unchanged.
impl<Text: Clone, UriValue: Clone, ComponentValue: Clone, Categories: Clone> Clone
    for Intent<Text, UriValue, ComponentValue, Categories> {
    #[inline(never)]
    fn clone(&self) -> Self {
        Self {
            action: self.action.clone(),
            data_uri: self.data_uri.clone(),
            mime_type: self.mime_type.clone(),
            identifier: self.identifier.clone(),
            package_name: self.package_name.clone(),
            component: self.component.clone(),
            categories: self.categories.clone(),
            flags: self.flags,
            data: self.data.clone(),
            client_label: self.client_label,
            client_intent: self.client_intent.clone(),
            alarm_count: self.alarm_count,
            reboot_nowait: self.reboot_nowait,
            time_zone: self.time_zone.clone(),
            extra_uid: self.extra_uid,
            extra_user_handle: self.extra_user_handle,
            extra_user: self.extra_user,
            extra_replacing: self.extra_replacing,
            extra_removed_for_all_users: self.extra_removed_for_all_users,
            extra_dock_state: self.extra_dock_state,
            extra_hdmi_plugged_state: self.extra_hdmi_plugged_state,
            extra_phone_state: self.extra_phone_state.clone(),
            extra_distraction_restrictions: self.extra_distraction_restrictions,
            extra_setting_name: self.extra_setting_name.clone(),
            extra_setting_new_value: self.extra_setting_new_value.clone(),
            extra_setting_restored_from_sdk_int: self.extra_setting_restored_from_sdk_int,
            extra_resource_type: self.extra_resource_type,
            extra_subscription_index: self.extra_subscription_index,
            extra_slot_index: self.extra_slot_index,
            extra_device_type: self.extra_device_type,
            extra_is_active: self.extra_is_active,
            extra_realtime_ns: self.extra_realtime_ns,
            extra_start_reason: self.extra_start_reason.clone(),
            extra_from_home_key: self.extra_from_home_key,
            extra_text: self.extra_text.clone(),
            extra_time: self.extra_time,
            extra_condition_id: self.extra_condition_id.clone(),
            extra_condition_id_uri_type: self.extra_condition_id_uri_type,
            extra_key: self.extra_key.clone(),
            extra_user_id: self.extra_user_id,
            extra_automatic_zen_rule_id: self.extra_automatic_zen_rule_id.clone(),
            extra_automatic_zen_rule_status: self.extra_automatic_zen_rule_status,
            extra_input_method_id: self.extra_input_method_id.clone(),
            extra_account_name: self.extra_account_name.clone(),
            extra_account_type: self.extra_account_type.clone(),
            extra_packages: self.extra_packages.clone(),
            extra_changed_package_list: self.extra_changed_package_list.clone(),
            extra_changed_component_name_list: self.extra_changed_component_name_list.clone(),
            extra_changed_component_name: self.extra_changed_component_name.clone(),
            extra_dont_kill_app: self.extra_dont_kill_app,
            extra_from_foreground_app: self.extra_from_foreground_app,
            extra_reason: self.extra_reason.clone(),
            extra_changed_uid_list: self.extra_changed_uid_list.clone(),
            extra_app_widget_ids: self.extra_app_widget_ids.clone(),
            extra_app_widget_id: self.extra_app_widget_id,
        }
    }
}

impl<Text, UriValue, ComponentValue, Categories: Default> Default
    for Intent<Text, UriValue, ComponentValue, Categories> {
    fn default() -> Self {
        Self {
            action: None, data_uri: None, mime_type: None, identifier: None,
            package_name: None, component: None, categories: Categories::default(),
            flags: 0, data: IntentData::default(), client_label: None, client_intent: None,
            alarm_count: None, reboot_nowait: None, time_zone: None, extra_uid: None,
            extra_user_handle: None, extra_user: None, extra_replacing: None,
            extra_removed_for_all_users: None, extra_dock_state: None,
            extra_hdmi_plugged_state: None, extra_phone_state: None,
            extra_distraction_restrictions: None, extra_setting_name: None,
            extra_setting_new_value: None, extra_setting_restored_from_sdk_int: None,
            extra_resource_type: None, extra_subscription_index: None, extra_slot_index: None,
            extra_device_type: None, extra_is_active: None, extra_realtime_ns: None,
            extra_start_reason: None, extra_from_home_key: None, extra_text: None, extra_time: None,
            extra_condition_id: None, extra_condition_id_uri_type: 0, extra_key: None,
            extra_user_id: None, extra_automatic_zen_rule_id: None,
            extra_automatic_zen_rule_status: None, extra_input_method_id: None,
            extra_account_name: None, extra_account_type: None, extra_packages: None,
            extra_changed_package_list: None, extra_changed_component_name_list: None,
            extra_changed_component_name: None, extra_dont_kill_app: None,
            extra_from_foreground_app: None, extra_reason: None, extra_changed_uid_list: None,
            extra_app_widget_ids: None,
            extra_app_widget_id: None,
        }
    }
}

impl Intent {
    /// Creates an otherwise-empty Intent with one action.
    pub fn with_action(action: impl Into<String>) -> Self {
        Self {
            action: Some(action.into()),
            ..Self::default()
        }
    }

    /// API-34's implicit camera predicate; an explicitly empty package still makes it explicit.
    pub fn is_implicit_image_capture_intent(&self) -> bool {
        self.package_name.is_none() && self.component.is_none()
            && matches!(self.action.as_deref(), Some("android.media.action.IMAGE_CAPTURE"
                | "android.media.action.IMAGE_CAPTURE_SECURE" | "android.media.action.VIDEO_CAPTURE"))
    }

    /// Adds a category with Android ArraySet duplicate suppression.
    pub fn add_category(&mut self, category: impl Into<String>) -> bool {
        self.categories.insert(category.into())
    }

    /// Adds flags without clearing existing bits.
    pub fn add_flags(&mut self, flags: u32) {
        self.flags |= flags;
    }

    /// Mechanical `Intent.setData`: data and MIME type are one structural field for `fillIn`.
    pub fn set_data_uri(&mut self, data_uri: Option<String>) {
        self.data_uri = data_uri;
        self.mime_type = None;
        self.data = self
            .data_uri
            .as_deref()
            .map(IntentData::from_uri_for_match)
            .unwrap_or_default();
    }

    /// Mechanical `Intent.setType`: setting a MIME type clears the data URI.
    pub fn set_mime_type(&mut self, mime_type: Option<String>) {
        self.data_uri = None;
        self.mime_type = mime_type;
        self.data = IntentData {
            mime_type: self.mime_type.clone(),
            ..IntentData::default()
        };
    }

    /// Mechanical `Intent.setDataAndType`, retaining both structural values.
    pub fn set_data_and_mime_type(&mut self, data_uri: Option<String>, mime_type: Option<String>) {
        self.data_uri = data_uri;
        self.mime_type = mime_type;
        self.data = self
            .data_uri
            .as_deref()
            .map(IntentData::from_uri_for_match)
            .unwrap_or_default();
        self.data.mime_type = self.mime_type.clone();
    }

    /// The narrow URI facts consumed by `IntentFilter.matchData`.
    ///
    /// `data_uri` is the authoritative `Uri` identity.  This method only derives the fields that
    /// AOSP feeds to `IntentFilter`; it deliberately is not a general-purpose `Uri` abstraction.
    pub fn matching_data(&self) -> IntentData {
        let mut data = self
            .data_uri
            .as_deref()
            .map(IntentData::from_uri_for_match)
            .unwrap_or_else(|| self.data.clone());
        data.mime_type = self.mime_type.clone();
        data
    }

    /// Applies Android's structural and shared-extra `Intent.fillIn` rules. Other typed owner
    /// payloads are merged by their operation owner.
    pub fn fill_in(&mut self, other: &Intent, flags: u32) -> u32 {
        let mut changes = 0;
        if other.action.is_some() && (self.action.is_none() || flags & FILL_IN_ACTION != 0) {
            self.action = other.action.clone();
            changes |= FILL_IN_ACTION;
        }
        if (other.data_uri.is_some() || other.data.has_uri || other.mime_type.is_some())
            && ((self.data_uri.is_none() && !self.data.has_uri && self.mime_type.is_none())
                || flags & FILL_IN_DATA != 0)
        {
            self.data_uri = other.data_uri.clone();
            self.mime_type = other.mime_type.clone();
            self.data = other.matching_data();
            changes |= FILL_IN_DATA;
        }
        if other.identifier.is_some()
            && (self.identifier.is_none() || flags & FILL_IN_IDENTIFIER != 0)
        {
            self.identifier = other.identifier.clone();
            changes |= FILL_IN_IDENTIFIER;
        }
        if !other.categories.is_empty()
            && (self.categories.is_empty() || flags & FILL_IN_CATEGORIES != 0)
        {
            self.categories = other.categories.clone();
            changes |= FILL_IN_CATEGORIES;
        }
        if other.package_name.is_some()
            && (self.package_name.is_none() || flags & FILL_IN_PACKAGE != 0)
        {
            self.package_name = other.package_name.clone();
            changes |= FILL_IN_PACKAGE;
        }
        // Like the Java owner, a sender can set or replace the component only when the creator
        // explicitly included FILL_IN_COMPONENT in the PendingIntent flags.
        if other.component.is_some() && flags & FILL_IN_COMPONENT != 0 {
            self.component = other.component.clone();
            changes |= FILL_IN_COMPONENT;
        }
        self.flags |= other.flags;
        // Intent.fillIn merges extras with this Intent taking precedence over the input.
        if self.client_label.is_none() { self.client_label = other.client_label; }
        if self.client_intent.is_none() { self.client_intent = other.client_intent.clone(); }
        if self.alarm_count.is_none() { self.alarm_count = other.alarm_count; }
        if self.reboot_nowait.is_none() { self.reboot_nowait = other.reboot_nowait; }
        if self.time_zone.is_none() { self.time_zone = other.time_zone.clone(); }
        if self.extra_uid.is_none() { self.extra_uid = other.extra_uid; }
        if self.extra_user_handle.is_none() { self.extra_user_handle = other.extra_user_handle; }
        if self.extra_user.is_none() { self.extra_user = other.extra_user; }
        if self.extra_replacing.is_none() { self.extra_replacing = other.extra_replacing; }
        if self.extra_removed_for_all_users.is_none() {
            self.extra_removed_for_all_users = other.extra_removed_for_all_users;
        }
        if self.extra_dock_state.is_none() { self.extra_dock_state = other.extra_dock_state; }
        if self.extra_hdmi_plugged_state.is_none() && self.extra_phone_state.is_none() {
            self.extra_hdmi_plugged_state = other.extra_hdmi_plugged_state;
            self.extra_phone_state = other.extra_phone_state.clone();
        }
        if self.extra_distraction_restrictions.is_none() {
            self.extra_distraction_restrictions = other.extra_distraction_restrictions;
        }
        if self.extra_setting_name.is_none() {
            self.extra_setting_name = other.extra_setting_name.clone();
        }
        if self.extra_account_name.is_none() {
            self.extra_account_name = other.extra_account_name.clone();
        }
        if self.extra_account_type.is_none() {
            self.extra_account_type = other.extra_account_type.clone();
        }
        if self.extra_setting_new_value.is_none() {
            self.extra_setting_new_value = other.extra_setting_new_value.clone();
        }
        if self.extra_setting_restored_from_sdk_int.is_none() {
            self.extra_setting_restored_from_sdk_int = other.extra_setting_restored_from_sdk_int;
        }
        if self.extra_resource_type.is_none() {
            self.extra_resource_type = other.extra_resource_type;
        }
        if self.extra_subscription_index.is_none() {
            self.extra_subscription_index = other.extra_subscription_index;
        }
        if self.extra_slot_index.is_none() { self.extra_slot_index = other.extra_slot_index; }
        if self.extra_start_reason.is_none() {
            self.extra_start_reason = other.extra_start_reason.clone();
        }
        if self.extra_from_home_key.is_none() {
            self.extra_from_home_key = other.extra_from_home_key;
        }
        if self.extra_text.is_none() { self.extra_text = other.extra_text.clone(); }
        if self.extra_time.is_none() { self.extra_time = other.extra_time; }
        if self.extra_condition_id.is_none() {
            self.extra_condition_id = other.extra_condition_id.clone();
            self.extra_condition_id_uri_type = other.extra_condition_id_uri_type;
        }
        if self.extra_key.is_none() { self.extra_key = other.extra_key.clone(); }
        if self.extra_user_id.is_none() { self.extra_user_id = other.extra_user_id; }
        if self.extra_automatic_zen_rule_id.is_none() {
            self.extra_automatic_zen_rule_id = other.extra_automatic_zen_rule_id.clone();
        }
        if self.extra_automatic_zen_rule_status.is_none() {
            self.extra_automatic_zen_rule_status = other.extra_automatic_zen_rule_status;
        }
        if self.extra_input_method_id.is_none() {
            self.extra_input_method_id = other.extra_input_method_id.clone();
        }
        if self.extra_packages.is_none() { self.extra_packages = other.extra_packages.clone(); }
        if self.extra_changed_package_list.is_none() {
            self.extra_changed_package_list = other.extra_changed_package_list.clone();
        }
        if self.extra_changed_component_name_list.is_none() {
            self.extra_changed_component_name_list = other.extra_changed_component_name_list.clone();
        }
        if self.extra_changed_component_name.is_none() {
            self.extra_changed_component_name = other.extra_changed_component_name.clone();
        }
        if self.extra_dont_kill_app.is_none() { self.extra_dont_kill_app = other.extra_dont_kill_app; }
        if self.extra_from_foreground_app.is_none() { self.extra_from_foreground_app = other.extra_from_foreground_app; }
        if self.extra_app_widget_id.is_none() { self.extra_app_widget_id = other.extra_app_widget_id; }
        if self.extra_reason.is_none() { self.extra_reason = other.extra_reason.clone(); }
        if self.extra_changed_uid_list.is_none() {
            self.extra_changed_uid_list = other.extra_changed_uid_list.clone();
        }
        changes
    }

    /// Exact `Intent.isExcludingStopped` precedence when include and exclude are both present.
    pub fn is_excluding_stopped(&self) -> bool {
        self.flags & (FLAG_EXCLUDE_STOPPED_PACKAGES | FLAG_INCLUDE_STOPPED_PACKAGES)
            == FLAG_EXCLUDE_STOPPED_PACKAGES
    }

    /// Clones only fields copied by Android's `COPY_MODE_FILTER`; public flags become zero.
    pub fn clone_filter(&self) -> Self {
        Self {
            action: self.action.clone(),
            data_uri: self.data_uri.clone(),
            mime_type: self.mime_type.clone(),
            identifier: self.identifier.clone(),
            package_name: self.package_name.clone(),
            component: self.component.clone(),
            categories: self.categories.clone(),
            flags: 0,
            data: self.matching_data(),
            client_label: None,
            client_intent: None,
            alarm_count: None,
            reboot_nowait: None,
            time_zone: None,
            extra_uid: None,
            extra_user_handle: None,
            extra_user: None,
            extra_replacing: None,
            extra_removed_for_all_users: None,
            extra_dock_state: None,
            extra_hdmi_plugged_state: None,
            extra_phone_state: None,
            extra_distraction_restrictions: None,
            extra_setting_name: None,
            extra_setting_new_value: None,
            extra_setting_restored_from_sdk_int: None,
            extra_resource_type: None,
            extra_subscription_index: None,
            extra_slot_index: None,
            extra_device_type: None,
            extra_is_active: None,
            extra_realtime_ns: None,
            extra_start_reason: None,
            extra_from_home_key: None,
            extra_text: None,
            extra_time: None,
            extra_condition_id: None,
            extra_condition_id_uri_type: 0,
            extra_key: None,
            extra_user_id: None,
            extra_automatic_zen_rule_id: None,
            extra_automatic_zen_rule_status: None,
            extra_input_method_id: None,
            extra_account_name: None,
            extra_account_type: None,
            extra_packages: None,
            extra_changed_package_list: None,
            extra_changed_component_name_list: None,
            extra_changed_component_name: None,
            extra_dont_kill_app: None,
            extra_from_foreground_app: None,
            extra_reason: None,
            extra_changed_uid_list: None,
            extra_app_widget_ids: None,
            extra_app_widget_id: None,
        }
    }

    /// Canonical equality/hash key used by `Intent.FilterComparison` in component owner maps.
    pub fn filter_key(&self) -> IntentFilterKey {
        IntentFilterKey {
            action: self.action.clone(),
            data_uri: self.data_uri.clone(),
            mime_type: self.mime_type.clone(),
            identifier: self.identifier.clone(),
            package_name: self.package_name.clone(),
            component: self.component.clone(),
            categories: self.categories.iter().cloned().collect(),
        }
    }

    /// Exact API-34 `Intent.filterEquals` comparison, excluding flags and owner payloads.
    pub fn filter_equals(&self, other: &Intent) -> bool {
        self.filter_key() == other.filter_key()
    }

    /// API-34 `Intent.filterHashCode`, using Java UTF-16 `String.hashCode` arithmetic.
    pub fn filter_hash_code(&self) -> i32 {
        let mut hash = 0_i32;
        for value in [
            self.action.as_deref(),
            self.data_uri.as_deref(),
            self.mime_type.as_deref(),
            self.identifier.as_deref(),
            self.package_name.as_deref(),
        ]
        .into_iter()
        .flatten()
        {
            hash = hash.wrapping_add(java_string_hash_code(value));
        }
        if let Some(component) = &self.component {
            hash = hash.wrapping_add(component.java_hash_code());
        }
        self.categories.iter().fold(hash, |result, category| {
            result.wrapping_add(java_string_hash_code(category))
        })
    }

    /// API-34 secure `Intent.toShortString` for the fields represented by this shared value.
    pub fn to_short_string(&self) -> String {
        self.format_short_string(true)
    }

    /// API-34 insecure `Intent.toShortString` for diagnostics that are explicitly permitted to
    /// include the raw URI spelling.
    pub fn to_insecure_short_string(&self) -> String {
        self.format_short_string(false)
    }

    fn format_short_string(&self, secure: bool) -> String {
        let mut fields = Vec::new();
        if let Some(action) = &self.action {
            fields.push(format!("act={action}"));
        }
        if !self.categories.is_empty() {
            fields.push(format!(
                "cat=[{}]",
                self.categories
                    .iter()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(",")
            ));
        }
        if let Some(data_uri) = &self.data_uri {
            let data = if secure {
                safe_uri_string(data_uri)
            } else {
                data_uri.clone()
            };
            fields.push(format!("dat={data}"));
        }
        if let Some(mime_type) = &self.mime_type {
            fields.push(format!("typ={mime_type}"));
        }
        if let Some(identifier) = &self.identifier {
            fields.push(format!("id={identifier}"));
        }
        if self.flags != 0 {
            fields.push(format!("flg=0x{:x}", self.flags));
        }
        if let Some(package_name) = &self.package_name {
            fields.push(format!("pkg={package_name}"));
        }
        if let Some(component) = &self.component {
            fields.push(format!("cmp={}", component.flatten_to_short_string()));
        }
        fields.join(" ")
    }

    /// Structural query consumed by Package's shared resolver.
    pub fn query(&self) -> IntentQuery {
        IntentQuery {
            action: self.action.clone(),
            categories: self.categories.clone(),
            data: self.matching_data(),
            package_name: self.package_name.clone(),
            component: self.component.clone(),
            exclude_stopped_packages: self.is_excluding_stopped(),
        }
    }
}

impl fmt::Display for Intent {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Intent {{ {} }}", self.to_short_string())
    }
}

/// Order-independent key matching Android `Intent.FilterComparison` equality fields.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct IntentFilterKey {
    action: Option<String>,
    data_uri: Option<String>,
    mime_type: Option<String>,
    identifier: Option<String>,
    package_name: Option<String>,
    component: Option<ComponentName>,
    categories: BTreeSet<String>,
}

/// Android `PatternMatcher` modes.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[repr(i32)]
pub enum PatternKind {
    /// Exact text.
    Literal = 0,
    /// Prefix text.
    Prefix = 1,
    /// Historical simple glob.
    SimpleGlob = 2,
    /// Android advanced glob.
    AdvancedGlob = 3,
    /// Suffix text.
    Suffix = 4,
}

/// One Android `PatternMatcher` value.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct DataPattern {
    /// Match mode.
    pub kind: PatternKind,
    /// Pattern text.
    pub value: String,
}

impl DataPattern {
    /// Validates construction-time advanced-glob syntax like `PatternMatcher`.
    pub fn new(kind: PatternKind, value: impl Into<String>) -> Result<Self, String> {
        let value = value.into();
        if kind == PatternKind::AdvancedGlob {
            validate_advanced_glob(&value)?;
        }
        Ok(Self { kind, value })
    }

    /// Matches one UTF-16-compatible Android string value.
    pub fn matches(&self, value: &str) -> bool {
        pattern_matches(self, value)
    }
}

impl fmt::Display for DataPattern {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = match self.kind {
            PatternKind::Literal => "LITERAL",
            PatternKind::Prefix => "PREFIX",
            PatternKind::SimpleGlob => "GLOB",
            PatternKind::AdvancedGlob => "ADVANCED",
            PatternKind::Suffix => "SUFFIX",
        };
        write!(formatter, "PatternMatcher{{{kind}: {}}}", self.value)
    }
}

/// One host and optional exact port in an intent filter.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DataAuthority {
    /// Host; a leading `*` is Android's suffix wildcard.
    pub host: String,
    /// Exact port, when declared.
    pub port: Option<i32>,
}

/// Shared Android intent-filter value. Entries preserve add order and suppress duplicates.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct IntentFilter {
    /// Resolve priority.
    pub priority: i32,
    /// Accepted actions.
    pub actions: OrderedStringSet,
    /// Accepted categories.
    pub categories: OrderedStringSet,
    /// MIME types.
    pub mime_types: Vec<String>,
    /// URI schemes.
    pub schemes: Vec<String>,
    /// URI authorities.
    pub authorities: Vec<DataAuthority>,
    /// URI paths.
    pub paths: Vec<DataPattern>,
    /// URI scheme-specific parts.
    pub scheme_specific_parts: Vec<DataPattern>,
}

impl IntentFilter {
    /// Releases parser growth capacity before an immutable parsed filter is published.
    /// Values, insertion order and subsequent mutation semantics are unchanged.
    #[inline(never)]
    pub fn shrink_to_fit(&mut self) {
        self.actions.0.shrink_to_fit();
        self.categories.0.shrink_to_fit();
        self.mime_types.shrink_to_fit();
        self.schemes.shrink_to_fit();
        self.authorities.shrink_to_fit();
        self.paths.shrink_to_fit();
        self.scheme_specific_parts.shrink_to_fit();
    }

    /// Adds an action with duplicate suppression.
    pub fn add_action(&mut self, action: impl Into<String>) -> bool {
        self.actions.insert(action.into())
    }

    /// Adds a category with duplicate suppression.
    pub fn add_category(&mut self, category: impl Into<String>) -> bool {
        self.categories.insert(category.into())
    }

    /// Adds a MIME type with duplicate suppression after validating basic Android spelling.
    pub fn add_data_type(&mut self, mime_type: impl Into<String>) -> Result<bool, String> {
        let mime_type = mime_type.into();
        let Some(slash) = mime_type.find('/') else {
            return Err(format!("malformed MIME type {mime_type:?}"));
        };
        if slash == 0 || slash + 1 >= mime_type.len() {
            return Err(format!("malformed MIME type {mime_type:?}"));
        }
        Ok(push_unique(&mut self.mime_types, mime_type))
    }

    /// Adds a URI scheme with duplicate suppression.
    pub fn add_data_scheme(&mut self, scheme: impl Into<String>) -> bool {
        push_unique(&mut self.schemes, scheme.into())
    }

    /// Matches action/categories/data and returns Android's match category/adjustment value.
    pub fn match_query(&self, query: &IntentQuery, default_only: bool) -> Option<i32> {
        intent_filter_match(self, query, default_only)
    }

    /// Matches action/categories/data and retains API-34's exact negative error result.
    pub fn match_query_result(&self, query: &IntentQuery, default_only: bool) -> i32 {
        intent_filter_match_result(self, query, default_only)
    }
}

/// Decomposed URI/MIME facts used by Android `IntentFilter.matchData`.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct IntentData {
    /// Resolved MIME type.
    pub mime_type: Option<String>,
    /// URI scheme.
    pub scheme: Option<String>,
    /// URI host.
    pub host: Option<String>,
    /// URI port.
    pub port: Option<i32>,
    /// URI path.
    pub path: Option<String>,
    /// URI scheme-specific part.
    pub scheme_specific_part: Option<String>,
    /// Distinguishes no URI from a URI whose decomposed fields are empty.
    pub has_uri: bool,
}

impl IntentData {
    /// Derives only the `Uri` accessors consumed by API-34 `IntentFilter.matchData`.
    ///
    /// The raw URI remains the identity value on `Intent`; this projection does not normalize or
    /// otherwise replace it.  URI grants, canonicalization, query handling, and UI ownership stay
    /// with their respective owners.
    pub fn from_uri_for_match(uri: &str) -> Self {
        let parsed = parse_intent_uri_for_match(uri);
        Self {
            mime_type: None,
            scheme: parsed.scheme,
            host: parsed.host,
            port: parsed.port,
            path: parsed.path,
            scheme_specific_part: Some(parsed.scheme_specific_part),
            has_uri: true,
        }
    }
}

/// Private, match-only projection of the API-34 `Uri` accessors used by `IntentFilter`.
///
/// Keeping this smaller than `Uri` is intentional: it has no grant, query, canonicalization, or
/// builder authority and never replaces the raw `Intent.data_uri` value.
#[derive(Debug)]
struct IntentUriMatchParts {
    scheme: Option<String>,
    scheme_specific_part: String,
    authority: Option<String>,
    host: Option<String>,
    port: Option<i32>,
    path: Option<String>,
}

fn parse_intent_uri_for_match(uri: &str) -> IntentUriMatchParts {
    let bytes = uri.as_bytes();
    let scheme_separator = uri.find(':');
    let after_scheme = scheme_separator.map(|index| index + 1).unwrap_or(0);
    // `StringUri.findFragmentSeparator()` starts at the scheme separator, so a `#` before a
    // later `:` is ordinary scheme text rather than a fragment delimiter.
    let fragment_separator = uri[after_scheme..]
        .find('#')
        .map(|offset| after_scheme + offset);
    let before_fragment = fragment_separator.unwrap_or(uri.len());
    let scheme_specific_part = decode_uri_component(&uri[after_scheme..before_fragment]);
    let hierarchical = scheme_separator.is_none() || bytes.get(after_scheme).copied() == Some(b'/');
    let authority = parse_intent_uri_authority(uri, after_scheme, before_fragment);
    let (host, port) = match authority.as_deref() {
        Some(authority) => {
            let (host, port) = parse_intent_uri_host_and_port(authority);
            (Some(host), port)
        }
        None => (None, None),
    };
    let path = parse_intent_uri_path(
        uri,
        after_scheme,
        before_fragment,
        authority.is_some(),
        hierarchical,
    );
    IntentUriMatchParts {
        scheme: scheme_separator.map(|index| uri[..index].to_owned()),
        scheme_specific_part,
        authority,
        host,
        port,
        path,
    }
}

fn parse_intent_uri_authority(
    uri: &str,
    after_scheme: usize,
    before_fragment: usize,
) -> Option<String> {
    let bytes = uri.as_bytes();
    if bytes.get(after_scheme).copied() != Some(b'/')
        || bytes.get(after_scheme + 1).copied() != Some(b'/')
    {
        return None;
    }
    let start = after_scheme + 2;
    let mut end = start;
    while end < before_fragment {
        match bytes[end] {
            b'/' | b'\\' | b'?' => break,
            _ => end += 1,
        }
    }
    Some(uri[start..end].to_owned())
}

fn parse_intent_uri_path(
    uri: &str,
    after_scheme: usize,
    before_fragment: usize,
    has_authority: bool,
    hierarchical: bool,
) -> Option<String> {
    if !hierarchical {
        return None;
    }
    let bytes = uri.as_bytes();
    let mut path_start = after_scheme;
    if has_authority {
        path_start += 2;
        while path_start < before_fragment {
            match bytes[path_start] {
                b'?' => return Some(String::new()),
                b'/' | b'\\' => break,
                _ => path_start += 1,
            }
        }
    }
    let mut path_end = path_start;
    while path_end < before_fragment && bytes[path_end] != b'?' {
        path_end += 1;
    }
    Some(decode_uri_component(&uri[path_start..path_end]))
}

fn parse_intent_uri_host_and_port(authority: &str) -> (String, Option<i32>) {
    let user_info_end = authority.rfind('@').map(|index| index + 1).unwrap_or(0);
    let port_separator = find_intent_uri_port_separator(authority);
    let host_end = port_separator.unwrap_or(authority.len());
    let host = decode_uri_component(&authority[user_info_end..host_end]);
    let port = port_separator.and_then(|separator| {
        decode_uri_component(&authority[separator + 1..])
            .parse::<i32>()
            .ok()
    });
    (host, port)
}

fn find_intent_uri_port_separator(authority: &str) -> Option<usize> {
    for index in (0..authority.len()).rev() {
        match authority.as_bytes()[index] {
            b':' => return Some(index),
            b'0'..=b'9' => {}
            _ => return None,
        }
    }
    None
}

/// API-34 `Uri.decode(..., false, UTF_8, false)` for the narrow match projection.
fn decode_uri_component(encoded: &str) -> String {
    let mut decoded = String::with_capacity(encoded.len());
    let encoded = encoded.to_utf16_vec();
    let mut literal_units = Vec::new();
    let mut percent_bytes = Vec::new();
    let mut index = 0;
    while index < encoded.len() {
        let character = encoded[index];
        index += 1;
        if character != u16::from(b'%') {
            flush_percent_bytes(&mut decoded, &mut percent_bytes);
            literal_units.push(character);
            continue;
        }

        flush_literal_units(&mut decoded, &mut literal_units);
        let mut byte = 0_u8;
        for _ in 0..2 {
            let Some(next) = encoded.get(index).copied() else {
                flush_percent_bytes(&mut decoded, &mut percent_bytes);
                decoded.push('\u{fffd}');
                return decoded;
            };
            index += 1;
            let Some(digit) = hex_digit(next) else {
                // This deliberately follows `UriCodec`: retain the partially accumulated byte,
                // emit one replacement character, then resume after the invalid code unit.
                flush_percent_bytes(&mut decoded, &mut percent_bytes);
                decoded.push('\u{fffd}');
                break;
            };
            byte = byte.wrapping_mul(16).wrapping_add(digit);
        }
        percent_bytes.push(byte);
    }
    flush_percent_bytes(&mut decoded, &mut percent_bytes);
    flush_literal_units(&mut decoded, &mut literal_units);
    decoded
}

fn hex_digit(character: u16) -> Option<u8> {
    match character {
        0x30..=0x39 => Some(character as u8 - b'0'),
        0x61..=0x66 => Some(character as u8 - b'a' + 10),
        0x41..=0x46 => Some(character as u8 - b'A' + 10),
        _ => None,
    }
}

fn flush_percent_bytes(decoded: &mut String, percent_bytes: &mut Vec<u8>) {
    if !percent_bytes.is_empty() {
        decoded.push_str(&String::from_utf8_lossy(percent_bytes));
        percent_bytes.clear();
    }
}

fn flush_literal_units(decoded: &mut String, literal_units: &mut Vec<u16>) {
    if !literal_units.is_empty() {
        decoded.push_str(&String::from_utf16_lossy(literal_units));
        literal_units.clear();
    }
}

fn safe_uri_string(uri: &str) -> String {
    let parsed = parse_intent_uri_for_match(uri);
    let Some(scheme) = parsed.scheme else {
        return String::new();
    };
    let mut safe = format!("{scheme}:");
    if ["tel", "sip", "sms", "smsto", "mailto", "nfc"]
        .iter()
        .any(|candidate| scheme.eq_ignore_ascii_case(candidate))
    {
        for code_unit in parsed.scheme_specific_part.encode_utf16() {
            match code_unit {
                value if value == u16::from(b'-') => safe.push('-'),
                value if value == u16::from(b'@') => safe.push('@'),
                value if value == u16::from(b'.') => safe.push('.'),
                _ => safe.push('x'),
            }
        }
        return safe;
    }

    if parsed.authority.is_some() {
        safe.push_str("//");
    }
    if let Some(host) = parsed.host {
        safe.push_str(&host);
    }
    if let Some(port) = parsed.port {
        safe.push(':');
        safe.push_str(&port.to_string());
    }
    if parsed.authority.is_some() || parsed.path.is_some() {
        safe.push_str("/...");
    }
    safe
}

/// Hash the UTF-16 contents with Java String.hashCode.
pub fn java_string_hash_code(value: &str) -> i32 {
    value.encode_utf16().fold(0_i32, |hash, code_unit| {
        hash.wrapping_mul(31).wrapping_add(i32::from(code_unit))
    })
}

/// Shared structural intent facts used for Package resolution and D03 component launch.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct IntentQuery {
    /// Optional action.
    pub action: Option<String>,
    /// Required categories.
    pub categories: OrderedStringSet,
    /// MIME/URI facts.
    pub data: IntentData,
    /// Explicit package restriction.
    pub package_name: Option<String>,
    /// Explicit component. Package resolution bypasses intent-filter matching when present.
    pub component: Option<ComponentName>,
    /// `FLAG_EXCLUDE_STOPPED_PACKAGES` after flag normalization.
    pub exclude_stopped_packages: bool,
}

/// `IntentFilter.MATCH_CATEGORY_EMPTY`.
pub const MATCH_CATEGORY_EMPTY: i32 = 0x010_0000;
/// `IntentFilter.NO_MATCH_TYPE`.
pub const NO_MATCH_TYPE: i32 = -1;
/// `IntentFilter.NO_MATCH_DATA`.
pub const NO_MATCH_DATA: i32 = -2;
/// `IntentFilter.NO_MATCH_ACTION`.
pub const NO_MATCH_ACTION: i32 = -3;
/// `IntentFilter.NO_MATCH_CATEGORY`.
pub const NO_MATCH_CATEGORY: i32 = -4;
/// `IntentFilter.MATCH_CATEGORY_SCHEME`.
pub const MATCH_CATEGORY_SCHEME: i32 = 0x020_0000;
/// `IntentFilter.MATCH_CATEGORY_HOST`.
pub const MATCH_CATEGORY_HOST: i32 = 0x030_0000;
/// `IntentFilter.MATCH_CATEGORY_PORT`.
pub const MATCH_CATEGORY_PORT: i32 = 0x040_0000;
/// `IntentFilter.MATCH_CATEGORY_PATH`.
pub const MATCH_CATEGORY_PATH: i32 = 0x050_0000;
/// `IntentFilter.MATCH_CATEGORY_SCHEME_SPECIFIC_PART`.
pub const MATCH_CATEGORY_SCHEME_SPECIFIC_PART: i32 = 0x058_0000;
/// `IntentFilter.MATCH_CATEGORY_TYPE`.
pub const MATCH_CATEGORY_TYPE: i32 = 0x060_0000;
/// Android's normal filter match adjustment.
pub const MATCH_ADJUSTMENT_NORMAL: i32 = 0x8000;

/// Matches a filter against shared structural intent facts.
pub fn intent_filter_match(
    filter: &IntentFilter,
    query: &IntentQuery,
    default_only: bool,
) -> Option<i32> {
    let result = intent_filter_match_result(filter, query, default_only);
    (result >= 0).then_some(result)
}

/// Matches a filter against shared structural intent facts and returns API-34's exact result.
pub fn intent_filter_match_result(
    filter: &IntentFilter,
    query: &IntentQuery,
    default_only: bool,
) -> i32 {
    if query
        .action
        .as_ref()
        .map_or(false, |action| !filter.actions.contains(action))
    {
        return NO_MATCH_ACTION;
    }
    let data_result = intent_filter_match_data(filter, &query.data);
    if data_result < 0 {
        return data_result;
    }
    if query
        .categories
        .iter()
        .any(|category| !filter.categories.contains(category))
        || default_only
            && !filter
                .categories
                .contains("android.intent.category.DEFAULT")
    {
        return NO_MATCH_CATEGORY;
    }
    data_result
}

/// API-34 `IntentFilter.matchData` over the shared URI/MIME projection.
pub fn intent_filter_match_data(filter: &IntentFilter, query: &IntentData) -> i32 {
    if filter.mime_types.is_empty() && filter.schemes.is_empty() {
        return if query.mime_type.is_none() && !query.has_uri {
            MATCH_CATEGORY_EMPTY + MATCH_ADJUSTMENT_NORMAL
        } else {
            NO_MATCH_DATA
        };
    }

    let mut matched = MATCH_CATEGORY_EMPTY;
    if !filter.schemes.is_empty() {
        let scheme = query.scheme.as_deref().unwrap_or("");
        if !filter.schemes.iter().any(|candidate| candidate == scheme) {
            return NO_MATCH_DATA;
        }
        matched = MATCH_CATEGORY_SCHEME;
        if !filter.scheme_specific_parts.is_empty() && query.has_uri {
            matched = if query
                .scheme_specific_part
                .as_deref()
                .map_or(false, |value| {
                    filter
                        .scheme_specific_parts
                        .iter()
                        .any(|pattern| pattern.matches(value))
                }) {
                MATCH_CATEGORY_SCHEME_SPECIFIC_PART
            } else {
                NO_MATCH_DATA
            };
        }
        if matched != MATCH_CATEGORY_SCHEME_SPECIFIC_PART && !filter.authorities.is_empty() {
            let Some(host) = query.host.as_deref() else {
                return NO_MATCH_DATA;
            };
            let Some(authority_result) = filter
                .authorities
                .iter()
                .filter_map(|authority| authority_match(authority, host, query.port))
                .next()
            else {
                return NO_MATCH_DATA;
            };
            matched = authority_result;
            if !filter.paths.is_empty() {
                let Some(path) = query.path.as_deref() else {
                    return NO_MATCH_DATA;
                };
                if !filter.paths.iter().any(|pattern| pattern.matches(path)) {
                    return NO_MATCH_DATA;
                }
                matched = MATCH_CATEGORY_PATH;
            }
        }
        if matched == NO_MATCH_DATA {
            return NO_MATCH_DATA;
        }
    } else if query.scheme.as_deref().map_or(false, |scheme| {
        !scheme.is_empty() && scheme != "content" && scheme != "file"
    }) {
        return NO_MATCH_DATA;
    }

    if filter.mime_types.is_empty() {
        if query.mime_type.is_some() {
            return NO_MATCH_TYPE;
        }
    } else {
        let Some(query_type) = query.mime_type.as_deref() else {
            return NO_MATCH_TYPE;
        };
        if !mime_type_matches(&filter.mime_types, query_type) {
            return NO_MATCH_TYPE;
        }
        matched = MATCH_CATEGORY_TYPE;
    }
    matched + MATCH_ADJUSTMENT_NORMAL
}

/// Android MIME wildcard matching shared by Package visibility and component resolution.
pub fn mime_type_matches(filter_types: &[String], query_type: &str) -> bool {
    if query_type == "*/*" {
        return !filter_types.is_empty();
    }
    filter_types.iter().any(|filter_type| {
        if filter_type == query_type || filter_type == "*/*" {
            return true;
        }
        match (
            filter_type.strip_suffix("/*"),
            query_type.strip_suffix("/*"),
        ) {
            (Some(filter_base), _) => query_type
                .strip_prefix(filter_base)
                .map_or(false, |rest| rest.starts_with('/')),
            (None, Some(query_base)) => filter_type
                .strip_prefix(query_base)
                .map_or(false, |rest| rest.starts_with('/')),
            (None, None) => false,
        }
    })
}

fn authority_match(
    authority: &DataAuthority,
    query_host: &str,
    query_port: Option<i32>,
) -> Option<i32> {
    let host = authority.host.strip_prefix('*').unwrap_or(&authority.host);
    let host_matches = if authority.host.starts_with('*') {
        query_host
            .to_ascii_lowercase()
            .ends_with(&host.to_ascii_lowercase())
    } else {
        query_host.eq_ignore_ascii_case(host)
    };
    if !host_matches {
        return None;
    }
    match authority.port {
        Some(port) if query_port == Some(port) => Some(MATCH_CATEGORY_PORT),
        Some(_) => None,
        None => Some(MATCH_CATEGORY_HOST),
    }
}

/// Matches one shared `PatternMatcher` value.
pub fn pattern_matches(pattern: &DataPattern, value: &str) -> bool {
    match pattern.kind {
        PatternKind::Literal => pattern.value == value,
        PatternKind::Prefix => value.starts_with(&pattern.value),
        PatternKind::Suffix => value.ends_with(&pattern.value),
        PatternKind::SimpleGlob => simple_glob_matches(&pattern.value, value),
        PatternKind::AdvancedGlob => advanced_glob_matches(&pattern.value, value),
    }
}

fn push_unique(values: &mut Vec<String>, value: String) -> bool {
    if values.contains(&value) {
        false
    } else {
        values.push(value);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn component_flattening_and_relative_expansion_match_android() {
        let component = ComponentName::create_relative("com.example", ".Main").unwrap();
        assert_eq!(component.class_name(), "com.example.Main");
        assert_eq!(
            component.flatten_to_string(),
            "com.example/com.example.Main"
        );
        assert_eq!(component.flatten_to_short_string(), "com.example/.Main");
        assert_eq!(
            ComponentName::unflatten("com.example/.Main"),
            Some(component)
        );
        assert_eq!(
            ComponentName::create_relative("com.example", "Main")
                .unwrap()
                .class_name(),
            "Main"
        );
        assert!(ComponentName::unflatten("missing-slash").is_none());
        let raw = Utf16ComponentName::unflatten_utf16(&[0xd800, 0x2f, 0x2e, 0x4d]).unwrap();
        assert_eq!(raw.package_utf16(), &[0xd800]);
        assert_eq!(raw.class_utf16(), &[0xd800, 0x2e, 0x4d]);
        assert_eq!(raw.flatten_utf16(), &[0xd800, 0x2f, 0xd800, 0x2e, 0x4d]);
        assert!(Utf16ComponentName::unflatten_utf16(&[0x70, 0x2f]).is_none());
    }

    #[test]
    fn ordered_filter_values_suppress_duplicates_without_sorting() {
        let mut filter = IntentFilter::default();
        assert!(filter.add_action("second"));
        assert!(filter.add_action("first"));
        assert!(!filter.add_action("second"));
        assert_eq!(filter.actions.as_slice(), ["second", "first"]);
    }

    #[test]
    fn intent_filter_comparison_ignores_category_order_and_excludes_extras_by_construction() {
        let mut first = Intent::with_action("example.ACTION");
        first.data_uri = Some("content://example/item".to_owned());
        first.mime_type = Some("text/plain".to_owned());
        first.identifier = Some("identity".to_owned());
        first.package_name = Some("example.package".to_owned());
        first.component = Some(ComponentName::new("example.package", "example.Service"));
        first.add_category("second");
        first.add_category("first");
        first.add_flags(FLAG_EXCLUDE_STOPPED_PACKAGES | 0x1000);
        first.client_label = Some(42);
        first.alarm_count = Some(3);

        let mut second = first.clone();
        second.categories.clear();
        second.add_category("first");
        second.add_category("second");
        second.flags = 0;
        second.client_label = Some(7);
        second.alarm_count = Some(0);
        assert_eq!(first.filter_key(), second.filter_key());

        let clone = first.clone_filter();
        assert_eq!(clone.flags, 0);
        assert_eq!(clone.client_label, None);
        assert!(clone.client_intent.is_none());
        assert_eq!(clone.alarm_count, None);
        let mut filled = first.clone();
        filled.fill_in(&second, 0);
        assert_eq!(filled.client_label, Some(42));
        assert_eq!(filled.alarm_count, Some(3));
        filled.alarm_count = None;
        filled.client_label = None;
        filled.fill_in(&second, 0);
        assert_eq!(filled.client_label, Some(7));
        assert_eq!(filled.alarm_count, Some(0));
        assert_eq!(clone.filter_key(), first.filter_key());
        assert!(first.is_excluding_stopped());
        first.add_flags(FLAG_INCLUDE_STOPPED_PACKAGES);
        assert!(!first.is_excluding_stopped());
    }

    #[test]
    fn intent_query_uses_resolved_type_and_uri_presence() {
        let mut intent = Intent::with_action("example.ACTION");
        intent.mime_type = Some("image/png".to_owned());
        intent.data_uri = Some("opaque:value".to_owned());
        intent.data.scheme = Some("opaque".to_owned());
        intent.package_name = Some("example.package".to_owned());
        intent.add_category("example.CATEGORY");
        let query = intent.query();
        assert_eq!(query.data.mime_type.as_deref(), Some("image/png"));
        assert!(query.data.has_uri);
        assert_eq!(query.package_name.as_deref(), Some("example.package"));
        assert!(query.component.is_none());
        assert_eq!(query.categories.as_slice(), ["example.CATEGORY"]);
    }

    #[test]
    fn intent_query_preserves_explicit_component_for_package_resolution() {
        let mut intent = Intent::with_action("ignored.for.explicit.component");
        intent.package_name = Some("ignored.package.restriction".to_owned());
        intent.component = Some(ComponentName::new(
            "example.package",
            "example.package.Service",
        ));

        assert_eq!(intent.query().component, intent.component);
    }

    #[test]
    fn filter_matches_action_categories_scheme_authority_path_and_mime() {
        let mut filter = IntentFilter::default();
        filter.add_action("example.ACTION");
        filter.add_category("android.intent.category.DEFAULT");
        filter.add_data_type("image/*").unwrap();
        filter.add_data_scheme("https");
        filter.authorities.push(DataAuthority {
            host: "*.example.com".to_owned(),
            port: Some(443),
        });
        filter.paths.push(DataPattern {
            kind: PatternKind::Prefix,
            value: "/images".to_owned(),
        });
        let query = IntentQuery {
            action: Some("example.ACTION".to_owned()),
            categories: ["android.intent.category.DEFAULT".to_owned()].into(),
            data: IntentData {
                mime_type: Some("image/png".to_owned()),
                scheme: Some("https".to_owned()),
                host: Some("cdn.example.com".to_owned()),
                port: Some(443),
                path: Some("/images/one".to_owned()),
                has_uri: true,
                ..IntentData::default()
            },
            ..IntentQuery::default()
        };
        assert_eq!(
            filter.match_query(&query, true),
            Some(MATCH_CATEGORY_TYPE + MATCH_ADJUSTMENT_NORMAL)
        );
    }
}
