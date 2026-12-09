// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Samples shared with ParserConfigValidTest and ParserConfigInvalidTest.

use super::*;
use native_framework::native_handler_runtime::CallbackFailure;
use std::error::Error;
use xml::reader::{EventReader, XmlEvent};

const FIXTURE_PACKAGE: &str = "com.android.safetycenter.config.tests";

struct FixtureResources(Vec<(String, String)>);

impl FixtureResources {
    fn new() -> Self {
        let input = include_bytes!("../../../../SafetyCenter/Config/tests/res/values/strings.xml");
        let mut values = Vec::new();
        let mut entry = None;
        for event in EventReader::new(input.as_slice()) {
            match event.unwrap() {
                XmlEvent::StartElement { name, attributes, .. } if name.local_name == "string" => {
                    let name = attributes.into_iter().find(|attribute| attribute.name.local_name == "name").unwrap().value;
                    entry = Some((name, String::new()));
                }
                XmlEvent::Characters(value) => {
                    if let Some((_, string)) = entry.as_mut() { string.push_str(&value); }
                }
                XmlEvent::EndElement { name } if name.local_name == "string" => values.push(entry.take().unwrap()),
                _ => {},
            }
        }
        Self(values)
    }
}

impl StringResources for FixtureResources {
    fn string_identifier(&self, package: &str, entry: &str) -> Result<u32, CallbackFailure> {
        Ok(if package == FIXTURE_PACKAGE { self.0.iter().position(|(name, _)| name == entry)
            .map_or(0, |index| index as u32 + 1) } else { 0 })
    }

    fn string(&self, id: u32) -> Result<String, CallbackFailure> { Ok(self.0[id as usize - 1].1.clone()) }
}

#[test]
fn valid_config_matches_expected() {
    let resources = FixtureResources::new();
    let input = include_bytes!("../../../../SafetyCenter/Config/tests/res/raw-v34/config_valid.xml");
    let config = parse(input.as_slice(), &resources).unwrap();
    assert_eq!(config.groups.len(), 10);
    let group = &config.groups[0];
    assert_eq!(group.id, "dynamic");
    assert_eq!(group.kind, GroupKind::Stateful);
    assert_eq!(group.stateless_icon, StatelessIcon::Privacy);
    let literal = &group.sources[1];
    let reference = &group.sources[2];
    assert_eq!(literal.id, "dynamic_all_optional");
    assert_eq!(reference.id, "dynamic_all_references");
    assert_eq!(reference.kind, SourceKind::Dynamic);
    assert_eq!(reference.package_name.as_deref(), Some("package"));
    assert_eq!(reference.title_for_work, resources.string_identifier(FIXTURE_PACKAGE, "reference").unwrap());
    assert_eq!(reference.profile, Profile::All);
    assert_eq!(reference.initial_display, InitialDisplay::Disabled);
    assert_eq!(reference.max_severity, literal.max_severity);
    assert_eq!(reference.max_severity, 300);
    assert!(!reference.logging_allowed);
    assert!(reference.refresh_on_page_open);
    assert!(reference.notifications_allowed);
    assert_eq!(reference.deduplication_group.as_deref(), Some("group"));
    assert!(reference.certificate_hashes.iter().map(String::as_str).eq(["feed1", "feed2"]));
    assert_eq!(config.groups[2].kind, GroupKind::Hidden);
}

#[test]
fn invalid_parser_samples_keep_builder_causes() {
    let resources = FixtureResources::new();
    let missing = include_bytes!("../../../../SafetyCenter/Config/tests/res/raw/config_dynamic_safety_source_all_disabled_no_work.xml");
    let duplicate = include_bytes!("../../../../SafetyCenter/Config/tests/res/raw/config_safety_sources_group_duplicate_id.xml");
    for (xml, message, cause) in [
        (missing.as_slice(), "Element dynamic-safety-source invalid", "Required attribute titleForWork missing"),
        (duplicate.as_slice(), "Element safety-sources-config invalid", "Duplicate id id among safety sources groups"),
    ] {
        let error = parse(xml, &resources).unwrap_err();
        assert_eq!(error.to_string(), message);
        assert_eq!(error.source().unwrap().to_string(), cause);
    }
}

#[test]
fn package_manager_resolves_safety_center_resources_apk() {
    let package_manager = native_framework::native_package_client::NativePackageClient::connect().unwrap().unwrap();
    let rows = package_manager.system_resource_activities(RESOURCES_ACTION, 0).unwrap();
    let selected = rows.iter().find(|row| row.sourceDir.starts_with("/apex/com.android.permission"))
        .expect("installed Permission APEX SafetyCenterResources activity");
    assert_eq!(selected.packageName, "com.android.safetycenter.resources");
}
