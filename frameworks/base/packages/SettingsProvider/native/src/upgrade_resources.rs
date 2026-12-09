// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SettingsProvider-owned resource snapshot required by API-34 `UpgradeController`.
//!
//! This file deliberately does not construct an `AssetManager2`. D04's Resources owner must use
//! the real SettingsProvider application `Resources` construction path (framework system assets,
//! SettingsProvider APK/splits, and the per-user ordered framework and target RRO paths) and
//! implement [`SettingsUpgradeResourceBridge`]. SettingsProvider asks only for the resources used
//! by versions 119..220 and rejects an incomplete, mixed-generation, or wrongly targeted result.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

const SETTINGS_PROVIDER_PACKAGE: &str = "com.android.providers.settings";
const FRAMEWORK_PACKAGE: &str = "android";

/// The two resource-table owners addressed by `SettingsProvider.UpgradeController`.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum SettingsUpgradeResourceTarget {
    /// `com.android.providers.settings.R` from the SettingsProvider APK resource table.
    SettingsProvider,
    /// `com.android.internal.R` from framework-res.apk.
    Framework,
}

impl SettingsUpgradeResourceTarget {
    pub fn package_name(self) -> &'static str {
        match self {
            Self::SettingsProvider => SETTINGS_PROVIDER_PACKAGE,
            Self::Framework => FRAMEWORK_PACKAGE,
        }
    }
}

/// Exact `Resources` accessor semantics used by the Java source.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SettingsUpgradeResourceKind {
    Boolean,
    Integer,
    String,
    /// `Resources.getStringArray`; `NotFoundException` is an explicit AOSP result.
    OptionalStringArray,
    /// `Resources.getDimensionPixelSize`, after density conversion and Android rounding.
    DimensionPixelSize,
}

/// SettingsProvider-specific identity for every resource read by upgrades 119..220.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum SettingsUpgradeResourceKey {
    DefDoubleTapToWake,
    DefNfcPaymentComponent,
    DefAddUsersFromLockscreen,
    DefBluetoothDisabledProfiles,
    DefShowImeWithHardKeyboard,
    DefLongPressTimeoutMillis,
    DefMultiPressTimeoutMillis,
    DefSyncParentSounds,
    DefEndButtonBehavior,
    DefWifiWakeupEnabled,
    ConfigDefaultAutofillService,
    DefRestrictBackgroundData,
    DefBackupManagerConstants,
    DefMobileDataAlwaysOn,
    ConfigNotificationBadging,
    DefBackupLocalTransportParameters,
    DefZenDuration,
    DefBackupAgentTimeoutParameters,
    DefMaxSoundTriggerDetectionServiceOpsPerDay,
    DefSoundTriggerDetectionServiceOpTimeout,
    DefVibrateWhenRinging,
    DefChargingSoundsEnabled,
    DefChargingVibrationEnabled,
    DefLocationMode,
    DefAwareEnabled,
    DefSkipGesture,
    DefSilenceGesture,
    DefAwareLockEnabled,
    DefWirelessChargingStartedSound,
    DefChargingStartedSound,
    ConfigNavBarInteractionMode,
    ConfigBackGestureInset,
    ConfigMagnificationArea,
    DefAccessibilityMagnificationCapabilities,
    DefSwipeBottomToNotificationEnabled,
    DefOneHandedModeEnabled,
    DefEnableNonResizableMultiWindow,
    DefAccessibilityButtonMode,
    DefOneHandedModeActivated,
    DefWearableHotwordDetectionEnabled,
    DefWearableSmartIlluminateEnabled,
    DefWearableOffChargerWifiUsageLimitMinutes,
    DefWearableMuteWhenOffBodyEnabled,
    DefWearableSideButtonPresent,
    DefWearableAndroidWearVersion,
    DefWearableLeSystemCapabilities,
    DefWearableSystemCapabilities,
    DefWearableMobileSignalDetectorAllowed,
    DefWearableAmbientEnabled,
    DefWearableTiltToWakeEnabled,
    DefWearableTouchToWakeEnabled,
    DefWearableTiltToBrightEnabled,
    ConfigEnableBurnInProtection,
    ConfigWearSysUiPackage,
    ConfigWearSysUiMainActivity,
    DefLockScreenShowQrCodeScanner,
    DefApplyRampingRinger,
    DefAirplaneModeRadios,
    AirplaneModeToggleableRadios,
    ConfigEnabledCredentialProviderService,
    DefStatusBarVibrateIconEnabled,
    DefLockScreenShowOnlyUnseenNotifications,
    DefPairedDeviceLocationMode,
    ConfigWearMediaControlsPackage,
    ConfigWearMediaSessionsPackage,
    ConfigPrimaryCredentialProviderService,
}

/// One narrowly scoped lookup requested from the D04 Resources owner.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SettingsUpgradeResourceRequest {
    pub key: SettingsUpgradeResourceKey,
    pub target: SettingsUpgradeResourceTarget,
    pub kind: SettingsUpgradeResourceKind,
    pub entry_name: &'static str,
    /// Persisted versions for which the value is read. These are the `currentVersion` values in
    /// Android 14 source, before the corresponding step advances.
    pub upgrade_from_versions: &'static [i32],
}

macro_rules! request {
    ($key:ident, $target:ident, $kind:ident, $name:literal, [$($version:literal),+ $(,)?]) => {
        SettingsUpgradeResourceRequest {
            key: SettingsUpgradeResourceKey::$key,
            target: SettingsUpgradeResourceTarget::$target,
            kind: SettingsUpgradeResourceKind::$kind,
            entry_name: $name,
            upgrade_from_versions: &[$($version),+],
        }
    };
}

