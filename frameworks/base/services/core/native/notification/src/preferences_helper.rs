// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/notification/PreferencesHelper.java
// Copyright (c) 2018, The Android Open Source Project

//! The original `PreferencesHelper` ranking-policy authority.  Its package and channel maps
//! are retained across policy restore, SystemNotificationChannels registration and posting;
//! this is not a parser-only copy of notification state.

#[cfg(native_services_image)]
use native_framework::native_system_time;
#[cfg(not(native_services_image))]
use native_system_time_client as native_system_time;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_framework::native_content_settings_client::NativeSettingsIntClient;
use native_framework::native_context_impl::{NativeApplicationContext, NativeContextPackageManager};
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_notification_channel::{group::NotificationChannelGroup, NotificationChannel};
use native_framework::native_xml::{
    serializer::ResolvedSerializer, Element, Event, ResolvedReader,
};
use parking_lot::ReentrantMutex;
use std::error::Error;
use std::collections::BTreeMap;
use std::io;
use std::sync::{Arc, Mutex, MutexGuard};

type PackageRestoreError = Box<dyn Error + Send + Sync>;

fn invalid_package_state() -> PackageRestoreError {
    Box::new(io::Error::new(
        io::ErrorKind::InvalidData,
        "PackagePreferences missing",
    ))
}

fn creation_argument(message: &str) -> CallbackFailure {
    native_throwable_sdk::illegal_argument_message(Some(&message.to_utf16_vec()))
}

fn creation_failure(error: PackageRestoreError) -> CallbackFailure {
    let error = match error.downcast::<CallbackFailure>() {
        Ok(original) => return *original,
        Err(error) => error,
    };
    let error = match error.downcast::<binder::Status>() {
        Ok(original) => return native_framework::native_binder_death::failure::status_to_callback_failure(*original),
        Err(error) => error,
    };
    match error.downcast::<native_framework::native_system_resources_client::ResourceReadError>() {
        Ok(original) => crate::notification_manager_service::notification_record::resource_failure(*original),
        Err(error) => CallbackFailure::from_boxed(error),
    }
}

/// The existing RankingHandler, MetricsLogger, NotificationChannelLogger and Zen owner must
/// perform these original effects; PreferencesHelper retains the package monitor around the
/// first three callbacks and releases it before the DND recomputation callback.
pub(in crate::notification_manager_service) trait ChannelMutationEffects {
    fn request_sort(&self) -> Result<(), CallbackFailure>;
    /// Clears/restores Binder identity around ActivityManager.getCurrentUser, as the original
    /// PreferencesHelper does before entering its package monitor.
    fn current_user_id(&self) -> Result<i32, CallbackFailure>;
    /// Calls the same PermissionHelper.hasPermission for every ArraySet candidate in reverse
    /// value order, even after finding one permission-bearing package.
    fn has_notification_permission(&self, uid: i32) -> Result<bool, CallbackFailure>;
    /// Applies the changed state to the original ZenModeHelper NotificationPolicy.
    fn update_zen_policy(
        &self,
        bypassing: bool,
        calling_uid: i32,
        from_system_or_system_ui: bool,
    ) -> Result<(), CallbackFailure>;
}

/// Creation uses the same two original loggers while the package monitor remains held.
pub(in crate::notification_manager_service) trait ChannelCreationEffects: ChannelMutationEffects {
    fn log_channel_created(&self, channel: &NotificationChannel, uid: i32, package: &str)
        -> Result<(), CallbackFailure>;
    fn log_channel_modified(&self, channel: &NotificationChannel, uid: i32, package: &str,
        previous_logging_importance: i32) -> Result<(), CallbackFailure>;
}

/// A parser error can enter NMS.loadPolicyFile's checked catch. A missing normal owner effect
/// cannot be relabeled as IOException and swallowed as corrupt policy data.
#[derive(Debug)]
pub enum PreferencesReadError {
    Io(std::io::Error),
    Settings(CallbackFailure),
    MissingProducer(&'static str),
}
impl std::fmt::Display for PreferencesReadError {
    fn fmt(&self, format: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => error.fmt(format),
            Self::Settings(error) => error.fmt(format),
            Self::MissingProducer(name) => write!(format, "missing notification producer: {name}"),
        }
    }
}
impl Error for PreferencesReadError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Settings(error) => Some(error),
            Self::MissingProducer(_) => None,
        }
    }
}
impl From<std::io::Error> for PreferencesReadError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

const UNKNOWN_UID: i32 = -10_000;
const DEFAULT_IMPORTANCE: i32 = -1000;
const DEFAULT_VISIBILITY: i32 = -1000;
const DEFAULT_CHANNEL_ID: &str = "miscellaneous";
const PLACEHOLDER_CONVERSATION_ID: &[u16] = &[
    b':' as u16,
    b'p' as u16,
    b'l' as u16,
    b'a' as u16,
    b'c' as u16,
    b'e' as u16,
    b'h' as u16,
    b'o' as u16,
    b'l' as u16,
    b'd' as u16,
    b'e' as u16,
    b'r' as u16,
    b'_' as u16,
    b'i' as u16,
    b'd' as u16,
];
const CHANNEL_LIMIT: usize = 5000;
const GROUP_LIMIT: usize = 6000;
const DELETED_RETENTION_MILLIS: i64 = 30 * 24 * 60 * 60 * 1000;

