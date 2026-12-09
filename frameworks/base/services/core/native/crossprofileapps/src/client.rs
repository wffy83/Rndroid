// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native Framework client for Android 14 CrossProfileApps.
//!
//! This is an owner-specific client of the one `crossprofileapps` Binder. It receives the Binder
//! from the Framework service construction path, just like `CrossProfileApps(Context,
//! ICrossProfileApps)`, and therefore does not make a second ServiceManager authority, retry
//! policy, callback thread, or Binder-death registry.

use binder::{ExceptionCode, SpIBinder, Status, Strong};
use native_cross_profile_apps_aidl::aidl::com::android::server::pm::nativecrossprofileapps::INativeCrossProfileApps::INativeCrossProfileApps;
use native_cross_profile_apps_owner::{
    wire, CrossProfileActivityOptions, CrossProfileAppOpMode, CrossProfileIntent,
    CrossProfileStartActivityRequest, CrossProfileStartIntentRequest,
    ACTION_MANAGE_CROSS_PROFILE_ACCESS,
};
use native_intent::ComponentName;
use std::sync::Arc;

/// The Context-derived identity held by one Framework `CrossProfileApps` client instance.
///
/// It corresponds to `getIApplicationThread`, package name, attribution tag, user ID and (for
/// the no-explicit-Activity overloads) Context activity token. The client never accepts a caller
/// package parameter from its public methods, so it cannot manufacture another app's identity.
#[derive(Clone)]
pub struct NativeCrossProfileAppsClientContext {
    /// Application process Binder supplied as the calling application thread, when available.
    pub application_thread: Option<SpIBinder>,
    /// Package name bound to this Framework context.
    pub package_name: String,
    /// Optional attribution tag passed as the calling feature ID.
    pub attribution_tag: Option<String>,
    /// User ID bound to this Framework context.
    pub user_id: u32,
    /// Optional Context activity token for overloads without an explicit calling Activity.
    pub context_activity_token: Option<SpIBinder>,
}

/// Typed result of `createRequestInteractAcrossProfilesIntent`.
///
/// The Native Framework does not retain Java `Intent` as an ABI. D04's Settings launch adapter
/// consumes this exact action/data pair; it must not replace it with a successful local UI path.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NativeCrossProfileAppsSettingsRequest {
    /// Settings action for managing cross-profile access.
    pub action: String,
    /// `package:` URI identifying the context-bound package.
    pub data_uri: String,
}

/// A real D04-rendered profile-switching icon raster at the current display density.
///
/// The source adapter owns the original User/Package/DevicePolicy/Resources logic: managed
/// profile badge lookup, personal default-user icon, night-mode color selection and resource
/// overlays. There is intentionally no generated default icon in this client.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NativeCrossProfileAppsProfileIcon {
    /// Raster width in pixels.
    pub width: u32,
    /// Raster height in pixels.
    pub height: u32,
    /// Display density used to render the raster.
    pub density_dpi: u32,
    /// Packed RGBA_8888 pixels for the raster.
    pub rgba_8888: Vec<u8>,
}

/// Narrow D04/DevicePolicy/Package presentation edge used only after server-side profile access
/// has been verified. It must query the real current resources and package label for every call;
/// CrossProfileApps does not cache profile state, labels, icons, policy resources, or overlays.
pub trait CrossProfileAppsPresentationSource: Send + Sync {
    /// Mirrors `getProfileSwitchingLabel`: target managed-profile state, DPM updatable string
    /// lookup/fallback, launcher-label preference, and safe application-label fallback.
    fn profile_switching_label(
        &self,
        calling_package: &str,
        target_user_id: u32,
    ) -> Result<String, String>;

    /// Mirrors `getProfileSwitchingIconDrawable` at the caller's current resource configuration.
    fn profile_switching_icon(
        &self,
        calling_package: &str,
        target_user_id: u32,
    ) -> Result<NativeCrossProfileAppsProfileIcon, String>;
}

/// Owner-specific Binder client with the same package-bound calling shape as the Framework API.
#[derive(Clone)]
pub struct NativeCrossProfileAppsClient {
    service: Strong<dyn INativeCrossProfileApps>,
    context: NativeCrossProfileAppsClientContext,
}

impl NativeCrossProfileAppsClient {
    /// Creates the client from Framework's already-acquired Binder. A dead Binder remains an
    /// ordinary Binder error for the real caller; this client does not hide it behind a fallback.
    pub fn new(
        service: Strong<dyn INativeCrossProfileApps>,
        context: NativeCrossProfileAppsClientContext,
    ) -> Self {
        Self { service, context }
    }

    /// Returns the package name bound to this client context.
    pub fn package_name(&self) -> &str {
        &self.context.package_name
    }

    /// Returns the user ID bound to this client context.
    pub fn user_id(&self) -> u32 {
        self.context.user_id
    }

