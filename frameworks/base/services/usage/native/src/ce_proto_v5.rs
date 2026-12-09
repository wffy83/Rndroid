// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The UsageStatsDatabase v5 disk format. This is the database owner, not a second wire
//! implementation: all field traversal and malformed-wire errors belong to ProtoInputStream.
//!
//! IntervalStats v5 keeps package, tracker, configuration and event records in their original
//! owner. Version-upgrade paths remain explicit gates; rollover uses these same values.
#![allow(dead_code)]

#[cfg(target_os = "android")]
use native_framework::native_log_output;

use native_proto_input::{Error, Input};
use native_proto_output::{Error as OutputError, Output};
use native_configuration::{Configuration, ProtoReadError, ProtoWriteError};
use native_usage_stats_value_client::UsageStatsValue;
use native_framework::native_usage_stats_value::{UsageStats, UsageStatsScalars};
use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};

/// Immutable shared name in this owner's token table and EventList. A sized
/// Arc keeps each optional event reference one word; the String length and
/// capacity belong to the shared value instead of every event/lookup entry.
/// Consuming decoded Strings also avoids copying their bytes into another Arc.
#[derive(Clone, Debug, Eq, Hash, PartialEq, Ord, PartialOrd)]
pub(in crate::native_usage_stats_service) struct SharedName(Arc<String>);
impl From<String> for SharedName {
    fn from(value: String) -> Self { Self(Arc::new(value)) }
}
impl From<&str> for SharedName {
    fn from(value: &str) -> Self { Self::from(value.to_owned()) }
}
impl std::ops::Deref for SharedName {
    type Target = str;
    fn deref(&self) -> &str { self.0.as_str() }
}
impl std::borrow::Borrow<str> for SharedName {
    fn borrow(&self) -> &str { self }
}

/// `PackagesTokenData.tokensToPackagesMap`, including the package name at index zero.
#[derive(Default)]
pub(in crate::native_usage_stats_service) struct PackageTokens {
    pub counter: i32,
    pub names: BTreeMap<i32, Vec<SharedName>>,
    // readMappingsLocked fills this only after the complete AtomicFile read and close.
    // A caught parse/close failure leaves already-read token-to-name entries in `names`,
    // but the original packagesToTokensMap is still empty at that point.
    inverse_packages: BTreeMap<SharedName, BTreeMap<SharedName, i32>>,
}

impl PackageTokens {
    pub fn new() -> Self {
        Self {
            counter: 1,
            names: BTreeMap::new(),
            inverse_packages: BTreeMap::new(),
        }
    }

    /// Rebuild only after the caller completes the read/close try block. Iterate the
    /// SparseArray in token order: duplicate package names resolve to the last token,
    /// and a malformed empty entry leaves earlier inverse entries already installed.
    pub fn finish_mappings_read(&mut self) -> super::Result<()> {
        for (&token, names) in &self.names {
            let package = names.first().ok_or_else(|| super::unfinished(
                "UsageStatsDatabase mappings empty token list exception"))?;
            let mut inverse = BTreeMap::new();
            inverse.insert(package.clone(), token);
            for (index, value) in names.iter().enumerate().skip(1) {
                inverse.insert(value.clone(), index as i32);
            }
            self.inverse_packages.insert(package.clone(), inverse);
        }
        Ok(())
    }

    pub fn package(&self, token: i32) -> Option<&str> {
        self.string_value(token, 0).map(|value| &**value)
    }

    pub fn string(&self, package_token: i32, token: i32) -> Option<&str> {
        self.string_value(package_token, token).map(|value| &**value)
    }

    // Parsed Event fields retain the same immutable strings as the original
    // PackagesTokenData list, rather than copying each name for every event.
    fn string_value(&self, package_token: i32, token: i32) -> Option<&SharedName> {
        usize::try_from(token).ok().and_then(|index| self.names.get(&package_token)?.get(index))
    }

    /// `PackagesTokenData.getPackageTokenOrAdd` for the reached first-boot and already-mapped
    /// event path. A failed mappings read retains its partial forward table but has no
    /// reconstructed inverse; newly allocated tokens are added to both tables immediately.
    /// Package-removal timestamps are a separate callback path and must be checked before
    /// that producer starts populating them.
    fn package_token_or_add(&mut self, package: &str) -> i32 {
        if let Some(&token) = self.inverse_packages.get(package).and_then(|strings| strings.get(package)) {
            return token;
        }
        let token = self.counter;
        self.counter = self.counter.wrapping_add(1);
        let package = SharedName::from(package);
        self.names.insert(token, vec![package.clone()]);
        self.inverse_packages.insert(package.clone(), BTreeMap::from([(package, token)]));
        token
    }

    /// Original getTokenOrAdd within the same package's token mappings. The package itself
    /// is always string token zero; newly seen channel strings append to its existing list.
    fn string_token_or_add(&mut self, package_token: i32, package: &str, value: &str) -> i32 {
        if package == value { return 0; }
        let inverse = self.inverse_packages.get_mut(package).expect("package token assigned");
        if let Some(&token) = inverse.get(value) { return token; }
        let names = self.names.get_mut(&package_token).expect("package token string list");
        let token = names.len() as i32;
        let value = SharedName::from(value);
        names.push(value.clone());
        inverse.insert(value, token);
        token
    }
}

/// `UsageStatsProtoV2.readObfuscatedData`; a caller must retain the partially read map when
/// ProtoInputStream throws, because the original catch does not clear it.
pub(in crate::native_usage_stats_service) fn read_mappings(bytes: &[u8], tokens: &mut PackageTokens) -> Result<(), Error> {
    let mut input = Input::from_stream_bytes(bytes)?;
    loop {
        match input.next_field()? {
            -1 => return Ok(()),
            1 => tokens.counter = input.read_int(1)?,
            2 => {
                let parent = input.start(2)?;
                let mut package_token = -1;
                let mut names = Vec::new();
                loop {
                    match input.next_field()? {
                        -1 => break,
                        1 => package_token = input.read_int(1)?.wrapping_sub(1),
                        2 => names.push(SharedName::from(input.read_string(2)?)),
                        _ => {}
                    }
                }
                input.end(parent)?;
                if package_token != -1 {
                    tokens.names.insert(package_token, names);
                }
            }
            _ => {}
        }
    }
}

