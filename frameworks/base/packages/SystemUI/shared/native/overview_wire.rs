// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless wire for the original SystemUI shared recents interfaces.
//! Bundle, Binder identity and each service's state stay in their original owners.
use binder::binder_impl::{BorrowedParcel, FIRST_CALL_TRANSACTION, FLAG_ONEWAY};
use binder::SpIBinder;
use native_binder_failure_sdk::{BinderTransactionFailure, write_int};
use native_bundle_object_client::Bundle;
use native_graphics_region_sdk::Region;
use native_handler_runtime::CallbackFailure;
use native_motion_event_client::{BorrowedMotionEvent, MotionEvent};

/// Original IOverviewProxy interface token.
pub const OVERVIEW_DESCRIPTOR: &str = "com.android.systemui.shared.recents.IOverviewProxy";
/// Original ISystemUiProxy interface token.
pub const SYSTEM_UI_DESCRIPTOR: &str = "com.android.systemui.shared.recents.ISystemUiProxy";

/// Field names in QuickStepContract, retaining the actual nullable Binder values.
pub const EXTRA_SYSTEM_UI_PROXY: &str = "extra_sysui_proxy";
/// Window corner radius in pixels.
pub const EXTRA_WINDOW_CORNER_RADIUS: &str = "extra_window_corner_radius";
/// Whether the product supports rounded window corners.
pub const EXTRA_SUPPORTS_WINDOW_CORNERS: &str = "extra_supports_window_corners";
/// Binder for the original SystemUI unlock animation controller.
pub const EXTRA_UNLOCK_ANIMATION: &str = "unlock_animation";
/// Binder for the optional original unfold animation forwarder.
pub const EXTRA_UNFOLD_ANIMATION: &str = "extra_unfold_animation";

const OVERVIEW_TOGGLE: u32 = FIRST_CALL_TRANSACTION + 6;
const OVERVIEW_SHOWN: u32 = FIRST_CALL_TRANSACTION + 7;
const OVERVIEW_HIDDEN: u32 = FIRST_CALL_TRANSACTION + 8;
const ACTIVE_NAV_BAR_REGION: u32 = FIRST_CALL_TRANSACTION + 11;
const INITIALIZE: u32 = FIRST_CALL_TRANSACTION + 12;
const ASSISTANT_AVAILABLE: u32 = FIRST_CALL_TRANSACTION + 13;
const ASSISTANT_VISIBILITY: u32 = FIRST_CALL_TRANSACTION + 14;
const SYSTEM_UI_STATE: u32 = FIRST_CALL_TRANSACTION + 16;
const ROTATION_PROPOSAL: u32 = FIRST_CALL_TRANSACTION + 18;
const DISABLE: u32 = FIRST_CALL_TRANSACTION + 19;
const BAR_ATTRIBUTES: u32 = FIRST_CALL_TRANSACTION + 20;
const SCREEN_TURNED_ON: u32 = FIRST_CALL_TRANSACTION + 21;
const NAV_BUTTONS_DARK: u32 = FIRST_CALL_TRANSACTION + 22;
const SCREEN_TURNING_ON: u32 = FIRST_CALL_TRANSACTION + 23;
const SCREEN_TURNING_OFF: u32 = FIRST_CALL_TRANSACTION + 24;
const STAGE_SPLIT: u32 = FIRST_CALL_TRANSACTION + 25;
const TASKBAR_TOGGLED: u32 = FIRST_CALL_TRANSACTION + 27;