/// Mechanical inventory of every resource/default read in API-34 UpgradeController 119..220.
///
/// `config_navBarInteractionMode` is also read at v207 by `isGestureNavigateEnabled`; it is one
/// resource identity and therefore appears once with all three source steps.
pub const SETTINGS_UPGRADE_RESOURCE_REQUESTS: &[SettingsUpgradeResourceRequest] = &[
    request!(
        DefDoubleTapToWake,
        SettingsProvider,
        Boolean,
        "def_double_tap_to_wake",
        [119]
    ),
    request!(
        DefNfcPaymentComponent,
        SettingsProvider,
        String,
        "def_nfc_payment_component",
        [121]
    ),
    request!(
        DefAddUsersFromLockscreen,
        SettingsProvider,
        Boolean,
        "def_add_users_from_lockscreen",
        [122]
    ),
    request!(
        DefBluetoothDisabledProfiles,
        SettingsProvider,
        String,
        "def_bluetooth_disabled_profiles",
        [123]
    ),
    request!(
        DefShowImeWithHardKeyboard,
        SettingsProvider,
        Boolean,
        "def_show_ime_with_hard_keyboard",
        [124]
    ),
    request!(
        DefLongPressTimeoutMillis,
        SettingsProvider,
        Integer,
        "def_long_press_timeout_millis",
        [129]
    ),
    request!(
        DefMultiPressTimeoutMillis,
        SettingsProvider,
        Integer,
        "def_multi_press_timeout_millis",
        [131]
    ),
    request!(
        DefSyncParentSounds,
        SettingsProvider,
        Boolean,
        "def_sync_parent_sounds",
        [132]
    ),
    request!(
        DefEndButtonBehavior,
        SettingsProvider,
        Integer,
        "def_end_button_behavior",
        [133]
    ),
    request!(
        DefWifiWakeupEnabled,
        SettingsProvider,
        Boolean,
        "def_wifi_wakeup_enabled",
        [142]
    ),
    request!(
        ConfigDefaultAutofillService,
        Framework,
        String,
        "config_defaultAutofillService",
        [143]
    ),
    request!(
        DefRestrictBackgroundData,
        SettingsProvider,
        Boolean,
        "def_restrict_background_data",
        [147]
    ),
    request!(
        DefBackupManagerConstants,
        SettingsProvider,
        String,
        "def_backup_manager_constants",
        [148]
    ),
    request!(
        DefMobileDataAlwaysOn,
        SettingsProvider,
        Boolean,
        "def_mobile_data_always_on",
        [149]
    ),
    request!(
        ConfigNotificationBadging,
        Framework,
        Boolean,
        "config_notificationBadging",
        [153]
    ),
    request!(
        DefBackupLocalTransportParameters,
        SettingsProvider,
        String,
        "def_backup_local_transport_parameters",
        [154]
    ),
    request!(
        DefZenDuration,
        SettingsProvider,
        Integer,
        "def_zen_duration",
        [156, 169]
    ),
    request!(
        DefBackupAgentTimeoutParameters,
        SettingsProvider,
        String,
        "def_backup_agent_timeout_parameters",
        [157]
    ),
    request!(
        DefMaxSoundTriggerDetectionServiceOpsPerDay,
        SettingsProvider,
        Integer,
        "def_max_sound_trigger_detection_service_ops_per_day",
        [160, 163]
    ),
    request!(
        DefSoundTriggerDetectionServiceOpTimeout,
        SettingsProvider,
        Integer,
        "def_sound_trigger_detection_service_op_timeout",
        [160]
    ),
    request!(
        DefVibrateWhenRinging,
        SettingsProvider,
        Boolean,
        "def_vibrate_when_ringing",
        [168]
    ),
    request!(
        DefChargingSoundsEnabled,
        SettingsProvider,
        Boolean,
        "def_charging_sounds_enabled",
        [170]
    ),
    request!(
        DefChargingVibrationEnabled,
        SettingsProvider,
        Boolean,
        "def_charging_vibration_enabled",
        [170]
    ),
    request!(
        DefLocationMode,
        SettingsProvider,
        Integer,
        "def_location_mode",
        [172]
    ),
    request!(
        DefAwareEnabled,
        SettingsProvider,
        Boolean,
        "def_aware_enabled",
        [177]
    ),
    request!(
        DefSkipGesture,
        SettingsProvider,
        Boolean,
        "def_skip_gesture",
        [178]
    ),
    request!(
        DefSilenceGesture,
        SettingsProvider,
        Boolean,
        "def_silence_gesture",
        [178]
    ),
    request!(
        DefAwareLockEnabled,
        SettingsProvider,
        Boolean,
        "def_aware_lock_enabled",
        [180]
    ),
    request!(
        DefWirelessChargingStartedSound,
        SettingsProvider,
        String,
        "def_wireless_charging_started_sound",
        [183]
    ),
    request!(
        DefChargingStartedSound,
        SettingsProvider,
        String,
        "def_charging_started_sound",
        [183]
    ),
    request!(
        ConfigNavBarInteractionMode,
        Framework,
        Integer,
        "config_navBarInteractionMode",
        [191, 198, 207]
    ),
    request!(
        ConfigBackGestureInset,
        Framework,
        DimensionPixelSize,
        "config_backGestureInset",
        [191]
    ),
    request!(
        ConfigMagnificationArea,
        Framework,
        Boolean,
        "config_magnification_area",
        [192]
    ),
    request!(
        DefAccessibilityMagnificationCapabilities,
        SettingsProvider,
        Integer,
        "def_accessibility_magnification_capabilities",
        [192]
    ),
    request!(
        DefSwipeBottomToNotificationEnabled,
        SettingsProvider,
        Boolean,
        "def_swipe_bottom_to_notification_enabled",
        [196]
    ),
    request!(
        DefOneHandedModeEnabled,
        SettingsProvider,
        Boolean,
        "def_one_handed_mode_enabled",
        [196]
    ),
    request!(
        DefEnableNonResizableMultiWindow,
        SettingsProvider,
        Boolean,
        "def_enable_non_resizable_multi_window",
        [197]
    ),
    request!(
        DefAccessibilityButtonMode,
        SettingsProvider,
        Integer,
        "def_accessibility_button_mode",
        [198]
    ),
    request!(
        DefOneHandedModeActivated,
        SettingsProvider,
        Boolean,
        "def_one_handed_mode_activated",
        [201]
    ),
    request!(
        DefWearableHotwordDetectionEnabled,
        SettingsProvider,
        Boolean,
        "def_wearable_hotwordDetectionEnabled",
        [203]
    ),
    request!(
        DefWearableSmartIlluminateEnabled,
        SettingsProvider,
        Boolean,
        "def_wearable_smartIlluminateEnabled",
        [203]
    ),
    request!(
        DefWearableOffChargerWifiUsageLimitMinutes,
        SettingsProvider,
        Integer,
        "def_wearable_offChargerWifiUsageLimitMinutes",
        [203]
    ),
    request!(
        DefWearableMuteWhenOffBodyEnabled,
        SettingsProvider,
        Boolean,
        "def_wearable_muteWhenOffBodyEnabled",
        [203]
    ),
    request!(
        DefWearableSideButtonPresent,
        SettingsProvider,
        Boolean,
        "def_wearable_sideButtonPresent",
        [203]
    ),
    request!(
        DefWearableAndroidWearVersion,
        SettingsProvider,
        String,
        "def_wearable_androidWearVersion",
        [203]
    ),
    request!(
        DefWearableLeSystemCapabilities,
        SettingsProvider,
        String,
        "def_wearable_leSystemCapabilities",
        [203]
    ),
    request!(
        DefWearableSystemCapabilities,
        SettingsProvider,
        String,
        "def_wearable_systemCapabilities",
        [203]
    ),
    request!(
        DefWearableMobileSignalDetectorAllowed,
        SettingsProvider,
        Boolean,
        "def_wearable_mobileSignalDetectorAllowed",
        [203]
    ),
    request!(
        DefWearableAmbientEnabled,
        SettingsProvider,
        Boolean,
        "def_wearable_ambientEnabled",
        [203]
    ),
    request!(
        DefWearableTiltToWakeEnabled,
        SettingsProvider,
        Boolean,
        "def_wearable_tiltToWakeEnabled",
        [203]
    ),
    request!(
        DefWearableTouchToWakeEnabled,
        SettingsProvider,
        Boolean,
        "def_wearable_touchToWakeEnabled",
        [203]
    ),
    request!(
        DefWearableTiltToBrightEnabled,
        SettingsProvider,
        Boolean,
        "def_wearable_tiltToBrightEnabled",
        [203]
    ),
    request!(
        ConfigEnableBurnInProtection,
        Framework,
        Boolean,
        "config_enableBurnInProtection",
        [203]
    ),
    request!(
        ConfigWearSysUiPackage,
        Framework,
        String,
        "config_wearSysUiPackage",
        [203]
    ),
    request!(
        ConfigWearSysUiMainActivity,
        Framework,
        String,
        "config_wearSysUiMainActivity",
        [203]
    ),
    request!(
        DefLockScreenShowQrCodeScanner,
        SettingsProvider,
        Boolean,
        "def_lock_screen_show_qr_code_scanner",
        [205]
    ),
    request!(
        DefApplyRampingRinger,
        SettingsProvider,
        Boolean,
        "def_apply_ramping_ringer",
        [206]
    ),
    request!(
        DefAirplaneModeRadios,
        SettingsProvider,
        String,
        "def_airplane_mode_radios",
        [215]
    ),
    request!(
        AirplaneModeToggleableRadios,
        SettingsProvider,
        String,
        "airplane_mode_toggleable_radios",
        [215]
    ),
    request!(
        ConfigEnabledCredentialProviderService,
        Framework,
        OptionalStringArray,
        "config_enabledCredentialProviderService",
        [216]
    ),
    request!(
        DefStatusBarVibrateIconEnabled,
        SettingsProvider,
        Integer,
        "def_statusBarVibrateIconEnabled",
        [217]
    ),
    request!(
        DefLockScreenShowOnlyUnseenNotifications,
        SettingsProvider,
        Boolean,
        "def_lock_screen_show_only_unseen_notifications",
        [217]
    ),
    request!(
        DefPairedDeviceLocationMode,
        SettingsProvider,
        Integer,
        "def_paired_device_location_mode",
        [217]
    ),
    request!(
        ConfigWearMediaControlsPackage,
        Framework,
        String,
        "config_wearMediaControlsPackage",
        [217]
    ),
    request!(
        ConfigWearMediaSessionsPackage,
        Framework,
        String,
        "config_wearMediaSessionsPackage",
        [217]
    ),
    request!(
        ConfigPrimaryCredentialProviderService,
        Framework,
        OptionalStringArray,
        "config_primaryCredentialProviderService",
        [219]
    ),
];