/// `UsageStatsProtoV2.writeObfuscatedData`: SparseArray token order and each
/// ArrayList string position are persisted, including a repeated empty string.
pub(in crate::native_usage_stats_service) fn write_mappings(tokens: &PackageTokens) -> Result<Vec<u8>, OutputError> {
    let mut output = Output::new()?;
    output.int32(1, tokens.counter)?;
    for (&token, names) in &tokens.names {
        output.repeated(2, |entry| {
            entry.int32(1, token.wrapping_add(1))?;
            for name in names {
                entry.repeated_string(2, name)?;
            }
            Ok(())
        })?;
    }
    output.bytes()
}

/// A decoded package entry before `IntervalStats.deobfuscateData` resolves its names.
#[derive(Default)]
pub(in crate::native_usage_stats_service) struct ObfuscatedUsageStats {
    pub package_token: i32,
    pub scalars: UsageStats,
    // SparseArray/SparseIntArray keys are sorted and duplicate put replaces the prior value.
    pub chooser_counts: BTreeMap<i32, BTreeMap<i32, i32>>,
}

/// v5 IntervalStats state, retaining Configuration-key ArrayMap hash order and EventList order.
pub(in crate::native_usage_stats_service) struct IntervalPackages {
    pub begin_time: i64,
    pub end_time: i64,
    pub last_time_saved: i64,
    pub major_version: i32,
    pub minor_version: i32,
    pub packages: BTreeMap<i32, ObfuscatedUsageStats>,
    // Newly reported values retain their package String until obfuscateData.
    pub raw_packages: Vec<(String, UsageStats)>,
    pub trackers: [EventTracker; 4],
    pub configurations: Vec<IntervalConfiguration>,
    pub active_configuration: Option<Arc<Mutex<Configuration>>>,
    pub events: Vec<ObfuscatedEvent>,
    event_names: HashSet<SharedName>,
}

#[derive(Clone, Copy, Default)]
pub(in crate::native_usage_stats_service) struct EventTracker {
    pub count: i32,
    pub duration: i64,
    // Transient EventTracker fields are deliberately not in the v5 count/time proto.
    pub current_start_time: i64,
    pub last_event_time: i64,
}

impl EventTracker {
    fn commit_time(&mut self, time: i64) {
        if self.current_start_time != 0 {
            self.duration = self.duration.wrapping_add(time.wrapping_sub(self.current_start_time));
            self.current_start_time = 0;
        }
    }

    fn update(&mut self, time: i64) {
        if self.current_start_time == 0 { self.count = self.count.wrapping_add(1); }
        self.commit_time(time);
        self.current_start_time = time;
        self.last_event_time = time;
    }
}

pub(in crate::native_usage_stats_service) struct IntervalConfiguration {
    pub hash: i32,
    // ConfigurationStats.mConfiguration and the ArrayMap key are the same mutable object.
    // A malformed repeated CONFIG field mutates it after its original hash was stored.
    pub configuration: Arc<Mutex<Configuration>>,
    pub last_time_active: i64,
    pub total_time_active: i64,
    pub activation_count: i32,
}

pub(in crate::native_usage_stats_service) struct ObfuscatedEvent {
    // A newly reported in-memory event keeps its original package String until
    // IntervalStats.obfuscateEventsData at persistence time. Parsed disk events retain the
    // token and have no newly allocated source String in this value representation.
    pub package_name: Option<SharedName>,
    pub package_token: i32,
    pub class_token: i32,
    pub class_name: Option<SharedName>,
    pub timestamp: i64,
    pub flags: i32,
    pub event_type: i32,
    // UsageEvents.Event holds a nullable Configuration reference. Ordinary
    // events must not reserve the complete Configuration value inside every
    // EventList slot; the present value remains uniquely owned by this event.
    pub configuration: Option<Box<Configuration>>,
    pub shortcut_token: i32,
    pub bucket_and_reason: i32,
    pub notification_channel_token: i32,
    pub notification_channel_name: Option<SharedName>,
    pub instance_id: i32,
    pub task_root_package_token: i32,
    pub task_root_class_token: i32,
    pub task_root_package_name: Option<SharedName>,
    pub task_root_class_name: Option<SharedName>,
    pub locus_token: i32,
}
impl Default for ObfuscatedEvent {
    fn default() -> Self {
        Self { package_name: None, package_token: -1, class_token: -1, class_name: None,
            timestamp: 0, flags: 0,
            event_type: 0, configuration: None, shortcut_token: -1,
            bucket_and_reason: 0, notification_channel_token: -1, notification_channel_name: None, instance_id: 0,
            task_root_package_token: -1, task_root_class_token: -1,
            task_root_package_name: None, task_root_class_name: None, locus_token: -1 }
    }
}

impl IntervalPackages {
    /// Original EventList insertion for the issued activity, device-state and passive events.
    /// Retain common fields and bucket/channel payloads until the v5 token boundary.
    pub fn add_event(&mut self, event: &super::proto::Event) {
        let pending = ObfuscatedEvent {
            package_name: Some(self.cached_event_name(&event.package)),
            class_name: event.class_name.as_deref().map(|name| self.cached_event_name(name)),
            task_root_package_name: event.task_root_package.as_deref().map(|name| self.cached_event_name(name)),
            task_root_class_name: event.task_root_class.as_deref().map(|name| self.cached_event_name(name)),
            instance_id: event.instance_id,
            timestamp: event.elapsed,
            flags: event.flags,
            event_type: event.kind,
            bucket_and_reason: event.bucket_reason,
            notification_channel_name: event.notification_channel_id.as_deref().map(|name| self.cached_event_name(name)),
            ..ObfuscatedEvent::default()
        };
        self.insert_event(pending);
        if event.elapsed > self.end_time { self.end_time = event.elapsed; }
    }

    fn cached_event_name(&mut self, name: &str) -> SharedName {
        // IntervalStats.getCachedStringRef shares immutable text within the same
        // live interval. Disk-restored events continue sharing names from the token table.
        if let Some(resident) = self.event_names.get(name) {
            return resident.clone();
        }
        let name = SharedName::from(name);
        self.event_names.insert(name.clone());
        name
    }

