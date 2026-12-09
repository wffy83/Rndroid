// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Task and ActivityRecord task-file XML with the original Framework value owners.
#[cfg(native_services_image)]
use native_framework::native_integer;
#[cfg(not(native_services_image))]
use native_integer_client as native_integer;
#[cfg(native_services_image)]
use native_framework::native_long_sdk_owner as native_long_sdk;

use super::{ActivityRecord, PersistedTaskSnapshotData, Task, TaskDescription, task_boundary};
use native_framework::native_graphics_point_client::Point;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_intent::{ComponentName, Intent, ParcelledIntent};
use native_framework::native_persistable_bundle::PersistableBundle;
use native_framework::native_rect::Rect;
use native_framework::native_xml::{self, Element, Event, ResolvedReader, serializer::ResolvedSerializer};
use std::{error::Error, sync::{Arc, Mutex, PoisonError}};

type XmlResult<T> = Result<T, Box<dyn Error + Send + Sync>>;

impl Task {
    /// Serialize under the WM global monitor, in memory. TaskPersister releases
    /// that monitor before handing these bytes to AtomicFile.
    pub(super) fn serialize_persisted_xml(&self) -> XmlResult<Vec<u8>> {
        let mut bytes = Vec::new();
        {
            let mut xml = ResolvedSerializer::new(&mut bytes)?;
            xml.start_document_with_indent(false)?;
            xml.start_tag("task")?;
            self.save_to_xml(&mut xml)?;
            xml.end_tag("task")?;
            xml.end_document()?;
        }
        Ok(bytes)
    }

    fn save_to_xml(&self, xml: &mut ResolvedSerializer<'_>) -> XmlResult<()> {
        let (last_description, description) = {
            let fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            let fields = fields.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            xml.attribute_int("task_id", fields.id)?;
            if let Some(component) = &fields.real_activity {
                xml.attribute("real_activity", &component.flatten_to_short_string())?;
            }
            xml.attribute_boolean("real_activity_suspended", fields.real_activity_suspended)?;
            if let Some(component) = &fields.orig_activity {
                xml.attribute("orig_activity", &component.flatten_to_short_string())?;
            }
            if let Some(affinity) = &fields.affinity {
                xml.attribute("affinity", affinity)?;
            }
            if fields.affinity != fields.root_affinity {
                xml.attribute("root_affinity", fields.root_affinity.as_deref().unwrap_or("@"))?;
            }
            if let Some(affinity) = &fields.window_layout_affinity {
                xml.attribute("window_layout_affinity", affinity)?;
            }
            xml.attribute_boolean("root_has_reset", fields.root_was_reset)?;
            xml.attribute_boolean("auto_remove_recents", fields.auto_remove_recents)?;
            xml.attribute_boolean("asked_compat_mode", fields.asked_compat_mode)?;
            xml.attribute_int("user_id", fields.user_id)?;
            xml.attribute_boolean("user_setup_complete", fields.user_setup_complete)?;
            xml.attribute_int("effective_uid", fields.effective_uid)?;
            xml.attribute_long("last_time_moved", fields.last_time_moved)?;
            xml.attribute_boolean("never_relinquish_identity", fields.never_relinquish_identity)?;
            (fields.last_description.clone(), Arc::clone(&fields.task_description))
        };
        if let Some(last_description) = last_description {
            xml.attribute_utf16("last_description", &last_description.text().to_utf16()?)?;
        }
        description.save_to_xml(xml)?;

        let (base, affinity, snapshot, min_width, min_height) = {
            let fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            let fields = fields.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            xml.attribute_int("task_affiliation", fields.task_affiliation)?;
            xml.attribute_int("prev_affiliation", fields.prev_affiliate_task_id)?;
            xml.attribute_int("next_affiliation", fields.next_affiliate_task_id)?;
            xml.attribute_int("calling_uid", fields.calling_uid)?;
            xml.attribute("calling_package", fields.calling_package.as_deref().unwrap_or(""))?;
            xml.attribute("calling_feature_id", fields.calling_feature.as_deref().unwrap_or(""))?;
            xml.attribute_int("resize_mode", fields.resize_mode)?;
            xml.attribute_boolean("supports_picture_in_picture", fields.supports_picture_in_picture)?;
            (fields.base_intent.clone(), fields.affinity_intent.clone(), Arc::clone(&fields.snapshot_data),
                fields.min_width, fields.min_height)
        };
        let bounds = *self.last_non_fullscreen_bounds.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(bounds) = bounds {
            xml.attribute("non_fullscreen_bounds", &rect_string(bounds))?;
        }
        xml.attribute_int("min_width", min_width)?;
        xml.attribute_int("min_height", min_height)?;
        xml.attribute_int("persist_task_version", 1)?;
        if let Some(size) = &snapshot.task_size {
            let size = *size.lock().unwrap_or_else(PoisonError::into_inner);
            xml.attribute("last_snapshot_task_size", &format!("{}x{}", size.x, size.y))?;
        }
        if let Some(rect) = &snapshot.content_insets {
            let rect = *rect.lock().unwrap_or_else(PoisonError::into_inner);
            xml.attribute("last_snapshot_content_insets", &rect_string(rect))?;
        }
        if let Some(size) = &snapshot.buffer_size {
            let size = *size.lock().unwrap_or_else(PoisonError::into_inner);
            xml.attribute("last_snapshot_buffer_size", &format!("{}x{}", size.x, size.y))?;
        }

        save_intent(xml, "affinity_intent", affinity)?;
        save_intent(xml, "intent", base)?;
        for activity in self.activities_top_to_bottom().map_err(task_boundary)? {
            // The API-34 document expression ORs RETAIN_IN_RECENTS into the
            // mask, so its comparison to NEW_DOCUMENT alone never terminates
            // this traversal. Both persistability tests do.
            if activity.is_root_only_persistable() || !activity.is_persistable_for_task() {
                break;
            }
            xml.start_tag("activity")?;
            activity.save_to_task_xml(xml)?;
            xml.end_tag("activity")?;
        }
        Ok(())
    }
}