/// Primitive result after real `Resources` semantics have been applied.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SettingsUpgradeResourceValue {
    Boolean(bool),
    Integer(i32),
    String(String),
    StringArray(Vec<String>),
    DimensionPixelSize(i32),
    /// Only valid for the two framework arrays whose Java call catches `NotFoundException`.
    NotFound,
}

impl SettingsUpgradeResourceValue {
    fn kind_name(&self) -> &'static str {
        match self {
            Self::Boolean(_) => "boolean",
            Self::Integer(_) => "integer",
            Self::String(_) => "string",
            Self::StringArray(_) => "string-array",
            Self::DimensionPixelSize(_) => "dimension-pixel-size",
            Self::NotFound => "not-found",
        }
    }
}

/// Opaque identity of one enabled RRO/idmap retained by the real Overlay/Resources owner.
///
/// Paths are intentionally absent: SettingsProvider must not rediscover or load arbitrary idmaps.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct SettingsUpgradeOverlayIdentity {
    pub package_name: String,
    pub overlay_name: Option<String>,
    pub owner_token: u64,
}

/// Per-target overlay precedence at one owner generation.
///
/// Vector order is AssetManager order: the target precedes these entries and a later applicable
/// overlay wins over an earlier one. D04 must report the order installed for `user_id`; this owner
/// never sorts it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SettingsUpgradeOverlayChain {
    pub target: SettingsUpgradeResourceTarget,
    pub ordered_overlays: Vec<SettingsUpgradeOverlayIdentity>,
}