mod ids {
    include!(concat!(
        env!("OUT_DIR"),
        "/notification_preferences_resource_ids.rs"
    ));
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn java_hash(value: &str) -> i32 {
    value.encode_utf16().fold(0_i32, |hash, unit| {
        hash.wrapping_mul(31).wrapping_add(i32::from(unit))
    })
}

fn java_units_hash(value: &[u16]) -> i32 {
    value.iter().fold(0_i32, |hash, unit| {
        hash.wrapping_mul(31).wrapping_add(i32::from(*unit))
    })
}

// String.getBytes(UTF_8) replaces malformed UTF-16 with the charset's '?' byte, not U+FFFD.
fn stats_string(value: &[u16]) -> String {
    char::decode_utf16(value.iter().copied()).map(|unit| unit.unwrap_or('?')).collect()
}

fn put_array_map<T>(entries: &mut Vec<(String, T)>, key: String, value: T) {
    if let Some((_, existing)) = entries.iter_mut().find(|(existing, _)| *existing == key) {
        *existing = value;
        return;
    }
    let hash = java_hash(&key);
    let place = entries
        .iter()
        .position(|(other, _)| java_hash(other) > hash)
        .unwrap_or(entries.len());
    entries.insert(place, (key, value));
}

fn put_channel(
    entries: &mut Vec<(Vec<u16>, Arc<Mutex<NotificationChannel>>)>,
    key: Vec<u16>,
    value: NotificationChannel,
) {
    if let Some((_, existing)) = entries.iter_mut().find(|(existing, _)| *existing == key) {
        // ArrayMap.put replaces the object reference. Existing NotificationRecord holders
        // continue to own the old channel; an in-place field overwrite would change them.
        *existing = Arc::new(Mutex::new(value));
        return;
    }
    let hash = java_units_hash(&key);
    let place = entries
        .iter()
        .position(|(other, _)| java_units_hash(other) > hash)
        .unwrap_or(entries.len());
    entries.insert(place, (key, Arc::new(Mutex::new(value))));
}

fn put_group(
    entries: &mut Vec<(Vec<u16>, NotificationChannelGroup)>,
    key: Vec<u16>,
    value: NotificationChannelGroup,
) {
    // PackagePreferences.groups is a ConcurrentHashMap, not the channels ArrayMap.  Membership
    // is used during restore; do not impose ArrayMap's signed-hash order on its group values.
    if let Some((_, existing)) = entries.iter_mut().find(|(existing, _)| *existing == key) {
        *existing = value;
    } else {
        entries.push((key, value));
    }
}

struct Delegate {
    package: String,
    uid: i32,
    enabled: bool,
}

struct PackagePreferences {
    package: String,
    uid: i32,
    importance: i32,
    priority: i32,
    visibility: i32,
    show_badge: bool,
    bubble_preference: i32,
    locked_app_fields: i32,
    sent_invalid_message: bool,
    sent_valid_message: bool,
    user_demoted_message_app: bool,
    migrate_to_permission: bool,
    delegate: Option<Delegate>,
    default_app_locked_importance: bool,
    fixed_importance: bool,
    channels: Vec<(Vec<u16>, Arc<Mutex<NotificationChannel>>)>,
    groups: Vec<(Vec<u16>, NotificationChannelGroup)>,
}

impl PackagePreferences {
    fn empty(package: String, uid: i32) -> Self {
        Self {
            package,
            uid,
            importance: DEFAULT_IMPORTANCE,
            priority: 0,
            visibility: DEFAULT_VISIBILITY,
            show_badge: true,
            bubble_preference: 0,
            locked_app_fields: 0,
            sent_invalid_message: false,
            sent_valid_message: false,
            user_demoted_message_app: false,
            migrate_to_permission: false,
            delegate: None,
            default_app_locked_importance: false,
            fixed_importance: false,
            channels: Vec::new(),
            groups: Vec::new(),
        }
    }
    fn new(package: String, uid: i32, root: &Element) -> Self {
        let mut prefs = Self::empty(package, uid);
        prefs.importance = root.integer("importance", DEFAULT_IMPORTANCE);
        prefs.priority = root.integer("priority", 0);
        prefs.visibility = root.integer("visibility", DEFAULT_VISIBILITY);
        prefs.show_badge = root.boolean("show_badge", true);
        prefs.bubble_preference = root.integer("allow_bubble", 0);
        prefs
    }
    fn channel(&self, id: &str) -> Option<&Arc<Mutex<NotificationChannel>>> {
        let id: Vec<_> = id.to_utf16_vec();
        self.channels
            .iter()
            .find(|(name, _)| *name == id)
            .map(|(_, channel)| channel)
    }
}

struct Preferences {
    packages: Vec<(String, PackagePreferences)>,
    restored_without_uid: Vec<(String, PackagePreferences)>,
    hide_silent_status_icons: bool,
    media_notification_filtering_enabled: bool,
    are_channels_bypassing_dnd: bool,
}

/// Parser I/O is caught by NMS.loadPolicyFile; unchecked Package/Context/Resource errors
/// remain owned by the per-package `restorePackage` catch, not a corrupt-file fallback.
pub(in crate::notification_manager_service) struct PreferencesHelper {
    context: NativeApplicationContext,
    pm: NativeContextPackageManager,
    settings: NativeSettingsIntClient,
    monitor: ReentrantMutex<()>,
    state: Mutex<Preferences>,
    // These are four distinct SparseBooleanArray fields in the original PreferencesHelper;
    // their first-read and update lifetimes do not belong to the package/channel monitor.
    badging_enabled: Mutex<Option<BTreeMap<i32, bool>>>,
    bubbles_enabled: Mutex<Option<BTreeMap<i32, bool>>>,
    lockscreen_show: Mutex<Option<BTreeMap<i32, bool>>>,
    lockscreen_private: Mutex<Option<BTreeMap<i32, bool>>>,
    show_review_permissions_notification: bool,
}

impl PreferencesHelper {
    pub(in crate::notification_manager_service) fn pull_package_stats(&self, events: &mut Vec<native_framework::native_stats_event_types::StatsEvent>,
        permissions: &mut Vec<((i32, String), (bool, bool))>) {
        let mut count = 0;
        {
            let _monitor = self.monitor.lock();
            let mut index = 0;
            loop {
                if count > 1000 { break; }
                let row = lock(&self.state).packages.get(index).map(|(_, prefs)|
                    (prefs.uid, prefs.package.clone(), prefs.visibility, prefs.locked_app_fields));
                let Some((uid, package, visibility, locked)) = row else { break; };
                count += 1;
                let permission = permissions.iter().position(|(key, _)|
                    key.0 == uid && key.1 == package);
                let (importance, user_set) = permission.map(|position| {
                    let (_, (granted, user_set)) = permissions.remove(position);
                    (if granted { 3 } else { 0 }, user_set)
                }).unwrap_or((-1000, false));
                let mut event = native_framework::native_stats_event_types::Builder::new_builder();
                event.set_atom_id(10071).write_int(uid).add_bool_annotation(1, true)
                    .write_int(importance).write_int(visibility).write_int(locked)
                    .write_boolean(user_set);
                events.push(event.build());
                index += 1;
            }
        }
        for ((uid, _), (granted, user_set)) in permissions.iter() {
            if count > 1000 { break; }
            count += 1;
            let mut event = native_framework::native_stats_event_types::Builder::new_builder();
            event.set_atom_id(10071).write_int(*uid).add_bool_annotation(1, true)
                .write_int(if *granted { 3 } else { 0 }).write_int(-1000).write_int(0)
                .write_boolean(*user_set);
            events.push(event.build());
        }
    }

    pub(in crate::notification_manager_service) fn pull_channel_stats(&self, events: &mut Vec<native_framework::native_stats_event_types::StatsEvent>)
        -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.lock();
        let mut count = 0;
        let mut package_index = 0;
        loop {
            if count > 2000 { break; }
            let package = lock(&self.state).packages.get(package_index)
                .map(|(_, prefs)| (prefs.uid, prefs.channels.clone()));
            let Some((uid, channels)) = package else { break; };
            for (_, shared) in channels {
                count += 1;
                if count > 2000 { break; }
                let channel = lock(&shared);
                let mut event = native_framework::native_stats_event_types::Builder::new_builder();
                event.set_atom_id(10072).write_int(uid).add_bool_annotation(1, true);
                let id = channel.id.as_deref().map(stats_string);
                event.write_string(id.as_deref());
                let name = channel.name.as_deref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                event.write_string(Some(&stats_string(name)));
                let description = channel.description.as_deref().map(stats_string);
                event.write_string(description.as_deref()).write_int(channel.importance)
                    .write_int(channel.user_locked_fields).write_boolean(channel.deleted)
                    .write_boolean(channel.conversation_id.is_some()).write_boolean(channel.demoted)
                    .write_boolean(channel.important_conversation);
                events.push(event.build());
            }
            package_index += 1;
        }
        Ok(())
    }