fn rect_string(rect: native_framework::native_rect::Rect) -> String {
    format!("{} {} {} {}", rect.left, rect.top, rect.right, rect.bottom)
}

fn save_intent(xml: &mut ResolvedSerializer<'_>, tag: &str,
    intent: Option<Arc<Mutex<ParcelledIntent>>>) -> XmlResult<()> {
    if let Some(intent) = intent {
        let value = intent.lock().unwrap_or_else(PoisonError::into_inner).value.clone();
        xml.start_tag(tag)?;
        native_framework::native_intent_sdk_owner::save_persisted_xml(&value, xml)?;
        xml.end_tag(tag)?;
    }
    Ok(())
}

/// Task constructor inputs persisted in system_ce. Intents and descriptions move
/// from the reader to the owning Task, as do the original ActivityRecord children.
pub(super) struct PersistedTask {
    pub(super) id: i32,
    pub(super) user_id: i32,
    pub(super) effective_uid: i32,
    pub(super) intent: Option<Intent>,
    pub(super) affinity_intent: Option<Intent>,
    pub(super) affinity: Option<String>,
    pub(super) root_affinity: Option<String>,
    pub(super) window_layout_affinity: Option<String>,
    pub(super) real_activity: Option<ComponentName>,
    pub(super) real_activity_suspended: bool,
    pub(super) orig_activity: Option<ComponentName>,
    pub(super) root_was_reset: bool,
    pub(super) auto_remove_recents: bool,
    pub(super) asked_compat_mode: bool,
    pub(super) user_setup_complete: bool,
    pub(super) last_description: Option<Vec<u16>>,
    pub(super) last_time_moved: i64,
    pub(super) never_relinquish_identity: bool,
    pub(super) description: Arc<TaskDescription>,
    pub(super) snapshot: PersistedTaskSnapshotData,
    pub(super) affiliation: i32,
    pub(super) prev_affiliate: i32,
    pub(super) next_affiliate: i32,
    pub(super) calling_uid: i32,
    pub(super) calling_package: Option<String>,
    pub(super) calling_feature: Option<String>,
    pub(super) resize_mode: i32,
    pub(super) supports_picture_in_picture: bool,
    pub(super) last_non_fullscreen_bounds: Option<Rect>,
    pub(super) min_width: i32,
    pub(super) min_height: i32,
    pub(super) activities: Vec<Arc<ActivityRecord>>,
}

pub(in crate::window_manager) struct PersistedActivity {
    pub(in crate::window_manager) info_user_id: i32,
    pub(in crate::window_manager) launched_from_uid: i32,
    pub(in crate::window_manager) launched_from_package: Option<String>,
    pub(in crate::window_manager) launched_from_feature: Option<String>,
    pub(in crate::window_manager) resolved_type: Option<String>,
    pub(in crate::window_manager) component_specified: bool,
    pub(in crate::window_manager) create_time: i64,
    pub(in crate::window_manager) intent: Intent,
    pub(in crate::window_manager) description: Arc<TaskDescription>,
    pub(in crate::window_manager) state: Option<PersistableBundle>,
}

