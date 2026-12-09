// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use crate::native_shortcut_state::ShortcutStringMap;
#[cfg(not(target_os = "android"))]
use crate::native_shortcut_state::ShortcutCategories;
// Android service maps and queued work retain the SAME Framework allocation.
// The existing host-only state samples keep their non-platform input values;
// they do not execute or verify this Android object/persistence path.
#[cfg(target_os="android")]
pub use native_framework::native_shortcut_info::object::{Object as ShortcutInfo,Fields as ShortcutFields,
    ComponentName,Value,Bundle,IconKind,IconSpec,Person,CapabilityBinding};
#[cfg(not(target_os="android"))]
pub type ShortcutFields=ShortcutInfo;

pub const PER_USER_RANGE: u32 = 100_000;
pub const SYSTEM_UID: u32 = 1_000;
pub const SHELL_UID: u32 = 2_000;

pub const FLAG_DYNAMIC: u32 = 1;
pub const FLAG_PINNED: u32 = 1 << 1;
pub const FLAG_HAS_ICON_RES: u32 = 1 << 2;
pub const FLAG_HAS_ICON_FILE: u32 = 1 << 3;
pub const FLAG_KEY_FIELDS_ONLY: u32 = 1 << 4;
pub const FLAG_MANIFEST: u32 = 1 << 5;
pub const FLAG_DISABLED: u32 = 1 << 6;
pub const FLAG_STRINGS_RESOLVED: u32 = 1 << 7;
pub const FLAG_IMMUTABLE: u32 = 1 << 8;
pub const FLAG_ADAPTIVE_BITMAP: u32 = 1 << 9;
pub const FLAG_RETURNED_BY_SERVICE: u32 = 1 << 10;
pub const FLAG_ICON_FILE_PENDING_SAVE: u32 = 1 << 11;
pub const FLAG_SHADOW: u32 = 1 << 12;
pub const FLAG_LONG_LIVED: u32 = 1 << 13;
pub const FLAG_CACHED_NOTIFICATIONS: u32 = 1 << 14;
pub const FLAG_HAS_ICON_URI: u32 = 1 << 15;
pub const FLAG_CACHED_PEOPLE_TILE: u32 = 1 << 29;
pub const FLAG_CACHED_BUBBLES: u32 = 1 << 30;
pub const FLAG_CACHED_ALL: u32 =
    FLAG_CACHED_NOTIFICATIONS | FLAG_CACHED_PEOPLE_TILE | FLAG_CACHED_BUBBLES;

pub const DISABLED_REASON_NOT_DISABLED: i32 = 0;
pub const DISABLED_REASON_BY_APP: i32 = 1;
pub const DISABLED_REASON_APP_CHANGED: i32 = 2;
pub const DISABLED_REASON_UNKNOWN: i32 = 3;
pub const DISABLED_REASON_RESTORE_ISSUE: i32 = 100;
pub const DISABLED_REASON_VERSION_LOWER: i32 = 101;
pub const DISABLED_REASON_BACKUP_NOT_SUPPORTED: i32 = 102;
pub const DISABLED_REASON_SIGNATURE_MISMATCH: i32 = 103;

pub const MATCH_DYNAMIC: u32 = 1;
pub const MATCH_PINNED: u32 = 1 << 1;
pub const GET_KEY_FIELDS_ONLY: u32 = 1 << 2;
pub const MATCH_MANIFEST: u32 = 1 << 3;
pub const MATCH_CACHED: u32 = 1 << 4;
pub const MATCH_PINNED_BY_ANY_LAUNCHER: u32 = 1 << 10;
pub const GET_PERSONS_DATA: u32 = 1 << 11;
pub const GET_PERSISTED_DATA: u32 = 1 << 12;
pub const MATCH_ALL_KINDS: u32 = MATCH_DYNAMIC | MATCH_PINNED | MATCH_MANIFEST | MATCH_CACHED;

pub const CLONE_REMOVE_ICON: u32 = 1;
pub const CLONE_REMOVE_INTENT: u32 = 1 << 1;
pub const CLONE_REMOVE_NON_KEY_INFO: u32 = 1 << 2;
pub const CLONE_REMOVE_RES_NAMES: u32 = 1 << 3;
pub const CLONE_REMOVE_PERSON: u32 = 1 << 4;
pub const CLONE_REMOVE_FOR_CREATOR: u32 = CLONE_REMOVE_ICON | CLONE_REMOVE_RES_NAMES;
pub const CLONE_REMOVE_FOR_LAUNCHER: u32 =
    CLONE_REMOVE_ICON | CLONE_REMOVE_INTENT | CLONE_REMOVE_RES_NAMES | CLONE_REMOVE_PERSON;