    pub(in crate::notification_manager_service) fn pull_group_stats(&self, events: &mut Vec<native_framework::native_stats_event_types::StatsEvent>)
        -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.lock();
        let mut count = 0;
        let mut package_index = 0;
        loop {
            if count > 1000 { break; }
            // Borrow the original groups under the same PackagePreferences monitor; the
            // StatsEvent operations consume only scalars/text and invoke no PH/APP callback.
            // Do not clone NotificationChannelGroup or replace its shared object identity.
            let state = lock(&self.state);
            let Some((_, preferences)) = state.packages.get(package_index) else { break; };
            for (_, group) in &preferences.groups {
                count += 1;
                if count > 1000 { break; }
                let mut event = native_framework::native_stats_event_types::Builder::new_builder();
                event.set_atom_id(10073).write_int(preferences.uid).add_bool_annotation(1, true);
                let id = group.id.as_deref().map(stats_string);
                event.write_string(id.as_deref());
                let name = group.name.as_deref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                event.write_string(Some(&stats_string(name)));
                let description = group.description.as_deref().map(stats_string);
                event.write_string(description.as_deref()).write_boolean(group.blocked)
                    .write_int(group.user_locked_fields);
                events.push(event.build());
            }
            drop(state);
            package_index += 1;
        }
        Ok(())
    }
    fn read_live_package<T>(&self, package: &str, uid: i32,
        read: impl FnOnce(&PackagePreferences) -> T) -> Result<T, PackageRestoreError> {
        let _monitor = self.monitor.lock();
        self.ensure_live_package(package, uid)?;
        let state = lock(&self.state);
        let key = format!("{package}|{uid}");
        let preferences = state.packages.iter().find(|(stored, _)| stored == &key)
            .map(|(_, preferences)| preferences).ok_or_else(invalid_package_state)?;
        Ok(read(preferences))
    }

    pub(in crate::notification_manager_service) fn has_sent_valid_msg(&self, package: &str, uid: i32)
        -> Result<bool, PackageRestoreError> {
        self.read_live_package(package, uid, |preferences| preferences.sent_valid_message)
    }
    pub(in crate::notification_manager_service) fn has_user_demoted_invalid_msg_app(&self, package: &str, uid: i32)
        -> Result<bool, PackageRestoreError> {
        self.read_live_package(package, uid, |preferences| preferences.user_demoted_message_app)
    }
    pub(in crate::notification_manager_service) fn can_show_badge(&self, package: &str, uid: i32)
        -> Result<bool, PackageRestoreError> {
        self.read_live_package(package, uid, |preferences| preferences.show_badge)
    }
    pub(in crate::notification_manager_service) fn is_group_blocked(&self, package: &str, uid: i32, group: Option<&[u16]>)
        -> Result<bool, PackageRestoreError> {
        // Original null group skips getOrCreatePackagePreferencesLocked entirely.
        let Some(group) = group else { return Ok(false); };
        self.read_live_package(package, uid, |preferences| preferences.groups.iter()
            .find(|(id, _)| id == group).map_or(false, |(_, group)| group.blocked))
    }
    pub(in crate::notification_manager_service) fn media_notification_filtering_enabled(&self) -> bool {
        lock(&self.state).media_notification_filtering_enabled
    }
    pub(in crate::notification_manager_service) fn badging_enabled(&self, user: i32) -> Result<bool, CallbackFailure> {
        if user == -1 { return Ok(false); }
        if let Some(enabled) = lock(&self.badging_enabled).as_ref()
            .and_then(|cache| cache.get(&user).copied()) { return Ok(enabled); }
        let enabled = self.settings.secure_for_user("notification_badging", 1, user)? != 0;
        lock(&self.badging_enabled).get_or_insert_with(BTreeMap::new).insert(user, enabled);
        Ok(enabled)
    }
    pub(in crate::notification_manager_service) fn can_show_notifications_on_lockscreen(&self, user: i32) -> bool {
        *lock(&self.lockscreen_show).get_or_insert_with(BTreeMap::new).get(&user).unwrap_or(&true)
    }
    pub(in crate::notification_manager_service) fn can_show_private_notifications_on_lock_screen(&self, user: i32) -> bool {
        *lock(&self.lockscreen_private).get_or_insert_with(BTreeMap::new).get(&user).unwrap_or(&true)
    }
    /// Supplies NMS's same Context PackageManager and constructor configuration.  The original
    /// Settings/AppOps/ranking initialization still surrounds this retained authority in init.
    pub(in crate::notification_manager_service) fn new(
        context: NativeApplicationContext,
        pm: NativeContextPackageManager,
        settings: NativeSettingsIntClient,
        show_review_permissions_notification: bool,
    ) -> Self {
        Self {
            context,
            pm,
            settings,
            monitor: ReentrantMutex::new(()),
            state: Mutex::new(Preferences {
                packages: Vec::new(),
                restored_without_uid: Vec::new(),
                hide_silent_status_icons: false,
                media_notification_filtering_enabled: true,
                are_channels_bypassing_dnd: false,
            }),
            badging_enabled: Mutex::new(None),
            bubbles_enabled: Mutex::new(None),
            lockscreen_show: Mutex::new(None),
            lockscreen_private: Mutex::new(None),
            show_review_permissions_notification,
        }
    }

    /// Completes the original constructor at NMS's initialization call site. Fresh badging and
    /// bubbles caches are empty, so their two update methods perform no Settings read or sort.
    /// Media filtering does read Global even at boot; a change from its initial true value
    /// requests a sort before the unconditional Zen bypass sync queries the current user.
    pub(in crate::notification_manager_service) fn initialize_constructor(
        &self,
        initial_policy_state: i32,
        effects: &dyn ChannelMutationEffects,
    ) -> Result<(), CallbackFailure> {
        self.update_badging_enabled(effects)?;
        self.update_bubbles_enabled(effects)?;
        let media_enabled = self.settings.global("qs_media_controls", 1)? > 0;
        let media_changed = {
            let mut state = lock(&self.state);
            let changed = state.media_notification_filtering_enabled != media_enabled;
            if changed {
                state.media_notification_filtering_enabled = media_enabled;
            }
            changed
        };
        if media_changed {
            effects.request_sort()?;
        }
        self.sync_channels_bypassing_dnd(initial_policy_state, effects)
    }

    /// SettingsObserver.update(uri) calls these on its existing caches; the original method
    /// only reads users already present and requests one sort if any cached value changed.
    pub(in crate::notification_manager_service) fn update_badging_enabled(&self, effects: &dyn ChannelMutationEffects)
        -> Result<(), CallbackFailure> {
        let mut cache = lock(&self.badging_enabled);
        let entries = cache.get_or_insert_with(BTreeMap::new);
        let mut changed = false;
        for (user, old) in entries.iter_mut() {
            let next = self.settings.secure_for_user("notification_badging", 1, *user)? != 0;
            changed |= *old != next;
            *old = next;
        }
        drop(cache);
        if changed { effects.request_sort()?; }
        Ok(())
    }

    pub(in crate::notification_manager_service) fn update_bubbles_enabled(&self, effects: &dyn ChannelMutationEffects)
        -> Result<(), CallbackFailure> {
        let mut cache = lock(&self.bubbles_enabled);
        let entries = cache.get_or_insert_with(BTreeMap::new);
        let mut changed = false;
        for (user, old) in entries.iter_mut() {
            let next = self.settings.secure_for_user("notification_bubbles", 1, *user)? != 0;
            changed |= *old != next;
            *old = next;
        }
        drop(cache);
        if changed { effects.request_sort()?; }
        Ok(())
    }

    pub(in crate::notification_manager_service) fn bubbles_enabled_for_user(&self, user: i32) -> Result<bool, CallbackFailure> {
        if user == -1 { return Ok(false); }
        if let Some(value) = lock(&self.bubbles_enabled).as_ref()
            .and_then(|values| values.get(&user)).copied() { return Ok(value); }
        let enabled = self.settings.secure_for_user("notification_bubbles", 1, user)? != 0;
        lock(&self.bubbles_enabled).get_or_insert_with(BTreeMap::new).insert(user, enabled);
        Ok(enabled)
    }

    pub(in crate::notification_manager_service) fn bubble_preference(&self, package: &str, uid: i32)
        -> Result<i32, Box<dyn std::error::Error + Send + Sync>> {
        self.read_live_package(package, uid, |preferences| preferences.bubble_preference)
    }

    pub(in crate::notification_manager_service) fn update_lockscreen_show_notifications(&self,
        effects: &dyn ChannelMutationEffects) -> Result<(), CallbackFailure> {
        let mut cache = lock(&self.lockscreen_show);
        let entries = cache.get_or_insert_with(BTreeMap::new);
        let mut changed = false;
        for (user, old) in entries.iter_mut() {
            let next = self.settings.secure_for_user(
                "lock_screen_show_notifications", 1, *user)? != 0;
            changed |= *old != next;
            *old = next;
        }
        drop(cache);
        if changed { effects.request_sort()?; }
        Ok(())
    }

    pub(in crate::notification_manager_service) fn update_lockscreen_private_notifications(&self,
        effects: &dyn ChannelMutationEffects) -> Result<(), CallbackFailure> {
        let mut cache = lock(&self.lockscreen_private);
        let entries = cache.get_or_insert_with(BTreeMap::new);
        let mut changed = false;
        for (user, old) in entries.iter_mut() {
            let next = self.settings.secure_for_user(
                "lock_screen_allow_private_notifications", 1, *user)? != 0;
            changed |= *old != next;
            *old = next;
        }
        drop(cache);
        if changed { effects.request_sort()?; }
        Ok(())
    }

    pub(in crate::notification_manager_service) fn update_media_notification_filtering_enabled(&self,
        effects: &dyn ChannelMutationEffects) -> Result<(), CallbackFailure> {
        let next = self.settings.global("qs_media_controls", 1)? > 0;
        let mut state = lock(&self.state);
        let changed = state.media_notification_filtering_enabled != next;
        state.media_notification_filtering_enabled = next;
        drop(state);
        if changed { effects.request_sort()?; }
        Ok(())
    }

    fn ensure_live_package(&self, package: &str, uid: i32) -> Result<(), PackageRestoreError> {
        let key = format!("{package}|{uid}");
        if lock(&self.state)
            .packages
            .iter()
            .any(|(stored, _)| stored == &key)
        {
            return Ok(());
        }
        let mut created = PackagePreferences::empty(package.to_owned(), uid);
        self.create_default_channel_if_needed(&mut created)?;
        put_array_map(&mut lock(&self.state).packages, key, created);
        Ok(())
    }

    /// RoleManager is the source of this snapshot; changing it does not write policy XML.
    pub(in crate::notification_manager_service) fn update_default_apps(&self, user: i32, remove: Option<&[String]>,
        add: Option<&[(String, i32)]>) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.lock();
        {
            let mut state = lock(&self.state);
            for (_, preferences) in &mut state.packages {
                if preferences.uid / 100_000 == user
                    && remove.map_or(false, |packages| packages.contains(&preferences.package)) {
                    preferences.default_app_locked_importance = false;
                    if !preferences.fixed_importance {
                        for (_, channel) in &preferences.channels {
                            lock(channel).importance_locked_default_app = false;
                        }
                    }
                }
            }
        }
        if let Some(packages) = add {
            for (package, uid) in packages {
                self.ensure_live_package(package, *uid).map_err(creation_failure)?;
                let mut state = lock(&self.state);
                let key = format!("{package}|{uid}");
                let preferences = state.packages.iter_mut().find(|(stored, _)| *stored == key)
                    .map(|(_, preferences)| preferences).expect("created PackagePreferences");
                preferences.default_app_locked_importance = true;
                for (_, channel) in &preferences.channels {
                    lock(channel).importance_locked_default_app = true;
                }
            }
        }
        Ok(())
    }

    /// Boot's fixed-importance update uses the Context PackageManager and Permission owner;
    /// only getOrCreate and channel writes are under the original package monitor.
    pub(in crate::notification_manager_service) fn update_fixed_importance(&self, users: &[i32],
        permissions: &crate::native_notification_permission_helper::PermissionHelper)
        -> Result<(), CallbackFailure> {
        for user in users {
            for package in self.pm.installed_packages_as_user(0x0010_0000, *user)
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)? {
                if permissions.is_permission_fixed(&package.packageName, *user)
                    .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)? {
                    let _monitor = self.monitor.lock();
                    self.ensure_live_package(&package.packageName, package.applicationUid).map_err(creation_failure)?;
                    let mut state = lock(&self.state);
                    let key = format!("{}|{}", package.packageName, package.applicationUid);
                    let prefs = state.packages.iter_mut().find(|(stored, _)| stored == &key)
                        .map(|(_, prefs)| prefs).expect("original package inserted");
                    prefs.fixed_importance = true;
                    for (_, channel) in &prefs.channels { lock(channel).importance_locked_default_app = true; }
                }
            }
        }
        Ok(())
    }

    /// Pre-T upgrade/restoration migration retains the original monitor and partial prefix.
    /// PackagePermission.userModifiedSettings is stored by Java but the migration overload
    /// explicitly passes userSet=true; no flag or migrateToPm field is reset here.
    pub(in crate::notification_manager_service) fn migrate_notification_permissions(&self, users: &[i32],
        permissions: &crate::native_notification_permission_helper::PermissionHelper)
        -> Result<(), CallbackFailure> {
        for user in users {
            for package in self.pm.installed_packages_as_user(0x0002_0000, *user)
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)? {
                let _monitor = self.monitor.lock();
                self.ensure_live_package(&package.packageName, package.applicationUid).map_err(creation_failure)?;
                let migration = {
                    let state = lock(&self.state);
                    let key = format!("{}|{}", package.packageName, package.applicationUid);
                    let prefs = &state.packages.iter().find(|(stored, _)| stored == &key)
                        .expect("original package inserted").1;
                    (prefs.migrate_to_permission && prefs.uid != UNKNOWN_UID)
                        .then(|| (prefs.package.clone(), prefs.uid / 100_000, prefs.importance != 0))
                };
                if let Some((package, user, granted)) = migration {
                    if let Err(error) = permissions.migrate_notification_permission(&package, user, granted) {
                        crate::native_notification_permission_helper::log_caught_failure(error, "NotificationPrefHelper",
                            &format!("could not migrate setting for {package}"), 6, true)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// getNotificationChannels observes the existing package only; unlike single-channel
    /// lookup it must not create PackagePreferences or query PackageManager.
    pub(in crate::notification_manager_service) fn has_channels(&self, package: &str, uid: i32, include_deleted: bool) -> bool {
        let _monitor = self.monitor.lock();
        let key = format!("{package}|{uid}");
        lock(&self.state).packages.iter().find(|(stored, _)| stored == &key)
            .map_or(false, |(_, prefs)| prefs.channels.iter()
                .any(|(_, channel)| include_deleted || !lock(channel).deleted))
    }

    /// The original channel object selected after mutation, without lossy UTF-16 conversion.
    pub(in crate::notification_manager_service) fn created_channel(&self, package: &str, uid: i32, id: &[u16])
        -> Result<Option<Arc<Mutex<NotificationChannel>>>, CallbackFailure> {
        let _monitor = self.monitor.lock();
        self.ensure_live_package(package, uid).map_err(creation_failure)?;
        let key = format!("{package}|{uid}");
        Ok(lock(&self.state).packages.iter().find(|(stored, _)| stored == &key)
            .and_then(|(_, prefs)| prefs.channels.iter().find(|(stored, _)| stored == id))
            .map(|(_, channel)| channel.clone()).filter(|channel| !lock(channel).deleted))
    }

    /// PreferencesHelper.createNotificationChannel's fromTargetApp branch. The package
    /// monitor spans mutation/logging/ranking, but the representation mutex never crosses
    /// those calls. DND recomputation occurs only after that original monitor is released.
    #[allow(clippy::too_many_arguments)] // Original independent identity and policy arguments.
    pub(in crate::notification_manager_service) fn create_notification_channel(&self, package: &str, uid: i32,
        channel: &mut NotificationChannel, has_dnd_access: bool, calling_uid: i32,
        from_system_or_system_ui: bool, effects: &impl ChannelCreationEffects)
        -> Result<bool, CallbackFailure> {
        if channel.id.is_none() { return Err(native_throwable_sdk::null_pointer_failure()); }
        if channel.name.as_ref().map_or(true, Vec::is_empty) {
            return Err(native_throwable_sdk::illegal_argument_message(None));
        }
        if !(0..=5).contains(&channel.importance) {
            return Err(native_throwable_sdk::illegal_argument_message(
                Some(&"Invalid importance level".to_utf16_vec())));
        }
        let mut changed = false;
        let mut needs_dnd_change = false;
        {
            let _monitor = self.monitor.lock();
            self.ensure_live_package(package, uid).map_err(creation_failure)?;
            let key = format!("{package}|{uid}");
            let existing = {
                let state = lock(&self.state);
                let prefs = state.packages.iter().find(|(stored, _)| stored == &key)
                    .map(|(_, prefs)| prefs).ok_or_else(|| creation_argument("Invalid package"))?;
                if channel.group.as_ref().map_or(false, |id|
                    !prefs.groups.iter().any(|(stored, _)| stored == id)) {
                    return Err(creation_argument("NotificationChannelGroup doesn't exist"));
                }
                let id = channel.id.as_ref().expect("validated channel ID");
                if id.iter().copied().eq(DEFAULT_CHANNEL_ID.encode_utf16()) {
                    return Err(creation_argument("Reserved id"));
                }
                prefs.channels.iter().find(|(stored, _)| stored == id)
                    .map(|(_, channel)| channel.clone())
            };
            if let Some(existing) = existing {
                let was_undeleted = {
                    let mut existing = lock(&existing);
                    if existing.deleted {
                        existing.deleted = false;
                        existing.deleted_time = -1;
                        changed = true;
                        true
                    } else { false }
                };
                if was_undeleted { effects.log_channel_created(channel, uid, package)?; }
                let bypassing = lock(&self.state).are_channels_bypassing_dnd;
                let previous_logging_importance;
                {
                    let mut existing = lock(&existing);
                    // Java evaluates existing.getName().toString after the undelete logs.
                    if existing.name.is_none() {
                        return Err(native_throwable_sdk::null_pointer_failure());
                    }
                    if channel.name != existing.name {
                        existing.set_name_utf16(channel.name.clone());
                        changed = true;
                    }
                    if channel.description != existing.description {
                        existing.set_description_utf16(channel.description.clone());
                        changed = true;
                    }
                    if channel.blockable_system != existing.blockable_system {
                        existing.blockable_system = channel.blockable_system;
                        changed = true;
                    }
                    if channel.group.is_some() && existing.group.is_none() {
                        existing.group = channel.group.clone();
                        changed = true;
                    }
                    let previous_importance = existing.importance;
                    previous_logging_importance =
                        crate::notification_manager_service::notification_channel_logger::NotificationChannelLoggerImpl::logging_importance(
                            &existing, existing.importance);
                    if existing.user_locked_fields == 0 && channel.importance < existing.importance {
                        existing.importance = channel.importance;
                        changed = true;
                    }
                    if existing.user_locked_fields == 0 && has_dnd_access
                        && (channel.bypass_dnd != existing.bypass_dnd || was_undeleted) {
                        existing.bypass_dnd = channel.bypass_dnd;
                        changed = true;
                        needs_dnd_change = channel.bypass_dnd != bypassing
                            || previous_importance != existing.importance;
                    }
                    if existing.original_importance == DEFAULT_IMPORTANCE {
                        existing.original_importance = channel.importance;
                        changed = true;
                    }
                }
                if changed { effects.request_sort()?; }
                if changed && !was_undeleted {
                    let value = lock(&existing).clone();
                    effects.log_channel_modified(&value, uid, package, previous_logging_importance)?;
                }
            } else {
                {
                    let mut state = lock(&self.state);
                    let bypassing = state.are_channels_bypassing_dnd;
                    let prefs = state.packages.iter_mut().find(|(stored, _)| stored == &key)
                        .map(|(_, prefs)| prefs).ok_or_else(|| creation_argument("Invalid package"))?;
                    if prefs.channels.len() >= CHANNEL_LIMIT {
                        return Err(native_throwable_sdk::illegal_state_message(Some(
                            &"Limit exceed; cannot create more channels".to_utf16_vec())));
                    }
                    changed = true;
                    if !has_dnd_access { channel.bypass_dnd = prefs.priority == 2; }
                    channel.lockscreen_visibility = prefs.visibility;
                    channel.allow_bubbles = -1;
                    channel.important_conversation = false;
                    channel.user_locked_fields = 0;
                    channel.importance_locked_default_app = prefs.default_app_locked_importance || prefs.fixed_importance;
                    if channel.lockscreen_visibility == 1 { channel.lockscreen_visibility = DEFAULT_VISIBILITY; }
                    if !prefs.show_badge { channel.show_badge = false; }
                    channel.original_importance = channel.importance;
                    if channel.parent_id.as_ref().map_or(false, |id|
                        !prefs.channels.iter().any(|(stored, _)| stored == id)) {
                        return Err(creation_argument(
                            "Tried to create a conversation channel without a preexisting parent"));
                    }
                    put_channel(&mut prefs.channels, channel.id.as_ref().unwrap().clone(), channel.clone());
                    needs_dnd_change = channel.bypass_dnd != bypassing;
                }
                effects.log_channel_created(channel, uid, package)?;
            }
        }
        if needs_dnd_change {
            self.update_channels_bypassing_dnd(calling_uid, from_system_or_system_ui, effects)?;
        }
        Ok(changed)
    }

    /// Original `getConversationNotificationChannel` no-conversation branch used when NMS
    /// enqueues PRE_BOOT on UPDATES. A first query creates the same PackagePreferences and
    /// default channel before lookup; null channel ID selects `miscellaneous`, and a deleted
    /// channel is absent unless explicitly requested. The package-map monitor remains held
    /// across the PackageManager query, but the native field mutex never crosses that call.
    pub(in crate::notification_manager_service) fn get_notification_channel(
        &self,
        package: &str,
        uid: i32,
        channel_id: Option<&str>,
        include_deleted: bool,
    ) -> Result<Option<Arc<Mutex<NotificationChannel>>>, PackageRestoreError> {
        let _monitor = self.monitor.lock();
        let key = format!("{package}|{uid}");
        self.ensure_live_package(package, uid)?;
        let state = lock(&self.state);
        let prefs = state
            .packages
            .iter()
            .find(|(stored, _)| stored == &key)
            .map(|(_, prefs)| prefs)
            .ok_or_else(invalid_package_state)?;
        Ok(prefs
            .channel(channel_id.unwrap_or(DEFAULT_CHANNEL_ID))
            .filter(|channel| include_deleted || !lock(channel).deleted)
            .cloned())
    }

    /// Original `isDelegateAllowed` reads the already restored PackagePreferences under its
    /// own monitor.  A missing source package or UNKNOWN_UID never creates preferences here.
    pub(in crate::notification_manager_service) fn is_delegate_allowed(
        &self,
        source_package: &str,
        source_uid: i32,
        delegate_package: &str,
        delegate_uid: i32,
    ) -> bool {
        let _monitor = self.monitor.lock();
        let key = format!("{source_package}|{source_uid}");
        lock(&self.state)
            .packages
            .iter()
            .find(|(stored, _)| stored == &key)
            .and_then(|(_, prefs)| prefs.delegate.as_ref())
            .map_or(false, |delegate| {
                delegate_uid != UNKNOWN_UID
                    && delegate.enabled
                    && delegate.package == delegate_package
                    && delegate.uid == delegate_uid
            })
    }

    /// The constructor first copies the active Zen policy bit, then recomputes from live
    /// channels. NMS must invoke this after its own ZenModeHelper and PermissionHelper exist,
    /// before policy recovery; a boolean constructor argument alone does not perform the sync.
    pub(in crate::notification_manager_service) fn sync_channels_bypassing_dnd(
        &self,
        initial_policy_state: i32,
        effects: &dyn ChannelMutationEffects,
    ) -> Result<(), CallbackFailure> {
        lock(&self.state).are_channels_bypassing_dnd = initial_policy_state & 1 != 0;
        self.update_channels_bypassing_dnd(1000, true, effects)
    }

    fn update_channels_bypassing_dnd(
        &self,
        calling_uid: i32,
        from_system_or_system_ui: bool,
        effects: &dyn ChannelMutationEffects,
    ) -> Result<(), CallbackFailure> {
        let user = effects.current_user_id()?;
        let mut candidates: Vec<(String, i32)> = Vec::new();
        {
            let _monitor = self.monitor.lock();
            let state = lock(&self.state);
            for (_, prefs) in &state.packages {
                if prefs.uid / 100_000 != user {
                    continue;
                }
                let has_live_bypass = prefs.channels.iter().any(|(_, channel)| {
                    let channel = lock(channel);
                    let group_blocked = channel
                        .group
                        .as_ref()
                        .and_then(|id| prefs.groups.iter().find(|(stored, _)| stored == id))
                        .map_or(false, |(_, group)| group.blocked);
                    !group_blocked
                        && !channel.deleted
                        && channel.importance != 0
                        && channel.bypass_dnd
                });
                if has_live_bypass {
                    // Android Pair.hashCode = String.hashCode XOR Integer.hashCode. ArraySet
                    // iterates signed hash order, with equal-hash entries in insertion order.
                    let hash = java_hash(&prefs.package) ^ prefs.uid;
                    let place = candidates
                        .iter()
                        .position(|(package, uid)| (java_hash(package) ^ *uid) > hash)
                        .unwrap_or(candidates.len());
                    candidates.insert(place, (prefs.package.clone(), prefs.uid));
                }
            }
        }
        for index in (0..candidates.len()).rev() {
            if !effects.has_notification_permission(candidates[index].1)? {
                candidates.remove(index);
            }
        }
        let bypassing = !candidates.is_empty();
        let changed = {
            let mut state = lock(&self.state);
            if state.are_channels_bypassing_dnd == bypassing {
                false
            } else {
                state.are_channels_bypassing_dnd = bypassing;
                true
            }
        };
        if changed {
            effects.update_zen_policy(bypassing, calling_uid, from_system_or_system_ui)?;
        }
        Ok(())
    }

    /// `deleteNotificationChannel`'s PreferencesHelper mutation, after NMS's caller/security,
    /// FGS/Job checks and `cancelAllNotificationsInt`. The two original loggers run in order
    /// under the package monitor on the same channel object after its deleted fields change;
    /// their failure escapes before DND, history/listeners or policy saving. The caller's
    /// original System clock function is invoked only on the first successful deletion. A
    /// previously deleted channel still triggers DND recomputation when it can bypass DND,
    /// even though the method returns false to the NMS archive/history branch.
    // Preserve the original caller identity and separate clock/logger evaluation boundaries.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::notification_manager_service) fn delete_notification_channel(
        &self,
        package: &str,
        uid: i32,
        channel_id: &str,
        calling_uid: i32,
        from_system_or_system_ui: bool,
        now_millis: impl FnOnce() -> i64,
        log_deleted: impl FnOnce(&Arc<Mutex<NotificationChannel>>) -> Result<(), CallbackFailure>,
        effects: &dyn ChannelMutationEffects,
    ) -> Result<bool, CallbackFailure> {
        let (newly_deleted, bypassed_dnd) = {
            let _monitor = self.monitor.lock();
            let key = format!("{package}|{uid}");
            let channel = {
                let state = lock(&self.state);
                state
                    .packages
                    .iter()
                    .find(|(stored, _)| stored == &key)
                    .and_then(|(_, prefs)| prefs.channel(channel_id))
                    .cloned()
            };
            let Some(channel) = channel else { return Ok(false); };
            let (bypassed_dnd, newly_deleted) = {
                let mut value = lock(&channel);
                let bypassed_dnd = value.bypass_dnd;
                if value.deleted {
                    (bypassed_dnd, false)
                } else {
                    value.deleted = true;
                    value.deleted_time = now_millis();
                    (bypassed_dnd, true)
                }
            };
            if newly_deleted {
                log_deleted(&channel)?;
            }
            (newly_deleted, bypassed_dnd)
        };
        if bypassed_dnd {
            self.update_channels_bypassing_dnd(
                calling_uid, from_system_or_system_ui, effects,
            )?;
        }
        Ok(newly_deleted)
    }

    /// Consumes through the matching ranking END_TAG on NMS's single streaming policy parser.
    /// A malformed individual package is caught locally after its preceding mutations, exactly
    /// as restorePackage does; parser I/O outside that catch propagates to loadPolicyFile.
    pub(in crate::notification_manager_service) fn read_policy_xml(
        &self,
        root: &Element,
        parser: &mut ResolvedReader,
    ) -> Result<(), PreferencesReadError> {
        if root.name != "ranking" {
            return Ok(());
        }
        let version = root.integer("version", -1);
        // XML v1 requires AppOps only for a package row with a known UID. An empty ranking
        // section does not read AppOps and must not acquire a new initialization gate.
        let upgrade_for_bubbles = version == 1;
        let migrate_to_permission = version < 3;
        if self.show_review_permissions_notification && version < 4 {
            // Settings.Global.putInt returns a boolean that readXml intentionally ignores.
            // This happens before entering the package-map monitor and before parser.next().
            self.settings
                .global_put_int("review_permissions_notification_state", 0)
                .map_err(PreferencesReadError::Settings)?;
        }
        let _monitor = self.monitor.lock();
        loop {
            match parser.next_event()? {
                Event::EndDocument => return Ok(()),
                Event::End { name, .. } if name == "ranking" => return Ok(()),
                Event::Start(element) if element.name == "silent_status_icons" => {
                    lock(&self.state).hide_silent_status_icons =
                        element.boolean("hide_gentle", false);
                }
                Event::Start(element) if element.name == "package" => {
                    let Some(name) = element.string("name").filter(|name| !name.is_empty())
                    else { continue; };
                    if upgrade_for_bubbles && element.integer("uid", UNKNOWN_UID) != UNKNOWN_UID {
                        return Err(PreferencesReadError::MissingProducer(
                            "PreferencesHelper bubble upgrade requires AppOps.noteOpNoThrow",
                        ));
                    }
                    if let Err(error) =
                        self.restore_package(&element, parser, name, migrate_to_permission)
                    {
                        native_framework::native_log_output::warning(
                            native_framework::native_log_output::SYSTEM,
                            "NotificationPrefHelper",
                            &format!("Failed to restore pkg: {error}"),
                        );
                    }
                }
                _ => {}
            }
        }
    }

    fn restore_package(
        &self,
        root: &Element,
        parser: &mut ResolvedReader,
        package: String,
        migrate_to_permission: bool,
    ) -> Result<(), PackageRestoreError> {
        let uid = root.integer("uid", UNKNOWN_UID);
        let key = format!("{package}|{}", if uid == UNKNOWN_UID { -1 } else { uid });
        let had_package = {
            let state = lock(&self.state);
            let source = if uid == UNKNOWN_UID {
                &state.restored_without_uid
            } else {
                &state.packages
            };
            source.iter().any(|(existing, _)| existing == &key)
        };
        if !had_package {
            let mut created = PackagePreferences::new(package.clone(), uid, root);
            if uid != UNKNOWN_UID {
                self.create_default_channel_if_needed(&mut created)?;
            }
            let mut state = lock(&self.state);
            let destination = if uid == UNKNOWN_UID {
                &mut state.restored_without_uid
            } else {
                &mut state.packages
            };
            put_array_map(destination, key.clone(), created);
        }
        {
            let mut state = lock(&self.state);
            let destination = if uid == UNKNOWN_UID {
                &mut state.restored_without_uid
            } else {
                &mut state.packages
            };
            let prefs = destination
                .iter_mut()
                .find(|(existing, _)| existing == &key)
                .map(|(_, prefs)| prefs)
                .ok_or_else(invalid_package_state)?;
            prefs.priority = root.integer("priority", 0);
            prefs.visibility = root.integer("visibility", DEFAULT_VISIBILITY);
            prefs.show_badge = root.boolean("show_badge", true);
            prefs.locked_app_fields = root.integer("app_user_locked_fields", 0);
            prefs.sent_invalid_message = root.boolean("sent_invalid_msg", false);
            prefs.sent_valid_message = root.boolean("sent_valid_msg", false);
            prefs.user_demoted_message_app = root.boolean("user_demote_msg_app", false);
        }
        let depth = root.depth;
        loop {
            let event = parser.next_event()?;
            match event {
                Event::EndDocument => break,
                Event::End { depth: end, .. } if end <= depth => break,
                Event::Start(element) if element.name == "channelGroup" => {
                    let mut state = lock(&self.state);
                    let prefs = find_package_mut(&mut state, &key, uid)
                        .ok_or_else(invalid_package_state)?;
                    if prefs.groups.len() >= GROUP_LIMIT {
                        continue;
                    }
                    let id = element.utf16("id");
                    let name = element.utf16("name");
                    if let Some(id) = id.filter(|id| !id.is_empty()) {
                        let mut group =
                            NotificationChannelGroup::from_utf16(Some(id.clone()), name);
                        group.populate_from_xml(&element);
                        put_group(&mut prefs.groups, id, group);
                    }
                }
                Event::Start(element) if element.name == "channel" => {
                    let mut state = lock(&self.state);
                    let prefs = find_package_mut(&mut state, &key, uid)
                        .ok_or_else(invalid_package_state)?;
                    if prefs.channels.len() >= CHANNEL_LIMIT {
                        continue;
                    }
                    restore_channel(prefs, &element);
                }
                Event::Start(element) if element.name == "delegate" => {
                    let delegate_uid = element.integer("uid", UNKNOWN_UID);
                    let delegate_name = element.string("name");
                    let mut state = lock(&self.state);
                    let prefs = find_package_mut(&mut state, &key, uid)
                        .ok_or_else(invalid_package_state)?;
                    prefs.delegate = if delegate_uid != UNKNOWN_UID {
                        delegate_name
                            .filter(|name| !name.is_empty())
                            .map(|name| Delegate {
                                package: name,
                                uid: delegate_uid,
                                enabled: element.boolean("enabled", true),
                            })
                    } else {
                        None
                    };
                }
                _ => {}
            }
        }
        let app_importance = root.integer("importance", DEFAULT_IMPORTANCE);
        let has_default_channel = {
            let mut state = lock(&self.state);
            find_package_mut(&mut state, &key, uid)
                .ok_or_else(invalid_package_state)?
                .channel(DEFAULT_CHANNEL_ID)
                .is_some()
        };
        // The original mPackagePreferences monitor stays held across this Package query, but
        // the native field mutex/borrow does not: a same-thread reentrant owner callback may
        // access this same package map just as Java's synchronized(ArrayMap) permits.
        let delete_default = if has_default_channel {
            self.target_sdk(&package, uid)?
                .map_or(false, |target_sdk| target_sdk >= 26)
        } else {
            false
        };
        {
            let mut state = lock(&self.state);
            let prefs =
                find_package_mut(&mut state, &key, uid).ok_or_else(invalid_package_state)?;
            if delete_default {
                prefs
                    .channels
                    .retain(|(id, _)| !id.iter().copied().eq(DEFAULT_CHANNEL_ID.encode_utf16()));
            }
            if migrate_to_permission {
                prefs.importance = app_importance;
                prefs.migrate_to_permission = true;
            }
        }
        Ok(())
    }

    fn target_sdk(&self, package: &str, uid: i32) -> Result<Option<i32>, PackageRestoreError> {
        // Java UserHandle.getUserId uses signed integer division, including malformed
        // negative UIDs read from persisted XML; the UNKNOWN_UID sentinel still yields 0.
        let user_id = uid / 100_000;
        Ok(self.pm.application_target_sdk_as_user(package, user_id)?)
    }

    /// Original package-upgrade pass over live preferences. A change to the legacy default
    /// channel is reported to the NMS worker for the original rank and policy-save effects.
    pub(in crate::notification_manager_service) fn on_package_changed(&self, package: &str, user: i32,
        package_manager: &native_framework::native_package_client::NativePackageClient)
        -> Result<bool, CallbackFailure> {
        let _monitor = self.monitor.lock();
        let uid = package_manager.package_uid_zero_flags(package, user)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        if uid == -1 { return Ok(false); }
        let key = format!("{package}|{uid}");
        let restored_key = format!("{package}|{user}");
        let mut state = lock(&self.state);
        if state.restored_without_uid.iter().any(|(stored, _)| stored == &restored_key) {
            return Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                "PreferencesHelper restore package channels and permissions on installation")));
        }
        let Some(prefs) = find_package_mut(&mut state, &key, uid) else { return Ok(false); };
        let added = self.create_default_channel_if_needed(prefs).map_err(creation_failure)?;
        let mut removed = false;
        if prefs.channel(DEFAULT_CHANNEL_ID).is_some()
            && self.target_sdk(package, uid).map_err(creation_failure)?.is_some_and(|sdk| sdk >= 26) {
            let len = prefs.channels.len();
            prefs.channels.retain(|(name, _)| !name.iter().copied().eq(DEFAULT_CHANNEL_ID.encode_utf16()));
            removed = prefs.channels.len() != len;
        }
        Ok(added || removed)
    }

    fn create_default_channel_if_needed(
        &self,
        prefs: &mut PackagePreferences,
    ) -> Result<bool, PackageRestoreError> {
        if prefs.uid == UNKNOWN_UID {
            return Ok(false);
        }
        if let Some(channel) = prefs.channel(DEFAULT_CHANNEL_ID) {
            let name = self
                .context
                .context_string_classified(ids::DEFAULT_NOTIFICATION_CHANNEL_LABEL)?;
            lock(channel).set_name(Some(&name));
            return Ok(false);
        }
        let Some(target_sdk) = self.target_sdk(&prefs.package, prefs.uid)? else {
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM,
                "NotificationPrefHelper", "createDefaultChannelIfNeededLocked - NameNotFound");
            return Ok(false);
        };
        if target_sdk >= 26 {
            return Ok(false);
        }
        let name = self
            .context
            .context_string_classified(ids::DEFAULT_NOTIFICATION_CHANNEL_LABEL)?;
        let mut channel =
            NotificationChannel::new(Some(DEFAULT_CHANNEL_ID), Some(&name), prefs.importance);
        channel.bypass_dnd = prefs.priority == 2;
        channel.lockscreen_visibility = prefs.visibility;
        if prefs.importance != DEFAULT_IMPORTANCE {
            channel.user_locked_fields |= 0x4;
        }
        if prefs.priority != 0 {
            channel.user_locked_fields |= 0x1;
        }
        if prefs.visibility != DEFAULT_VISIBILITY {
            channel.user_locked_fields |= 0x2;
        }
        put_channel(
            &mut prefs.channels,
            DEFAULT_CHANNEL_ID.to_utf16_vec(),
            channel,
        );
        Ok(true)
    }

    /// The non-backup ranking section of NMS.writePolicyXml.  Its state is the same state
    /// read at onStart and later mutated by channel registration, not a serializer snapshot.
    /// The caller retains the shared policy AtomicFile transaction and original section order.
    pub(in crate::notification_manager_service) fn write_policy_xml(
        &self,
        out: &mut ResolvedSerializer<'_>,
    ) -> Result<(), Box<dyn Error + Send + Sync>> {
        let _monitor = self.monitor.lock();
        let state = lock(&self.state);
        out.start_tag("ranking")?;
        out.attribute_int("version", 4)?;
        if state.hide_silent_status_icons {
            out.start_tag("silent_status_icons")?;
            out.attribute_boolean("hide_gentle", true)?;
            out.end_tag("silent_status_icons")?;
        }
        for (_, prefs) in &state.packages {
            out.start_tag("package")?;
            out.attribute("name", &prefs.package)?;
            if prefs.importance != DEFAULT_IMPORTANCE {
                out.attribute_int("importance", prefs.importance)?;
            }
            if prefs.priority != 0 {
                out.attribute_int("priority", prefs.priority)?;
            }
            if prefs.visibility != DEFAULT_VISIBILITY {
                out.attribute_int("visibility", prefs.visibility)?;
            }
            if prefs.bubble_preference != 0 {
                out.attribute_int("allow_bubble", prefs.bubble_preference)?;
            }
            out.attribute_boolean("show_badge", prefs.show_badge)?;
            out.attribute_int("app_user_locked_fields", prefs.locked_app_fields)?;
            out.attribute_boolean("sent_invalid_msg", prefs.sent_invalid_message)?;
            out.attribute_boolean("sent_valid_msg", prefs.sent_valid_message)?;
            out.attribute_boolean("user_demote_msg_app", prefs.user_demoted_message_app)?;
            out.attribute_int("uid", prefs.uid)?;
            if let Some(delegate) = &prefs.delegate {
                out.start_tag("delegate")?;
                out.attribute("name", &delegate.package)?;
                out.attribute_int("uid", delegate.uid)?;
                if !delegate.enabled {
                    out.attribute_boolean("enabled", false)?;
                }
                out.end_tag("delegate")?;
            }
            // PackagePreferences.groups is a ConcurrentHashMap.  Its ordinary unmodified
            // traversal visits table bins in index order, then insertion order within a bin;
            // it is not the channels ArrayMap's signed-hash traversal.
            let mut bins = 16_usize;
            while prefs.groups.len() > bins * 3 / 4 {
                bins *= 2;
            }
            let mut group_indices: Vec<usize> = (0..prefs.groups.len()).collect();
            let group_bin = |index: usize| {
                let hash = java_units_hash(&prefs.groups[index].0) as u32;
                ((hash ^ (hash >> 16)) as usize) & (bins - 1)
            };
            native_framework::native_arrays::sort_indices_by(&mut group_indices, &mut |left, right| {
                group_bin(left).cmp(&group_bin(right))
            });
            for index in group_indices {
                prefs.groups[index].1.write_policy_xml(out)?;
            }
            for (_, channel) in &prefs.channels {
                lock(channel).write_policy_xml(out)?;
            }
            out.end_tag("package")?;
        }
        out.end_tag("ranking")
    }
}

