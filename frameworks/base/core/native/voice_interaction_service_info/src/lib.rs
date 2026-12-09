// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0

//! android/service/voice/VoiceInteractionServiceInfo.java

use crate::native_context_impl::{package_name_not_found, NativeContextPackageManager};
use crate::native_intent::ComponentName;
use crate::native_package_client::{NativePackageClient, ServiceResolveInfo};
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::{ResourceReadError, Resources, XmlResourceParser};

mod r {
    include!(concat!(
        env!("OUT_DIR"),
        "/voice_interaction_service_resource_ids.rs"
    ));
}

const TAG: &str = "VoiceInteractionServiceInfo";
const METADATA: &str = "android.voice_interaction";
const BIND_PERMISSION: &str = "android.permission.BIND_VOICE_INTERACTION";
const LOOKUP_FLAGS: i64 = 0x80 | 0x0004_0000 | 0x0008_0000;

/// Parsed metadata. ServiceInfo is owned only after validation succeeds.
/// The parser, typed array, and resources stay on the calling thread and are released
/// before returning. There is no package or resource cache in this owner.
#[derive(Default)]
pub struct VoiceInteractionServiceInfo {
    /// The original parse diagnostic, if validation failed.
    pub parse_error: Option<String>,
    /// The validated ServiceInfo from the original package query.
    pub service_info: Option<ServiceResolveInfo>,
    /// Class name of the service that hosts voice interaction sessions.
    pub session_service: Option<String>,
    /// Recognition service declared in the voice interaction metadata.
    pub recognition_service: Option<String>,
    /// Optional activity that configures this voice interaction service.
    pub settings_activity: Option<String>,
    /// Whether this service handles the assist action.
    pub supports_assist: bool,
    /// Whether this service accepts a voice assist launch from Keyguard.
    pub supports_launch_from_keyguard: bool,
    /// Whether activities may start a local voice interaction.
    pub supports_local_interaction: bool,
    /// Optional class name of the hotword detector service.
    pub hotword_detection_service: Option<String>,
    /// Optional class name of the visual query detector service.
    pub visual_query_detection_service: Option<String>,
}

impl VoiceInteractionServiceInfo {
    /// Resolve directly through AppGlobals' PackageManager for the requested user.
    /// The caller's PackageManager subsequently opens resources from that same result.
    pub fn from_component(
        pm: &NativeContextPackageManager,
        component: &ComponentName,
        user: i32,
    ) -> Result<Self, CallbackFailure> {
        use crate::native_binder_death::{
            failure::status_to_callback_failure, is_remote_aidl_exception_status,
        };
        let package = NativePackageClient::connect()
            .map_err(status_to_callback_failure)?
            .ok_or_else(crate::native_throwable_sdk::null_pointer_failure)?;
        match package.service_info_facts(component, LOOKUP_FLAGS, user) {
            Ok(Some(service)) => Self::parse(pm, service),
            Ok(None) => Err(package_name_not_found(&component.to_string())),
            Err(error) if is_remote_aidl_exception_status(&error) => {
                Err(package_name_not_found(&component.to_string()))
            }
            Err(error) => Err(status_to_callback_failure(error)),
        }
    }

