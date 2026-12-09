// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DatabaseHelper.loadBookmarks, using the retained Resources cursor and original Intent owner.
use super::{database_error, ids, NativeSettingsStateBootstrap, SettingsBootstrapError};
use native_component_name_sdk::ComponentName;
use native_intent_sdk::Intent;
use native_system_resources_client::XmlResourceError;
use rusqlite::{params, Connection};
use std::path::Path;

fn input(detail: String) -> SettingsBootstrapError { SettingsBootstrapError::DefaultInput { detail } }

fn xml_failure(error: XmlResourceError) -> Result<(), SettingsBootstrapError> {
    match error {
        XmlResourceError::Parser(detail) => {
            log::warn!(target: "DatabaseHelper", "Got execption parsing bookmarks. {detail}");
            Ok(())
        }
        XmlResourceError::Resource(detail) => Err(input(detail)),
    }
}

impl NativeSettingsStateBootstrap {
    /// Original bookmark creation. The package callbacks are lazy: category-only documents do
    /// not resolve activities. `activity_title` combines getActivityInfo(cn,0)/loadLabel and returns
    /// None only for NameNotFoundException; other failures propagate. Canonical fallback is
    /// DatabaseHelper policy and stays here. These effects must use this provider's PackageManager.
    /// The caller owns SQLiteOpenHelper's transaction; this does not publish a ready provider.
    pub fn load_bookmarks(&self, database: &Connection, path: &Path,
        mut activity_title: impl FnMut(&ComponentName) -> Result<Option<String>, String>,
        mut current_package_name: impl FnMut(&str) -> Result<String, String>)
        -> Result<(), SettingsBootstrapError> {
        let mut parser = self.resources.xml(ids::BOOKMARKS).map_err(input)?;
        let depth = match native_xml_utils_resource_cursor::begin_document(&mut parser, "bookmarks") {
            Ok(event) => event.depth,
            Err(error) => return xml_failure(error),
        };
        loop {
            let event = match parser.next_event() {
                Ok(event) => event,
                Err(error) => return xml_failure(error),
            };
            if event.event_type == 1 || (event.event_type == 3 && event.depth <= depth) { break; }
            if event.event_type != 2 { continue; }
            if event.name.as_deref() != Some("bookmark") { break; }

            let package = parser.attribute_value(None, "package").map_err(input)?;
            let class = parser.attribute_value(None, "class").map_err(input)?;
            let shortcut = parser.attribute_value(None, "shortcut").map_err(input)?;
            let category = parser.attribute_value(None, "category").map_err(input)?;
            // AOSP charAt(0) precedes isEmpty: null/empty shortcut is a runtime failure, not skip.
            let shortcut = shortcut.ok_or_else(|| input(
                "NullPointerException: bookmark shortcut is null".to_owned()))?;
            let shortcut_value = shortcut.encode_utf16().next().ok_or_else(|| input(
                "StringIndexOutOfBoundsException: bookmark shortcut index 0, length 0".to_owned()))?;

            let (intent, title) = if let (Some(package), Some(class)) = (&package, &class) {
                let package_units: Vec<u16> = package.encode_utf16().collect();
                let class_units: Vec<u16> = class.encode_utf16().collect();
                let mut component = ComponentName::new(Some(&package_units), Some(&class_units))
                    .map_err(SettingsBootstrapError::Original)?;
                let title = match activity_title(&component).map_err(input)? {
                    Some(title) => title,
                    None => {
                        let current_package: Vec<u16> = current_package_name(package)
                            .map_err(input)?.encode_utf16().collect();
                        component = ComponentName::new(Some(&current_package), Some(&class_units))
                            .map_err(SettingsBootstrapError::Original)?;
                        match activity_title(&component).map_err(input)? {
                            Some(title) => title,
                            None => {
                                log::warn!(target: "DatabaseHelper", "Unable to add bookmark: {package}/{class}");
                                continue;
                            }
                        }
                    }
                };
                let action: Vec<u16> = "android.intent.action.MAIN".encode_utf16().collect();
                let launcher: Vec<u16> = "android.intent.category.LAUNCHER".encode_utf16().collect();
                let intent = Intent::new_action_data(Some(&action), None)
                    .map_err(SettingsBootstrapError::Original)?;
                intent.add_category(Some(&launcher)).map_err(SettingsBootstrapError::Original)?;
                intent.set_component(Some(&component)).map_err(SettingsBootstrapError::Original)?;
                (intent, title)
            } else if let Some(category) = category {
                let action: Vec<u16> = "android.intent.action.MAIN".encode_utf16().collect();
                let category: Vec<u16> = category.encode_utf16().collect();
                (Intent::make_main_selector_activity(Some(&action), Some(&category))
                    .map_err(SettingsBootstrapError::Original)?, String::new())
            } else {
                log::warn!(target: "DatabaseHelper", "Unable to add bookmark for shortcut {shortcut}: missing package/class or category attributes");
                continue;
            };

            intent.set_flags(0x1000_0000).map_err(SettingsBootstrapError::Original)?;
            let uri = intent.to_uri(0).map_err(SettingsBootstrapError::Original)?;
            // These constructors' URI fields are percent-encoded by the shared
            // Intent owner; SQLite receives its exact String, never lossy text.
            let intent = String::from_utf16(&uri)
                .map_err(|error| input(error.to_string()))?;

            database.execute("DELETE FROM bookmarks WHERE shortcut = ?", [shortcut_value.to_string()])
                .map_err(|error| database_error(path, error))?;
            // SQLiteDatabase.insert catches SQLException and returns -1; delete does not.
            match database.execute("INSERT INTO bookmarks(intent,title,shortcut) VALUES(?,?,?)",
                params![intent, title, i32::from(shortcut_value)]) {
                Ok(_) => {},
                Err(rusqlite::Error::SqliteFailure(error, message)) => {
                    log::error!(target: "SQLiteDatabase", "Error inserting bookmarks: {error}: {message:?}");
                }
                Err(error) => return Err(database_error(path, error)),
            }
        }
        Ok(())
    }
}