/// Transaction metadata for the original IOverviewProxy Stub.
pub const OVERVIEW_METHODS: &[(u32, &str, &str)] = &[
    (OVERVIEW_TOGGLE, "onOverviewToggle", "AIDL::java::IOverviewProxy::onOverviewToggle::server"),
    (OVERVIEW_SHOWN, "onOverviewShown", "AIDL::java::IOverviewProxy::onOverviewShown::server"),
    (OVERVIEW_HIDDEN, "onOverviewHidden", "AIDL::java::IOverviewProxy::onOverviewHidden::server"),
    (ACTIVE_NAV_BAR_REGION, "onActiveNavBarRegionChanges", "AIDL::java::IOverviewProxy::onActiveNavBarRegionChanges::server"),
    (INITIALIZE, "onInitialize", "AIDL::java::IOverviewProxy::onInitialize::server"),
    (ASSISTANT_AVAILABLE, "onAssistantAvailable", "AIDL::java::IOverviewProxy::onAssistantAvailable::server"),
    (ASSISTANT_VISIBILITY, "onAssistantVisibilityChanged", "AIDL::java::IOverviewProxy::onAssistantVisibilityChanged::server"),
    (SYSTEM_UI_STATE, "onSystemUiStateChanged", "AIDL::java::IOverviewProxy::onSystemUiStateChanged::server"),
    (ROTATION_PROPOSAL, "onRotationProposal", "AIDL::java::IOverviewProxy::onRotationProposal::server"),
    (DISABLE, "disable", "AIDL::java::IOverviewProxy::disable::server"),
    (BAR_ATTRIBUTES, "onSystemBarAttributesChanged", "AIDL::java::IOverviewProxy::onSystemBarAttributesChanged::server"),
    (SCREEN_TURNED_ON, "onScreenTurnedOn", "AIDL::java::IOverviewProxy::onScreenTurnedOn::server"),
    (NAV_BUTTONS_DARK, "onNavButtonsDarkIntensityChanged", "AIDL::java::IOverviewProxy::onNavButtonsDarkIntensityChanged::server"),
    (SCREEN_TURNING_ON, "onScreenTurningOn", "AIDL::java::IOverviewProxy::onScreenTurningOn::server"),
    (SCREEN_TURNING_OFF, "onScreenTurningOff", "AIDL::java::IOverviewProxy::onScreenTurningOff::server"),
    (STAGE_SPLIT, "enterStageSplitFromRunningApp", "AIDL::java::IOverviewProxy::enterStageSplitFromRunningApp::server"),
    (TASKBAR_TOGGLED, "onTaskbarToggled", "AIDL::java::IOverviewProxy::onTaskbarToggled::server"),
];

/// Ordinary one-way callbacks on the original Launcher peer.
pub enum OverviewEvent {
    /// Toggle Overview from the current state.
    Toggle,
    /// Show Overview, optionally via the keyboard path.
    Show {
        /// The request originated from Alt-Tab.
        from_alt_tab: bool,
    },
    /// Hide Overview.
    Hide {
        /// The request originated from Alt-Tab.
        from_alt_tab: bool,
        /// The request originated from the Home key.
        from_home: bool,
    },
    /// SystemUI navigation buttons' current exact touchable region.
    ActiveNavBarRegion(Option<Region>),
    /// Install the Binder endpoints and other original initialization parameters.
    Initialize(Option<Bundle>),
    /// Deliver assistant availability and the current Home-button behavior.
    AssistantAvailable {
        /// Whether the assistant is currently available.
        available: bool,
        /// Whether a long press on Home can start the assistant.
        long_press_home_enabled: bool,
    },
    /// Fraction of the assistant UI which is visible.
    AssistantVisibility(f32),
    /// Current QuickStepContract system UI bitmask.
    SystemUiState(i32),
    /// Proposed display rotation.
    RotationProposal {
        /// Rotation value from Surface.
        rotation: i32,
        /// Whether the proposal can be shown.
        valid: bool,
    },
    /// Current StatusBarManager disable flags for the specified display.
    Disable {
        /// Display associated with the flags.
        display: i32,
        /// First disable mask.
        first: i32,
        /// Second disable mask.
        second: i32,
        /// Whether to animate the change.
        animate: bool,
    },
    /// Change in the insets behavior of the system bars.
    SystemBarAttributes {
        /// Display associated with the system bars.
        display: i32,
        /// WindowInsetsController behavior.
        behavior: i32,
    },
    /// The screen is ready to be used.
    ScreenTurnedOn,
    /// Desired tint intensity for the navigation buttons.
    NavButtonsDarkIntensity(f32),
    /// The screen has started turning on.
    ScreenTurningOn,
    /// The screen has started turning off.
    ScreenTurningOff,
    /// Start a stage split from the running application.
    StageSplit {
        /// Place the running app at the left or top.
        left_or_top: bool,
    },
    /// The keyboard shortcut requests a taskbar stash toggle.
    TaskbarToggled,
}

