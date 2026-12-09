// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! QuickstepOnboardingPrefs' real constructor and original anonymous listeners.
//! The returned object is the SAME flattened OnboardingPrefs allocation. No
//! listener is fired by construction, and education UI is not fabricated here.
use crate::{abstract_floating_view::TYPE_ALL_APPS_EDU, launcher::Launcher,launcher_state::LauncherState,
    statemanager::state_manager::{StateListener,StateListenerBody,StateManager},
    util::onboarding_prefs::{OnboardingPrefs,HOME_BOUNCE_SEEN,HOME_BOUNCE_COUNT,
        HOTSEAT_DISCOVERY_TIP_COUNT,ALL_APPS_VISITED_COUNT}};
use native_handler_runtime::CallbackFailure;
use native_shared_preferences_client::NativeSharedPreferences;
use std::{cell::Cell,rc::{Rc,Weak}};

pub fn new(launcher:&Rc<Launcher>,preferences:&NativeSharedPreferences)->Result<Rc<OnboardingPrefs>,CallbackFailure>{
    let same=OnboardingPrefs::new(launcher,preferences)?;
    let manager=launcher.state_manager()?;
    if !same.get_boolean(HOME_BOUNCE_SEEN)?{
        let listener=StateListener::new(HomeBounce{preferences:same.clone(),manager:Rc::downgrade(&manager)},launcher.activity_source()?);
        manager.add_state_listener(&listener)?;
    }
    if !crate::utilities::Utilities::is_running_in_test_harness()?
        &&!same.has_reached_max_count(HOTSEAT_DISCOVERY_TIP_COUNT)?{
        let listener=StateListener::new(HotseatDiscovery{preferences:same.clone(),from_all_apps:Cell::new(false)},launcher.activity_source()?);
        manager.add_state_listener(&listener)?;
    }
    let info=crate::image::class_fields()?.display_controller(launcher.application_context())?
        .get_info().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if info.navigation_mode==crate::util::display_controller::NavigationMode::NoButton{
        let listener=StateListener::new(NavBarEducation{preferences:same.clone(),count:Cell::new(0),
            should_increase_count:Cell::new(false)},launcher.activity_source()?);
        manager.add_state_listener(&listener)?;
    }
    if !same.has_reached_max_count(ALL_APPS_VISITED_COUNT)?{
        // Original reevaluates mLauncher.getStateManager at this call site.
        let listener=StateListener::new(AllAppsVisited{preferences:same.clone()},launcher.activity_source()?);
        same.launcher()?.state_manager()?.add_state_listener(&listener)?;
    }
    Ok(same)
}
struct HomeBounce{preferences:Rc<OnboardingPrefs>,manager:Weak<StateManager>}
impl StateListenerBody for HomeBounce{
    fn complete(&self,same:&Rc<StateListener>,state:LauncherState)->Result<(),CallbackFailure>{
        let launcher=self.preferences.launcher()?;
        let info=crate::image::class_fields()?.display_controller(launcher.application_context())?
            .get_info().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let gestures=info.navigation_mode.has_gestures();
        let manager=self.manager.upgrade().ok_or_else(||crate::boundary("onboarding callback lost same StateManager field"))?;
        let previous=manager.last_stable_state();
        if (gestures&&state==LauncherState::Overview)
            ||(!gestures&&state==LauncherState::AllApps&&previous==LauncherState::Normal)
            ||self.preferences.has_reached_max_count(HOME_BOUNCE_COUNT)?{
            self.preferences.mark_checked(HOME_BOUNCE_SEEN)?;
            {manager.remove_state_listener(same)?;}
        }Ok(())
    }
}
struct HotseatDiscovery{preferences:Rc<OnboardingPrefs>,from_all_apps:Cell<bool>}
impl StateListenerBody for HotseatDiscovery{
    fn start(&self,_same:&Rc<StateListener>,_state:LauncherState)->Result<(),CallbackFailure>{
        self.from_all_apps.set(self.preferences.launcher()?.state_manager()?.current_stable_state()==LauncherState::AllApps);Ok(())
    }
    fn complete(&self,_same:&Rc<StateListener>,state:LauncherState)->Result<(),CallbackFailure>{
        if !self.from_all_apps.get() || state != LauncherState::Normal {
            return Ok(());
        }
        let launcher = self.preferences.launcher()?;
        if launcher.hotseat_prediction_controller()?.has_predictions()
            && !launcher.device_profile()?.is_tablet
            && self.preferences.increment_event_count(HOTSEAT_DISCOVERY_TIP_COUNT)? {
            return Err(crate::boundary("Hotseat prediction education requires its view and animation"));
        }
        Ok(())
    }
}
struct NavBarEducation{preferences:Rc<OnboardingPrefs>,count:Cell<i32>,should_increase_count:Cell<bool>}
impl StateListenerBody for NavBarEducation{
    fn start(&self,_same:&Rc<StateListener>,state:LauncherState)->Result<(),CallbackFailure>{
        if state==LauncherState::Normal{return Ok(());}
        self.should_increase_count.set(state == LauncherState::Hint
            && self.preferences.launcher()?.workspace()?.acquire_on_owner()?.fields().is_on_default_page());
        Ok(())
    }
    fn complete(&self,_same:&Rc<StateListener>,state:LauncherState)->Result<(),CallbackFailure>{
        if state == LauncherState::Normal {
            if self.count.get() >= 3 {
                let launcher = self.preferences.launcher()?;
                if launcher.top_open_floating_view(TYPE_ALL_APPS_EDU)?.is_none() {
                    return Err(crate::boundary("All Apps education needs its original floating view"));
                }
                self.count.set(0);
            }
            return Ok(());
        }
        if self.should_increase_count.get()&&state==LauncherState::Hint{self.count.set(self.count.get().wrapping_add(1));}
        else{self.count.set(0);}
        if state == LauncherState::AllApps {
            let launcher = self.preferences.launcher()?;
            if let Some(view) = launcher.top_open_floating_view(TYPE_ALL_APPS_EDU)? {
                crate::abstract_floating_view::close_floating_view(&view, false)?;
            }
        }
        Ok(())
    }
}
struct AllAppsVisited{preferences:Rc<OnboardingPrefs>}
impl StateListenerBody for AllAppsVisited{
    fn complete(&self,same:&Rc<StateListener>,state:LauncherState)->Result<(),CallbackFailure>{
        if state==LauncherState::AllApps{self.preferences.increment_event_count(ALL_APPS_VISITED_COUNT)?;return Ok(());}
        let reached = self.preferences.has_reached_max_count(ALL_APPS_VISITED_COUNT)?;
        let launcher = self.preferences.launcher()?;
        unsafe {
            {
                let apps = launcher.apps_view()?.acquire_on_owner()?;
                let header = apps.fields().header(apps.view())?;
                let divider = header.fields().fixed_apps_divider()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?.acquire(&header.view().owner())?;
                divider.fields().set_show_all_apps_label(!reached)?;
            }
            if reached { launcher.state_manager()?.remove_state_listener(same)?; }
        }
        Ok(())
    }
}