pub const CLONE_REMOVE_FOR_LAUNCHER_APPROVAL: u32 =
    CLONE_REMOVE_INTENT | CLONE_REMOVE_RES_NAMES | CLONE_REMOVE_PERSON;
pub const CLONE_REMOVE_FOR_APP_PREDICTION: u32 = CLONE_REMOVE_ICON | CLONE_REMOVE_RES_NAMES;

pub const CACHE_FLAG_NOTIFICATIONS: u32 = 0;
pub const CACHE_FLAG_BUBBLES: u32 = 1;
pub const CACHE_FLAG_PEOPLE_TILE: u32 = 2;

pub const PERMISSION_ACCESS_SHORTCUTS: &str = "android.permission.ACCESS_SHORTCUTS";
pub const PERMISSION_UNLIMITED_SHORTCUTS: &str = "android.permission.UNLIMITED_SHORTCUTS_API_CALLS";
pub const PERMISSION_MANAGE_APP_PREDICTIONS: &str = "android.permission.MANAGE_APP_PREDICTIONS";
pub const PERMISSION_INTERACT_ACROSS_USERS_FULL: &str =
    "android.permission.INTERACT_ACROSS_USERS_FULL";
pub const PERMISSION_RESET_THROTTLING: &str =
    "android.permission.RESET_SHORTCUT_MANAGER_THROTTLING";
pub const PERMISSION_READ_FRAME_BUFFER: &str = "android.permission.READ_FRAME_BUFFER";

#[cfg(not(target_os="android"))]
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ComponentName {
    pub package_name: String,
    pub class_name: String,
}

#[cfg(not(target_os="android"))]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Value {
    Null,
    String(String),
    Long(i64),
    Boolean(bool),
    Bytes(Vec<u8>),
    StringArray(Vec<String>),
}

#[cfg(not(target_os="android"))]
pub type Bundle = BTreeMap<String, Value>;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IntentSpec {
    pub action: Option<String>,
    pub data_uri: Option<String>,
    pub mime_type: Option<String>,
    pub package_name: Option<String>,
    pub component: Option<ComponentName>,
    pub categories: BTreeSet<String>,
    pub flags: u32,
    pub extras: Bundle,
}

impl IntentSpec {
    pub fn view() -> Self {
        Self {
            action: Some("android.intent.action.VIEW".to_owned()),
            data_uri: None,
            mime_type: None,
            package_name: None,
            component: None,
            categories: BTreeSet::new(),
            flags: 0,
            extras: Bundle::new(),
        }
    }
}

#[cfg(not(target_os="android"))]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum IconKind {
    Resource,
    Bitmap,
    AdaptiveBitmap,
    Uri,
    AdaptiveUri,
}

#[cfg(not(target_os="android"))]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IconSpec {
    pub kind: IconKind,
    pub resource_id: u32,
    pub resource_package: Option<String>,
    pub uri: Option<String>,
    pub encoded_data: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

#[cfg(not(target_os="android"))]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Person {
    pub name: Option<String>,
    pub uri: Option<String>,
    pub key: Option<String>,
    pub icon_png: Option<Vec<u8>>,
    pub is_bot: bool,
    pub is_important: bool,
}

#[cfg(not(target_os="android"))]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CapabilityBinding {
    pub capability: String,
    pub parameter: String,
    pub values: Vec<String>,
}

#[cfg(not(target_os="android"))]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ShortcutInfo {
    pub user_id: u32,
    pub id: String,
    pub package_name: String,
    pub activity: Option<ComponentName>,
    pub short_label: Option<String>,
    pub long_label: Option<String>,
    pub disabled_message: Option<String>,
    pub short_label_resource_id: u32,
    pub long_label_resource_id: u32,
    pub disabled_message_resource_id: u32,
    pub short_label_resource_name: Option<String>,
    pub long_label_resource_name: Option<String>,
    pub disabled_message_resource_name: Option<String>,
    pub categories: ShortcutCategories,
    pub intents: Vec<crate::native_shortcut_state::ShortcutIntent>,
    pub rank: u32,
    pub extras: Bundle,
    pub last_changed_timestamp: i64,
    pub flags: u32,
    pub icon: Option<IconSpec>,
    /// Original mIconResId is independent of nullable mIcon and survives launcher cloning.
    pub icon_resource_id: u32,
    pub bitmap_path: Option<String>,
    pub icon_resource_name: Option<String>,
    pub icon_uri: Option<String>,
    pub locus_id: Option<String>,
    pub starting_theme_resource_name: Option<String>,
    pub persons: Vec<Person>,
    pub capability_bindings: Vec<CapabilityBinding>,
    pub disabled_reason: i32,
    pub excluded_surfaces: u32,
    pub implicit_rank: u32,
    pub rank_changed: bool,
}