/// Generation identity of the real application resource graph used for every returned value.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SettingsUpgradeResourceGeneration {
    /// Opaque identity for the complete `ResTable_config`, not merely locale and density.
    pub configuration: u64,
    /// Ordered per-user OverlayManager state generation.
    pub overlays: u64,
    /// AssetManager/Resources graph generation after path redirection and cache invalidation.
    pub assets: u64,
    /// Package generation for framework-res.apk.
    pub framework_package: u64,
    /// Package generation for the SettingsProvider APK and splits.
    pub settings_provider_package: u64,
    /// Locale list used by the complete opaque configuration, retained for diagnostics.
    pub locale_tags: Vec<String>,
    /// Density used by `getDimensionPixelSize`; zero is retained as Android's default-density
    /// sentinel rather than rewritten.
    pub density_dpi: u16,
}

/// One resolved resource plus enough provenance to reject a wrong name, target, or RRO chain.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RawSettingsUpgradeResource {
    pub key: SettingsUpgradeResourceKey,
    pub target_package: String,
    pub resource_type: String,
    pub entry_name: String,
    pub selected_overlay: Option<SettingsUpgradeOverlayIdentity>,
    pub value: SettingsUpgradeResourceValue,
}

/// Atomic response produced only by the real D04 Resources owner.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RawSettingsUpgradeResourceSnapshot {
    pub user_id: i32,
    pub generation: SettingsUpgradeResourceGeneration,
    pub framework_overlays: SettingsUpgradeOverlayChain,
    pub settings_provider_overlays: SettingsUpgradeOverlayChain,
    pub resources: Vec<RawSettingsUpgradeResource>,
}

/// Narrow construction seam which D04 must implement over its real Resources/Overlay authority.
pub trait SettingsUpgradeResourceBridge: Send + Sync {
    /// Resolve the exact request list in one coherent application Resources generation.
    ///
    /// The implementation must not parse source XML. It must use compiled resources.arsc through
    /// the same AssetManager2 owner and full configuration used by the SettingsProvider process.
    /// It must take a single atomic owner snapshot: generations, ordered per-user overlay chains,
    /// selected overlay provenance, and values may not be assembled across invalidations.
    fn read_settings_upgrade_resources(
        &self,
        user_id: i32,
        requests: &[SettingsUpgradeResourceRequest],
    ) -> Result<RawSettingsUpgradeResourceSnapshot, String>;
}

/// Validated owner-local view consumed by UpgradeController's Rust translation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SettingsUpgradeResourceSnapshot {
    user_id: i32,
    generation: SettingsUpgradeResourceGeneration,
    framework_overlays: SettingsUpgradeOverlayChain,
    settings_provider_overlays: SettingsUpgradeOverlayChain,
    values: BTreeMap<SettingsUpgradeResourceKey, SettingsUpgradeResourceValue>,
}

impl SettingsUpgradeResourceSnapshot {
    /// Reads and validates one complete real-owner snapshot. No value fallback exists.
    pub fn read(
        bridge: &dyn SettingsUpgradeResourceBridge,
        user_id: i32,
    ) -> Result<Self, SettingsUpgradeResourceError> {
        if user_id < 0 {
            return Err(SettingsUpgradeResourceError::InvalidUser { user_id });
        }
        let raw = bridge
            .read_settings_upgrade_resources(user_id, SETTINGS_UPGRADE_RESOURCE_REQUESTS)
            .map_err(SettingsUpgradeResourceError::OwnerUnavailable)?;
        Self::validate(user_id, raw)
    }

    /// Re-reads after a successful OverlayManager mutation and rejects stale/cross-config output.
    ///
    /// Upgrade steps 176 and 191 mutate the framework overlay chain. A caller must replace its
    /// previous snapshot before reading any later resource. Failed overlay mutations retain the
    /// old snapshot, matching the Java branch which did not publish a new resource graph.
    pub fn read_after_overlay_update(
        bridge: &dyn SettingsUpgradeResourceBridge,
        previous: &Self,
        changed_target: SettingsUpgradeResourceTarget,
    ) -> Result<Self, SettingsUpgradeResourceError> {
        let next = Self::read(bridge, previous.user_id)?;
        if next.generation.configuration != previous.generation.configuration {
            return Err(
                SettingsUpgradeResourceError::ConfigurationChangedDuringOverlayUpdate {
                    before: previous.generation.configuration,
                    after: next.generation.configuration,
                },
            );
        }
        if next.generation.locale_tags != previous.generation.locale_tags
            || next.generation.density_dpi != previous.generation.density_dpi
        {
            return Err(
                SettingsUpgradeResourceError::ConfigurationDetailsChangedDuringOverlayUpdate,
            );
        }
        if next.generation.framework_package != previous.generation.framework_package
            || next.generation.settings_provider_package
                != previous.generation.settings_provider_package
        {
            return Err(SettingsUpgradeResourceError::PackageChangedDuringOverlayUpdate);
        }
        if next.generation.overlays <= previous.generation.overlays
            || next.generation.assets <= previous.generation.assets
        {
            return Err(SettingsUpgradeResourceError::StaleOverlayGeneration {
                previous_overlays: previous.generation.overlays,
                next_overlays: next.generation.overlays,
                previous_assets: previous.generation.assets,
                next_assets: next.generation.assets,
            });
        }
        if next.overlay_chain(changed_target) == previous.overlay_chain(changed_target) {
            return Err(SettingsUpgradeResourceError::OverlayChainUnchanged {
                target: changed_target,
            });
        }
        Ok(next)
    }

