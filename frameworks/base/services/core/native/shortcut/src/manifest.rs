// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ShortcutParser on the same Resources/XmlBlock cursor and Intent owner.
//! Package metadata is produced by the original PMS read adapter, never rediscovered here.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{original, ShortcutBoot};
use native_framework::{native_binder_process::BinderCallingIdentity, native_handler_runtime::CallbackFailure,
    native_log_output, native_system_resources_client::{Resources, XmlResourceParser}, native_throwable_sdk};
use crate::native_shortcut_state::*;

mod r { include!(concat!(env!("OUT_DIR"), "/native_shortcut_styleable.rs")); }
fn native(message: &str) -> ShortcutError { ShortcutError::Dependency(format!("NativeBoundary: {message}")) }
fn resources(boot: &ShortcutBoot) -> Result<Resources, ShortcutError> {
    boot.context.context_resources().map_err(|error| original(error.into_callback_failure()))?
        .ok_or_else(|| original(native_throwable_sdk::null_pointer_failure()))
}
fn scalar(value: Vec<u16>) -> Result<String, ShortcutError> {
    String::from_utf16(&value).map_err(|_| native("Shortcut String owner field still needs arbitrary UTF16"))
}
fn log(priority: i32, text: &str) -> Result<(), ShortcutError> {
    let tag = "ShortcutService".to_utf16_vec();
    let text = text.to_utf16_vec();
    let result = if priority == 5 {
        native_log_output::warning_nullable(native_log_output::MAIN, Some(&tag), Some(&text))
    } else {
        native_log_output::error_nullable(native_log_output::MAIN, Some(&tag), Some(&text))
    };
    result.map(|_| ()).map_err(original)
}
fn runtime(error: &CallbackFailure) -> bool {
    native_throwable_sdk::borrowed_readout(error).map_or(false, |view|
        view.operations.runtime_exception && !view.operations.java_error)
}

impl ShortcutBoot {
    /// Original queryActivities' Context-cached ApplicationPackageManager and its
    /// same retained mPM. Do not substitute the PackageManagerInternal LocalService.
    pub(super) fn shortcut_activities(&self, package: &str, class: Option<&str>, main: bool, user: u32)
        -> Result<Vec<native_framework::native_package_client::ShortcutActivity>, ShortcutError> {
        let mut activities = {
            let _identity = BinderCallingIdentity::clear();
            let manager = self.context.package_manager().map_err(|error| original(
                native_framework::native_binder_failure_sdk::status_to_callback_failure(error)))?
                .ok_or_else(|| original(native_throwable_sdk::null_pointer_failure()))?;
            manager.shortcut_package_client().shortcut_activities_original(package, class, main, 0x000c_2200, user as i32)
                .map_err(|status| {
                    let status = if native_framework::native_binder_death::is_remote_aidl_exception_status(&status) {
                        native_framework::native_binder_death::remote_exception::rethrow_from_system_server(status)
                    } else { status };
                    original(native_framework::native_binder_failure_sdk::status_to_callback_failure(status))
                })?
        };
        // Original three removeIf passes: installed, non-system enabled, then exported. Do not
        // fuse them, because getComponentEnabledSetting is an independently observed query.
        activities.retain(|info| info.applicationEnabled && info.applicationFlags & 0x0080_0000 != 0);
        let mut index = 0;
        while index < activities.len() {
            let info = &activities[index];
            let enabled = if info.applicationFlags & 0x81 != 0 { true } else {
                let _identity = BinderCallingIdentity::clear();
                match self.package_binder()?.component_enabled_setting(&info.packageName, &info.className, user as i32) {
                    Ok(setting) => setting == 1 || setting == 0 && info.enabled,
                    Err(status) if native_framework::native_binder_death::is_remote_aidl_exception_status(&status) => {
                        self.report_wtf("RemoteException", native_framework::native_binder_failure_sdk::status_to_callback_failure(status))?; false
                    },
                    Err(status) => return Err(original(native_framework::native_binder_failure_sdk::status_to_callback_failure(status))),
                }
            };
            if enabled { index += 1; } else { activities.remove(index); }
        }
        activities.retain(|info| info.exported);
        Ok(activities)
    }