    /// Parse the supplied ServiceInfo without a package-name requery.
    pub fn parse(
        pm: &NativeContextPackageManager,
        service: ServiceResolveInfo,
    ) -> Result<Self, CallbackFailure> {
        let mut info = Self::default();
        if service.service.permission.as_deref() != Some(BIND_PERMISSION) {
            info.parse_error = Some(format!(
                "Service does not require permission {BIND_PERMISSION}"
            ));
            return Ok(info);
        }
        let result = info.read_metadata(pm, &service);
        match result {
            Ok(()) if info.parse_error.is_none() => info.service_info = Some(service),
            Ok(()) => {}
            Err(error) if caught_metadata_error(&error) => {
                let description = crate::native_throwable_sdk::callback_failure_to_string(&error)?;
                info.parse_error = Some(format!(
                    "Error parsing voice interation service meta-data: {}",
                    String::from_utf16_lossy(&description),
                ));
                let tag: Vec<u16> = TAG.encode_utf16().collect();
                let message: Vec<u16> = "error parsing voice interaction service meta-data"
                    .encode_utf16()
                    .collect();
                let readout = crate::native_throwable_sdk::borrowed_readout(&error)
                    .ok_or_else(|| error.clone())?;
                unsafe {
                    crate::native_log_output::write_exception_utf16(
                        crate::native_log_output::MAIN,
                        5,
                        &tag,
                        &message,
                        readout,
                    )
                }
                .map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)?;
            }
            Err(error) => return Err(error),
        }
        Ok(info)
    }

    fn read_metadata(
        &mut self,
        pm: &NativeContextPackageManager,
        service: &ServiceResolveInfo,
    ) -> Result<(), CallbackFailure> {
        let Some(mut parser) = pm.load_service_xml_metadata(service, METADATA)? else {
            self.parse_error = Some(format!("No {METADATA} meta-data for {}", service.service.packageName));
            return Ok(());
        };
        let result = self.read_attributes(pm, service, &mut parser);
        parser.close();
        result
    }

    fn read_attributes(
        &mut self,
        pm: &NativeContextPackageManager,
        service: &ServiceResolveInfo,
        parser: &mut XmlResourceParser,
    ) -> Result<(), CallbackFailure> {
        let resources = Resources::from_package(pm.resolved_service_resources(service)?);
        let root = loop {
            let event = parser
                .next_event_classified()
                .map_err(ResourceReadError::into_callback_failure)?;
            if matches!(event.event_type, 1 | 2) {
                break event;
            }
        };
        if root.name.as_deref() != Some("voice-interaction-service") {
            self.parse_error =
                Some("Meta-data does not start with voice-interaction-service tag".to_owned());
            return Ok(());
        }

        let mut attributes = resources.obtain_attributes(parser, &r::VOICEINTERACTIONSERVICE)?;
        self.session_service =
            attributes.get_string_classified(r::VOICEINTERACTIONSERVICE_SESSIONSERVICE)?;
        self.recognition_service =
            attributes.get_string_classified(r::VOICEINTERACTIONSERVICE_RECOGNITIONSERVICE)?;
        self.settings_activity =
            attributes.get_string_classified(r::VOICEINTERACTIONSERVICE_SETTINGSACTIVITY)?;
        self.supports_assist =
            attributes.get_boolean_classified(r::VOICEINTERACTIONSERVICE_SUPPORTSASSIST, false)?;
        self.supports_launch_from_keyguard = attributes.get_boolean_classified(
            r::VOICEINTERACTIONSERVICE_SUPPORTSLAUNCHVOICEASSISTFROMKEYGUARD,
            false,
        )?;
        self.supports_local_interaction = attributes
            .get_boolean_classified(r::VOICEINTERACTIONSERVICE_SUPPORTSLOCALINTERACTION, false)?;
        self.hotword_detection_service =
            attributes.get_string_classified(r::VOICEINTERACTIONSERVICE_HOTWORDDETECTIONSERVICE)?;
        self.visual_query_detection_service = attributes
            .get_string_classified(r::VOICEINTERACTIONSERVICE_VISUALQUERYDETECTIONSERVICE)?;
        attributes.recycle_classified()?;

        self.parse_error = if self.session_service.is_none() {
            Some("No sessionService specified".to_owned())
        } else if self.recognition_service.is_none() {
            Some("No recognitionService specified".to_owned())
        } else {
            None
        };
        Ok(())
    }
}

fn caught_metadata_error(error: &CallbackFailure) -> bool {
    use crate::native_throwable_sdk::{has_catch_membership, CatchMembership};
    [
        CatchMembership::XmlPullParser,
        CatchMembership::IOException,
        CatchMembership::NameNotFound,
    ]
    .into_iter()
    .any(|kind| has_catch_membership(error, kind))
}
