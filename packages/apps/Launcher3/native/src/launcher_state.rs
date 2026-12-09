// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LauncherState identities consumed by the original StateManager fields.
//! No state transition or provider is replaced by a fixed NORMAL predicate.
use crate::{launcher::Launcher, util::display_controller::NavigationMode};
use native_handler_runtime::CallbackFailure;
#[derive(Clone,Copy,PartialEq,Eq)]
pub enum LauncherState{
    Normal,SpringLoaded,EditMode,AllApps,Hint,HintTwoButton,Overview,
    OverviewModalTask,QuickSwitchFromHome,BackgroundApp,OverviewSplitSelect,
}
impl LauncherState{
    // Original LauncherState.values() slots, shared with TestProtocol and the saved Bundle.
    const SAVED_STATES: [Self; 11] = [
        Self::Normal, Self::SpringLoaded, Self::Overview, Self::OverviewModalTask,
        Self::QuickSwitchFromHome, Self::AllApps, Self::BackgroundApp, Self::Hint,
        Self::HintTwoButton, Self::OverviewSplitSelect, Self::EditMode,
    ];

    pub(crate) fn saved_ordinal(self) -> i32 {
        Self::SAVED_STATES.iter().position(|&state| state == self)
            .expect("all LauncherState ordinals are declared") as i32
    }