    /// API-34 `startMainActivity(ComponentName, UserHandle)`: a non-null basic ActivityOptions
    /// bundle and Context activity token are supplied even when the token itself is null.
    pub fn start_main_activity(
        &self,
        component: ComponentName,
        target_user_id: u32,
    ) -> binder::Result<()> {
        self.start_activity_as_user(
            component,
            target_user_id,
            true,
            self.context.context_activity_token.clone(),
            Some(basic_activity_options()),
        )
    }

    /// API-34 `startMainActivity` overload that takes an explicit Activity and nullable options.
    pub fn start_main_activity_from(
        &self,
        component: ComponentName,
        target_user_id: u32,
        calling_activity: Option<SpIBinder>,
        options: Option<CrossProfileActivityOptions>,
    ) -> binder::Result<()> {
        self.start_activity_as_user(component, target_user_id, true, calling_activity, options)
    }

    /// Hidden/system API-34 component launch. The service applies the exact own-package,
    /// exported/main/profile/permission rules and D04 launch handoff.
    pub fn start_activity_by_component(
        &self,
        component: ComponentName,
        target_user_id: u32,
        calling_activity: Option<SpIBinder>,
        options: Option<CrossProfileActivityOptions>,
    ) -> binder::Result<()> {
        self.start_activity_as_user(component, target_user_id, false, calling_activity, options)
    }

    /// API-34 arbitrary-own-activity path. `CrossProfileIntent` has an owner-specific typed
    /// extra schema; an unsupported value must be rejected by the Native Framework conversion
    /// before this call, never silently removed across profiles.
    pub fn start_activity_by_intent(
        &self,
        intent: CrossProfileIntent,
        target_user_id: u32,
        calling_activity: Option<SpIBinder>,
        options: Option<CrossProfileActivityOptions>,
    ) -> binder::Result<()> {
        let request = CrossProfileStartIntentRequest {
            caller_application_thread: self.context.application_thread.clone(),
            calling_package: self.context.package_name.clone(),
            calling_feature_id: self.context.attribution_tag.clone(),
            intent,
            target_user_id,
            calling_activity,
            options: nullable_activity_options(options),
        };
        let request = wire::start_intent_request_to_aidl(&request).map_err(illegal_argument)?;
        self.service.r#startActivityAsUserByIntent(&request)
    }

    /// Queries target user profiles available to the context-bound package.
    pub fn get_target_user_profiles(&self) -> binder::Result<Vec<u32>> {
        self.service
            .r#getTargetUserProfiles(&self.context.package_name)?
            .into_iter()
            .map(|user_id| wire::user_id_from_wire(user_id).map_err(illegal_state))
            .collect()
    }

    /// Returns whether the context-bound package can currently interact across profiles.
    pub fn can_interact_across_profiles(&self) -> binder::Result<bool> {
        self.service
            .r#canInteractAcrossProfiles(&self.context.package_name)
    }

    /// Returns whether the context-bound package can request cross-profile interaction.
    pub fn can_request_interact_across_profiles(&self) -> binder::Result<bool> {
        self.service
            .r#canRequestInteractAcrossProfiles(&self.context.package_name)
    }

    /// Returns the exact API-34 Settings action/data pair after the same Binder authorization
    /// check used by the Java Framework client.
    pub fn create_request_interact_across_profiles_intent(
        &self,
    ) -> binder::Result<NativeCrossProfileAppsSettingsRequest> {
        if !self.can_request_interact_across_profiles()? {
            return Err(security(
                "The calling package can not request to interact across profiles.",
            ));
        }
        Ok(NativeCrossProfileAppsSettingsRequest {
            action: ACTION_MANAGE_CROSS_PROFILE_ACCESS.to_owned(),
            data_uri: format!("package:{}", self.context.package_name),
        })
    }

    /// Sets the cross-profile AppOp for a package in this context's user.
    pub fn set_interact_across_profiles_app_op(
        &self,
        package_name: &str,
        new_mode: CrossProfileAppOpMode,
    ) -> binder::Result<()> {
        let user_id = wire::user_id_to_wire(self.context.user_id).map_err(illegal_argument)?;
        self.service
            .r#setInteractAcrossProfilesAppOp(user_id, package_name, new_mode.0)
    }

    /// Returns whether a package can be configured for cross-profile interaction in this user.
    pub fn can_configure_interact_across_profiles(
        &self,
        package_name: &str,
    ) -> binder::Result<bool> {
        let user_id = wire::user_id_to_wire(self.context.user_id).map_err(illegal_argument)?;
        self.service
            .r#canConfigureInteractAcrossProfiles(user_id, package_name)
    }