impl OverviewEvent {
    /// Explicit transaction numbers from IOverviewProxy.aidl.
    pub fn transaction(&self) -> u32 {
        match self {
            Self::Toggle => OVERVIEW_TOGGLE,
            Self::Show { .. } => OVERVIEW_SHOWN,
            Self::Hide { .. } => OVERVIEW_HIDDEN,
            Self::ActiveNavBarRegion(_) => ACTIVE_NAV_BAR_REGION,
            Self::Initialize(_) => INITIALIZE,
            Self::AssistantAvailable { .. } => ASSISTANT_AVAILABLE,
            Self::AssistantVisibility(_) => ASSISTANT_VISIBILITY,
            Self::SystemUiState(_) => SYSTEM_UI_STATE,
            Self::RotationProposal { .. } => ROTATION_PROPOSAL,
            Self::Disable { .. } => DISABLE,
            Self::SystemBarAttributes { .. } => BAR_ATTRIBUTES,
            Self::ScreenTurnedOn => SCREEN_TURNED_ON,
            Self::NavButtonsDarkIntensity(_) => NAV_BUTTONS_DARK,
            Self::ScreenTurningOn => SCREEN_TURNING_ON,
            Self::ScreenTurningOff => SCREEN_TURNING_OFF,
            Self::StageSplit { .. } => STAGE_SPLIT,
            Self::TaskbarToggled => TASKBAR_TOGGLED,
        }
    }

    /// Sends the original one-way transaction with the same Bundle writer and interface token.
    pub fn send(&self, peer: &SpIBinder) -> Result<(), BinderTransactionFailure> {
        one_way(peer, OVERVIEW_DESCRIPTOR, self.transaction(), |mut parcel| {
            use OverviewEvent::*;
            match self {
                Show { from_alt_tab } => write_int(&mut parcel, i32::from(*from_alt_tab)),
                Hide { from_alt_tab, from_home } => {
                    write_int(&mut parcel, i32::from(*from_alt_tab))?;
                    write_int(&mut parcel, i32::from(*from_home))
                }
                ActiveNavBarRegion(region) => {
                    write_int(&mut parcel, i32::from(region.is_some()))?;
                    if let Some(region) = region {
                        region.write_to_parcel(&mut parcel, 0)?;
                    }
                    Ok(())
                }
                Initialize(bundle) => {
                    write_int(&mut parcel, i32::from(bundle.is_some()))?;
                    if let Some(bundle) = bundle {
                        Bundle::write_nullable_typed(&mut parcel, Some(bundle))?;
                    }
                    Ok(())
                }
                AssistantAvailable { available, long_press_home_enabled } => {
                    write_int(&mut parcel, i32::from(*available))?;
                    write_int(&mut parcel, i32::from(*long_press_home_enabled))
                }
                AssistantVisibility(value) | NavButtonsDarkIntensity(value) =>
                    write_int(&mut parcel, value.to_bits() as i32),
                SystemUiState(value) => write_int(&mut parcel, *value),
                RotationProposal { rotation, valid } => {
                    write_int(&mut parcel, *rotation)?;
                    write_int(&mut parcel, i32::from(*valid))
                }
                Disable { display, first, second, animate } => {
                    write_int(&mut parcel, *display)?;
                    write_int(&mut parcel, *first)?;
                    write_int(&mut parcel, *second)?;
                    write_int(&mut parcel, i32::from(*animate))
                }
                SystemBarAttributes { display, behavior } => {
                    write_int(&mut parcel, *display)?;
                    write_int(&mut parcel, *behavior)
                }
                StageSplit { left_or_top } => write_int(&mut parcel, i32::from(*left_or_top)),
                Toggle | ScreenTurnedOn | ScreenTurningOn | ScreenTurningOff | TaskbarToggled => Ok(()),
            }
        })
    }

    /// Original receiver-side decoding and trailing-data guard.
    pub fn read(code: u32, parcel: &BorrowedParcel<'_>) -> Result<Option<Self>, CallbackFailure> {
        let int = || read_int(parcel);
        let boolean = || int() != 0;
        let float = || f32::from_bits(int() as u32);
        let value = match code {
            OVERVIEW_TOGGLE => Self::Toggle,
            OVERVIEW_SHOWN => Self::Show { from_alt_tab: boolean() },
            OVERVIEW_HIDDEN => Self::Hide { from_alt_tab: boolean(), from_home: boolean() },
            ACTIVE_NAV_BAR_REGION => Self::ActiveNavBarRegion(if boolean() {
                Some(Region::read_from_parcel(parcel)?)
            } else { None }),
            INITIALIZE => Self::Initialize(if boolean() {
                Bundle::read_nullable(parcel).map_err(parcel_failure)?
            } else { None }),
            ASSISTANT_AVAILABLE => Self::AssistantAvailable { available: boolean(), long_press_home_enabled: boolean() },
            ASSISTANT_VISIBILITY => Self::AssistantVisibility(float()),
            SYSTEM_UI_STATE => Self::SystemUiState(int()),
            ROTATION_PROPOSAL => Self::RotationProposal { rotation: int(), valid: boolean() },
            DISABLE => Self::Disable { display: int(), first: int(), second: int(), animate: boolean() },
            BAR_ATTRIBUTES => Self::SystemBarAttributes { display: int(), behavior: int() },
            SCREEN_TURNED_ON => Self::ScreenTurnedOn,
            NAV_BUTTONS_DARK => Self::NavButtonsDarkIntensity(float()),
            SCREEN_TURNING_ON => Self::ScreenTurningOn,
            SCREEN_TURNING_OFF => Self::ScreenTurningOff,
            STAGE_SPLIT => Self::StageSplit { left_or_top: boolean() },
            TASKBAR_TOGGLED => Self::TaskbarToggled,
            _ => return Ok(None),
        };
        if !matches!(value, Self::Toggle | Self::ScreenTurnedOn | Self::ScreenTurningOn
            | Self::ScreenTurningOff | Self::TaskbarToggled) {
            native_binder_failure_sdk::enforce_no_data_avail(parcel)?;
        }
        Ok(Some(value))
    }
}

