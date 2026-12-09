// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Direction of the navigation bar in the selected touch rotation.
use crate::util::display_controller::NavigationMode;
pub struct NavBarPosition { mode: NavigationMode, display_rotation: i32 }
impl NavBarPosition {
    pub fn for_rotation(mode: NavigationMode, display_rotation: i32) -> Self {
        Self { mode, display_rotation }
    }
    pub fn is_right_edge(&self) -> bool { self.mode != NavigationMode::NoButton && self.display_rotation == 1 }
    pub fn is_left_edge(&self) -> bool { self.mode != NavigationMode::NoButton && self.display_rotation == 3 }
    pub fn rotation(&self) -> f32 { if self.is_left_edge() { 90.0 } else if self.is_right_edge() { -90.0 } else { 0.0 } }
    pub(crate) fn inward_axis(&self) -> (bool, f32) {
        if self.is_left_edge() { (true, 1.0) }
        else if self.is_right_edge() { (true, -1.0) }
        else { (false, -1.0) }
    }
}