    /// Returns whether the user can attempt to configure a package for cross-profile interaction.
    pub fn can_user_attempt_to_configure_interact_across_profiles(
        &self,
        package_name: &str,
    ) -> binder::Result<bool> {
        let user_id = wire::user_id_to_wire(self.context.user_id).map_err(illegal_argument)?;
        self.service
            .r#canUserAttemptToConfigureInteractAcrossProfiles(user_id, package_name)
    }

    /// API-34 Framework helper: only packages present in the previous collection but absent from
    /// the new cross-profile set are sent to the service. In particular, an empty previous
    /// collection and an empty difference perform no Binder transaction.
    pub fn reset_interact_across_profiles_app_ops(
        &self,
        previous_cross_profile_packages: &[String],
        new_cross_profile_packages: &[String],
    ) -> binder::Result<()> {
        if previous_cross_profile_packages.is_empty() {
            return Ok(());
        }
        let package_names: Vec<String> = previous_cross_profile_packages
            .iter()
            .filter(|package_name| !new_cross_profile_packages.contains(*package_name))
            .cloned()
            .collect();
        if package_names.is_empty() {
            return Ok(());
        }
        let user_id = wire::user_id_to_wire(self.context.user_id).map_err(illegal_argument)?;
        self.service
            .r#resetInteractAcrossProfilesAppOps(user_id, &package_names)
    }

    /// Clears cross-profile AppOps for the context-bound user.
    pub fn clear_interact_across_profiles_app_ops(&self) -> binder::Result<()> {
        let user_id = wire::user_id_to_wire(self.context.user_id).map_err(illegal_argument)?;
        self.service.r#clearInteractAcrossProfilesAppOps(user_id)
    }

    /// Binds the Framework-only label/icon projection to a mandatory real D04 presentation
    /// source. No presentation operation is available without this real owner edge.
    pub fn with_presentation_source(
        self,
        source: Arc<dyn CrossProfileAppsPresentationSource>,
    ) -> NativeCrossProfileAppsPresentationClient {
        NativeCrossProfileAppsPresentationClient {
            client: self,
            source,
        }
    }

    fn start_activity_as_user(
        &self,
        component: ComponentName,
        target_user_id: u32,
        launch_main_activity: bool,
        target_task: Option<SpIBinder>,
        options: Option<CrossProfileActivityOptions>,
    ) -> binder::Result<()> {
        let request = CrossProfileStartActivityRequest {
            caller_application_thread: self.context.application_thread.clone(),
            calling_package: self.context.package_name.clone(),
            calling_feature_id: self.context.attribution_tag.clone(),
            component,
            target_user_id,
            launch_main_activity,
            target_task,
            options: nullable_activity_options(options),
        };
        let request = wire::start_activity_request_to_aidl(&request).map_err(illegal_argument)?;
        self.service.r#startActivityAsUser(&request)
    }
}

/// Framework-only profile-presentation methods paired with one package-bound client.
#[derive(Clone)]
pub struct NativeCrossProfileAppsPresentationClient {
    client: NativeCrossProfileAppsClient,
    source: Arc<dyn CrossProfileAppsPresentationSource>,
}

impl NativeCrossProfileAppsPresentationClient {
    /// Returns the D04-rendered profile-switching label after verifying target-user access.
    pub fn get_profile_switching_label(&self, target_user_id: u32) -> binder::Result<String> {
        self.verify_can_access_user(target_user_id)?;
        self.source
            .profile_switching_label(self.client.package_name(), target_user_id)
            .map_err(illegal_state)
    }

    /// Returns the D04-rendered profile-switching icon after verifying target-user access.
    pub fn get_profile_switching_icon(
        &self,
        target_user_id: u32,
    ) -> binder::Result<NativeCrossProfileAppsProfileIcon> {
        self.verify_can_access_user(target_user_id)?;
        self.source
            .profile_switching_icon(self.client.package_name(), target_user_id)
            .map_err(illegal_state)
    }

    fn verify_can_access_user(&self, target_user_id: u32) -> binder::Result<()> {
        if self
            .client
            .get_target_user_profiles()?
            .contains(&target_user_id)
        {
            Ok(())
        } else {
            Err(security(format!("Cannot access user {target_user_id}")))
        }
    }
}

fn basic_activity_options() -> CrossProfileActivityOptions {
    CrossProfileActivityOptions {
        present: true,
        ..CrossProfileActivityOptions::default()
    }
}

fn nullable_activity_options(
    options: Option<CrossProfileActivityOptions>,
) -> CrossProfileActivityOptions {
    match options {
        Some(mut options) => {
            // A caller holding an ActivityOptions value cannot make it null by setting a field.
            options.present = true;
            options
        }
        None => CrossProfileActivityOptions::default(),
    }
}

fn security(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::SECURITY, Some(message.into()))
}

fn illegal_argument(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT, Some(message.into()))
}

fn illegal_state(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message.into()))
}