/// Restore each ActivityRecord at its original parser position. Task publication
/// comes after the entire subtree and the effective-UID lookup have succeeded.
pub(super) fn restore_task(
    reader: &mut ResolvedReader,
    element: Element,
    mut construct_activity: impl FnMut(PersistedActivity) -> Result<Arc<ActivityRecord>, CallbackFailure>,
) -> Result<PersistedTask, CallbackFailure> {
    const RESIZE_MODE_RESIZEABLE_VIA_SDK_VERSION: i32 = 1;
    const RESIZE_MODE_RESIZEABLE: i32 = 2;
    const RESIZE_MODE_RESIZEABLE_AND_PIPABLE_DEPRECATED: i32 = 3;
    const RESIZE_MODE_FORCE_RESIZEABLE: i32 = 4;
    let mut task = PersistedTask {
        id: -1, user_id: 0, effective_uid: -1, intent: None, affinity_intent: None,
        affinity: None, root_affinity: None, window_layout_affinity: None,
        real_activity: None, real_activity_suspended: false, orig_activity: None,
        root_was_reset: false, auto_remove_recents: false, asked_compat_mode: false,
        user_setup_complete: true, last_description: None, last_time_moved: 0,
        never_relinquish_identity: true, description: TaskDescription::new_default(),
        snapshot: PersistedTaskSnapshotData::default(),
        affiliation: -1, prev_affiliate: -1, next_affiliate: -1, calling_uid: -1,
        calling_package: Some(String::new()), calling_feature: None,
        resize_mode: RESIZE_MODE_FORCE_RESIZEABLE, supports_picture_in_picture: false,
        last_non_fullscreen_bounds: None, min_width: -1, min_height: -1,
        activities: Vec::new(),
    };
    let mut has_root_affinity = false;
    let mut legacy_task_type = 0;
    let mut version = 0;
    // Task.java iterates attributes by index in reverse and reads every numeric
    // attribute as a String, including the original ABX writer's typed values.
    for attribute in element.attributes.iter().rev() {
        let units = || attribute.value.as_utf16();
        let string = || units().map(|value| String::from_utf16(&value))
            .transpose().map_err(CallbackFailure::new);
        let integer = || native_integer::parse_int(units().as_deref());
        let boolean = || units().as_deref().is_some_and(is_true);
        match attribute.name.as_str() {
            "task_id" if task.id == -1 => task.id = integer()?,
            "task_id" => {}
            "real_activity" => task.real_activity = string()?.as_deref().and_then(ComponentName::unflatten),
            "real_activity_suspended" => task.real_activity_suspended = boolean(),
            "orig_activity" => task.orig_activity = string()?.as_deref().and_then(ComponentName::unflatten),
            "affinity" => task.affinity = string()?,
            "root_affinity" => {
                task.root_affinity = string()?;
                has_root_affinity = true;
            }
            "window_layout_affinity" => task.window_layout_affinity = string()?,
            "root_has_reset" => task.root_was_reset = boolean(),
            "auto_remove_recents" => task.auto_remove_recents = boolean(),
            "asked_compat_mode" => task.asked_compat_mode = boolean(),
            "user_id" => task.user_id = integer()?,
            "user_setup_complete" => task.user_setup_complete = boolean(),
            "effective_uid" => task.effective_uid = integer()?,
            "task_type" => legacy_task_type = integer()?,
            "last_description" => task.last_description = units(),
            "last_time_moved" => task.last_time_moved = native_long_sdk::parse_long(units().as_deref())?,
            "never_relinquish_identity" => task.never_relinquish_identity = boolean(),
            "task_affiliation" => task.affiliation = integer()?,
            "prev_affiliation" => task.prev_affiliate = integer()?,
            "next_affiliation" => task.next_affiliate = integer()?,
            "calling_uid" => task.calling_uid = integer()?,
            "calling_package" => task.calling_package = string()?,
            "calling_feature_id" => task.calling_feature = string()?,
            "resize_mode" => task.resize_mode = integer()?,
            "supports_picture_in_picture" => task.supports_picture_in_picture = boolean(),
            "non_fullscreen_bounds" => task.last_non_fullscreen_bounds = Rect::unflatten_from_string(string()?.as_deref())?,
            "min_width" => task.min_width = integer()?,
            "min_height" => task.min_height = integer()?,
            "persist_task_version" => version = integer()?,
            "last_snapshot_task_size" => task.snapshot.task_size = Some(Arc::new(Mutex::new(point(units())?))),
            "last_snapshot_content_insets" => {
                task.snapshot.content_insets = Rect::unflatten_from_string(string()?.as_deref())?
                    .map(|insets| Arc::new(Mutex::new(insets)));
            }
            "last_snapshot_buffer_size" => task.snapshot.buffer_size = Some(Arc::new(Mutex::new(point(units())?))),
            name if name.starts_with("task_description_") => {}
            name => {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                    "Task", &format!("Task: Unknown attribute={name}"));
            }
        }
    }
    task.description.restore_from_xml(&element)?;
    while let Some(child) = next_child(reader, element.depth)? {
        match child.name.as_str() {
            "intent" => task.intent = Some(native_framework::native_intent_sdk_owner::restore_persisted_xml(reader, child)?),
            "affinity_intent" => task.affinity_intent = Some(
                native_framework::native_intent_sdk_owner::restore_persisted_xml(reader, child)?),
            "activity" => task.activities.push(construct_activity(restore_activity(reader, child)?)?),
            name => {
                native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM,
                    "Task", &format!("restoreTask: Unexpected name={name}"));
                skip_element(reader, child.depth)?;
            }
        }
    }
    if !has_root_affinity {
        task.root_affinity = task.affinity.clone();
    } else if task.root_affinity.as_deref() == Some("@") {
        task.root_affinity = None;
    }
    if version < 1 {
        if legacy_task_type == 1 && task.resize_mode == RESIZE_MODE_RESIZEABLE {
            task.resize_mode = RESIZE_MODE_RESIZEABLE_VIA_SDK_VERSION;
        }
    } else if task.resize_mode == RESIZE_MODE_RESIZEABLE_AND_PIPABLE_DEPRECATED {
        task.resize_mode = RESIZE_MODE_RESIZEABLE;
        task.supports_picture_in_picture = true;
    }
    Ok(task)
}

