// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original OnboardingPrefs limits and SharedPreferences operations.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::launcher::Launcher;
use native_handler_runtime::CallbackFailure;
use native_shared_preferences_client::NativeSharedPreferences;
use std::rc::{Rc, Weak};

pub const HOME_BOUNCE_SEEN:&str="launcher.apps_view_shown";
pub const HOME_BOUNCE_COUNT:&str="launcher.home_bounce_count";
pub const HOTSEAT_DISCOVERY_TIP_COUNT:&str="launcher.hotseat_discovery_tip_count";
pub const HOTSEAT_LONGPRESS_TIP_SEEN:&str="launcher.hotseat_longpress_tip_seen";
pub const SEARCH_KEYBOARD_EDU_SEEN:&str="launcher.search_edu_seen";
pub const SEARCH_SNACKBAR_COUNT:&str="launcher.keyboard_snackbar_count";
pub const SEARCH_ONBOARDING_COUNT:&str="launcher.search_onboarding_count";
pub const ALL_APPS_VISITED_COUNT:&str="launcher.all_apps_visited_count";
pub const QSB_SEARCH_ONBOARDING_CARD_DISMISSED:&str="launcher.qsb_edu_dismiss";
pub const TASKBAR_EDU_TOOLTIP_STEP:&str="launcher.taskbar_edu_tooltip_step";

const MAX_COUNTS: [(&str, i32); 6] = [
    (HOME_BOUNCE_COUNT, 3),
    (HOTSEAT_DISCOVERY_TIP_COUNT, 5),
    (SEARCH_SNACKBAR_COUNT, 3),
    (SEARCH_ONBOARDING_COUNT, 3),
    (ALL_APPS_VISITED_COUNT, 20),
    (TASKBAR_EDU_TOOLTIP_STEP, 2),
];

/// Same original preference object. Its inward Launcher binding is covered by
/// the actual Activity field and every anonymous StateListener's field source;
/// listeners retain this SAME Rc even when the later constructor fails.
pub struct OnboardingPrefs{
    launcher:Weak<Launcher>,
    preferences:NativeSharedPreferences,
}
impl OnboardingPrefs{
    pub const ALL_APPS_VISITED_COUNT:&'static str=ALL_APPS_VISITED_COUNT;
    pub fn new(launcher:&Rc<Launcher>,preferences:&NativeSharedPreferences)->Result<Rc<Self>,CallbackFailure>{
        crate::image::class_fields()?;
        Ok(Rc::new(Self{launcher:Rc::downgrade(launcher),preferences:preferences.clone()}))
    }
    pub fn launcher(&self)->Result<Rc<Launcher>,CallbackFailure>{self.launcher.upgrade()
        .ok_or_else(||crate::boundary("OnboardingPrefs lost its actual enclosing Activity source"))}
    pub fn get_count(&self,key:&str)->Result<i32,CallbackFailure>{self.preferences.get_int(key,0)}
    pub fn get_boolean(&self,key:&str)->Result<bool,CallbackFailure>{self.preferences.get_boolean(key,false)}
    pub fn has_reached_max_count(&self,key:&str)->Result<bool,CallbackFailure>{
        self.has_reached_max_count_value(self.get_count(key)?,key)
    }
    fn has_reached_max_count_value(&self,count:i32,key:&str)->Result<bool,CallbackFailure>{
        let limit = MAX_COUNTS.iter().find_map(|&(name, count)| (name == key).then_some(count));
        // Preserve the original missing-value failure at the actual unboxing point.
        let maximum=limit.ok_or_else(||native_throwable_sdk::null_pointer_message(Some(
            &"Attempt to invoke virtual method 'int java.lang.Integer.intValue()' on a null object reference".to_utf16_vec())))?;
        Ok(count>=maximum)
    }
    pub fn mark_checked(&self,key:&str)->Result<(),CallbackFailure>{
        self.preferences.edit()?.put_boolean(key,true)?.apply()
    }
    pub fn increment_event_count(&self,key:&str)->Result<bool,CallbackFailure>{
        let count=self.get_count(key)?;
        if self.has_reached_max_count_value(count,key)?{return Ok(true);}
        let count=count.wrapping_add(1);
        self.preferences.edit()?.put_int(key,count)?.apply()?;
        self.has_reached_max_count_value(count,key)
    }
    pub fn set_event_count(&self,count:i32,key:&str)->Result<bool,CallbackFailure>{
        self.preferences.edit()?.put_int(key,count)?.apply()?;
        self.has_reached_max_count_value(count,key)
    }
}
