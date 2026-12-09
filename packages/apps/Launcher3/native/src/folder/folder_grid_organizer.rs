// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original unconditional FolderGridOrganizer constructor on MODEL. The
//! nonempty folder rank/preview traversal is a separate explicit boundary.
use crate::invariant_device_profile::InvariantDeviceProfile;
use native_graphics_point_sdk::Point;
use native_handler_runtime::CallbackFailure;
use std::cell::Cell;

pub struct FolderGridOrganizer{
    _point:Point,
    _max_count_x:i32,
    _max_count_y:i32,
    _max_items_per_page:i32,
    _num_items_in_folder:Cell<i32>,
    _count_x:Cell<i32>,
    _count_y:Cell<i32>,
    _displaying_upper_left_quadrant:Cell<bool>,
}
impl FolderGridOrganizer{
    pub fn new(profile:&InvariantDeviceProfile)->Result<Self,CallbackFailure>{
        // Original Point field initializer precedes the constructor's IDP reads.
        let point=Point::new()?;
        let profile=profile.fields();
        let max_count_x=profile.num_folder_columns;
        let max_count_y=profile.num_folder_rows;
        Ok(Self{_point:point,_max_count_x:max_count_x,_max_count_y:max_count_y,
            _max_items_per_page:max_count_x.wrapping_mul(max_count_y),
            _num_items_in_folder:Cell::new(0),_count_x:Cell::new(0),_count_y:Cell::new(0),
            _displaying_upper_left_quadrant:Cell::new(false)})
    }
}