    fn package_mut(&mut self, package: &str, tokens: &PackageTokens) -> &mut UsageStats {
        let existing = self.packages.iter().rev().find(|(token, _)|
            tokens.package(**token) == Some(package)).map(|(token, _)| *token);
        if let Some(token) = existing {
            return &mut self.packages.get_mut(&token).expect("selected same package").scalars;
        }
        let index = match self.raw_packages.iter().position(|(name, _)| name == package) {
            Some(index) => index,
            None => {
                let hash = crate::native_usage_stats_service::proto::hash(package);
                let index = self.raw_packages.iter().position(|(name, _)|
                    crate::native_usage_stats_service::proto::hash(name) > hash).unwrap_or(self.raw_packages.len());
                self.raw_packages.insert(index, (package.to_owned(), UsageStatsScalars {
                    begin_time_stamp: self.begin_time, end_time_stamp: self.end_time,
                    ..UsageStatsScalars::default() }.into()));
                index
            },
        };
        &mut self.raw_packages[index].1
    }

    /// Delegates the original instance accounting to the SAME Framework UsageStats field.
    pub fn update_activity(&mut self, event: &super::proto::Event, tokens: &PackageTokens,
        increment_launch: bool) {
        let usage = self.package_mut(&event.package, tokens);
        usage.update_activity(event.elapsed, event.kind, event.instance_id);
        if increment_launch { usage.app_launch_count = usage.app_launch_count.wrapping_add(1); }
        if event.elapsed > self.end_time { self.end_time = event.elapsed; }
    }

    /// Original IntervalStats.update(FLUSH_TO_DISK) touches ALL packages, not "android".
    pub fn flush_usage(&mut self, time: i64) {
        for usage in self.packages.values_mut() { usage.scalars.flush_usage(time); }
        for (_, usage) in &mut self.raw_packages { usage.flush_usage(time); }
        if time > self.end_time { self.end_time = time; }
    }
    /// UsageStats.update's default arm changes only mEndTimeStamp, including standby
    /// changes and passive notifications. No launch/foreground/component counter changes.
    pub fn update_passive_event(&mut self, package: &str, time: i64,
        tokens: &PackageTokens) {
        if let Some((_, usage)) = self.packages.iter_mut().rev().find(|(token, _)|
            tokens.package(**token) == Some(package)) {
            usage.scalars.end_time_stamp = time;
        } else if let Some((_, scalars)) = self.raw_packages.iter_mut().find(|(name, _)| name == package) {
            scalars.end_time_stamp = time;
        } else {
            let value = UsageStatsScalars { begin_time_stamp: self.begin_time,
                end_time_stamp: time, ..UsageStatsScalars::default() };
            let hash = crate::native_usage_stats_service::proto::hash(package);
            let index = self.raw_packages.iter().position(|(name, _)| crate::native_usage_stats_service::proto::hash(name) > hash)
                .unwrap_or(self.raw_packages.len());
            self.raw_packages.insert(index, (package.to_owned(), value.into()));
        }
        if time > self.end_time { self.end_time = time; }
    }
    /// IntervalStats.addEvent for the two boot events created by UserUsageStatsService.init.
    /// Package token assignment is deferred until the original obfuscate/persist boundary.
    pub fn add_device_event(&mut self, event_type: i32, timestamp: i64) {
        let package_name = Some(self.cached_event_name("android"));
        self.insert_event(ObfuscatedEvent { package_name,
            timestamp, event_type, ..ObfuscatedEvent::default() });
        if timestamp > self.end_time { self.end_time = timestamp; }
    }

    /// IntervalStats.addEvent for CONFIGURATION_CHANGE. The daily event carries the
    /// UserUsageStatsService-computed delta; the other intervals do not store the event.
    pub fn add_configuration_event(&mut self, timestamp: i64, delta: Configuration) {
        let package_name = Some(self.cached_event_name("android"));
        self.insert_event(ObfuscatedEvent { package_name,
            timestamp, event_type: 5, configuration: Some(Box::new(delta)),
            ..ObfuscatedEvent::default() });
        if timestamp > self.end_time { self.end_time = timestamp; }
    }

    /// IntervalStats.updateConfigurationStats. The active key is the same object retained
    /// in the ArrayMap; a new full configuration is inserted by Configuration hash order.
    pub fn update_configuration_stats(&mut self, full: &Arc<Mutex<Configuration>>, timestamp: i64)
        -> super::Result<()> {
        self.update_configuration_stats_optional(Some(full), timestamp)
    }

    pub fn update_configuration_stats_optional(&mut self,
        full: Option<&Arc<Mutex<Configuration>>>, timestamp: i64) -> super::Result<()> {
        if let Some(active) = &self.active_configuration {
            let index = self.configurations.iter().position(|entry|
                Arc::ptr_eq(&entry.configuration, active)).ok_or_else(||
                    super::unfinished("IntervalStats activeConfiguration missing from configurations"))?;
            let stats = &mut self.configurations[index];
            stats.total_time_active = stats.total_time_active.wrapping_add(
                timestamp.wrapping_sub(stats.last_time_active));
            stats.last_time_active = timestamp.wrapping_sub(1);
        }
        if let Some(full) = full {
            let (index, _) = self.get_or_create_configuration(full);
            let stats = &mut self.configurations[index];
            stats.last_time_active = timestamp;
            stats.activation_count = stats.activation_count.wrapping_add(1);
            self.active_configuration = Some(Arc::clone(&stats.configuration));
        }
        if timestamp > self.end_time { self.end_time = timestamp; }
        Ok(())
    }

    /// Rebuild the original packageStats ArrayMap key order from the same decoded entries.
    /// No UsageStats object/map is copied; equal names select the final token as deobfuscateData.
    pub fn package_names(&self, tokens: &PackageTokens) -> Vec<String> {
        let mut names = native_framework::native_array_map::ArrayMap::<String, ()>::new();
        for token in self.packages.keys() {
            if let Some(name) = tokens.package(*token) { names.insert(name.to_owned(), ()); }
        }
        for (name, _) in &self.raw_packages { names.insert(name.clone(), ()); }
        names.keys().cloned().collect()
    }