    pub(crate) fn from_saved_ordinal(ordinal: i32) -> Result<Self, CallbackFailure> {
        Self::SAVED_STATES.get(ordinal as usize).copied()
            .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)
    }

    /// Actual state flag used by Workspace's original child interception policy.
    pub fn workspace_icons_can_be_dragged(self)->Result<bool,CallbackFailure>{match self{
        Self::Normal | Self::Overview=>Ok(true),
        Self::AllApps => Ok(false),
        _=>Err(crate::boundary("selected workspace icon-drag state flag is not paired"))}}
    pub fn stats_log_ordinal(self)->Result<i32,CallbackFailure>{match self{
        Self::Normal | Self::SpringLoaded | Self::Hint => Ok(2),
        Self::Overview | Self::OverviewModalTask | Self::HintTwoButton | Self::OverviewSplitSelect => Ok(3),
        Self::QuickSwitchFromHome | Self::BackgroundApp => Ok(1),
        Self::AllApps => Ok(4),
        Self::EditMode => Err(crate::boundary("Launcher edit-mode stats ordinal is unavailable")),
    }}
    pub fn should_disable_restore(self)->Result<bool,CallbackFailure>{match self{
        Self::Normal | Self::SpringLoaded | Self::Overview | Self::OverviewModalTask |
        Self::QuickSwitchFromHome | Self::BackgroundApp | Self::Hint | Self::HintTwoButton |
        Self::OverviewSplitSelect => Ok(true),
        Self::AllApps => Ok(false),
        Self::EditMode => Err(crate::boundary("Launcher edit-mode restore flag is unavailable")),
    }}
    pub fn is_non_interactive(self)->Result<bool,CallbackFailure>{match self{
        Self::Normal | Self::Overview | Self::AllApps | Self::Hint=>Ok(false),
        Self::QuickSwitchFromHome=>Ok(true),
        _=>Err(crate::boundary("selected LauncherState non-interactive flag is not paired"))}}
    pub(crate) fn transition_duration(self, launcher: &Launcher, is_to_state: bool)
        -> Result<i64, CallbackFailure> {
        match self {
            Self::Normal => Ok(0),
            Self::Hint => Ok(80),
            Self::QuickSwitchFromHome => if is_to_state {
                Self::Overview.transition_duration(launcher, true)
            } else { Ok(250) },
            Self::Overview if is_to_state => {
                Ok(if Self::navigation_mode(launcher)?.has_gestures() { 380 } else { 250 })
            }
            Self::Overview => Ok(250),
            Self::AllApps => {
                let profile = launcher.device_profile()?;
                let layout = profile.layout();
                Ok(i64::from(if is_to_state { layout.all_apps_open_duration }
                    else { layout.all_apps_close_duration }))
            }
            _ => Err(crate::boundary("selected LauncherState transition duration is not paired")),
        }
    }

    pub(crate) fn navigation_mode(launcher: &Launcher) -> Result<NavigationMode, CallbackFailure> {
        launcher.class_statics().display_controller(launcher.application_context())?
            .get_info().map(|info| info.navigation_mode)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(crate) fn display_overview_tasks_as_grid(self, is_tablet: bool) -> bool {
        // OverviewModalTask and SplitScreenSelect inherit OverviewState's rule.
        // QuickSwitch inherits BackgroundAppState's false override.
        is_tablet && matches!(self, Self::Overview | Self::OverviewModalTask | Self::OverviewSplitSelect)
    }

    pub(crate) fn overview_scale_and_offset(self, launcher: &Launcher) -> Result<[f32; 2], CallbackFailure> {
        match self {
            Self::Normal | Self::AllApps | Self::Hint =>
                Ok(if Self::navigation_mode(launcher)?.has_gestures() { [1.0, 1.0] } else { [1.1, 0.0] }),
            Self::Overview => Ok([1.0, 0.0]),
            Self::QuickSwitchFromHome => launcher.with_overview_panel(|recents, view|
                    Ok([recents.max_scale_for_fullscreen(view, launcher)?, 0.0])),
            _ => Err(crate::boundary("selected Overview scale and offset is not paired")),
        }
    }
    pub(crate) fn workspace_scale_and_translation(self, launcher: &Launcher)
        -> Result<[f32; 3], CallbackFailure> {
        match self {
            Self::Normal => Ok([1.0, 0.0, 0.0]),
            Self::Hint => Ok([0.92, 0.0, 0.0]),
            Self::QuickSwitchFromHome => Ok([0.9, 0.0, 0.0]),
            Self::AllApps => Ok([launcher.device_profile()?.workspace_content_scale, 0.0, 0.0]),
            Self::Overview => {
                let bounds = launcher.with_overview_panel(|recents, view| recents.get_task_size(view))?;
                let profile = launcher.device_profile()?;
                let scale = if profile.is_two_panels {
                    (bounds[3] - bounds[1]) as f32 / profile.get_cell_layout_height() as f32
                } else {
                    (bounds[2] - bounds[0]) as f32 / profile.get_cell_layout_width() as f32
                };
                let swipe_height = {
                    let layout = profile.layout();
                    layout.all_apps_cell_height_px as f32 - layout.all_apps_icon_text_size_px
                };
                let navigation = Self::navigation_mode(launcher)?;
                let bottom = if navigation == NavigationMode::NoButton { profile.insets()[3] } else { 0 };
                Ok([scale, 0.0, -(swipe_height - bottom as f32) * 0.5])
            }
            _ => Err(crate::boundary("selected workspace scale and translation is not paired")),
        }
    }
    pub(crate) fn hotseat_scale_and_translation(self, launcher: &Launcher)
        -> Result<[f32; 3], CallbackFailure> {
        if self == Self::AllApps {
            let profile = launcher.device_profile()?;
            if !profile.is_tablet {
                let [_, x, y] = Self::Overview.workspace_scale_and_translation(launcher)?;
                return Ok([profile.workspace_content_scale, x, y]);
            }
        }
        self.workspace_scale_and_translation(launcher)
    }
    pub fn workspace_page_translation(self,_index:i32)->Result<f32,CallbackFailure>{match self{
        Self::Normal | Self::Overview | Self::AllApps | Self::Hint | Self::QuickSwitchFromHome=>Ok(0.0),
        _=>Err(crate::boundary("selected workspace page translation is not paired"))}}
    pub fn hotseat_inaccessible(self)->Result<bool,CallbackFailure>{match self{
        Self::Normal | Self::Overview=>Ok(false),
        Self::AllApps | Self::Hint | Self::QuickSwitchFromHome => Ok(true),
        _=>Err(crate::boundary("selected hotseat accessibility flag is not paired"))}}
    pub fn workspace_background_alpha(self)->Result<f32,CallbackFailure>{match self{
        Self::Normal | Self::Overview | Self::AllApps | Self::Hint | Self::QuickSwitchFromHome=>Ok(0.0),
        _=>Err(crate::boundary("selected workspace background alpha is not paired"))}}
    pub fn has_sysui_scrim(self)->Result<bool,CallbackFailure>{match self{
        Self::Normal | Self::Hint=>Ok(true),Self::Overview | Self::AllApps | Self::QuickSwitchFromHome=>Ok(false),
        _=>Err(crate::boundary("selected system UI scrim flag is not paired"))}}
    pub(crate) fn workspace_scrim_color(self, launcher: &Launcher) -> Result<u32, CallbackFailure> {
        match self {
            Self::Normal => Ok(0),
            Self::Overview | Self::QuickSwitchFromHome => crate::util::themes::attr_color(
                &launcher.base.constructor_context()?, crate::r::ATTR_OVERVIEWSCRIMCOLOR),
            Self::Hint => Ok((crate::util::themes::attr_color(
                &launcher.base.constructor_context()?, crate::r::ATTR_OVERVIEWSCRIMCOLOR)? & 0x00ff_ffff)
                | (100 << 24)),
            Self::AllApps => {
                if launcher.device_profile()?.is_tablet {
                    launcher.resources()?.color_with_theme(crate::r::WIDGETS_PICKER_SCRIM, None)
                        .map_err(|error| error.into_callback_failure())
                } else {
                    crate::util::themes::attr_color(
                        &launcher.base.constructor_context()?, crate::r::ATTR_ALLAPPSSCRIMCOLOR)
                }
            }
            _ => Err(crate::boundary("selected workspace scrim color is not paired")),
        }
    }
    pub fn vertical_progress(self)->Result<f32,CallbackFailure>{match self{
        Self::Normal | Self::Overview | Self::Hint | Self::QuickSwitchFromHome=>Ok(1.0),
        Self::AllApps => Ok(0.0),
        _=>Err(crate::boundary("selected vertical progress is not paired"))}}
    pub fn visible_elements(self, launcher: &Launcher) -> Result<i32, CallbackFailure> {
        match self {
            Self::Normal | Self::Hint => Ok((1 << 0) | (1 << 5) | (1 << 2)),
            Self::QuickSwitchFromHome => Ok(0),
            Self::Overview => Ok((1 << 3) | (1 << 4)),
            Self::AllApps => Ok((1 << 1) | i32::from(launcher.device_profile()?.is_tablet)),
            _ => Err(crate::boundary("selected visible elements are not paired")),
        }
    }

    pub fn workspace_page_alpha(self, launcher: &Launcher, _index: i32) -> Result<f32, CallbackFailure> {
        match self {
            Self::Normal | Self::Hint => Ok(1.0),
            Self::Overview | Self::QuickSwitchFromHome => Ok(0.0),
            Self::AllApps => Ok(if launcher.device_profile()?.is_tablet { 1.0 } else { 0.0 }),
            _ => Err(crate::boundary("selected LauncherState PageAlphaProvider is unpaired")),
        }
    }

    pub(crate) fn history_for_state(self, previous: Self) -> Self {
        if self == Self::AllApps && previous == Self::Overview { previous } else { Self::Normal }
    }
    pub fn is_spring_or_edit(self)->bool{matches!(self,Self::SpringLoaded|Self::EditMode)}

    pub(crate) fn has_overview_ui(self) -> bool {
        matches!(self, Self::Overview | Self::OverviewModalTask | Self::OverviewSplitSelect
            | Self::BackgroundApp | Self::QuickSwitchFromHome)
    }

    pub(crate) fn supports_workspace_transition(self) -> bool {
        matches!(self, Self::Normal | Self::Overview | Self::AllApps | Self::Hint | Self::QuickSwitchFromHome)
    }
}