#[cfg(not(target_os="android"))]
impl ShortcutInfo {
    pub fn new(fields:ShortcutFields)->Self{fields}
    pub fn fields(&self)->&ShortcutFields{self}
    pub fn fields_mut(&mut self)->&mut ShortcutFields{self}
    pub fn id(&self)->String{self.id.clone()}
    pub fn package_name(&self)->String{self.package_name.clone()}
    pub fn user_id(&self)->u32{self.user_id}
    pub fn replace_intents(&mut self,intents:Vec<crate::native_shortcut_state::ShortcutIntent>){self.intents=intents;}
    pub fn activity(&self)->Option<ComponentName>{self.activity.clone()}
    pub fn short_label(&self)->Option<String>{self.short_label.clone()}
    pub fn long_label(&self)->Option<String>{self.long_label.clone()}
    pub fn disabled_message(&self)->Option<String>{self.disabled_message.clone()}
    pub fn short_label_resource_id(&self)->u32{self.short_label_resource_id}
    pub fn long_label_resource_id(&self)->u32{self.long_label_resource_id}
    pub fn disabled_message_resource_id(&self)->u32{self.disabled_message_resource_id}
    pub fn short_label_resource_name(&self)->Option<String>{self.short_label_resource_name.clone()}
    pub fn long_label_resource_name(&self)->Option<String>{self.long_label_resource_name.clone()}
    pub fn disabled_message_resource_name(&self)->Option<String>{self.disabled_message_resource_name.clone()}
    pub fn categories(&self)->ShortcutCategories{self.categories.clone()}
    pub fn intents(&self)->Vec<crate::native_shortcut_state::ShortcutIntent>{self.intents.clone()}
    pub fn get_intents(&self)->Result<Vec<crate::native_shortcut_state::ShortcutIntent>,native_handler_runtime::CallbackFailure>{Ok(self.intents.clone())}
    pub fn rank(&self)->u32{self.rank}
    pub fn extras(&self)->Bundle{self.extras.clone()}
    pub fn last_changed_timestamp(&self)->i64{self.last_changed_timestamp}
    pub fn flags(&self)->u32{self.flags}
    pub fn icon(&self)->Option<IconSpec>{self.icon.clone()}
    pub fn icon_resource_id(&self)->u32{self.icon_resource_id}
    pub fn bitmap_path(&self)->Option<String>{self.bitmap_path.clone()}
    pub fn icon_resource_name(&self)->Option<String>{self.icon_resource_name.clone()}
    pub fn icon_uri(&self)->Option<String>{self.icon_uri.clone()}
    pub fn locus_id(&self)->Option<String>{self.locus_id.clone()}
    pub fn starting_theme_resource_name(&self)->Option<String>{self.starting_theme_resource_name.clone()}
    pub fn persons(&self)->Vec<Person>{self.persons.clone()}
    pub fn capability_bindings(&self)->Vec<CapabilityBinding>{self.capability_bindings.clone()}
    pub fn disabled_reason(&self)->i32{self.disabled_reason}
    pub fn excluded_surfaces(&self)->u32{self.excluded_surfaces}
    pub fn implicit_rank(&self)->u32{self.implicit_rank}
    pub fn rank_changed(&self)->bool{self.rank_changed}
    pub fn has_category(&self,category:&str)->bool{self.categories.contains(category)}
    pub fn has_flags(&self, flags: u32) -> bool {
        self.flags & flags != 0
    }

    pub fn is_enabled(&self) -> bool {
        self.flags & FLAG_DISABLED == 0
    }

    pub fn is_alive(&self) -> bool {
        self.flags & (FLAG_DYNAMIC | FLAG_PINNED | FLAG_MANIFEST | FLAG_CACHED_ALL) != 0
    }

    pub fn is_floating(&self) -> bool {
        self.flags & (FLAG_DYNAMIC | FLAG_MANIFEST) == 0
    }

    pub fn is_immutable(&self) -> bool {
        self.flags & FLAG_IMMUTABLE != 0
    }

    pub fn clear_icon(&mut self) {
        self.icon = None;
        self.icon_resource_id = 0;
        self.bitmap_path = None;
        self.icon_resource_name = None;
        self.icon_uri = None;
        self.flags &= !(FLAG_HAS_ICON_RES
            | FLAG_HAS_ICON_FILE
            | FLAG_ADAPTIVE_BITMAP
            | FLAG_ICON_FILE_PENDING_SAVE
            | FLAG_HAS_ICON_URI);
    }