    pub fn usage_for_package(&mut self, package: &str, tokens: &PackageTokens) -> &mut UsageStats {
        self.package_mut(package, tokens)
    }

    pub fn update_rollover(&mut self, package: &str, class: Option<&str>, time: i64,
        kind: i32, instance: i32, tokens: &PackageTokens) {
        let usage = self.package_mut(package, tokens);
        match kind {
            1 | 2 | 23 | 24 => usage.update_activity(time, kind, instance),
            3 => usage.end_activity_day(time),
            22 => usage.rollover_foreground_services(time),
            19 | 21 => if let Some(class) = class {
                usage.continue_foreground_service(class, time, kind);
            },
            _ => {},
        }
        if time > self.end_time { self.end_time = time; }
    }

    pub fn commit_time(&mut self, time: i64) {
        for tracker in &mut self.trackers {
            tracker.commit_time(time);
        }
    }

    /// The four UserUsageStatsService switch cases update the active tracker before
    /// committing its opposite. These methods do not change this interval's end time.
    pub fn update_device_state(&mut self, kind: i32, time: i64) {
        let (active, inactive) = match kind {
            15 => (0, 1), // SCREEN_INTERACTIVE
            16 => (1, 0), // SCREEN_NON_INTERACTIVE
            17 => (2, 3), // KEYGUARD_SHOWN
            18 => (3, 2), // KEYGUARD_HIDDEN
            _ => unreachable!("paired device-state report"),
        };
        self.trackers[active].update(time);
        self.trackers[inactive].commit_time(time);
    }

    pub fn clear_chooser_counts(&mut self) {
        for usage in self.packages.values_mut() { usage.scalars.clear_chooser_counts(); }
        for (_, usage) in &mut self.raw_packages { usage.clear_chooser_counts(); }
        // API-34 prune clears mChooserCounts, not mChooserCountsObfuscated. The latter
        // survives obfuscateUsageStatsData's empty-loop and remains in the original v5 wire.
    }

    /// Original readLocked deobfuscates event tokens before query or chooser rewrite.
    /// Unknown package/required-string events are removed; optional class/root misses stay null.
    pub fn resolve_event_tokens(&mut self, tokens: &PackageTokens) {
        let mut omitted = std::collections::BTreeSet::new();
        let mut data_omitted = false;
        for index in (0..self.events.len()).rev() {
            let event = &mut self.events[index];
            let token = event.package_token;
            let Some(package) = tokens.string_value(token, 0) else {
                omitted.insert(token);
                data_omitted = true;
                self.events.remove(index);
                continue;
            };
            event.package_name = Some(package.clone());
            if event.class_token != -1 { event.class_name = tokens.string_value(token, event.class_token).cloned(); }
            if event.task_root_package_token != -1 { event.task_root_package_name =
                tokens.string_value(token, event.task_root_package_token).cloned(); }
            if event.task_root_class_token != -1 { event.task_root_class_name =
                tokens.string_value(token, event.task_root_class_token).cloned(); }
            let missing = match event.event_type {
                5 => { if event.configuration.is_none() { event.configuration = Some(Box::default()); } None },
                8 if tokens.string(token, event.shortcut_token).is_none() => Some(("shortcut", event.shortcut_token)),
                12 => {
                    event.notification_channel_name = tokens.string_value(token, event.notification_channel_token).cloned();
                    event.notification_channel_name.is_none().then_some(("notification channel", event.notification_channel_token))
                },
                30 if tokens.string(token, event.locus_token).is_none() => Some(("locus", event.locus_token)),
                _ => None,
            };
            if let Some((name, value)) = missing {
                data_omitted = true;
                native_log_output::verbose(native_log_output::SYSTEM, "IntervalStats",
                    &format!("Unable to parse {name} {value} for package {token}"));
                self.events.remove(index);
            }
        }
        if data_omitted {
            native_log_output::debug(native_log_output::SYSTEM, "IntervalStats",
                &format!("Unable to parse event packages: {:?}", omitted.into_iter().collect::<Vec<_>>()));
        }
    }

    /// The original `IntervalStats.obfuscateEventsData` visits events backwards. Token
    /// allocation therefore follows reverse event order, even though the writer emits events
    /// forwards. Previously read events already retain their package token; newly reported
    /// events retain the source String until this persistence boundary.
    pub fn obfuscate_pending_events(&mut self, tokens: &mut PackageTokens) {
        for event in self.events.iter_mut().rev() {
            if let Some(package) = event.package_name.as_deref() {
                event.package_token = tokens.package_token_or_add(package);
                if let Some(class) = event.class_name.as_deref().filter(|class| !class.is_empty()) {
                    event.class_token = tokens.string_token_or_add(event.package_token, package, class);
                }
                if let Some(root) = event.task_root_package_name.as_deref().filter(|root| !root.is_empty()) {
                    event.task_root_package_token = tokens.string_token_or_add(event.package_token, package, root);
                }
                if let Some(class) = event.task_root_class_name.as_deref().filter(|class| !class.is_empty()) {
                    event.task_root_class_token = tokens.string_token_or_add(event.package_token, package, class);
                }
                if event.event_type == 12 {
                    if let Some(channel) = event.notification_channel_name.as_deref().filter(|channel| !channel.is_empty()) {
                        event.notification_channel_token = tokens.string_token_or_add(event.package_token, package, channel);
                    }
                }
            }
        }
    }

    /// `IntervalStats.update` for APP_COMPONENT_USED. This event does not enter EventList,
    /// but it updates UsageStats.mLastTimeComponentUsed and mEndTimeStamp in every interval.
    pub fn update_component_used(&mut self, package: &str, time: i64,
        tokens: &PackageTokens) {
        if let Some((_, usage)) = self.packages.iter_mut().rev().find(|(token, _)|
            tokens.package(**token) == Some(package)) {
            usage.scalars.last_time_component_used = time;
            usage.scalars.end_time_stamp = time;
        } else if let Some((_, scalars)) = self.raw_packages.iter_mut()
            .find(|(name, _)| name == package) {
            scalars.last_time_component_used = time;
            scalars.end_time_stamp = time;
        } else {
            let scalars = UsageStatsScalars {
                begin_time_stamp: self.begin_time,
                end_time_stamp: time,
                last_time_component_used: time,
                ..UsageStatsScalars::default()
            };
            let hash = crate::native_usage_stats_service::proto::hash(package);
            let index = self.raw_packages.iter().position(|(name, _)|
                crate::native_usage_stats_service::proto::hash(name) > hash).unwrap_or(self.raw_packages.len());
            self.raw_packages.insert(index, (package.to_owned(), scalars.into()));
        }
        if time > self.end_time { self.end_time = time; }
    }