    pub fn user_id(&self) -> i32 {
        self.user_id
    }

    pub fn generation(&self) -> &SettingsUpgradeResourceGeneration {
        &self.generation
    }

    pub fn overlay_chain(
        &self,
        target: SettingsUpgradeResourceTarget,
    ) -> &SettingsUpgradeOverlayChain {
        match target {
            SettingsUpgradeResourceTarget::Framework => &self.framework_overlays,
            SettingsUpgradeResourceTarget::SettingsProvider => &self.settings_provider_overlays,
        }
    }

    pub fn value(&self, key: SettingsUpgradeResourceKey) -> &SettingsUpgradeResourceValue {
        // Validation guarantees every key exactly once.
        self.values.get(&key).expect("validated resource key")
    }

    fn validate(
        requested_user: i32,
        raw: RawSettingsUpgradeResourceSnapshot,
    ) -> Result<Self, SettingsUpgradeResourceError> {
        if raw.user_id != requested_user {
            return Err(SettingsUpgradeResourceError::WrongUser {
                requested: requested_user,
                returned: raw.user_id,
            });
        }
        for (name, value) in [
            ("configuration", raw.generation.configuration),
            ("overlay", raw.generation.overlays),
            ("assets", raw.generation.assets),
            ("framework package", raw.generation.framework_package),
            (
                "SettingsProvider package",
                raw.generation.settings_provider_package,
            ),
        ] {
            if value == 0 {
                return Err(SettingsUpgradeResourceError::InvalidGeneration { name });
            }
        }
        validate_overlay_chain(
            &raw.framework_overlays,
            SettingsUpgradeResourceTarget::Framework,
        )?;
        validate_overlay_chain(
            &raw.settings_provider_overlays,
            SettingsUpgradeResourceTarget::SettingsProvider,
        )?;

        let requests = SETTINGS_UPGRADE_RESOURCE_REQUESTS
            .iter()
            .map(|request| (request.key, request))
            .collect::<BTreeMap<_, _>>();
        if requests.len() != SETTINGS_UPGRADE_RESOURCE_REQUESTS.len() {
            return Err(SettingsUpgradeResourceError::InvalidInventory(
                "duplicate SettingsProvider request key",
            ));
        }

        let mut values = BTreeMap::new();
        for resource in raw.resources {
            let request = requests
                .get(&resource.key)
                .ok_or(SettingsUpgradeResourceError::UnexpectedResource { key: resource.key })?;
            if values.contains_key(&resource.key) {
                return Err(SettingsUpgradeResourceError::DuplicateResource { key: resource.key });
            }
            if resource.target_package != request.target.package_name()
                || resource.resource_type != resource_type(request.kind)
                || resource.entry_name != request.entry_name
            {
                return Err(SettingsUpgradeResourceError::WrongResourceIdentity {
                    key: resource.key,
                    expected: format!(
                        "{}:{}/{}",
                        request.target.package_name(),
                        resource_type(request.kind),
                        request.entry_name
                    ),
                    returned: format!(
                        "{}:{}/{}",
                        resource.target_package, resource.resource_type, resource.entry_name
                    ),
                });
            }
            validate_value(*request, &resource.value)?;
            if let Some(overlay) = resource.selected_overlay.as_ref() {
                let chain = match request.target {
                    SettingsUpgradeResourceTarget::Framework => &raw.framework_overlays,
                    SettingsUpgradeResourceTarget::SettingsProvider => {
                        &raw.settings_provider_overlays
                    }
                };
                if !chain.ordered_overlays.contains(overlay) {
                    return Err(
                        SettingsUpgradeResourceError::OverlayProvenanceOutsideChain {
                            key: resource.key,
                            overlay: overlay.clone(),
                        },
                    );
                }
            }
            values.insert(resource.key, resource.value);
        }
        for request in SETTINGS_UPGRADE_RESOURCE_REQUESTS {
            if !values.contains_key(&request.key) {
                return Err(SettingsUpgradeResourceError::MissingResource { key: request.key });
            }
        }

        Ok(Self {
            user_id: raw.user_id,
            generation: raw.generation,
            framework_overlays: raw.framework_overlays,
            settings_provider_overlays: raw.settings_provider_overlays,
            values,
        })
    }
}

fn resource_type(kind: SettingsUpgradeResourceKind) -> &'static str {
    match kind {
        SettingsUpgradeResourceKind::Boolean => "bool",
        SettingsUpgradeResourceKind::Integer => "integer",
        SettingsUpgradeResourceKind::String => "string",
        SettingsUpgradeResourceKind::OptionalStringArray => "array",
        SettingsUpgradeResourceKind::DimensionPixelSize => "dimen",
    }
}

