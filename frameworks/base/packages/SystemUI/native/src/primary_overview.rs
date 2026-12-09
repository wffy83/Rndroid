// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The phone OverviewProxyService's basic window, lockscreen and input dependencies.
use crate::{
    command_queue::CommandQueue,
    keyguard_state_controller::{Callback, KeyguardStateController},
    overview_proxy_service::OverviewDependencies,
    primary_ui_windows::ShadeInput,
    settings::display_tracker::DisplayTracker,
    shade_expansion_state_manager::{PanelState, PanelStateListener, ShadeExpansionStateManager},
    sys_ui_state::SysUiState,
};
use binder::SpIBinder;
use native_application_client::InwardApplicationContext;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use native_input_manager_global_client::InputManagerGlobal;
use native_key_event_client::KeyEvent;
use native_view_client::MainLocalValue;
use std::sync::{Arc, Weak};

type Result<T> = std::result::Result<T, CallbackFailure>;

pub(crate) struct PhoneOverview {
    context: InwardApplicationContext,
    flags: Arc<SysUiState>,
    keyguard: Arc<KeyguardStateController>,
    shade: Arc<ShadeExpansionStateManager>,
    displays: Arc<DisplayTracker>,
    commands: Arc<CommandQueue>,
    shade_input: MainLocalValue<ShadeInput>,
    callbacks: Arc<Callbacks>,
}

struct Callbacks(Weak<PhoneOverview>);

impl PhoneOverview {
    pub(crate) fn new(context: InwardApplicationContext, flags: Arc<SysUiState>,
        keyguard: Arc<KeyguardStateController>, shade: Arc<ShadeExpansionStateManager>,
        displays: Arc<DisplayTracker>, commands: Arc<CommandQueue>,
        shade_input: MainLocalValue<ShadeInput>) -> Result<Arc<Self>> {
        let overview = Arc::new_cyclic(|same| Self {
            context, flags, keyguard, shade, displays, commands, shade_input,
            callbacks: Arc::new(Callbacks(same.clone())),
        });
        overview.keyguard.add_callback(overview.callbacks.clone())?;
        overview.shade.add_panel_state_listener(overview.callbacks.clone());
        overview.update_system_ui_state_flags()?;
        Ok(overview)
    }

    fn send_back(&self, manager: &InputManagerGlobal, action: i32) -> Result<()> {
        const KEYCODE_BACK: i32 = 4;
        const VIRTUAL_KEYBOARD: i32 = -1;
        const FROM_SYSTEM_AND_VIRTUAL_HARD_KEY: i32 = 0x8 | 0x40;
        const SOURCE_KEYBOARD: i32 = 0x101;
        let time = native_system_clock_client::uptime_millis() as i64;
        let event = KeyEvent::new(time, time, action, KEYCODE_BACK, 0, 0,
            VIRTUAL_KEYBOARD, 0, FROM_SYSTEM_AND_VIRTUAL_HARD_KEY, SOURCE_KEYBOARD);
        event.set_display_id(self.displays.default_display_id())?;
        manager.inject_key_event(&event, 0).map(drop)
    }
}

impl OverviewDependencies for PhoneOverview {
    fn window_corner_radius(&self) -> Result<f32> {
        let source = self.context.rooted()?;
        let context = Context::from_borrowed(source.as_abi());
        native_screen_decorations_utils_sdk::window_corner_radius(&context.constructor_context()?)
    }

    fn unlock_animation_controller(&self) -> Result<Option<SpIBinder>> { Ok(None) }

    fn unfold_animation_forwarder(&self) -> Result<Option<SpIBinder>> { Ok(None) }

    fn dispatch_navigation_bar_surface(&self, _: &SpIBinder) -> Result<()> {
        // The basic phone component has no Taskbar using the navigation surface.
        Ok(())
    }

    fn update_system_ui_state_flags(&self) -> Result<()> {
        const NOTIFICATION_PANEL_EXPANDED: i32 = 1 << 2;
        const BOUNCER_SHOWING: i32 = 1 << 3;
        const KEYGUARD_SHOWING: i32 = 1 << 6;
        const OCCLUDED: i32 = 1 << 9;
        let state = self.keyguard.state();
        let expanded = !state.showing && self.shade.panel_state() == PanelState::Open;
        self.flags.set_flag(NOTIFICATION_PANEL_EXPANDED, expanded)
            .set_flag(BOUNCER_SHOWING, state.bouncer_showing)
            .set_flag(KEYGUARD_SHOWING, state.showing && !state.occluded)
            .set_flag(OCCLUDED, state.showing && state.occluded)
            .commit_update(self.displays.default_display_id())
    }

    fn start_input_focus_transfer(&self) -> Result<()> {
        if !self.commands.panels_enabled(self.displays.default_display_id()) { return Ok(()); }
        self.shade_input.with(ShadeInput::start_focus_transfer)
    }

    fn finish_input_focus_transfer(&self, cancel: bool) -> Result<()> {
        self.shade_input.with(|shade| shade.finish_focus_transfer(cancel))
    }

    fn show_screen_pinning(&self, _: i32, _: bool) -> Result<()> {
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "Screen pinning UI is deferred during basic SystemUI validation")))
    }

    fn inject_back_key_pair(&self) -> Result<()> {
        let manager = InputManagerGlobal::get_instance_original()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.send_back(&manager, 0)?;
        self.send_back(&manager, 1)
    }
}

impl Drop for PhoneOverview {
    fn drop(&mut self) {
        let keyguard: Arc<dyn Callback> = self.callbacks.clone();
        let shade: Arc<dyn PanelStateListener> = self.callbacks.clone();
        let _ = self.keyguard.remove_callback(&keyguard);
        self.shade.remove_panel_state_listener(&shade);
    }
}

impl Callbacks {
    fn publish(&self) -> Result<()> {
        self.0.upgrade().map_or(Ok(()), |owner| owner.update_system_ui_state_flags())
    }
}

impl Callback for Callbacks {
    fn on_showing_changed(&self) -> Result<()> { self.publish() }
    fn on_bouncer_showing_changed(&self) -> Result<()> { self.publish() }
}

impl PanelStateListener for Callbacks {
    fn on_panel_state_changed(&self, _: PanelState) -> Result<()> { self.publish() }
}