    pub fn projected(&self,clone_flags:u32)->Result<Self,native_handler_runtime::CallbackFailure>{
        let mut result=self.clone_filtered(clone_flags)?;result.flags|=FLAG_RETURNED_BY_SERVICE;Ok(result)
    }

    pub fn clone_filtered(&self,clone_flags:u32)->Result<Self,native_handler_runtime::CallbackFailure>{
        // Original ShortcutInfo619–678 copies the always-kept fields first.
        // Do not clone an Intent/API resident and clear it afterwards: selected
        // launcher clones never acquire those removed fields in the first place.
        let full = clone_flags & CLONE_REMOVE_NON_KEY_INFO == 0;
        let icons = full && clone_flags & CLONE_REMOVE_ICON == 0;
        let names = full && clone_flags & CLONE_REMOVE_RES_NAMES == 0;
        Ok(Self {
            user_id: self.user_id, id: self.id.clone(), package_name: self.package_name.clone(),
            activity: self.activity.clone(), flags: self.flags | if full { 0 } else { FLAG_KEY_FIELDS_ONLY },
            last_changed_timestamp: self.last_changed_timestamp, disabled_reason: self.disabled_reason,
            locus_id: self.locus_id.clone(), excluded_surfaces: self.excluded_surfaces,
            icon_resource_id: self.icon_resource_id,
            icon: if icons { self.icon.clone() } else { None },
            bitmap_path: if icons { self.bitmap_path.clone() } else { None },
            icon_uri: if icons { self.icon_uri.clone() } else { None },
            short_label: if full { self.short_label.clone() } else { None },
            long_label: if full { self.long_label.clone() } else { None },
            disabled_message: if full { self.disabled_message.clone() } else { None },
            short_label_resource_id: if full { self.short_label_resource_id } else { 0 },
            long_label_resource_id: if full { self.long_label_resource_id } else { 0 },
            disabled_message_resource_id: if full { self.disabled_message_resource_id } else { 0 },
            categories: if full { self.categories.clone() } else { ShortcutCategories::new() },
            persons: if full && clone_flags & CLONE_REMOVE_PERSON == 0 { self.persons.clone() } else { Vec::new() },
            intents: if full && clone_flags & CLONE_REMOVE_INTENT == 0 { self.intents.clone() } else { Vec::new() },
            rank: if full { self.rank } else { 0 },
            extras: if full { self.extras.clone() } else { Bundle::new() },
            short_label_resource_name: if names { self.short_label_resource_name.clone() } else { None },
            long_label_resource_name: if names { self.long_label_resource_name.clone() } else { None },
            disabled_message_resource_name: if names { self.disabled_message_resource_name.clone() } else { None },
            icon_resource_name: if names { self.icon_resource_name.clone() } else { None },
            capability_bindings: self.capability_bindings.clone(),
            starting_theme_resource_name: self.starting_theme_resource_name.clone(),
            implicit_rank: 0, rank_changed: false,
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ShareTarget {
    pub target_class: ComponentName,
    pub categories: BTreeSet<String>,
    pub schemes: BTreeSet<String>,
    pub hosts: BTreeSet<String>,
    pub ports: BTreeSet<String>,
    pub paths: BTreeSet<String>,
    pub path_patterns: BTreeSet<String>,
    pub path_prefixes: BTreeSet<String>,
    pub mime_types: BTreeSet<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ShareShortcut {
    pub shortcut: ShortcutInfo,
    pub target_component: ComponentName,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageSnapshot {
    pub package_name: String,
    pub user_id: u32,
    pub uid: u32,
    pub version_code: i64,
    pub last_update_time: i64,
    pub backup_allowed: bool,
    pub signatures: Vec<Vec<u8>>,
    pub installed: bool,
    pub enabled: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ShortcutPackageInfo {
    pub version_code: i64,
    pub last_update_time: i64,
    pub backup_allowed: bool,
    pub backup_allowed_initialized: bool,
    pub backup_source_version_code: i64,
    pub backup_source_backup_allowed: bool,
    pub signatures: Vec<Vec<u8>>,
    pub shadow: bool,
}

impl Default for ShortcutPackageInfo {
    fn default() -> Self {
        Self { version_code: -1, last_update_time: 0, backup_allowed: false,
            backup_allowed_initialized: false, backup_source_version_code: -1,
            backup_source_backup_allowed: false, signatures: Vec::new(), shadow: false }
    }
}

impl ShortcutPackageInfo {
    pub fn from_snapshot(snapshot: &PackageSnapshot) -> Self {
        Self {
            version_code: snapshot.version_code,
            last_update_time: snapshot.last_update_time,
            backup_allowed: snapshot.backup_allowed,
            backup_allowed_initialized: true,
            backup_source_version_code: -1,
            backup_source_backup_allowed: false,
            signatures: snapshot.signatures.clone(),
            shadow: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ShortcutPackage {
    pub(in crate::native_shortcut_state) bitmap_saver: std::sync::Arc<crate::native_shortcut_state::bitmap::BitmapSaver>,
    pub package_name: String,
    pub package_user_id: u32,
    pub api_call_count: u32,
    pub last_reset_time: i64,
    pub last_known_foreground_elapsed_time: i64,
    pub app_search_schema_up_to_date: bool,
    pub package_info: ShortcutPackageInfo,
    pub shortcuts: ShortcutStringMap<ShortcutInfo>,
    pub transient_shortcuts: ShortcutStringMap<ShortcutInfo>,
    pub share_targets: Vec<ShareTarget>,
    pub runtime: Option<ShortcutPackageRuntime>,
}

impl ShortcutPackage {
    pub fn new(package_name: String, package_user_id: u32, _now: i64) -> Self {
        Self {
            bitmap_saver: crate::native_shortcut_state::bitmap::BitmapSaver::new(),
            package_name,
            package_user_id,
            api_call_count: 0,
            last_reset_time: 0,
            last_known_foreground_elapsed_time: 0,
            app_search_schema_up_to_date: false,
            package_info: ShortcutPackageInfo::default(),
            shortcuts: ShortcutStringMap::new(),
            transient_shortcuts: ShortcutStringMap::new(),
            share_targets: Vec::new(),
            runtime: None,
        }
    }
}

// Equality is the persisted PackageItem value, not its transient executor identity. Snapshot
// clones share the same BitmapSaver; disk reconstruction creates the original new field owner.
impl PartialEq for ShortcutPackage {
    fn eq(&self, other: &Self) -> bool {
        self.package_name == other.package_name && self.package_user_id == other.package_user_id
            && self.api_call_count == other.api_call_count && self.last_reset_time == other.last_reset_time
            && self.last_known_foreground_elapsed_time == other.last_known_foreground_elapsed_time
            && self.app_search_schema_up_to_date == other.app_search_schema_up_to_date && self.package_info == other.package_info
            && self.shortcuts == other.shortcuts && self.share_targets == other.share_targets
    }
}
impl Eq for ShortcutPackage {}

/// The original ShortcutPackage object. mPackages and Handler Message.obj hold
/// this SAME allocation, including its real BitmapSaver and package fields.
/// The storage mutex is only a short borrow under the original owner monitor;
/// Binder, resources and callbacks must run after its guard has been released.
struct PackageObjectFields {
    fields: std::sync::Mutex<ShortcutPackage>,
    user: std::sync::Mutex<std::sync::Weak<std::sync::Mutex<ShortcutUser>>>,
    outward: std::sync::Mutex<std::sync::Weak<std::sync::Mutex<PackageEnclosingFields>>>,
    monitor: native_monitor_client::Monitor,
    token: native_handler_runtime::ObjectToken,
    save_callback: native_handler_runtime::CallbackToken,
    save_token: native_handler_runtime::ObjectToken,
}
#[derive(Clone)]
pub struct ShortcutPackageObject(std::sync::Arc<PackageObjectFields>);
impl ShortcutPackageObject {
    pub fn new(fields: ShortcutPackage) -> Self {
        Self(std::sync::Arc::new(PackageObjectFields { fields: std::sync::Mutex::new(fields),
            user: std::sync::Mutex::new(std::sync::Weak::new()),
            outward: std::sync::Mutex::new(std::sync::Weak::new()),
            monitor: native_monitor_client::Monitor::new(), token: native_handler_runtime::ObjectToken::new(),
            save_callback: native_handler_runtime::CallbackToken::new(),
            save_token: native_handler_runtime::ObjectToken::new() }))
    }
    pub fn fields(&self) -> std::sync::MutexGuard<'_, ShortcutPackage> {
        self.0.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
    pub fn monitor(&self) -> &native_monitor_client::Monitor { &self.0.monitor }
    pub fn token(&self) -> native_handler_runtime::ObjectToken { self.0.token }
    pub fn save_callback(&self) -> native_handler_runtime::CallbackToken { self.0.save_callback }
    pub fn save_token(&self) -> native_handler_runtime::ObjectToken { self.0.save_token }
    pub fn replace_user(&self, user: &ShortcutUserObject) {
        *self.0.user.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = std::sync::Arc::downgrade(&user.0);
        let outward = self.0.outward.lock().unwrap_or_else(std::sync::PoisonError::into_inner).upgrade();
        if let Some(outward) = outward {
            // Existing escaped sp roots follow the SAME mutable mShortcutUser field;
            // a queued message must not pin only the old user's field snapshot.
            let service = user.fields().service.upgrade().expect("original published User service");
            let retired = std::mem::replace(&mut *outward.lock().unwrap_or_else(std::sync::PoisonError::into_inner),
                PackageEnclosingFields { user: user.clone(), service });
            drop(retired);
        }
    }
    pub fn rooted(&self) -> Result<ShortcutPackageSource, ShortcutError> {
        let mut outward = self.0.outward.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(enclosing) = outward.upgrade() {
            return Ok(ShortcutPackageSource { package: self.clone(), enclosing });
        }
        let user = self.0.user.lock().unwrap_or_else(std::sync::PoisonError::into_inner).upgrade()
            .ok_or_else(|| ShortcutError::Dependency("NativeBoundary: detached ShortcutPackage has no original User root".into()))?;
        let service = user.lock().unwrap_or_else(std::sync::PoisonError::into_inner).service.upgrade()
            .ok_or_else(|| ShortcutError::Dependency("NativeBoundary: detached ShortcutUser has no original Service root".into()))?;
        let enclosing = std::sync::Arc::new(std::sync::Mutex::new(
            PackageEnclosingFields { user: ShortcutUserObject(user), service }));
        *outward = std::sync::Arc::downgrade(&enclosing);
        Ok(ShortcutPackageSource { package: self.clone(), enclosing })
    }
}
impl fmt::Debug for ShortcutPackageObject {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result { self.fields().fmt(out) }
}

/// Outward sp reference. The inward map edges are weak toward User/Service;
/// every escaping Message keeps these exact original objects, not ids/snapshots.
#[derive(Clone)]
pub struct ShortcutPackageSource {
    pub package: ShortcutPackageObject,
    enclosing: std::sync::Arc<std::sync::Mutex<PackageEnclosingFields>>,
}
struct PackageEnclosingFields {
    user: ShortcutUserObject,
    service: std::sync::Arc<crate::native_shortcut_state::ShortcutAuthority>,
}
impl ShortcutPackageSource {
    pub fn user(&self) -> ShortcutUserObject {
        self.enclosing.lock().unwrap_or_else(std::sync::PoisonError::into_inner).user.clone()
    }
    pub fn service(&self) -> std::sync::Arc<crate::native_shortcut_state::ShortcutAuthority> {
        self.enclosing.lock().unwrap_or_else(std::sync::PoisonError::into_inner).service.clone()
    }
}

/// Original Package constructor's final UID and BackgroundThread executor.
#[derive(Clone)]
pub struct ShortcutPackageRuntime {
    pub uid: i32,
    pub executor: native_handler_runtime::HandlerExecutor,
}
impl fmt::Debug for ShortcutPackageRuntime {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("ShortcutPackage fields").field("mPackageUid", &self.uid).finish()
    }
}

#[derive(Clone, Copy)]
pub enum ShortcutPackageWork { NotifyListeners, Save, Remove }

/// Actual private ShortcutPackage session actions. No replacement AppSearch
/// request protocol or persistence state lives in this enum.
pub enum ShortcutAppSearchAction { Save(Vec<ShortcutInfo>), RemoveIds(Vec<String>), RemoveAll }

#[derive(Clone, Debug)]
pub struct ShortcutUserObject(std::sync::Arc<std::sync::Mutex<ShortcutUser>>);
impl ShortcutUserObject {
    pub fn new(mut user: ShortcutUser, service: std::sync::Weak<crate::native_shortcut_state::ShortcutAuthority>) -> Self {
        user.service = service;
        let object = Self(std::sync::Arc::new(std::sync::Mutex::new(user)));
        let packages = object.fields().packages.values().cloned().collect::<Vec<_>>();
        for package in packages { package.replace_user(&object); }
        object
    }
    pub fn fields(&self) -> std::sync::MutexGuard<'_, ShortcutUser> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}
impl PartialEq for ShortcutPackageObject {
    fn eq(&self, other: &Self) -> bool {
        if std::sync::Arc::ptr_eq(&self.0, &other.0) { return true; }
        let left = self.fields().clone();
        let right = other.fields().clone();
        left == right
    }
}
impl Eq for ShortcutPackageObject {}

#[derive(Clone, Debug)]
pub struct ShortcutLauncher {
    pub(in crate::native_shortcut_state) monitor: ShortcutItemMonitor,
    pub(in crate::native_shortcut_state) bitmap_saver: std::sync::Arc<crate::native_shortcut_state::bitmap::BitmapSaver>,
    pub package_name: String,
    pub package_user_id: u32,
    pub owner_user_id: u32,
    pub package_info: ShortcutPackageInfo,
    pub pinned_shortcuts: BTreeMap<(u32, String), BTreeSet<String>>,
}

impl ShortcutLauncher {
    pub fn new(package_name: String, package_user_id: u32, owner_user_id: u32) -> Self {
        Self {
            monitor: ShortcutItemMonitor(std::sync::Arc::new(native_monitor_client::Monitor::new())),
            bitmap_saver: crate::native_shortcut_state::bitmap::BitmapSaver::new(),
            package_name,
            package_user_id,
            owner_user_id,
            package_info: ShortcutPackageInfo::default(),
            pinned_shortcuts: BTreeMap::new(),
        }
    }
}

/// Original PackageItem.mLock, shared by cloned inward representations of the
/// same Launcher. It is not the BitmapSaver's independent executor storage.
#[derive(Clone)]
pub(in crate::native_shortcut_state) struct ShortcutItemMonitor(pub std::sync::Arc<native_monitor_client::Monitor>);
impl fmt::Debug for ShortcutItemMonitor {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result { out.write_str("ShortcutPackageItem.mLock") }
}
impl PartialEq for ShortcutLauncher {
    fn eq(&self, other: &Self) -> bool {
        self.package_name == other.package_name && self.package_user_id == other.package_user_id
            && self.owner_user_id == other.owner_user_id && self.package_info == other.package_info
            && self.pinned_shortcuts == other.pinned_shortcuts
    }
}
impl Eq for ShortcutLauncher {}

/// The original ShortcutUser's Context/nullable AppSearchManager/executor and in-flight list.
/// This finite same-product interface keeps these fields in their User, not a side registry.
pub trait ShortcutUserRuntimeFields: Send + Sync {
    fn cancel_all_in_flight_tasks(&self) -> Result<(), ShortcutError>;
    /// Same ShortcutPackage override and its original User's manager/future fields.
    /// The internal state fragment does not statically copy the AppSearch module owner.
    fn package_app_search_action(&self, source: ShortcutPackageSource,
        action: ShortcutAppSearchAction) -> Result<(), ShortcutError>;
}

#[derive(Clone)]
pub struct ShortcutUserRuntime(pub std::sync::Arc<dyn ShortcutUserRuntimeFields>);
impl fmt::Debug for ShortcutUserRuntime {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result { out.write_str("ShortcutUser fields") }
}
impl PartialEq for ShortcutUserRuntime {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(std::sync::Arc::as_ptr(&self.0) as *const (),
            std::sync::Arc::as_ptr(&other.0) as *const ())
    }
}
impl Eq for ShortcutUserRuntime {}

#[derive(Clone, Debug)]
pub struct ShortcutUser {
    pub(in crate::native_shortcut_state) service: std::sync::Weak<crate::native_shortcut_state::ShortcutAuthority>,
    pub user_id: u32,
    pub known_locales: Option<String>,
    pub last_app_scan_time: i64,
    pub last_app_scan_os_fingerprint: Option<String>,
    pub restore_from_os_fingerprint: Option<String>,
    pub cached_launcher: Option<String>,
    pub packages: ShortcutStringMap<ShortcutPackageObject>,
    pub launchers: BTreeMap<(u32, String), ShortcutLauncher>,
    pub nonpersistent_host_packages: BTreeMap<u32, String>,
    /// None only for detached value/parser test construction. Production initializes the
    /// same user's fields before reading its attributes and before publishing it in mUsers.
    pub runtime: Option<ShortcutUserRuntime>,
}

impl ShortcutUser {
    pub fn new(user_id: u32, locales: String) -> Self {
        Self {
            service: std::sync::Weak::new(),
            user_id,
            known_locales: if locales.is_empty() { None } else { Some(locales) },
            last_app_scan_time: 0,
            last_app_scan_os_fingerprint: None,
            restore_from_os_fingerprint: None,
            cached_launcher: None,
            packages: ShortcutStringMap::new(),
            launchers: BTreeMap::new(),
            nonpersistent_host_packages: BTreeMap::new(),
            runtime: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CallerIdentity {
    pub uid: u32,
    pub pid: u32,
}

impl CallerIdentity {
    pub fn user_id(self) -> u32 {
        self.uid / PER_USER_RANGE
    }

    pub fn app_id(self) -> u32 {
        self.uid % PER_USER_RANGE
    }

    pub fn is_system(self) -> bool {
        self.app_id() == SYSTEM_UID
    }

    pub fn is_shell(self) -> bool {
        self.app_id() == SHELL_UID
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PublisherMutationKind {
    SetDynamic,
    AddDynamic,
    Update,
    PushDynamic,
    RemoveDynamic,
    RemoveAllDynamic,
    Disable,
    Enable,
    RemoveLongLived,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PublisherMutation {
    pub kind: PublisherMutationKind,
    pub user_id: u32,
    pub package_name: String,
    pub shortcuts: Vec<ShortcutInfo>,
    pub shortcut_ids: Vec<String>,
    pub disabled_message: Option<String>,
    pub disabled_message_resource_id: u32,
    pub for_pin_request: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MutationResult {
    pub success: bool,
    pub changed: bool,
    pub remaining_calls: u32,
    pub reset_time_millis: i64,
    pub shortcuts: Vec<ShortcutInfo>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ShortcutQuery {
    pub user_id: u32,
    pub launcher_user_id: u32,
    pub package_name: Option<String>,
    pub shortcut_ids: BTreeSet<String>,
    pub locus_ids: BTreeSet<String>,
    pub activity: Option<ComponentName>,
    pub changed_since: i64,
    pub query_flags: u32,
    pub clone_flags: u32,
    pub calling_package: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UsageLimit {
    pub max_shortcuts_per_activity: u32,
    pub max_shortcuts_per_app: u32,
    pub max_updates_per_interval: u32,
    pub remaining_call_count: u32,
    pub reset_time_millis: i64,
    pub icon_max_width: u32,
    pub icon_max_height: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackageEventKind {
    Added,
    Removed,
    Changed,
    DataCleared,
    Available,
    Unavailable,
    Suspended,
    Unsuspended,
    LoadingProgress,
    ShortcutsChanged,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PackageEvent {
    pub kind: PackageEventKind,
    pub user_id: u32,
    pub package_name: String,
    pub package_names: Vec<String>,
    pub replacing: bool,
    pub loading_progress: f32,
    pub extras: Option<Vec<u8>>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PinRequest {
    pub request_type: i32,
    pub user_id: u32,
    pub package_name: String,
    pub shortcut: Option<ShortcutInfo>,
    pub app_widget_provider_info: Option<Vec<u8>>,
    pub app_widget_extras: Option<Vec<u8>>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ShortcutError {
    Original(native_handler_runtime::CallbackFailure),
    Security(String),
    InvalidArgument(String),
    IllegalState(String),
    UserLocked(u32),
    NotFound(String),
    RateLimited,
    Io(String),
    Dependency(String),
}

impl fmt::Display for ShortcutError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Original(error) => fmt::Display::fmt(error, formatter),
            Self::Security(message)
            | Self::InvalidArgument(message)
            | Self::IllegalState(message)
            | Self::NotFound(message)
            | Self::Io(message)
            | Self::Dependency(message) => formatter.write_str(message),
            Self::UserLocked(user_id) => {
                write!(formatter, "User {user_id} is locked or not running")
            }
            Self::RateLimited => formatter.write_str("Shortcut API call rate limit exceeded"),
        }
    }
}

impl std::error::Error for ShortcutError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::Original(error) => Some(error), _ => None }
    }
}
impl ShortcutError {
    pub fn into_callback_failure(self) -> native_handler_runtime::CallbackFailure {
        match self { Self::Original(original) => original,
            other => native_handler_runtime::CallbackFailure::new(other) }
    }
}

impl From<native_handler_runtime::CallbackFailure> for ShortcutError{
    fn from(cause:native_handler_runtime::CallbackFailure)->Self{Self::Original(cause)}
}

impl From<std::io::Error> for ShortcutError {
    fn from(error: std::io::Error) -> Self {
        #[cfg(target_os = "android")]
        if let Some(original) = error.get_ref().and_then(|source|
            source.downcast_ref::<crate::native_shortcut_state::persistence::writer::OriginalWriteFailure>()) {
            return Self::Original(original.0.clone());
        }
        #[cfg(target_os = "android")]
        let error = match native_framework::native_xml::into_uncaught(error) {
            Ok(original) => return Self::Original(unsafe {
                native_handler_runtime::CallbackFailure::from_uncaught(original) }),
            Err(error) => error,
        };
        let error = match native_atomic_file::into_policy_uncaught(error) {
            Ok(original) => return Self::Original(unsafe {
                native_handler_runtime::CallbackFailure::from_uncaught(original) }),
            Err(error) => error,
        };
        #[cfg(target_os = "android")]
        let error = match native_atomic_file::into_uncaught(error) {
            Ok(original) => return Self::Original(unsafe {
                native_handler_runtime::CallbackFailure::from_uncaught(original) }),
            Err(error) => error,
        };
        Self::Original(native_handler_runtime::CallbackFailure::new(error))
    }
}

// Validation failures in this owner's legacy wire projection retain the existing
// IllegalArgumentException classification; original Throwable failures use Original.
impl From<String> for ShortcutError {
    fn from(message: String) -> Self { Self::InvalidArgument(message) }
}

#[cfg(native_services_image)]
use native_framework::native_atomic_file;
