// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! WindowManagerService's thirteen fixed SettingsObserver URIs over the existing resolver.
//! This handle owns no setting value or observer; WMS retains both the observer and registrations.

use super::*;
use native_application_abi::SharedReference;

/// One original WMS SettingsObserver field, in Java declaration/registration order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WindowManagerObservedSetting {
    DisplayInversionEnabled,
    WindowAnimationScale,
    TransitionAnimationScale,
    AnimatorDurationScale,
    ImmersiveModeConfirmations,
    PolicyControl,
    PointerLocation,
    ForceDesktopModeOnExternalDisplays,
    FreeformWindow,
    ForceResizable,
    DevEnableNonResizableMultiWindow,
    DisplaySettingsPath,
    MaximumObscuringOpacityForTouch,
}

impl WindowManagerObservedSetting {
    /// Java field-initializer order, also reused by its thirteen registration calls.
    pub const ORDER: [Self; 13] = [
        Self::DisplayInversionEnabled,
        Self::WindowAnimationScale,
        Self::TransitionAnimationScale,
        Self::AnimatorDurationScale,
        Self::ImmersiveModeConfirmations,
        Self::PolicyControl,
        Self::PointerLocation,
        Self::ForceDesktopModeOnExternalDisplays,
        Self::FreeformWindow,
        Self::ForceResizable,
        Self::DevEnableNonResizableMultiWindow,
        Self::DisplaySettingsPath,
        Self::MaximumObscuringOpacityForTouch,
    ];

    fn namespace_and_name(self) -> (&'static str, &'static str) {
        match self {
            Self::DisplayInversionEnabled => ("secure", "accessibility_display_inversion_enabled"),
            Self::WindowAnimationScale => ("global", "window_animation_scale"),
            Self::TransitionAnimationScale => ("global", "transition_animation_scale"),
            Self::AnimatorDurationScale => ("global", "animator_duration_scale"),
            Self::ImmersiveModeConfirmations => ("secure", "immersive_mode_confirmations"),
            Self::PolicyControl => ("global", "policy_control"),
            Self::PointerLocation => ("system", "pointer_location"),
            Self::ForceDesktopModeOnExternalDisplays => {
                ("global", "force_desktop_mode_on_external_displays")
            }
            Self::FreeformWindow => ("global", "enable_freeform_support"),
            Self::ForceResizable => ("global", "force_resizable_activities"),
            Self::DevEnableNonResizableMultiWindow => {
                ("global", "enable_non_resizable_multi_window")
            }
            Self::DisplaySettingsPath => ("global", "wm_display_settings_path"),
            Self::MaximumObscuringOpacityForTouch => {
                ("global", "maximum_obscuring_opacity_for_touch")
            }
        }
    }
}

/// Typed WMS view over precisely the same Settings client retained by `NativeSettingsIntClient`.
#[derive(Clone)]
pub struct NativeWindowManagerSettingsClient {
    reference: SharedReference,
}

impl NativeWindowManagerSettingsClient {
    pub(super) fn new(reference: SharedReference) -> Self {
        Self { reference }
    }

    fn client(&self) -> &NativeSystemServerSettingsClient {
        // The original Reference retains this exact Arc across consumer and owner crates.
        unsafe {
            &*self
                .reference
                .as_ptr()
                .cast::<NativeSystemServerSettingsClient>()
        }
    }

    /// `Settings.{Secure,System,Global}.getUriFor`, without reading or caching a value.
    pub fn uri_for(
        &self,
        setting: WindowManagerObservedSetting,
    ) -> Result<ContentUri, ContentError> {
        let (namespace, name) = setting.namespace_and_name();
        ContentUri::parse(format!("content://settings/{namespace}/{name}"))
    }

    /// BlurController's separate `Settings.Global.getUriFor(DISABLE_WINDOW_BLURS)` call.
    /// It must not be added to WMS SettingsObserver's thirteen-URI initialization order.
    pub fn disable_window_blurs_uri(&self) -> Result<ContentUri, ContentError> {
        ContentUri::parse("content://settings/global/disable_window_blurs")
    }

    /// Same Context `ContentResolver`, USER_ALL and `notifyForDescendants=false`; a swallowed
    /// provider registration is returned as `None`, and the caller retains each prior success.
    pub fn register_observer_uri(
        &self,
        service: Arc<dyn ContentObserverServiceEndpoint>,
        observer: Arc<dyn ContentObserverTransport>,
        uri: &ContentUri,
        target_sdk: i32,
    ) -> Result<Option<ContentObserverRegistration>, ContentError> {
        self.client()
            .resolver
            .register_content_observer(service, uri, false, observer, USER_ALL, target_sdk)
    }

    /// Ensures WMS' Context has not been replaced by a distinct resolver or provider authority.
    pub fn matches_resolver(&self, resolver: &NativeContentResolver) -> bool {
        self.client().resolver.same_instance(resolver)
    }
}
