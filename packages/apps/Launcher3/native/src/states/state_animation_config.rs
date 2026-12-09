// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original default StateAnimationConfig object, not a running animation.
use native_interpolator_client::Interpolator;
pub struct StateAnimationConfig{
    pub duration:i64,pub user_controlled:bool,pub anim_flags:i32,
    interpolators:[Option<Interpolator>;20],
}
impl StateAnimationConfig{
    pub fn new()->Self{Self{duration:0,user_controlled:false,anim_flags:0,
        interpolators:std::array::from_fn(|_|None)}}
    pub fn interpolator(&self,index:usize,default:&Interpolator)->Interpolator{
        self.interpolators[index].as_ref().unwrap_or(default).clone()
    }
}

pub(crate) const ANIM_VERTICAL_PROGRESS: usize = 0;
pub(crate) const ANIM_WORKSPACE_SCALE: usize = 1;
pub(crate) const ANIM_WORKSPACE_TRANSLATE: usize = 2;
pub(crate) const ANIM_WORKSPACE_FADE: usize = 3;
pub(crate) const ANIM_HOTSEAT_SCALE: usize = 4;
pub(crate) const ANIM_HOTSEAT_TRANSLATE: usize = 5;
pub(crate) const ANIM_OVERVIEW_SCALE: usize = 6;
pub(crate) const ANIM_OVERVIEW_TRANSLATE_X: usize = 7;
pub(crate) const ANIM_OVERVIEW_TRANSLATE_Y: usize = 8;
pub(crate) const ANIM_OVERVIEW_FADE: usize = 9;
pub(crate) const ANIM_ALL_APPS_FADE: usize = 10;
pub(crate) const ANIM_SCRIM_FADE: usize = 11;
pub(crate) const ANIM_OVERVIEW_MODAL: usize = 12;
pub(crate) const ANIM_DEPTH: usize = 13;
pub(crate) const ANIM_OVERVIEW_ACTIONS_FADE: usize = 14;
pub(crate) const ANIM_WORKSPACE_PAGE_TRANSLATE_X: usize = 15;
pub(crate) const ANIM_HOTSEAT_FADE: usize = 16;
pub(crate) const ANIM_ALL_APPS_BOTTOM_SHEET_FADE: usize = 19;

impl StateAnimationConfig {
    pub(crate) fn set_interpolator(&mut self, index: usize, value: Interpolator) {
        self.interpolators[index] = Some(value);
    }
}