fn validate_value(
    request: SettingsUpgradeResourceRequest,
    value: &SettingsUpgradeResourceValue,
) -> Result<(), SettingsUpgradeResourceError> {
    let valid = matches!(
        (request.kind, value),
        (
            SettingsUpgradeResourceKind::Boolean,
            SettingsUpgradeResourceValue::Boolean(_)
        ) | (
            SettingsUpgradeResourceKind::Integer,
            SettingsUpgradeResourceValue::Integer(_)
        ) | (
            SettingsUpgradeResourceKind::String,
            SettingsUpgradeResourceValue::String(_)
        ) | (
            SettingsUpgradeResourceKind::OptionalStringArray,
            SettingsUpgradeResourceValue::StringArray(_)
        ) | (
            SettingsUpgradeResourceKind::OptionalStringArray,
            SettingsUpgradeResourceValue::NotFound
        ) | (
            SettingsUpgradeResourceKind::DimensionPixelSize,
            SettingsUpgradeResourceValue::DimensionPixelSize(_)
        )
    );
    if valid {
        Ok(())
    } else {
        Err(SettingsUpgradeResourceError::WrongResourceType {
            key: request.key,
            expected: request.kind,
            returned: value.kind_name(),
        })
    }
}

fn validate_overlay_chain(
    chain: &SettingsUpgradeOverlayChain,
    expected_target: SettingsUpgradeResourceTarget,
) -> Result<(), SettingsUpgradeResourceError> {
    if chain.target != expected_target {
        return Err(SettingsUpgradeResourceError::WrongOverlayTarget {
            expected: expected_target,
            returned: chain.target,
        });
    }
    let mut identities = BTreeSet::new();
    for overlay in &chain.ordered_overlays {
        if overlay.package_name.is_empty() || overlay.owner_token == 0 {
            return Err(SettingsUpgradeResourceError::InvalidOverlayIdentity {
                target: expected_target,
            });
        }
        let identity = (&overlay.package_name, &overlay.overlay_name);
        if !identities.insert(identity) {
            return Err(SettingsUpgradeResourceError::DuplicateOverlayIdentity {
                target: expected_target,
                overlay: overlay.clone(),
            });
        }
    }
    Ok(())
}

#[derive(Debug, Eq, PartialEq)]
pub enum SettingsUpgradeResourceError {
    InvalidUser {
        user_id: i32,
    },
    OwnerUnavailable(String),
    WrongUser {
        requested: i32,
        returned: i32,
    },
    InvalidGeneration {
        name: &'static str,
    },
    InvalidInventory(&'static str),
    WrongOverlayTarget {
        expected: SettingsUpgradeResourceTarget,
        returned: SettingsUpgradeResourceTarget,
    },
    InvalidOverlayIdentity {
        target: SettingsUpgradeResourceTarget,
    },
    DuplicateOverlayIdentity {
        target: SettingsUpgradeResourceTarget,
        overlay: SettingsUpgradeOverlayIdentity,
    },
    UnexpectedResource {
        key: SettingsUpgradeResourceKey,
    },
    DuplicateResource {
        key: SettingsUpgradeResourceKey,
    },
    MissingResource {
        key: SettingsUpgradeResourceKey,
    },
    WrongResourceIdentity {
        key: SettingsUpgradeResourceKey,
        expected: String,
        returned: String,
    },
    WrongResourceType {
        key: SettingsUpgradeResourceKey,
        expected: SettingsUpgradeResourceKind,
        returned: &'static str,
    },
    OverlayProvenanceOutsideChain {
        key: SettingsUpgradeResourceKey,
        overlay: SettingsUpgradeOverlayIdentity,
    },
    ConfigurationChangedDuringOverlayUpdate {
        before: u64,
        after: u64,
    },
    ConfigurationDetailsChangedDuringOverlayUpdate,
    PackageChangedDuringOverlayUpdate,
    StaleOverlayGeneration {
        previous_overlays: u64,
        next_overlays: u64,
        previous_assets: u64,
        next_assets: u64,
    },
    OverlayChainUnchanged {
        target: SettingsUpgradeResourceTarget,
    },
}

impl fmt::Display for SettingsUpgradeResourceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidUser { user_id } => {
                write!(formatter, "Settings upgrade requires a concrete user, got {user_id}")
            }
            Self::OwnerUnavailable(detail) => {
                write!(formatter, "D04 Resources owner could not create upgrade snapshot: {detail}")
            }
            Self::WrongUser { requested, returned } => write!(
                formatter,
                "D04 Resources owner returned user {returned} for requested user {requested}"
            ),
            Self::InvalidGeneration { name } => {
                write!(formatter, "D04 Resources owner returned zero {name} generation")
            }
            Self::InvalidInventory(detail) => formatter.write_str(detail),
            Self::WrongOverlayTarget { expected, returned } => write!(
                formatter,
                "overlay chain target is {returned:?}, expected {expected:?}"
            ),
            Self::InvalidOverlayIdentity { target } => {
                write!(formatter, "{target:?} overlay chain contains an invalid identity")
            }
            Self::DuplicateOverlayIdentity { target, overlay } => write!(
                formatter,
                "{target:?} overlay chain repeats {overlay:?}"
            ),
            Self::UnexpectedResource { key } => {
                write!(formatter, "D04 Resources owner returned unexpected {key:?}")
            }
            Self::DuplicateResource { key } => {
                write!(formatter, "D04 Resources owner returned duplicate {key:?}")
            }
            Self::MissingResource { key } => {
                write!(formatter, "D04 Resources owner omitted required {key:?}")
            }
            Self::WrongResourceIdentity {
                key,
                expected,
                returned,
            } => write!(
                formatter,
                "D04 Resources owner mapped {key:?} to {returned}, expected {expected}"
            ),
            Self::WrongResourceType {
                key,
                expected,
                returned,
            } => write!(
                formatter,
                "D04 Resources owner returned {returned} for {key:?}, expected {expected:?}"
            ),
            Self::OverlayProvenanceOutsideChain { key, overlay } => write!(
                formatter,
                "{key:?} selected overlay {overlay:?} outside its ordered target chain"
            ),
            Self::ConfigurationChangedDuringOverlayUpdate { before, after } => write!(
                formatter,
                "resource configuration changed from {before} to {after} during overlay update"
            ),
            Self::ConfigurationDetailsChangedDuringOverlayUpdate => formatter.write_str(
                "resource locale or density changed without a configuration generation change",
            ),
            Self::PackageChangedDuringOverlayUpdate => formatter.write_str(
                "framework or SettingsProvider package changed during overlay update",
            ),
            Self::StaleOverlayGeneration {
                previous_overlays,
                next_overlays,
                previous_assets,
                next_assets,
            } => write!(
                formatter,
                "overlay refresh did not advance both generations (overlay {previous_overlays}->{next_overlays}, assets {previous_assets}->{next_assets})"
            ),
            Self::OverlayChainUnchanged { target } => write!(
                formatter,
                "successful overlay refresh did not change the {target:?} chain"
            ),
        }
    }
}

