// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AccessibilityServiceInfo constructor for the service's package metadata.
use super::{Result, ServiceInfo};
use crate::system_server_resource_ids as r;
use native_framework::{
    native_context_impl::NativeContextPackageManager,
    native_package_client::ServiceResolveInfo,
};
use native_framework::native_system_resources_client::Resources;

const METADATA: &str = "android.accessibilityservice";

impl ServiceInfo {
    pub(in crate::native_accessibility_service::manager_service) fn from_manifest(
        packages: &NativeContextPackageManager, service: &ServiceResolveInfo,
    ) -> Result<Option<Self>> {
        let mut info = Self { event_types: 0, packages: None, feedback: 0,
            notification_timeout: 0, noninteractive_timeout: 0, interactive_timeout: 0,
            flags: 0, crashed: 0, component: Some((
                Some(service.service.packageName.encode_utf16().collect()),
                Some(service.service.className.encode_utf16().collect()),
            )),
            settings_activity: None, capabilities: 0, summary_res: 0, summary: None,
            description_res: 0, animation_res: 0, html_res: 0, description: None,
            tool: false, tile: None, intro_res: 0, motion_sources: 0, uses_cache: false,
            target_sdk: Some(service.service.targetSdkVersion),
        };
        let Some(mut parser) = packages.load_service_xml_metadata(service, METADATA)? else { return Ok(Some(info)); };
        let result = (|| {
            loop {
                let event = parser.next_event_classified().map_err(|error| error.into_callback_failure())?;
                if matches!(event.event_type, 1 | 2) {
                    if event.name.as_deref() != Some("accessibility-service") {
                        native_framework::native_log_output::error_record(native_framework::native_log_output::SYSTEM,
                            "AccessibilityManagerService", &format!(
                                "{}: metadata does not start with accessibility-service tag", service.service.className));
                        return Ok(None);
                    }
                    break;
                }
            }
            let resources = Resources::from_package(packages.resolved_service_resources(service)?);
            let mut array = resources.obtain_attributes(&mut parser, &r::ACCESSIBILITYSERVICE)?;
            let int = |index| array.get_int_classified(index, 0);
            let string = |index| array.get_string_units_classified(index);
            let resource = |index| array.get_resource_id_classified(index, 0);
            info.event_types = int(r::ACCESSIBILITYSERVICE_ACCESSIBILITYEVENTTYPES)?;
            info.packages = string(r::ACCESSIBILITYSERVICE_PACKAGENAMES)?.map(|names| split_packages(&names));
            info.feedback = int(r::ACCESSIBILITYSERVICE_ACCESSIBILITYFEEDBACKTYPE)?;
            info.notification_timeout = i64::from(int(r::ACCESSIBILITYSERVICE_NOTIFICATIONTIMEOUT)?);
            info.noninteractive_timeout = int(r::ACCESSIBILITYSERVICE_NONINTERACTIVEUITIMEOUT)?;
            info.interactive_timeout = int(r::ACCESSIBILITYSERVICE_INTERACTIVEUITIMEOUT)?;
            info.flags = int(r::ACCESSIBILITYSERVICE_ACCESSIBILITYFLAGS)?;
            info.settings_activity = string(r::ACCESSIBILITYSERVICE_SETTINGSACTIVITY)?;

            for (attribute, capability) in [
                (r::ACCESSIBILITYSERVICE_CANRETRIEVEWINDOWCONTENT, 0x01),
                (r::ACCESSIBILITYSERVICE_CANREQUESTTOUCHEXPLORATIONMODE, 0x02),
                (r::ACCESSIBILITYSERVICE_CANREQUESTFILTERKEYEVENTS, 0x08),
                (r::ACCESSIBILITYSERVICE_CANCONTROLMAGNIFICATION, 0x10),
                (r::ACCESSIBILITYSERVICE_CANPERFORMGESTURES, 0x20),
                (r::ACCESSIBILITYSERVICE_CANREQUESTFINGERPRINTGESTURES, 0x40),
                (r::ACCESSIBILITYSERVICE_CANTAKESCREENSHOT, 0x80),
            ] {
                if array.get_boolean_classified(attribute, false)? { info.capabilities |= capability; }
            }
            info.description_res = resource(r::ACCESSIBILITYSERVICE_DESCRIPTION)?;
            info.description = string(r::ACCESSIBILITYSERVICE_DESCRIPTION)?.map(trim_label);
            info.summary_res = resource(r::ACCESSIBILITYSERVICE_SUMMARY)?;
            info.summary = string(r::ACCESSIBILITYSERVICE_SUMMARY)?.map(trim_label);
            info.animation_res = resource(r::ACCESSIBILITYSERVICE_ANIMATEDIMAGEDRAWABLE)?;
            info.html_res = resource(r::ACCESSIBILITYSERVICE_HTMLDESCRIPTION)?;
            info.tool = array.get_boolean_classified(r::ACCESSIBILITYSERVICE_ISACCESSIBILITYTOOL, false)?;
            info.tile = string(r::ACCESSIBILITYSERVICE_TILESERVICE)?;
            info.intro_res = resource(r::ACCESSIBILITYSERVICE_INTRO)?;
            array.recycle_classified()?;
            Ok(Some(info))
        })();
        parser.close();
        result
    }

    pub(in crate::native_accessibility_service::manager_service) fn dump_manifest_config(&self,
        output: &mut impl std::io::Write) -> std::io::Result<()> {
        writeln!(output, "events={:#x} feedback={:#x} flags={:#x} capabilities={:#x} tool={}",
            self.event_types, self.feedback, self.flags, self.capabilities, self.tool)
    }
}

fn split_packages(value: &[u16]) -> Vec<Option<Vec<u16>>> {
    // Java String.split around the comma recognises ASCII regex whitespace only.
    if value.is_empty() { return vec![Some(Vec::new())]; }
    let whitespace = |ch| matches!(ch, 9..=13 | 32);
    let mut packages = Vec::new();
    let mut rest = value;
    while let Some(comma) = rest.iter().position(|&unit| unit == u16::from(b',')) {
        let start = &rest[..comma];
        let end = start.iter().rposition(|&unit| !whitespace(unit)).map_or(0, |at| at + 1);
        packages.push(Some(start[..end].to_vec()));
        rest = &rest[comma + 1..];
        rest = &rest[rest.iter().position(|&unit| !whitespace(unit)).unwrap_or(rest.len())..];
    }
    packages.push(Some(rest.to_vec()));
    while packages.last().is_some_and(|name| name.as_ref().is_some_and(Vec::is_empty)) {
        packages.pop();
    }
    packages
}

fn trim_label(units: Vec<u16>) -> Vec<u16> {
    let start = units.iter().position(|&unit| unit > 0x20).unwrap_or(units.len());
    let end = units.iter().rposition(|&unit| unit > 0x20).map_or(start, |index| index + 1);
    units[start..end].to_vec()
}