    /// `obfuscateUsageStatsData` runs before event obfuscation. Original packageStats
    /// ArrayMap order determines new token allocation, not report-event order.
    pub fn obfuscate_raw_packages(&mut self, tokens: &mut PackageTokens) {
        for (package, scalars) in self.raw_packages.drain(..) {
            let token = tokens.package_token_or_add(&package);
            self.packages.insert(token, ObfuscatedUsageStats {
                package_token: token,
                scalars,
                chooser_counts: BTreeMap::new(),
            });
        }
    }

    /// The original `new IntervalStats()` has version 1.1 even if a malformed or
    /// older protobuf omits both version fields.
    pub fn empty(begin_time: i64) -> Self {
        Self {
            begin_time,
            end_time: begin_time.wrapping_add(1),
            last_time_saved: 0,
            major_version: 1,
            minor_version: 1,
            packages: BTreeMap::new(),
            raw_packages: Vec::new(),
            trackers: [EventTracker::default(); 4],
            configurations: Vec::new(),
            active_configuration: None,
            events: Vec::new(),
            event_names: HashSet::new(),
        }
    }

    fn get_or_create_configuration(&mut self,
        configuration: &Arc<Mutex<Configuration>>) -> (usize, bool) {
        // ArrayMap keeps signed hashes in ascending order and scans only an equal-hash
        // run for Configuration.equals. The hash is fixed at insertion even if the
        // same Configuration object is subsequently mutated by another CONFIG field.
        let snapshot = configuration.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let hash = snapshot.java_hash_code();
        // ArrayMap.indexOf starts at ContainerHelpers.binarySearch's first equal-hash
        // midpoint, then checks later slots, then earlier slots. Reusing that order matters
        // when a malformed record has mutated an already-inserted key into a duplicate.
        let mut low = 0_isize;
        let mut high = self.configurations.len() as isize - 1;
        let mut match_hash = None;
        while low <= high {
            let middle = (low + high) >> 1;
            let stored = self.configurations[middle as usize].hash;
            match stored.cmp(&hash) {
                std::cmp::Ordering::Less => low = middle + 1,
                std::cmp::Ordering::Greater => high = middle - 1,
                std::cmp::Ordering::Equal => {
                    match_hash = Some(middle as usize);
                    break;
                }
            }
        }
        let after = if let Some(index) = match_hash {
            let matches = |candidate: usize| {
                self.configurations[candidate].configuration.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .equals_for_resources_key(&snapshot)
            };
            if matches(index) { return (index, false); }
            let mut after = index + 1;
            while after < self.configurations.len()
                && self.configurations[after].hash == hash {
                if matches(after) { return (after, false); }
                after += 1;
            }
            let mut before = index;
            while before > 0 && self.configurations[before - 1].hash == hash {
                before -= 1;
                if matches(before) { return (before, false); }
            }
            after
        } else {
            low as usize
        };
        self.configurations.insert(after, IntervalConfiguration {
            hash,
            configuration: Arc::clone(configuration), last_time_active: 0,
            total_time_active: 0, activation_count: 0,
        });
        (after, true)
    }

    fn insert_event(&mut self, event: ObfuscatedEvent) {
        // EventList's ArrayList uses ten initial slots and 1.5x growth. Keep the
        // same values/order in Rust's Vec without doubling a large restored log.
        if self.events.len() == self.events.capacity() {
            let additional = if self.events.capacity() == 0 { 10 }
                else { (self.events.capacity() / 2).max(1) };
            self.events.reserve_exact(additional);
        }
        // EventList.insert appends on equal/latest timestamps. For older timestamps it
        // inserts just after the last equal timestamp, retaining original tie order.
        if self.events.last().map_or(true, |last| event.timestamp >= last.timestamp) {
            self.events.push(event);
        } else {
            let index = self.events.partition_point(|older| older.timestamp <= event.timestamp);
            self.events.insert(index, event);
        }
    }

    /// `IntervalStats.deobfuscateUsageStats` populates its ArrayMap in ascending SparseArray
    /// package-token order. Missing package mappings omit just that record; missing chooser
    /// strings omit just the action/category, never replace them with empty strings.
    pub fn deobfuscated_usage_values(
        &self,
        tokens: &PackageTokens,
    ) -> binder::Result<(Vec<UsageStatsValue>, bool)> {
        let mut values: Vec<(String, UsageStatsValue)> = Vec::new();
        let mut omitted = false;
        for (&package_token, usage) in &self.packages {
            let Some(package) = tokens.package(package_token) else {
                omitted = true;
                continue;
            };
            let mut value = unsafe { UsageStatsValue::adopt(
                usage.scalars.copy_for_package(package).into_sdk_reference()) }
                .expect("same Framework UsageStats allocation");
            for (&action_token, counts) in &usage.chooser_counts {
                let Some(action) = tokens.string(package_token, action_token) else { continue; };
                for (&category_token, &count) in counts {
                    let Some(category) = tokens.string(package_token, category_token) else {
                        continue;
                    };
                    value
                        .put_chooser_count(action, category, count)
                        .map_err(binder::Status::from)?;
                }
            }
            if let Some(index) = values.iter().position(|(name, _)| name == package) {
                values[index].1 = value;
            } else {
                let hash = crate::native_usage_stats_service::proto::hash(package);
                let index = values
                    .iter()
                    .position(|(name, _)| crate::native_usage_stats_service::proto::hash(name) > hash)
                    .unwrap_or(values.len());
                values.insert(index, (package.to_owned(), value));
            }
        }
        for (package, scalars) in &self.raw_packages {
            let value = unsafe { UsageStatsValue::adopt(
                scalars.copy_for_package(package).into_sdk_reference()) }
                .expect("same Framework UsageStats allocation");
            if let Some(index) = values.iter().position(|(name, _)| name == package) {
                values[index].1 = value;
            } else {
                let hash = crate::native_usage_stats_service::proto::hash(package);
                let index = values.iter().position(|(name, _)| crate::native_usage_stats_service::proto::hash(name) > hash)
                    .unwrap_or(values.len());
                values.insert(index, (package.clone(), value));
            }
        }
        Ok((
            values.into_iter().map(|(_, value)| value).collect(),
            omitted,
        ))
    }
}