impl std::error::Error for SettingsUpgradeResourceError {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct Bridge {
        snapshots: Mutex<Vec<RawSettingsUpgradeResourceSnapshot>>,
    }

    impl SettingsUpgradeResourceBridge for Bridge {
        fn read_settings_upgrade_resources(
            &self,
            _user_id: i32,
            requests: &[SettingsUpgradeResourceRequest],
        ) -> Result<RawSettingsUpgradeResourceSnapshot, String> {
            assert_eq!(requests, SETTINGS_UPGRADE_RESOURCE_REQUESTS);
            let mut snapshots = self.snapshots.lock().unwrap();
            if snapshots.is_empty() {
                return Err("fixture exhausted".to_owned());
            }
            Ok(snapshots.remove(0))
        }
    }

    fn overlay(package_name: &str, owner_token: u64) -> SettingsUpgradeOverlayIdentity {
        SettingsUpgradeOverlayIdentity {
            package_name: package_name.to_owned(),
            overlay_name: None,
            owner_token,
        }
    }

    fn value(request: SettingsUpgradeResourceRequest) -> SettingsUpgradeResourceValue {
        match request.kind {
            SettingsUpgradeResourceKind::Boolean => SettingsUpgradeResourceValue::Boolean(
                request.key == SettingsUpgradeResourceKey::DefDoubleTapToWake,
            ),
            SettingsUpgradeResourceKind::Integer => SettingsUpgradeResourceValue::Integer(37),
            SettingsUpgradeResourceKind::String => {
                SettingsUpgradeResourceValue::String(format!("resolved-{}", request.entry_name))
            }
            SettingsUpgradeResourceKind::OptionalStringArray => {
                SettingsUpgradeResourceValue::StringArray(vec![format!(
                    "resolved-{}",
                    request.entry_name
                )])
            }
            SettingsUpgradeResourceKind::DimensionPixelSize => {
                SettingsUpgradeResourceValue::DimensionPixelSize(29)
            }
        }
    }

    fn snapshot(
        overlay_generation: u64,
        assets_generation: u64,
        framework_overlays: Vec<SettingsUpgradeOverlayIdentity>,
    ) -> RawSettingsUpgradeResourceSnapshot {
        RawSettingsUpgradeResourceSnapshot {
            user_id: 10,
            generation: SettingsUpgradeResourceGeneration {
                configuration: 7,
                overlays: overlay_generation,
                assets: assets_generation,
                framework_package: 3,
                settings_provider_package: 4,
                locale_tags: vec!["en-US".to_owned()],
                density_dpi: 420,
            },
            framework_overlays: SettingsUpgradeOverlayChain {
                target: SettingsUpgradeResourceTarget::Framework,
                ordered_overlays: framework_overlays,
            },
            settings_provider_overlays: SettingsUpgradeOverlayChain {
                target: SettingsUpgradeResourceTarget::SettingsProvider,
                ordered_overlays: vec![overlay("com.test.settings.overlay", 20)],
            },
            resources: SETTINGS_UPGRADE_RESOURCE_REQUESTS
                .iter()
                .map(|request| RawSettingsUpgradeResource {
                    key: request.key,
                    target_package: request.target.package_name().to_owned(),
                    resource_type: resource_type(request.kind).to_owned(),
                    entry_name: request.entry_name.to_owned(),
                    selected_overlay: None,
                    value: value(*request),
                })
                .collect(),
        }
    }

    #[test]
    fn inventory_covers_every_requested_aosp_upgrade_step() {
        let actual = SETTINGS_UPGRADE_RESOURCE_REQUESTS
            .iter()
            .flat_map(|request| request.upgrade_from_versions.iter().copied())
            .collect::<BTreeSet<_>>();
        let expected = [
            119, 121, 122, 123, 124, 129, 131, 132, 133, 142, 143, 147, 148, 149, 153, 154, 156,
            157, 160, 163, 168, 169, 170, 172, 177, 178, 180, 183, 191, 192, 196, 197, 198, 201,
            203, 205, 206, 207, 215, 216, 217, 219,
        ]
        .into_iter()
        .collect();
        assert_eq!(actual, expected);
    }

    #[test]
    fn complete_snapshot_preserves_v119_value_and_generation() {
        let bridge = Bridge {
            snapshots: Mutex::new(vec![snapshot(8, 9, vec![overlay("android.test", 10)])]),
        };
        let result = SettingsUpgradeResourceSnapshot::read(&bridge, 10).unwrap();
        assert_eq!(result.user_id(), 10);
        assert_eq!(result.generation().locale_tags, vec!["en-US".to_owned()]);
        assert_eq!(result.generation().density_dpi, 420);
        assert_eq!(
            result.value(SettingsUpgradeResourceKey::DefDoubleTapToWake),
            &SettingsUpgradeResourceValue::Boolean(true)
        );
    }

