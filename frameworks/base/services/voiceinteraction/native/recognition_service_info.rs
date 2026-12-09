// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0

//! services/voiceinteraction/java/com/android/server/voiceinteraction/RecognitionServiceInfo.java

use native_framework::native_context_impl::{
    NativeApplicationContext, NativeContextPackageManager,
};
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_intent::Intent;
use native_framework::native_package_client::ServiceResolveInfo;
use native_framework::native_system_resources_client::{
    ResourceReadError, Resources, XmlResourceParser,
};
use native_framework::native_throwable_sdk::{
    callback_failure_to_string, has_catch_membership, CatchMembership,
};

mod r {
    include!(concat!(
        env!("OUT_DIR"),
        "/voice_recognition_service_resource_ids.rs"
    ));
}

const TAG: &str = "RecognitionServiceInfo";
const METADATA: &str = "android.speech";
const MATCH_DIRECT_BOOT: i64 = 0x0004_0000 | 0x0008_0000;

/// Owns the PackageManager ServiceInfo returned for the requested user.
/// XML, resources, and typed attributes are local to the parser call.
pub struct RecognitionServiceInfo {
    /// ServiceInfo from the original package query, retained even on a parse error.
    pub service_info: ServiceResolveInfo,
    /// Whether default recognizer selection may use this service.
    pub selectable_as_default: bool,
    /// The original parse diagnostic, or an empty string on success.
    pub parse_error: String,
}

impl RecognitionServiceInfo {
    /// Query Direct Boot aware and unaware recognition services for this user in resolve order.
    pub fn available_services(
        context: &NativeApplicationContext,
        user: i32,
    ) -> Result<Vec<Self>, CallbackFailure> {
        use native_framework::native_binder_death::failure::status_to_callback_failure;
        let pm = context
            .package_manager()
            .map_err(status_to_callback_failure)?
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        let intent = Intent {
            action: Some("android.speech.RecognitionService".to_owned()),
            ..Intent::default()
        };
        pm.query_intent_services_as_user(&intent, MATCH_DIRECT_BOOT, user)?
            .into_iter()
            .map(|service| {
                let info = Self::parse(&pm, service)?;
                if !info.parse_error.is_empty() {
                    use native_framework::native_log_output::{warning_record, MAIN};
                    warning_record(
                        MAIN,
                        TAG,
                        &format!("Parse error in getAvailableServices: {}", info.parse_error),
                    );
                }
                // Compatibility with earlier Android releases retains malformed candidates.
                Ok(info)
            })
            .collect()
    }

    /// Read the recognition service metadata associated with this exact ServiceInfo.
    pub fn parse(
        pm: &NativeContextPackageManager,
        service_info: ServiceResolveInfo,
    ) -> Result<Self, CallbackFailure> {
        let parsed = Self::read_selectable(pm, &service_info);
        let (selectable_as_default, parse_error) = match parsed {
            Ok(Some(selectable)) => (selectable, String::new()),
            Ok(None) => (
                true,
                format!(
                    "No {METADATA} meta-data for {}",
                    service_info.service.packageName
                ),
            ),
            Err(error)
                if [
                    CatchMembership::XmlPullParser,
                    CatchMembership::IOException,
                    CatchMembership::NameNotFound,
                ]
                .into_iter()
                .any(|kind| has_catch_membership(&error, kind)) =>
            {
                let description = callback_failure_to_string(&error)?;
                (
                    true,
                    format!(
                        "Error parsing recognition service meta-data: {}",
                        String::from_utf16_lossy(&description)
                    ),
                )
            }
            Err(error) => return Err(error),
        };
        Ok(Self {
            service_info,
            selectable_as_default,
            parse_error,
        })
    }

    fn read_selectable(
        pm: &NativeContextPackageManager,
        service_info: &ServiceResolveInfo,
    ) -> Result<Option<bool>, CallbackFailure> {
        let Some(mut parser) = pm.load_service_xml_metadata(service_info, METADATA)? else {
            return Ok(None);
        };
        let selectable = Self::read_attributes(pm, service_info, &mut parser);
        parser.close();
        selectable.map(Some)
    }

    fn read_attributes(
        pm: &NativeContextPackageManager,
        service_info: &ServiceResolveInfo,
        parser: &mut XmlResourceParser,
    ) -> Result<bool, CallbackFailure> {
        let resources = Resources::from_package(pm.resolved_service_resources(service_info)?);
        let root = loop {
            let event = parser
                .next_event_classified()
                .map_err(ResourceReadError::into_callback_failure)?;
            if matches!(event.event_type, 1 | 2) {
                break event;
            }
        };
        if root.name.as_deref() != Some("recognition-service") {
            use native_framework::native_xml::{into_uncaught, xml_parser_exception};
            let error =
                xml_parser_exception("Meta-data does not start with recognition-service tag");
            return Err(match into_uncaught(error) {
                Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
                Err(original) => CallbackFailure::new(original),
            });
        }
        let mut array = resources.obtain_attributes(parser, &r::RECOGNITIONSERVICE)?;
        let selectable =
            array.get_boolean_classified(r::RECOGNITIONSERVICE_SELECTABLEASDEFAULT, true)?;
        array.recycle_classified()?;
        Ok(selectable)
    }
}