const START_SCREEN_PINNING: u32 = FIRST_CALL_TRANSACTION + 1;
const REPORT_OVERVIEW_SHOWN: u32 = FIRST_CALL_TRANSACTION + 6;
const STATUS_BAR_MOTION: u32 = FIRST_CALL_TRANSACTION + 9;
const PRIORITIZED_ROTATION: u32 = FIRST_CALL_TRANSACTION + 25;
const BACK_PRESSED: u32 = FIRST_CALL_TRANSACTION + 44;
const HOME_ROTATION_ENABLED: u32 = FIRST_CALL_TRANSACTION + 45;
const TASKBAR_STATUS: u32 = FIRST_CALL_TRANSACTION + 47;
const TASKBAR_AUTOHIDE_SUSPEND: u32 = FIRST_CALL_TRANSACTION + 48;

/// Transaction metadata for the original ISystemUiProxy Stub.
pub const SYSTEM_UI_METHODS: &[(u32, &str, &str)] = &[
    (START_SCREEN_PINNING, "startScreenPinning", "AIDL::java::ISystemUiProxy::startScreenPinning::server"),
    (REPORT_OVERVIEW_SHOWN, "onOverviewShown", "AIDL::java::ISystemUiProxy::onOverviewShown::server"),
    (STATUS_BAR_MOTION, "onStatusBarMotionEvent", "AIDL::java::ISystemUiProxy::onStatusBarMotionEvent::server"),
    (PRIORITIZED_ROTATION, "notifyPrioritizedRotation", "AIDL::java::ISystemUiProxy::notifyPrioritizedRotation::server"),
    (BACK_PRESSED, "onBackPressed", "AIDL::java::ISystemUiProxy::onBackPressed::server"),
    (HOME_ROTATION_ENABLED, "setHomeRotationEnabled", "AIDL::java::ISystemUiProxy::setHomeRotationEnabled::server"),
    (TASKBAR_STATUS, "notifyTaskbarStatus", "AIDL::java::ISystemUiProxy::notifyTaskbarStatus::server"),
    (TASKBAR_AUTOHIDE_SUSPEND, "notifyTaskbarAutohideSuspend", "AIDL::java::ISystemUiProxy::notifyTaskbarAutohideSuspend::server"),
];

/// Selected one-way callbacks on the original SystemUI peer.
pub enum SystemUiEvent {
    /// Request screen pinning for this task id.
    StartScreenPinning(i32),
    /// Notify SystemUI that Overview is visible.
    OverviewShown {
        /// Overview was shown from Home.
        from_home: bool,
    },
    /// MotionEvent parcel from the active Launcher touch dispatch.
    StatusBarMotion(Option<MotionEvent>),
    /// Rotation to prioritize while Overview controls the transition.
    PrioritizedRotation(i32),
    /// Request the original synthetic Back key pair.
    BackPressed,
    /// Whether the launcher allows Home rotation.
    HomeRotationEnabled(bool),
    /// Change in the taskbar visibility and stash state.
    TaskbarStatus {
        /// Whether the taskbar is visible.
        visible: bool,
        /// Whether the taskbar is stashed.
        stashed: bool,
    },
    /// Whether taskbar auto-hide is suspended.
    TaskbarAutohideSuspend(bool),
}