    #[test]
    fn only_source_optional_arrays_may_be_not_found() {
        let mut raw = snapshot(8, 9, Vec::new());
        for resource in &mut raw.resources {
            if matches!(
                resource.key,
                SettingsUpgradeResourceKey::ConfigEnabledCredentialProviderService
                    | SettingsUpgradeResourceKey::ConfigPrimaryCredentialProviderService
            ) {
                resource.value = SettingsUpgradeResourceValue::NotFound;
            }
        }
        let bridge = Bridge {
            snapshots: Mutex::new(vec![raw]),
        };
        assert!(SettingsUpgradeResourceSnapshot::read(&bridge, 10).is_ok());

        let mut raw = snapshot(8, 9, Vec::new());
        raw.resources[0].value = SettingsUpgradeResourceValue::NotFound;
        let bridge = Bridge {
            snapshots: Mutex::new(vec![raw]),
        };
        assert!(matches!(
            SettingsUpgradeResourceSnapshot::read(&bridge, 10),
            Err(SettingsUpgradeResourceError::WrongResourceType { .. })
        ));
    }

    #[test]
    fn incomplete_or_wrong_target_snapshot_fails_closed() {
        let mut missing = snapshot(8, 9, Vec::new());
        missing.resources.pop();
        let bridge = Bridge {
            snapshots: Mutex::new(vec![missing]),
        };
        assert!(matches!(
            SettingsUpgradeResourceSnapshot::read(&bridge, 10),
            Err(SettingsUpgradeResourceError::MissingResource { .. })
        ));

        let mut wrong_target = snapshot(8, 9, Vec::new());
        wrong_target.resources[0].target_package = FRAMEWORK_PACKAGE.to_owned();
        let bridge = Bridge {
            snapshots: Mutex::new(vec![wrong_target]),
        };
        assert!(matches!(
            SettingsUpgradeResourceSnapshot::read(&bridge, 10),
            Err(SettingsUpgradeResourceError::WrongResourceIdentity { .. })
        ));
    }

    #[test]
    fn overlay_refresh_requires_new_asset_generation_and_changed_ordered_chain() {
        let first = snapshot(8, 9, vec![overlay("android.first", 10)]);
        let stale = snapshot(8, 9, vec![overlay("android.second", 11)]);
        let bridge = Bridge {
            snapshots: Mutex::new(vec![first, stale]),
        };
        let previous = SettingsUpgradeResourceSnapshot::read(&bridge, 10).unwrap();
        assert!(matches!(
            SettingsUpgradeResourceSnapshot::read_after_overlay_update(
                &bridge,
                &previous,
                SettingsUpgradeResourceTarget::Framework,
            ),
            Err(SettingsUpgradeResourceError::StaleOverlayGeneration { .. })
        ));

        let first = snapshot(8, 9, vec![overlay("android.first", 10)]);
        let changed = snapshot(
            10,
            11,
            vec![
                overlay("android.first-in-precedence", 11),
                overlay("android.last-wins", 12),
            ],
        );
        let bridge = Bridge {
            snapshots: Mutex::new(vec![first, changed]),
        };
        let previous = SettingsUpgradeResourceSnapshot::read(&bridge, 10).unwrap();
        let next = SettingsUpgradeResourceSnapshot::read_after_overlay_update(
            &bridge,
            &previous,
            SettingsUpgradeResourceTarget::Framework,
        )
        .unwrap();
        assert_eq!(next.generation().overlays, 10);
        let ordered = &next
            .overlay_chain(SettingsUpgradeResourceTarget::Framework)
            .ordered_overlays;
        assert_eq!(ordered[0].package_name, "android.first-in-precedence");
        assert_eq!(ordered[1].package_name, "android.last-wins");
    }

    #[test]
    fn overlay_refresh_rejects_mixed_configuration_or_package_generations() {
        let first = snapshot(8, 9, vec![overlay("android.first", 10)]);
        let mut mixed_configuration = snapshot(10, 11, vec![overlay("android.second", 11)]);
        mixed_configuration.generation.locale_tags = vec!["de-DE".to_owned()];
        let bridge = Bridge {
            snapshots: Mutex::new(vec![first, mixed_configuration]),
        };
        let previous = SettingsUpgradeResourceSnapshot::read(&bridge, 10).unwrap();
        assert!(matches!(
            SettingsUpgradeResourceSnapshot::read_after_overlay_update(
                &bridge,
                &previous,
                SettingsUpgradeResourceTarget::Framework,
            ),
            Err(SettingsUpgradeResourceError::ConfigurationDetailsChangedDuringOverlayUpdate)
        ));

        let first = snapshot(8, 9, vec![overlay("android.first", 10)]);
        let mut mixed_package = snapshot(10, 11, vec![overlay("android.second", 11)]);
        mixed_package.generation.framework_package = 12;
        let bridge = Bridge {
            snapshots: Mutex::new(vec![first, mixed_package]),
        };
        let previous = SettingsUpgradeResourceSnapshot::read(&bridge, 10).unwrap();
        assert!(matches!(
            SettingsUpgradeResourceSnapshot::read_after_overlay_update(
                &bridge,
                &previous,
                SettingsUpgradeResourceTarget::Framework,
            ),
            Err(SettingsUpgradeResourceError::PackageChangedDuringOverlayUpdate)
        ));
    }

    #[test]
    fn duplicate_overlay_identifier_fails_even_if_owner_tokens_differ() {
        let raw = snapshot(
            8,
            9,
            vec![overlay("android.same", 10), overlay("android.same", 11)],
        );
        let bridge = Bridge {
            snapshots: Mutex::new(vec![raw]),
        };
        assert!(matches!(
            SettingsUpgradeResourceSnapshot::read(&bridge, 10),
            Err(SettingsUpgradeResourceError::DuplicateOverlayIdentity { .. })
        ));
    }
}