fn restore_activity(reader: &mut ResolvedReader, element: Element)
    -> Result<PersistedActivity, CallbackFailure> {
    let description = TaskDescription::new_default();
    description.restore_from_xml(&element)?;
    let mut intent = None;
    let mut state = None;
    while let Some(child) = next_child(reader, element.depth)? {
        match child.name.as_str() {
            "intent" => intent = Some(native_framework::native_intent_sdk_owner::restore_persisted_xml(reader, child)?),
            "persistable_bundle" => state = Some(PersistableBundle::restore_from_xml(
                reader, &child).map_err(CallbackFailure::from_boxed)?),
            name => {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                    "ActivityRecord", &format!("restoreActivity: unexpected name={name}"));
                skip_element(reader, child.depth)?;
            }
        }
    }
    Ok(PersistedActivity {
        info_user_id: element.strict_integer_exception("user_id").unwrap_or(0),
        launched_from_uid: element.strict_integer_exception("launched_from_uid").unwrap_or(0),
        launched_from_package: element.string("launched_from_package"),
        launched_from_feature: element.string("launched_from_feature"),
        resolved_type: element.string("resolved_type"),
        component_specified: element.boolean("component_specified", false),
        create_time: element.strict_long_exception("id").unwrap_or(-1),
        intent: intent.ok_or_else(|| xml_failure(native_xml::xml_parser_exception(
            "restoreActivity error intent=null")))?,
        description,
        state,
    })
}

fn next_child(reader: &mut ResolvedReader, outer_depth: usize) -> Result<Option<Element>, CallbackFailure> {
    loop {
        match reader.next_event().map_err(xml_failure)? {
            Event::Start(child) => return Ok(Some(child)),
            Event::End { depth, .. } if depth >= outer_depth => return Ok(None),
            Event::EndDocument => return Ok(None),
            _ => {}
        }
    }
}

fn skip_element(reader: &mut ResolvedReader, depth: usize) -> Result<(), CallbackFailure> {
    loop {
        match reader.next_event().map_err(xml_failure)? {
            Event::End { depth: end, .. } if end <= depth => return Ok(()),
            Event::EndDocument => return Ok(()),
            _ => {}
        }
    }
}

fn is_true(units: &[u16]) -> bool {
    units.len() == 4 && units.iter().zip(b"true").all(|(&unit, &byte)| {
        unit == u16::from(byte) || unit == u16::from(byte.to_ascii_uppercase())
    })
}

fn point(units: Option<Vec<u16>>) -> Result<Point, CallbackFailure> {
    let units = units.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let separator = units.iter().position(|&unit| unit == u16::from(b'x'))
        .ok_or_else(|| native_throwable_sdk::string_index_out_of_bounds_message(
            Some(&format!("begin 0, end -1, length {}", units.len()).encode_utf16().collect::<Vec<_>>())))?;
    Ok(Point {
        x: native_integer::parse_int(Some(&units[..separator]))?,
        y: native_integer::parse_int(Some(&units[separator + 1..]))?,
    })
}

pub(super) fn xml_failure(error: std::io::Error) -> CallbackFailure {
    match native_xml::into_uncaught(error) {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(error) => CallbackFailure::new(error),
    }
}