    pub(super) fn manifest_shortcuts(&self, package: &str, user: u32, maximum: u32,
        clear_share_targets: &mut dyn FnMut()) -> Result<Option<Vec<ShortcutInfo>>, ShortcutError> {
        let activities = self.shortcut_activities(package, None, true, user)?;
        if activities.is_empty() { return Ok(None); }
        clear_share_targets();
        let mut output = None;
        let result = (|| {
            for activity in activities {
                let metadata = {
                    let _identity = BinderCallingIdentity::clear();
                    match self.package_binder()?.shortcut_activity_metadata_original(&activity.packageName, &activity.className, user as i32) {
                        Ok(value) => value,
                        Err(status) if native_framework::native_binder_death::is_remote_aidl_exception_status(&status) => {
                            self.report_wtf("RemoteException", native_framework::native_binder_failure_sdk::status_to_callback_failure(status))?; None
                        },
                        Err(status) => return Err(original(native_framework::native_binder_failure_sdk::status_to_callback_failure(status))),
                    }
                };
                let Some(metadata) = metadata else { continue; };
                if !metadata.applicationEnabled || metadata.applicationFlags & 0x0080_0000 == 0 {
                    continue;
                }
                let manager = self.context.package_manager().map_err(|error| original(
                    native_framework::native_binder_failure_sdk::status_to_callback_failure(error)))?;
                use native_framework::native_bundle_object_client::{ProjectedMetadataIntError, ProjectedMetadataScalar, Text};
                let value = match metadata.metadata.iter().find(|entry| entry.name == "android.app.shortcuts") {
                    None => ProjectedMetadataScalar { present: false, kind: 0, bits: 0,
                        text: Text { data: std::ptr::null(), length: 0 } },
                    Some(entry) => ProjectedMetadataScalar { present: true, kind: entry.kind, bits: entry.bits,
                        text: Text { data: entry.text.as_ptr(), length: entry.text.len() } },
                };
                let id = native_framework::native_bundle_object_client::projected_metadata_get_int(
                    "android.app.shortcuts", value).map_err(|cause| match cause {
                        ProjectedMetadataIntError::Log(cause) => original(cause),
                        ProjectedMetadataIntError::InvalidCarrier(_) => native("invalid original ActivityInfo metadata carrier"),
                    })? as u32;
                if id == 0 { continue; }
                let manager = manager.ok_or_else(|| original(native_throwable_sdk::null_pointer_failure()))?;
                let fields = metadata.applicationResources.as_ref()
                    .ok_or_else(|| native("PMS did not supply the same ActivityInfo ApplicationInfo resource fields"))?;
                let Some(mut parser) = manager.xml_for_resolved_application(package, id, fields)
                    .map_err(|cause| original(cause.into_callback_failure()))? else { continue; };
                let activity = ComponentName { package_name: package.into(), class_name: metadata.className };
                let parsed = self.parse_manifest_file(&mut parser, package, user, activity, maximum, &mut output);
                parser.close(); // Original finally, including Error/native protocol failure.
                parsed?;
            }
            Ok(())
        })();
        match result {
            Ok(()) => Ok(output),
            Err(ShortcutError::Original(cause)) if runtime(&cause) => {
                self.report_wtf(&format!("Exception caught while parsing shortcut XML for package={package}"), cause)?;
                Ok(None)
            },
            Err(cause) => Err(cause),
        }
    }

