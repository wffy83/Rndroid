// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original QuickstepLauncher selected by the APP's Activity factory.
use super::boundary;
use crate::launcher::{resident::LauncherResident, Launcher};
use native_activity_client::{
    image::{self, ActivityComponent, FactoryRequest, FactoryResult, Lifecycle, Overrides},
    inflation_abi::{Inflation, InflationCallbacks},
    Activity,
};
use native_application_abi::{ActivityCallbackArgument, Reference};
use native_configuration_client::Configuration;
use native_handler_runtime::CallbackFailure;
use native_motion_event_client::BorrowedMotionEvent;
use native_system_resources_client::XmlParserSdkView;
use native_view_client::{action_mode::{ActionMode, ActionModeMember}, ConstructorContext, View, ViewResult};
use std::{ffi::c_void, sync::Arc};

const CLASS: &str = "com.android.launcher3.uioverrides.QuickstepLauncher";

impl ActivityComponent for Launcher {
    const CLASS: &'static [u16] = &image::ascii_class::<{ CLASS.len() }>(CLASS);
    const OVERRIDES: Overrides<Self> = Overrides {
        declared_view: Some(|launcher, name, context, attrs| {
            // LayoutInflater lends the same Context and AttributeSet for construction.
            unsafe { launcher.create_declared_view(name, context, attrs) }
        }),
        declared_fragment: Some(|launcher, name, context| {
            unsafe { launcher.create_declared_fragment(name, context) }
        }),
        inflation: Some(|launcher| Inflation::inherited(launcher.resident_inflation())),
        dispatch_key_event: Some(|launcher, event| {
            let (_, code) = event.action_and_code()?;
            Ok(code == 3 || launcher.base.dispatch_key_event(event)?)
        }),
        on_key_down: Some(|launcher, event| {
            let (_, code) = event.action_and_code()?;
            launcher.on_key_down(code, event)
        }),
        on_key_up: Some(|launcher, event| {
            let (_, code) = event.action_and_code()?;
            launcher.on_key_up(code, event)
        }),
        on_back_pressed: Some(|launcher| unsafe { launcher.on_back_pressed() }),
        on_new_intent: Some(|launcher, intent| unsafe { launcher.on_new_intent(intent) }),
        retain_non_configuration_instance: Some(|launcher| launcher.retain_non_configuration_instance().map(Some)),
        ..Overrides::NONE
    };

    fn base(&self) -> &Activity { &self.base }

    fn lifecycle(&self, event: Lifecycle<'_>, owner: &ActivityCallbackArgument) -> Result<(), CallbackFailure> {
        match event {
            Lifecycle::Create(state) => unsafe { self.on_create(state, owner) },
            Lifecycle::Start => self.on_start(),
            Lifecycle::Resume => self.on_resume(),
            Lifecycle::Pause => self.on_pause(),
            Lifecycle::Stop => self.on_stop(),
            Lifecycle::Destroy => self.on_destroy(),
            Lifecycle::PostCreate(state) => self.on_post_create(state),
            Lifecycle::EnterAnimationComplete => self.on_enter_animation_complete(),
            Lifecycle::Save(state) => self.save_instance_state_reference(state),
            Lifecycle::Restore(state) => self.restore_instance_state_reference(state),
            Lifecycle::UserLeaveHint => unsafe { self.on_user_leave_hint() },
            other => other.inherited(&self.base),
        }
    }

    fn on_configuration_changed(&self, arg: &Configuration) -> Result<(), CallbackFailure> {
        Launcher::on_configuration_changed(self, arg)
    }

    fn on_window_focus_changed(&self, focused: bool) -> Result<(), CallbackFailure> {
        unsafe { Launcher::on_window_focus_changed(self, focused) }
    }

    fn on_trim_memory(&self, level: i32) -> Result<(), CallbackFailure> {
        Launcher::on_trim_memory(self, level)
    }

    fn on_action_mode_started(&self, _mode: &ActionMode, member: &ActionModeMember) -> Result<(), CallbackFailure> {
        self.set_current_action_mode(Some(member.clone()));
        Ok(())
    }

    fn on_action_mode_finished(&self, _mode: &ActionMode) -> Result<(), CallbackFailure> {
        self.set_current_action_mode(None);
        Ok(())
    }

    fn dispatch_touch_event(&self, event: BorrowedMotionEvent<'_>) -> Result<bool, CallbackFailure> {
        Launcher::dispatch_touch_event(self, event)
    }

    fn object_text(&self) -> Result<Vec<u16>, CallbackFailure> { self.object_to_string_units() }

    fn on_create_view(&self, parent: Option<&View<'_>>, name: Option<&[u16]>,
        context: Option<&ConstructorContext>, attrs: Option<&XmlParserSdkView>)
        -> Result<Option<Reference>, CallbackFailure> {
        unsafe { Launcher::on_create_view(self, parent, name, context, attrs) }
    }
}

impl InflationCallbacks for LauncherResident {
    fn create_view(&self, parent: Option<&View<'_>>, name: Option<&[u16]>,
        context: Option<&ConstructorContext>, attrs: Option<&XmlParserSdkView>)
        -> Result<Option<Reference>, CallbackFailure> {
        unsafe { self.on_create_view(parent, name, context, attrs) }
    }

    fn create_declared(this: &Arc<Self>, name: &[u16], context: &ConstructorContext,
        attrs: &XmlParserSdkView) -> Result<Option<Option<ViewResult>>, CallbackFailure> {
        this.create_declared_view(name, context, attrs)
    }
}

/// Constructs the selected derived Launcher and its independent Framework base lease.
///
/// # Safety
/// The live image host lends the request and writable result on ActivityThread's owner.
// API: M:android.app.AppComponentFactory#instantiateActivity(ClassLoader,String,android.content.Intent)
#[no_mangle]
pub unsafe extern "C" fn native_launcher3_instantiate_activity_v2(
    request: *const FactoryRequest, output: *mut FactoryResult,
) -> *mut c_void {
    unsafe { image::instantiate(request, output, |name, selected| {
        if name != CLASS.as_bytes() { return Err(boundary("unpaired Activity factory input")); }
        selected.publish(Launcher::new()?);
        Ok(())
    }) }
}
