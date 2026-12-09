// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityManager.java
// Copyright (C) 2007 The Android Open Source Project

//! ActivityManager.TaskDescription attributes shared by Task and ActivityRecord XML.
use crate::native_activity_manager_task_values::TaskDescription;
use native_handler_runtime::CallbackFailure;
use crate::native_xml::{Element, serializer::ResolvedSerializer};
use std::error::Error;

const LABEL: &str = "task_description_label";
const PRIMARY: &str = "task_description_color";
const BACKGROUND: &str = "task_description_color_background";
const FLOATING: &str = "task_description_color_background_floating";
const ICON_FILENAME: &str = "task_description_icon_filename";
const ICON_RESOURCE: &str = "task_description_icon_resource";
const ICON_PACKAGE: &str = "task_description_icon_package";

impl TaskDescription {
    /// Persist the original label, nonzero colors, filename and resource Icon.
    pub fn save_to_xml(&self, xml: &mut ResolvedSerializer<'_>)
        -> Result<(), Box<dyn Error + Send + Sync>> {
        if let Some(label) = self.label() {
            xml.attribute_utf16(LABEL, &label)?;
        }
        for (name, color) in [
            (PRIMARY, self.primary_color()),
            (BACKGROUND, self.background_color()),
            (FLOATING, self.background_color_floating()),
        ] {
            if color != 0 { xml.attribute_int_hex(name, color)?; }
        }
        if let Some(filename) = self.icon_filename() {
            xml.attribute_utf16(ICON_FILENAME, &filename)?;
        }
        // XML only includes resource Icon attributes. It never loads the Bitmap behind
        // a filename or serializes the original non-resource Icon into this format.
        if let Some(icon) = self.raw_icon() {
            let icon = icon.downcast::<crate::native_icon_owner::Icon>().map_err(|_|
                native_throwable_sdk::class_cast_message(None))?;
            if icon.kind() == 2 {
                xml.attribute_int(ICON_RESOURCE, icon.resource_id()?)?;
                xml.attribute_optional_utf16(ICON_PACKAGE, icon.resource_package()?)?;
            }
        }
        Ok(())
    }

    /// Restore these attributes on the actual description, in original setter order.
    pub fn restore_from_xml(&self, element: &Element) -> Result<(), CallbackFailure> {
        if let Some(label) = element.utf16(LABEL) {
            self.set_label(Some(label));
        }
        let primary = element.integer_hex(PRIMARY, 0);
        if primary != 0 { self.set_primary_color(primary)?; }
        let background = element.integer_hex(BACKGROUND, 0);
        if background != 0 { self.set_background_color(background)?; }
        let floating = element.integer_hex(FLOATING, 0);
        if floating != 0 { self.set_background_color_floating(floating)?; }
        if let Some(filename) = element.utf16(ICON_FILENAME) {
            self.set_icon_filename(Some(filename));
        }
        let id = element.integer(ICON_RESOURCE, 0);
        if id != 0 {
            if let Some(package) = element.utf16(ICON_PACKAGE) {
                self.set_raw_icon(Some(crate::native_icon_owner::Icon::create_with_resource(
                    Some(&package), id)?));
            }
        }
        Ok(())
    }
}