fn read_category_count(input: &mut Input<'_>) -> Result<Option<(i32, i32)>, Error> {
    let mut category = -1;
    let mut count = 0;
    loop {
        match input.next_field()? {
            -1 => return Ok((category != -1).then_some((category, count))),
            1 => category = input.read_int(1)?.wrapping_sub(1),
            2 => count = input.read_int(2)?,
            _ => {}
        }
    }
}

fn read_chooser_action(
    input: &mut Input<'_>,
    usage: &mut ObfuscatedUsageStats,
) -> Result<(), Error> {
    let mut first_field = true;
    let mut actions = Vec::new();
    let mut counts = BTreeMap::new();
    loop {
        match input.next_field()? {
            -1 => {
                // When ACTION_TOKEN is the first field, AOSP reuses the SparseIntArray
                // already stored for that action. Otherwise its slow path creates a fresh
                // array and replaces the old value, including on a duplicate action.
                // Multiple tokens in one malformed record all point at this same array.
                for action in actions {
                    usage.chooser_counts.insert(action, counts.clone());
                }
                return Ok(());
            }
            1 => {
                let action = input.read_int(1)?.wrapping_sub(1);
                if first_field {
                    counts = usage.chooser_counts.get(&action).cloned().unwrap_or_default();
                }
                actions.push(action);
            }
            2 => {
                let token = input.start(2)?;
                if let Some((category, count)) = read_category_count(input)? {
                    counts.insert(category, count);
                }
                input.end(token)?;
            }
            _ => {}
        }
        first_field = false;
    }
}

fn read_usage(input: &mut Input<'_>, begin_time: i64) -> Result<ObfuscatedUsageStats, Error> {
    let mut usage = ObfuscatedUsageStats {
        package_token: -1,
        ..ObfuscatedUsageStats::default()
    };
    loop {
        match input.next_field()? {
            -1 => return Ok(usage),
            1 => usage.package_token = input.read_int(1)?.wrapping_sub(1),
            3 => usage.scalars.last_time_used = begin_time.wrapping_add(input.read_long(3)?),
            4 => usage.scalars.total_time_in_foreground = input.read_long(4)?,
            // API-34 UsageStatsProtoV2.parseUsageStats does not read field 5 (LAST_EVENT).
            6 => usage.scalars.app_launch_count = input.read_int(6)?,
            7 => {
                let token = input.start(7)?;
                read_chooser_action(input, &mut usage)?;
                input.end(token)?;
            }
            8 => {
                usage.scalars.last_time_foreground_service_used =
                    begin_time.wrapping_add(input.read_long(8)?)
            }
            9 => usage.scalars.total_time_foreground_service_used = input.read_long(9)?,
            10 => usage.scalars.last_time_visible = begin_time.wrapping_add(input.read_long(10)?),
            11 => usage.scalars.total_time_visible = input.read_long(11)?,
            12 => {
                usage.scalars.last_time_component_used =
                    begin_time.wrapping_add(input.read_long(12)?)
            }
            _ => {}
        }
    }
}

fn proto_error(message: String) {
    native_log_output::error(native_log_output::SYSTEM, "UsageStatsProtoV2", &message);
}

fn read_configuration_value(input: &mut Input<'_>, configuration: &mut Configuration,
    field: i32) -> super::Result<()> {
    match configuration.read_from_proto(input, field) {
        Ok(()) => Ok(()),
        Err(ProtoReadError::Input(cause)) => Err(Box::new(cause)),
        Err(cause @ ProtoReadError::Original(_)) => Err(Box::new(cause)),
        Err(ProtoReadError::LegacyLocale) => Err(super::unfinished(
            "UsageStats v5 deprecated LocaleProto Locale.Builder recovery")),
        Err(ProtoReadError::LocaleLayout(cause)) => Err(super::unfinished(&format!(
            "UsageStats v5 Configuration locale layout: {cause}"))),
    }
}

fn load_count_and_time(input: &mut Input<'_>, field: i32,
    tracker: &mut EventTracker) -> Result<(), Error> {
    let token = input.start(field)?;
    loop {
        match input.next_field()? {
            -1 => return input.end(token),
            1 => tracker.count = input.read_int(1)?,
            2 => tracker.duration = input.read_long(2)?,
            _ => {}
        }
    }
}