    fn parse_manifest_file(&self, parser: &mut XmlResourceParser, package: &str, user: u32,
        activity: ComponentName, maximum: u32, output: &mut Option<Vec<ShortcutInfo>>) -> Result<(), ShortcutError> {
        let mut rank = 0;
        let mut count = 0;
        let mut current: Option<ShortcutInfo> = None;
        let mut categories: Option<ShortcutCategories> = None;
        let mut intents = Vec::<ShortcutIntent>::new();
        loop {
            let event = parser.next_event_classified().map_err(|cause| original(cause.into_callback_failure()))?;
            let depth = parser.depth();
            if event.event_type == 1 || event.event_type == 3 && depth <= 0 { break; }
            let tag = event.name.as_deref().unwrap_or("");
            if event.event_type == 3 && depth == 2 && tag == "shortcut" {
                let Some(mut shortcut) = current.take() else { continue; };
                if shortcut.is_enabled() {
                    if intents.is_empty() {
                        log(6, &format!("Shortcut {} has no intent. Skipping it.", shortcut.id()))?;
                        continue;
                    }
                } else {
                    intents.clear(); intents.push(ShortcutIntent::view());
                }
                if count >= maximum {
                    log(6, &format!("More than {maximum} shortcuts found for ComponentInfo{{{}/{}}}. Skipping the rest.",
                        activity.package_name, activity.class_name))?;
                    return Ok(());
                }
                intents[0].add_flags(0x1000_c000);
                // Original setIntents is a copying constructor, not a URI reparse. The parser
                // hands over canonical original objects; its no-extra selected values are the
                // only supported producer here. Positive PersistableBundle remains unpaired.
                let copied=intents.iter().map(|intent|{
                    let copied=intent.copy_original().map_err(original)?;
                    if copied.has_extras(){return Err(native("ShortcutInfo.setIntents PersistableBundle positive branch"));}
                    Ok(copied)
                }).collect::<Result<Vec<_>,_>>()?;
                shortcut.replace_intents(copied);
                intents.clear();
                if let Some(value) = categories.take() { shortcut.fields_mut().categories = value; }
                output.get_or_insert_with(Vec::new).push(shortcut);
                count += 1; rank += 1;
                continue;
            }
            if event.event_type != 2 { continue; }
            if depth == 1 && tag == "shortcuts" { continue; }
            if depth == 2 && tag == "shortcut" {
                let parsed = self.shortcut_attributes(parser, package, user, &activity, rank)?;
                let Some(parsed) = parsed else { continue; };
                if output.as_ref().map_or(false, |items| items.iter().rev().any(|item| item.id() == parsed.id())) {
                    log(6, "Duplicate shortcut ID detected. Skipping it.")?; continue;
                }
                current = Some(parsed); categories = None; continue;
            }
            if depth == 3 && tag == "intent" {
                if !current.as_ref().map_or(false, ShortcutInfo::is_enabled) {
                    log(6, "Ignoring excessive intent tag.")?; continue;
                }
                let value = native_framework::native_intent_sdk_owner::parse_intent_xml(&resources(self)?, parser)
                    .map_err(original)?;
                if value.value.action.as_ref().map_or(true, |action| action.is_empty()) {
                    log(6, &format!("Shortcut intent action must be provided. activity=ComponentInfo{{{}/{}}}",
                        activity.package_name, activity.class_name))?;
                    current = None; continue;
                }
                let reference = native_framework::native_intent_sdk_owner::reference(value);
                intents.push(unsafe { ShortcutIntent::from_owned_reference(reference) });
                continue;
            }
            if depth == 3 && tag == "categories" {
                if current.is_none() { continue; }
                let resource = resources(self)?;
                let mut array = resource.obtain_attributes(parser, &r::SHORTCUTCATEGORIES).map_err(original)?;
                let category = (|| {
                    if array.get_type_classified(r::SHORTCUTCATEGORIES_NAME)? == 3 {
                        array.get_non_resource_string_units(r::SHORTCUTCATEGORIES_NAME)
                    } else {
                        log(5, "android:name for shortcut category must be string literal.")
                            .map_err(ShortcutError::into_callback_failure)?;
                        Ok(None)
                    }
                })();
                let recycled = array.recycle_classified();
                recycled.map_err(original)?;
                match category.map_err(original)?.filter(|value| !value.is_empty()) {
                    Some(value) => { categories.get_or_insert_with(ShortcutCategories::new).add(value); },
                    None => log(6, &format!("Empty category found. activity=ComponentInfo{{{}/{}}}",
                        activity.package_name, activity.class_name))?,
                }
                continue;
            }
            if depth == 2 && tag == "share-target" {
                return Err(native("ShortcutParser share-target positive branch is not selected/paired"));
            }
            log(5, &format!("Invalid tag '{tag}' found at depth {depth}"))?;
        }
        Ok(())
    }