impl SystemUiEvent {
    /// Explicit transaction numbers from ISystemUiProxy.aidl.
    pub fn transaction(&self) -> u32 {
        match self {
            Self::StartScreenPinning(_) => START_SCREEN_PINNING,
            Self::OverviewShown { .. } => REPORT_OVERVIEW_SHOWN,
            Self::StatusBarMotion(_) => STATUS_BAR_MOTION,
            Self::PrioritizedRotation(_) => PRIORITIZED_ROTATION,
            Self::BackPressed => BACK_PRESSED,
            Self::HomeRotationEnabled(_) => HOME_ROTATION_ENABLED,
            Self::TaskbarStatus { .. } => TASKBAR_STATUS,
            Self::TaskbarAutohideSuspend(_) => TASKBAR_AUTOHIDE_SUSPEND,
        }
    }

    /// Same selected SystemUI Binder transaction with its original one-way flag.
    pub fn send(&self, peer: &SpIBinder) -> Result<(), BinderTransactionFailure> {
        one_way(peer, SYSTEM_UI_DESCRIPTOR, self.transaction(), |mut parcel| {
            match self {
                Self::StartScreenPinning(value) | Self::PrioritizedRotation(value) => write_int(&mut parcel, *value),
                Self::OverviewShown { from_home: value } | Self::HomeRotationEnabled(value)
                | Self::TaskbarAutohideSuspend(value) => write_int(&mut parcel, i32::from(*value)),
                Self::BackPressed => Ok(()),
                Self::StatusBarMotion(event) => {
                    write_int(&mut parcel, i32::from(event.is_some()))?;
                    event.as_ref().map_or(Ok(()), |event| event.borrowed().write_to_parcel(&mut parcel))
                }
                Self::TaskbarStatus { visible, stashed } => {
                    write_int(&mut parcel, i32::from(*visible))?;
                    write_int(&mut parcel, i32::from(*stashed))
                }
            }
        })
    }

    /// Sends the callback's borrowed event synchronously into the one-way transaction parcel.
    pub fn send_status_bar_motion(peer: &SpIBinder, event: BorrowedMotionEvent<'_>)
        -> Result<(), BinderTransactionFailure> {
        one_way(peer, SYSTEM_UI_DESCRIPTOR, STATUS_BAR_MOTION, |mut parcel| {
            write_int(&mut parcel, 1)?;
            event.write_to_parcel(&mut parcel)
        })
    }

    /// Original receiver-side scalar fields and trailing-data check.
    pub fn read(code: u32, parcel: &BorrowedParcel<'_>) -> Result<Option<Self>, CallbackFailure> {
        let int = || read_int(parcel);
        let boolean = || int() != 0;
        let value = match code {
            START_SCREEN_PINNING => Self::StartScreenPinning(int()),
            REPORT_OVERVIEW_SHOWN => Self::OverviewShown { from_home: boolean() },
            STATUS_BAR_MOTION => Self::StatusBarMotion(if parcel.read::<i32>().map_err(parcel_failure)? != 0 {
                Some(MotionEvent::create_from_parcel(parcel)?)
            } else { None }),
            PRIORITIZED_ROTATION => Self::PrioritizedRotation(int()),
            BACK_PRESSED => Self::BackPressed,
            HOME_ROTATION_ENABLED => Self::HomeRotationEnabled(boolean()),
            TASKBAR_STATUS => Self::TaskbarStatus { visible: boolean(), stashed: boolean() },
            TASKBAR_AUTOHIDE_SUSPEND => Self::TaskbarAutohideSuspend(boolean()),
            _ => return Ok(None),
        };
        if !matches!(value, Self::BackPressed) {
            native_binder_failure_sdk::enforce_no_data_avail(parcel)?;
        }
        Ok(Some(value))
    }
}

fn one_way(peer: &SpIBinder, descriptor: &str, transaction: u32,
    write: impl FnOnce(BorrowedParcel<'_>) -> Result<(), CallbackFailure>)
    -> Result<(), BinderTransactionFailure> {
    let descriptor = descriptor.encode_utf16().collect::<Vec<_>>();
    native_binder_failure_sdk::transact_with_descriptor(
        peer, &descriptor, transaction, FLAG_ONEWAY, false, write).map(|_| ())
}

fn read_int(parcel: &BorrowedParcel<'_>) -> i32 { parcel.read::<i32>().unwrap_or_default() }
fn parcel_failure(status: binder::StatusCode) -> CallbackFailure {
    native_binder_failure_sdk::status_to_callback_failure(status.into())
}
