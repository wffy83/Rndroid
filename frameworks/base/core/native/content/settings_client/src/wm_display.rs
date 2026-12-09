// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DisplayRotation and DisplayPolicy Settings over the process's existing resolver.
//! This view retains the original provider holders; it owns no value cache or observer.

#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_decimal_parse;
#[cfg(native_framework_libcore)]
use crate::native_floating_decimal as native_float_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use native_application_abi::SharedReference;

/// The eight Settings names observed by the two WMS per-display owners. The three
/// GestureNavigation observers and ForceShowNavBar observer are distinct registrations.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WmDisplayObservedSetting {
    ShowRotationSuggestions,
    AccelerometerRotation,
    UserRotation,
    CameraAutorotate,
    BackGestureInsetScaleLeft,
    BackGestureInsetScaleRight,
    UserSetupComplete,
    NavBarForceVisible,
}

impl WmDisplayObservedSetting {
    pub const ROTATION_ORDER: [Self; 4] = [
        Self::ShowRotationSuggestions,
        Self::AccelerometerRotation,
        Self::UserRotation,
        Self::CameraAutorotate,
    ];
    pub const GESTURE_ORDER: [Self; 3] = [
        Self::BackGestureInsetScaleLeft,
        Self::BackGestureInsetScaleRight,
        Self::UserSetupComplete,
    ];

    fn namespace_and_name(self) -> (&'static str, &'static str) {
        match self {
            Self::ShowRotationSuggestions => ("secure", "show_rotation_suggestions"),
            Self::AccelerometerRotation => ("system", "accelerometer_rotation"),
            Self::UserRotation => ("system", "user_rotation"),
            Self::CameraAutorotate => ("secure", "camera_autorotate"),
            Self::BackGestureInsetScaleLeft => ("secure", "back_gesture_inset_scale_left"),
            Self::BackGestureInsetScaleRight => ("secure", "back_gesture_inset_scale_right"),
            Self::UserSetupComplete => ("secure", "user_setup_complete"),
            Self::NavBarForceVisible => ("secure", "nav_bar_force_visible"),
        }
    }

    fn get_method(self) -> &'static str {
        match self.namespace_and_name().0 {
            "system" => CALL_GET_SYSTEM,
            "secure" => CALL_GET_SECURE,
            _ => unreachable!("WMS display setting namespace"),
        }
    }
}

/// A narrow WMS client with the same Reference as NativeSettingsIntClient.
#[derive(Clone)]
pub struct NativeWmDisplaySettingsClient {
    reference: SharedReference,
}

impl NativeWmDisplaySettingsClient {
    /// Original typed integer read for Rotation's reversion branch. It preserves the
    /// existing provider failure rather than entering the older String-only adapter.
    pub fn rotation_int_for_user(&self, setting: WmDisplayObservedSetting, fallback: i32, user: i32)
        -> Result<i32, native_handler_runtime::CallbackFailure> {
        let (_, name) = setting.namespace_and_name();
        self.client().read_name_value_typed(setting.get_method(), name, user)
            .map(|value| value.and_then(|text| native_decimal_parse::i32_from_utf16(
                &text.to_utf16_vec())).unwrap_or(fallback))
            .map_err(ContentError::into_callback_failure)
    }

    /// Settings.System.putIntForUser on the same resolver/System provider holder.
    /// The original caller ignores false; provider and logging exceptions still escape.
    pub fn put_rotation_int_for_user(&self, setting: WmDisplayObservedSetting, value: i32, user: i32)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        let (namespace, name) = setting.namespace_and_name();
        assert_eq!(namespace, "system");
        self.client().write_system_string_for_user(name, &value.to_string(), user)
            .map_err(ContentError::into_callback_failure)
    }
    pub(super) fn new(reference: SharedReference) -> Self {
        Self { reference }
    }

    fn client(&self) -> &NativeSystemServerSettingsClient {
        unsafe {
            &*self
                .reference
                .as_ptr()
                .cast::<NativeSystemServerSettingsClient>()
        }
    }

    pub fn matches_resolver(&self, resolver: &NativeContentResolver) -> bool {
        self.client().resolver.same_instance(resolver)
    }

    /// Settings.{Secure,System}.getUriFor at the original field/registration slot.
    pub fn uri_for(&self, setting: WmDisplayObservedSetting) -> Result<ContentUri, ContentError> {
        let (namespace, name) = setting.namespace_and_name();
        ContentUri::parse(format!("content://settings/{namespace}/{name}"))
    }

    /// ContentResolver.registerContentObserver(..., false, observer, USER_ALL) on
    /// the same Context resolver; callers retain each successful registration.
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

    /// Original Settings.System/Secure.getIntForUser, including malformed-value fallback.
    pub fn int_for_user(
        &self,
        setting: WmDisplayObservedSetting,
        fallback: i32,
        user: i32,
    ) -> Result<i32, String> {
        let (_, name) = setting.namespace_and_name();
        self.client()
            .read_name_value_typed(setting.get_method(), name, user)
            .map(|value| {
                value
                    .and_then(|text| {
                        native_decimal_parse::i32_from_utf16(
                            &text.to_utf16_vec(),
                        )
                    })
                    .unwrap_or(fallback)
            })
            .map_err(|error| error.to_string())
    }

    /// GestureNavigationSettingsObserver's two Secure FloatForUser reads. A missing
    /// or malformed value uses the caller's default; a provider failure remains an error.
    pub fn secure_float_for_user(
        &self,
        setting: WmDisplayObservedSetting,
        fallback: f32,
        user: i32,
    ) -> Result<f32, native_handler_runtime::CallbackFailure> {
        assert!(matches!(
            setting,
            WmDisplayObservedSetting::BackGestureInsetScaleLeft
                | WmDisplayObservedSetting::BackGestureInsetScaleRight
        ));
        let (_, name) = setting.namespace_and_name();
        self.client()
            .read_name_value_typed(CALL_GET_SECURE, name, user)
            .map(|value| {
                value
                    .and_then(|text| native_float_client::parse(&text).ok())
                    .unwrap_or(fallback)
            })
            .map_err(ContentError::into_callback_failure)
    }
}