    fn shortcut_attributes(&self, parser: &mut XmlResourceParser, package: &str, user: u32,
        activity: &ComponentName, rank: u32) -> Result<Option<ShortcutInfo>, ShortcutError> {
        let resource = resources(self)?;
        let mut array = resource.obtain_attributes(parser, &r::SHORTCUT).map_err(original)?;
        let result = (|| {
            let activity_text = format!("ComponentInfo{{{}/{}}}", activity.package_name, activity.class_name);
            if array.get_type_classified(r::SHORTCUT_SHORTCUTID).map_err(original)? != 3 {
                log(5, &format!("android:shortcutId must be string literal. activity={activity_text}"))?;
                return Ok(None);
            }
            let id = array.get_non_resource_string_units(r::SHORTCUT_SHORTCUTID).map_err(original)?;
            let enabled = array.get_boolean_classified(r::SHORTCUT_ENABLED, true).map_err(original)?;
            let icon = array.get_resource_id_classified(r::SHORTCUT_ICON, 0).map_err(original)? as u32;
            let title = array.get_resource_id_classified(r::SHORTCUT_SHORTCUTSHORTLABEL, 0).map_err(original)? as u32;
            let text = array.get_resource_id_classified(r::SHORTCUT_SHORTCUTLONGLABEL, 0).map_err(original)? as u32;
            let disabled = array.get_resource_id_classified(r::SHORTCUT_SHORTCUTDISABLEDMESSAGE, 0).map_err(original)? as u32;
            let splash = array.get_resource_id_classified(r::SHORTCUT_SPLASHSCREENTHEME, 0).map_err(original)? as u32;
            let splash_name = if splash == 0 { None } else {
                Some(resources(self)?.resource_name(splash).map_err(|cause| original(cause.into_callback_failure()))?)
            };
            let Some(id) = id.filter(|value| !value.is_empty()) else {
                log(5, &format!("android:shortcutId must be provided. activity={activity_text}"))?;
                return Ok(None);
            };
            if title == 0 {
                log(5, &format!("android:shortcutShortLabel must be provided. activity={activity_text}"))?;
                return Ok(None);
            }
            Ok(Some(ShortcutInfo::new(ShortcutFields { user_id: user, id: scalar(id)?, package_name: package.into(),
                activity: Some(activity.clone()), short_label: None, long_label: None, disabled_message: None,
                short_label_resource_id: title, long_label_resource_id: text, disabled_message_resource_id: disabled,
                short_label_resource_name: None, long_label_resource_name: None, disabled_message_resource_name: None,
                categories: ShortcutCategories::new(), intents: Vec::new(), rank, extras: Bundle::new(),
                last_changed_timestamp: self.wall_time_millis(),
                flags: (if enabled { FLAG_MANIFEST } else { FLAG_DISABLED }) | FLAG_IMMUTABLE
                    | if icon != 0 { FLAG_HAS_ICON_RES } else { 0 },
                icon: None, icon_resource_id: icon, bitmap_path: None, icon_resource_name: None, icon_uri: None,
                locus_id: None, starting_theme_resource_name: splash_name, persons: Vec::new(), capability_bindings: Vec::new(),
                disabled_reason: if enabled { DISABLED_REASON_NOT_DISABLED } else { DISABLED_REASON_BY_APP },
                excluded_surfaces: 0, implicit_rank: 0, rank_changed: false })))
        })();
        let recycled = array.recycle_classified();
        recycled.map_err(original)?;
        result
    }
}