fn load_configuration(input: &mut Input<'_>, interval: &mut IntervalPackages)
    -> super::Result<()> {
    let configuration = Arc::new(Mutex::new(Configuration::default()));
    let mut pending = (0_i64, 0_i64, 0_i32);
    let mut current: Option<usize> = None;
    let mut active = false;
    let mut first = true;
    loop {
        match input.next_field()? {
            -1 => {
                if active {
                    interval.active_configuration = current.map(|index|
                        Arc::clone(&interval.configurations[index].configuration));
                }
                return Ok(());
            }
            1 => {
                {
                    let mut value = configuration.lock().unwrap_or_else(PoisonError::into_inner);
                    read_configuration_value(input, &mut value, 1)?;
                }
                let (next, inserted) = interval.get_or_create_configuration(&configuration);
                if inserted {
                    if let Some(previous) = &mut current {
                        if *previous >= next { *previous += 1; }
                    }
                }
                if !first {
                    // The original slow path copies the previously selected temporary or
                    // stored ConfigurationStats scalars into the newly selected key.
                    let values = current.map_or(pending, |index| {
                        let prior = &interval.configurations[index];
                        (prior.last_time_active, prior.total_time_active,
                            prior.activation_count)
                    });
                    let destination = &mut interval.configurations[next];
                    destination.last_time_active = values.0;
                    destination.total_time_active = values.1;
                    destination.activation_count = values.2;
                }
                current = Some(next);
            }
            2 => {
                let value = interval.begin_time.wrapping_add(input.read_long(2)?);
                if let Some(index) = current {
                    interval.configurations[index].last_time_active = value;
                } else { pending.0 = value; }
            }
            3 => {
                let value = input.read_long(3)?;
                if let Some(index) = current {
                    interval.configurations[index].total_time_active = value;
                } else { pending.1 = value; }
            }
            4 => {
                let value = input.read_int(4)?;
                if let Some(index) = current {
                    interval.configurations[index].activation_count = value;
                } else { pending.2 = value; }
            }
            5 => active = input.read_boolean(5)?,
            _ => {}
        }
        first = false;
    }
}

fn parse_event(input: &mut Input<'_>, begin_time: i64)
    -> super::Result<Option<ObfuscatedEvent>> {
    let mut event = ObfuscatedEvent::default();
    loop {
        match input.next_field()? {
            -1 => return Ok((event.package_token != -1).then_some(event)),
            1 => event.package_token = input.read_int(1)?.wrapping_sub(1),
            2 => event.class_token = input.read_int(2)?.wrapping_sub(1),
            3 => event.timestamp = begin_time.wrapping_add(input.read_long(3)?),
            4 => event.flags = input.read_int(4)?,
            5 => event.event_type = input.read_int(5)?,
            6 => {
                event.configuration = Some(Box::default());
                read_configuration_value(input,
                    event.configuration.as_mut().expect("just set event configuration"), 6)?;
            }
            7 => event.shortcut_token = input.read_int(7)?.wrapping_sub(1),
            8 => event.bucket_and_reason = input.read_int(8)?,
            9 => event.notification_channel_token = input.read_int(9)?.wrapping_sub(1),
            10 => event.instance_id = input.read_int(10)?,
            11 => event.task_root_package_token = input.read_int(11)?.wrapping_sub(1),
            12 => event.task_root_class_token = input.read_int(12)?.wrapping_sub(1),
            13 => event.locus_token = input.read_int(13)?.wrapping_sub(1),
            _ => {}
        }
    }
}

/// The query-side portion of `UsageStatsProtoV2.read`. ProtoParseException and
/// WireTypeMismatchException extend RuntimeException, so they escape each inner
/// catch(IOException) and are caught only by UsageStatsDatabase's outer catch(Exception),
/// retaining earlier entries. Allocation still propagates as the original uncaught Error.
/// Mid-stream FileInputStream IOException cannot yet occur in this byte-array cursor; the
/// unlocked CE path remains gated until that original stream boundary is paired.
pub(in crate::native_usage_stats_service) fn read_interval_packages(
    bytes: &[u8],
    begin_time: i64,
) -> super::Result<IntervalPackages> {
    let mut input = Input::from_stream_bytes(bytes)?;
    let mut interval = IntervalPackages::empty(begin_time);
    // Unlike a newly created active interval, a just-parsed file has the Java
    // `IntervalStats` constructor's zero endTime until END_TIME_MS is read.
    interval.end_time = 0;
    let mut reached_end = false;
    let parse = (|| -> super::Result<()> {
        loop {
            match input.next_field()? {
                -1 => {
                    reached_end = true;
                    return Ok(());
                }
                1 => interval.end_time = begin_time.wrapping_add(input.read_long(1)?),
                2 => interval.major_version = input.read_int(2)?,
                3 => interval.minor_version = input.read_int(3)?,
                10..=13 => {
                    let field = input.field_number();
                    // `loadCountAndTime` catches IOException, not ProtoParseException.
                    // This byte-array cursor has no mid-stream IOException producer.
                    load_count_and_time(&mut input, field,
                        &mut interval.trackers[(field - 10) as usize])?;
                }
                20 => {
                    let package = (|| -> Result<ObfuscatedUsageStats, Error> {
                        let token = input.start(20)?;
                        let usage = read_usage(&mut input, begin_time)?;
                        input.end(token)?;
                        Ok(usage)
                    })();
                    match package {
                        Ok(usage) if usage.package_token != -1 => {
                            interval.packages.insert(usage.package_token, usage);
                        }
                        Ok(_) => {}
                        Err(cause) => return Err(Box::new(cause)),
                    }
                }
                21 => {
                    let token = input.start(21)?;
                    load_configuration(&mut input, &mut interval)?;
                    input.end(token)?;
                }
                22 => {
                    let token = input.start(22)?;
                    let event = parse_event(&mut input, begin_time)?;
                    input.end(token)?;
                    if let Some(event) = event { interval.insert_event(event); }
                }
                _ => {}
            }
        }
    })();
    if let Err(cause) = parse {
        if super::uncaught(cause.as_ref()) {
            return Err(cause);
        }
        native_log_output::error(
            native_log_output::SYSTEM,
            "UsageStatsDatabase",
            &format!("Unable to read interval stats from proto: {cause}"),
        );
    }
    if reached_end {
        for usage in interval.packages.values_mut() {
            usage.scalars.begin_time_stamp = begin_time;
            usage.scalars.end_time_stamp = interval.end_time;
        }
    }
    Ok(interval)
}

fn offset_timestamp(timestamp: i64, begin_time: i64) -> i64 {
    let offset = timestamp.wrapping_sub(begin_time);
    if offset == 0 { 1 } else { offset }
}

fn write_offset_timestamp(output: &mut Output, field: u32, timestamp: i64,
    begin_time: i64) -> Result<(), OutputError> {
    // The one-hour rollover grace belongs only to optional event/package/config timestamps.
    if timestamp > begin_time.wrapping_sub(3_600_000) {
        output.int64(field, offset_timestamp(timestamp, begin_time))?;
    }
    Ok(())
}

fn write_configuration_entry(output: &mut Output,
    configuration: &Configuration,
    tail: impl FnOnce(&mut Output) -> Result<(), OutputError>) -> super::Result<()> {
    // Output::repeated's closure is typed to the shared ProtoOutput error. Capture the
    // separate LocaleList owner failure outside it, so that it is never mislabeled as an
    // encoder failure while the unbalanced failed output is discarded by Drop.
    let mut locale_failure = None;
    let written = output.repeated(21, |nested| {
        match configuration.dump_debug(nested, 1) {
            Ok(()) => {},
            Err(ProtoWriteError::Output(cause)) => return Err(cause),
            Err(ProtoWriteError::LocaleTags(cause)) => {
                locale_failure = Some(cause);
                return Err(OutputError::Encoding);
            }
        }
        tail(nested)
    });
    if let Some(cause) = locale_failure {
        return Err(Box::new(ProtoWriteError::LocaleTags(cause)));
    }
    written.map_err(|cause| Box::new(cause) as Box<dyn std::error::Error + Send + Sync>)
}

/// The API-34 v5 interval writer after `IntervalStats.obfuscateData`. It keeps the
/// original tracker/package/configuration/event order and the per-field omission rules.
/// AtomicFile start/finish/fail and token-map persistence remain with UsageStatsDatabase;
/// this value encoder alone does not publish an unlocked CE service.
pub(in crate::native_usage_stats_service) fn write_interval_packages(interval: &IntervalPackages) -> super::Result<Vec<u8>> {
    let mut output = Output::new()?;
    output.int64(1, offset_timestamp(interval.end_time, interval.begin_time))?;
    output.int32(2, interval.major_version)?;
    output.int32(3, interval.minor_version)?;
    for (index, tracker) in interval.trackers.iter().enumerate() {
        output.message(10 + index as u32, |nested| {
            nested.int32(1, tracker.count)?;
            nested.int64(2, tracker.duration)
        })?;
    }
    for usage in interval.packages.values() {
        output.repeated(20, |nested| {
            nested.int32(1, usage.package_token.wrapping_add(1))?;
            write_offset_timestamp(nested, 3, usage.scalars.last_time_used,
                interval.begin_time)?;
            nested.int64(4, usage.scalars.total_time_in_foreground)?;
            write_offset_timestamp(nested, 8, usage.scalars.last_time_foreground_service_used,
                interval.begin_time)?;
            nested.int64(9, usage.scalars.total_time_foreground_service_used)?;
            write_offset_timestamp(nested, 10, usage.scalars.last_time_visible,
                interval.begin_time)?;
            nested.int64(11, usage.scalars.total_time_visible)?;
            write_offset_timestamp(nested, 12, usage.scalars.last_time_component_used,
                interval.begin_time)?;
            nested.int32(6, usage.scalars.app_launch_count)?;
            for (&action, counts) in &usage.chooser_counts {
                if counts.is_empty() { continue; }
                nested.repeated(7, |action_output| {
                    action_output.int32(1, action.wrapping_add(1))?;
                    for (&category, &count) in counts {
                        if count <= 0 { continue; }
                        action_output.repeated(2, |count_output| {
                            count_output.int32(1, category.wrapping_add(1))?;
                            count_output.int32(2, count)
                        })?;
                    }
                    Ok(())
                })?;
            }
            Ok(())
        })?;
    }
    for config in &interval.configurations {
        let value = config.configuration.lock().unwrap_or_else(PoisonError::into_inner);
        let active = interval.active_configuration.as_ref().ok_or_else(
            native_framework::native_throwable_sdk::null_pointer_failure)?;
        let is_active = if Arc::ptr_eq(active, &config.configuration) { true } else {
            let other = active.lock().unwrap_or_else(PoisonError::into_inner);
            other.equals_for_resources_key(&value)
        };
        write_configuration_entry(&mut output, &value, |nested| {
            write_offset_timestamp(nested, 2, config.last_time_active,
                interval.begin_time)?;
            nested.int64(3, config.total_time_active)?;
            nested.int32(4, config.activation_count)?;
            nested.boolean(5, is_active)
        })?;
    }
    for event in &interval.events {
        let write_tail = |nested: &mut Output| -> Result<(), OutputError> {
            nested.int32(1, event.package_token.wrapping_add(1))?;
            if event.class_token != -1 {
                nested.int32(2, event.class_token.wrapping_add(1))?;
            }
            write_offset_timestamp(nested, 3, event.timestamp, interval.begin_time)?;
            nested.int32(4, event.flags)?;
            nested.int32(5, event.event_type)?;
            nested.int32(10, event.instance_id)?;
            if event.task_root_package_token != -1 {
                nested.int32(11, event.task_root_package_token.wrapping_add(1))?;
            }
            if event.task_root_class_token != -1 {
                nested.int32(12, event.task_root_class_token.wrapping_add(1))?;
            }
            match event.event_type {
                11 if event.bucket_and_reason != 0 =>
                    nested.int32(8, event.bucket_and_reason)?,
                8 if event.shortcut_token != -1 =>
                    nested.int32(7, event.shortcut_token.wrapping_add(1))?,
                30 if event.locus_token != -1 =>
                    nested.int32(13, event.locus_token.wrapping_add(1))?,
                12 if event.notification_channel_token != -1 =>
                    nested.int32(9, event.notification_channel_token.wrapping_add(1))?,
                _ => {},
            }
            Ok(())
        };
        if event.event_type == 5 {
            if let Some(configuration) = &event.configuration {
                // CONFIG is written after the common fields by the original switch.
                // This specialized closure preserves that order within one repeated entry.
                let mut locale_failure = None;
                let written = output.repeated(22, |nested| {
                    write_tail(nested)?;
                    match configuration.dump_debug(nested, 6) {
                        Ok(()) => Ok(()),
                        Err(ProtoWriteError::Output(cause)) => Err(cause),
                        Err(ProtoWriteError::LocaleTags(cause)) => {
                            locale_failure = Some(cause);
                            Err(OutputError::Encoding)
                        }
                    }
                });
                if let Some(cause) = locale_failure {
                    return Err(Box::new(ProtoWriteError::LocaleTags(cause)));
                }
                written?;
                continue;
            }
        }
        output.repeated(22, write_tail)?;
    }
    output.bytes().map_err(|cause| Box::new(cause) as Box<dyn std::error::Error + Send + Sync>)
}

#[cfg(native_services_image)]
use native_framework::{native_configuration, native_proto_input, native_proto_output};
