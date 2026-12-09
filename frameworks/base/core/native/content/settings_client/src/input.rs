// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! InputManagerService's SettingsObserver view of the already attached Context resolver.
//! The ten URIs are registration keys; values still come from the same Settings provider
//! holders and are read afresh for the current user on every update.

use super::*;
use native_handler_runtime::CallbackFailure;

/// Original `FeatureFlagUtils.isEnabled` keeps the Settings lookup failure distinct from the
/// subsequent SystemProperties failure; neither is an absent override.
#[derive(Debug)]
pub enum InputKeyboardFlagError {
    /// The actual Context-backed Settings.Global.getString failed.
    Settings(String),
    /// FeatureFlagUtils' persistent SystemProperties lookup failed.
    Property(crate::native_feature_flag_utils_client::PropertyError),
}

impl std::fmt::Display for InputKeyboardFlagError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Settings(error) => f.write_str(error),
            Self::Property(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for InputKeyboardFlagError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::Settings(_) => None, Self::Property(error) => Some(error) }
    }
}

/// The ten original InputSettingsObserver Map entries. One enum value names one URI and
/// its update Consumer; the Input owner retains its single Map identity and iteration.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum InputObservedSetting {
    PointerSpeed,
    TouchpadPointerSpeed,
    TouchpadNaturalScrolling,
    TouchpadTapToClick,
    TouchpadRightClickZone,
    ShowTouches,
    AccessibilityLargePointerIcon,
    LongPressTimeout,
    MaximumObscuringOpacityForTouch,
    ShowKeyPresses,
}

impl InputObservedSetting {
    pub const ALL: [Self; 10] = [
        Self::PointerSpeed,
        Self::TouchpadPointerSpeed,
        Self::TouchpadNaturalScrolling,
        Self::TouchpadTapToClick,
        Self::TouchpadRightClickZone,
        Self::ShowTouches,
        Self::AccessibilityLargePointerIcon,
        Self::LongPressTimeout,
        Self::MaximumObscuringOpacityForTouch,
        Self::ShowKeyPresses,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::PointerSpeed => "pointer_speed",
            Self::TouchpadPointerSpeed => "touchpad_pointer_speed",
            Self::TouchpadNaturalScrolling => "touchpad_natural_scrolling",
            Self::TouchpadTapToClick => "touchpad_tap_to_click",
            Self::TouchpadRightClickZone => "touchpad_right_click_zone",
            Self::ShowTouches => "show_touches",
            Self::AccessibilityLargePointerIcon => "accessibility_large_pointer_icon",
            Self::LongPressTimeout => "long_press_timeout",
            Self::MaximumObscuringOpacityForTouch => "maximum_obscuring_opacity_for_touch",
            Self::ShowKeyPresses => "show_key_presses",
        }
    }

    pub fn uri(self) -> String {
        let table = match self {
            Self::AccessibilityLargePointerIcon | Self::LongPressTimeout => "secure",
            Self::MaximumObscuringOpacityForTouch => "global",
            _ => "system",
        };
        format!("content://settings/{table}/{}", self.name())
    }
}

#[derive(Clone)]
pub struct NativeInputSettingsClient {
    client: Arc<NativeSystemServerSettingsClient>,
    scalar: NativeSettingsIntClient,
}

impl NativeInputSettingsClient {
    /// Reads Input/KLM Settings through the same Context's actual ContentResolver.
    /// This is the original direct query path, with no D01-D03 attachment/attribution guard.
    /// Provider holders and value policy remain in the shared Settings owner.
    pub fn from_resolver(resolver: NativeContentResolver) -> Self {
        Self::new(Arc::new(NativeSystemServerSettingsClient { resolver }))
    }

    pub(super) fn new(client: Arc<NativeSystemServerSettingsClient>) -> Self {
        Self {
            scalar: NativeSettingsIntClient::new(client.clone()),
            client,
        }
    }

    pub fn matches_resolver(&self, resolver: &NativeContentResolver) -> bool {
        self.client.resolver.same_instance(resolver)
    }

    /// ContentResolver.registerContentObserver(uri, true, sameObserver, USER_ALL).
    /// The caller retains each registration before proceeding to the next Map key.
    pub fn register_observer_uri(
        &self,
        service: Arc<dyn ContentObserverServiceEndpoint>,
        observer: Arc<dyn ContentObserverTransport>,
        setting: InputObservedSetting,
        target_sdk: i32,
    ) -> Result<Option<ContentObserverRegistration>, String> {
        let uri = ContentUri::parse(setting.uri()).map_err(|error| error.to_string())?;
        self.client
            .resolver
            .register_content_observer(service, &uri, true, observer, USER_ALL, target_sdk)
            .map_err(|error| error.to_string())
    }

    pub fn system_int_for_current_user(
        &self,
        name: &str,
        fallback: i32,
    ) -> Result<i32, CallbackFailure> {
        self.scalar
            .system_for_user(name, fallback, crate::native_content_runtime::USER_CURRENT)
    }

    pub fn secure_int_for_current_user(
        &self,
        name: &str,
        fallback: i32,
    ) -> Result<i32, CallbackFailure> {
        self.scalar
            .secure_for_user(name, fallback, crate::native_content_runtime::USER_CURRENT)
    }

    pub fn maximum_obscuring_opacity_for_touch(&self) -> Result<f32, CallbackFailure> {
        self.scalar.global_float(
            InputObservedSetting::MaximumObscuringOpacityForTouch.name(),
            0.8,
        )
    }

    /// `FeatureFlagUtils.isEnabled(context, SETTINGS_NEW_KEYBOARD_UI)` at the keyboard
    /// controller's actual callback edge; the shared Framework owner supplies the property
    /// precedence and true default, while this Context retains the Settings provider identity.
    pub fn new_keyboard_ui_enabled(&self) -> Result<bool, InputKeyboardFlagError> {
        let value = self.client.read_name_value(CALL_GET_GLOBAL,
            "settings_new_keyboard_ui", SYSTEM_USER_ID)
            .map_err(InputKeyboardFlagError::Settings)?;
        crate::native_feature_flag_utils_client::new_keyboard_ui_enabled(value.as_deref())
            .map_err(InputKeyboardFlagError::Property)
    }

    /// The distinct modifier-key FeatureFlagUtils read, using the same original Context.
    pub fn new_keyboard_modifier_key_enabled(&self) -> Result<bool, InputKeyboardFlagError> {
        let value = self.client.read_name_value(CALL_GET_GLOBAL,
            "settings_new_keyboard_modifier_key", SYSTEM_USER_ID)
            .map_err(InputKeyboardFlagError::Settings)?;
        crate::native_feature_flag_utils_client::new_keyboard_modifier_key_enabled(value.as_deref())
            .map_err(InputKeyboardFlagError::Property)
    }
}