fn find_package_mut<'a>(
    state: &'a mut Preferences,
    key: &str,
    uid: i32,
) -> Option<&'a mut PackagePreferences> {
    let source = if uid == UNKNOWN_UID {
        &mut state.restored_without_uid
    } else {
        &mut state.packages
    };
    source
        .iter_mut()
        .find(|(existing, _)| existing == key)
        .map(|(_, prefs)| prefs)
}

fn restore_channel(prefs: &mut PackagePreferences, element: &Element) {
    let id = element.utf16("id");
    let name = element.utf16("name");
    let Some(id) = id.filter(|id| !id.is_empty()) else { return; };
    let Some(name) = name.filter(|name| !name.is_empty()) else { return; };
    let mut channel = NotificationChannel::from_utf16(
        Some(id.clone()),
        Some(name),
        element.integer("importance", DEFAULT_IMPORTANCE),
    );
    if let Err(error) = channel.populate_from_xml(element) {
        native_framework::native_log_output::warning(
            native_framework::native_log_output::SYSTEM,
            "NotificationPrefHelper",
            &format!("could not restore channel: {error}"),
        );
        return;
    }
    channel.importance_locked_default_app =
        prefs.default_app_locked_importance || prefs.fixed_importance;
    let shortcut_ok = channel
        .conversation_id
        .as_ref()
        .map_or(true, |conversation| {
            !conversation
                .windows(PLACEHOLDER_CONVERSATION_ID.len())
                .any(|window| window == PLACEHOLDER_CONVERSATION_ID)
        });
    let now = native_system_time::current_time_millis();
    let deletion_ok =
        !channel.deleted || channel.deleted_time > now.saturating_sub(DELETED_RETENTION_MILLIS);
    if shortcut_ok && deletion_ok {
        put_channel(&mut prefs.channels, id, channel);
    }
}
