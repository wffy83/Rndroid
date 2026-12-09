// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/policy/DividerSnapAlgorithm.java
// Copyright (C) 2015 The Android Open Source Project

//! Original DividerSnapAlgorithm constructor/targets in the shared Framework policy owner.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::Resources;
use std::{ffi::c_void, sync::Arc};
mod ids { include!(concat!(env!("OUT_DIR"), "/divider_snap_algorithm_resource_ids.rs")); }
struct SnapTarget { position: i32, _task_position: i32, _flag: i32, _distance_multiplier: f32, is_middle: bool }
impl SnapTarget {
    fn new(position: i32, flag: i32) -> Self {
        Self { position, _task_position: position, _flag: flag,
            _distance_multiplier: if flag == 0 { 1.0 } else { 0.35 }, is_middle: false }
    }
}
/// Same original Framework policy object and constructor-created snap targets.
pub struct DividerSnapAlgorithm {
    _minimum_fling_velocity: f32, _minimum_dismiss_velocity: f32,
    _display_width: i32, _display_height: i32, _divider_size: i32,
    _horizontal: bool, _insets: [i32; 4], _snap_mode: i32, free_snap: bool,
    _fixed_ratio: f32, _minimal_task: i32, _minimized_task_height: i32,
    targets: Vec<SnapTarget>, first: usize, last: usize, dismiss_start: usize, dismiss_end: usize, middle: usize,
}
impl DividerSnapAlgorithm {
    /// Original seven-argument overload: minimized=false and homeResizable=true.
    #[allow(clippy::too_many_arguments)]
    pub fn new(resources: &Resources, width: i32, height: i32, divider: i32,
        horizontal: bool, insets: [i32; 4], dock_side: i32) -> Result<Arc<Self>, CallbackFailure> {
        let minimum_fling_velocity = 400.0 * resources.display_metrics()?.density();
        let minimum_dismiss_velocity = 600.0 * resources.display_metrics()?.density();
        let snap_mode = resources.integer(ids::CONFIG_DOCKEDSTACKDIVIDERSNAPMODE).map_err(|error| error.into_callback_failure())?;
        let free_snap = resources.boolean(ids::CONFIG_DOCKEDSTACKDIVIDERFREESNAPMODE).map_err(|error| error.into_callback_failure())?;
        let fixed_ratio = resources.fraction(ids::DOCKED_STACK_DIVIDER_FIXED_RATIO, 1, 1).map_err(|error| error.into_callback_failure())?;
        let minimal_task = resources.dimension(ids::DEFAULT_MINIMAL_SIZE_RESIZABLE_TASK).map_err(|error| error.into_callback_failure())?;
        // Original seven-argument overload selects minimized=false, resizable=true.
        let minimized_task_height = resources.dimension(ids::TASK_HEIGHT_OF_MINIMIZED_MODE).map_err(|error| error.into_callback_failure())?;
        let maximum = if horizontal { height } else { width };
        let start = if horizontal { insets[1] } else { insets[0] };
        let end_inset = if horizontal { insets[3] } else { insets[2] };
        let end = maximum.wrapping_sub(end_inset);
        let middle_position = start.wrapping_add(end.wrapping_sub(start) / 2).wrapping_sub(divider / 2);
        let dismiss_start = divider.wrapping_neg().wrapping_add(if dock_side == 3 { insets[0] } else { 0 });
        let mut targets = vec![SnapTarget::new(dismiss_start, 1)];
        match snap_mode {
            0 | 1 => {
                let size = if snap_mode == 0 {
                    let other_start = if horizontal { insets[0] } else { insets[1] };
                    let other_end = if horizontal { width.wrapping_sub(insets[2]) } else { height.wrapping_sub(insets[3]) };
                    (9.0_f32 / 16.0 * other_end.wrapping_sub(other_start) as f32).floor() as i32
                } else { ((fixed_ratio * end.wrapping_sub(start) as f32) as i32).wrapping_sub(divider / 2) };
                let top = start.wrapping_add(size);
                let bottom = end.wrapping_sub(size).wrapping_sub(divider);
                if top.wrapping_sub(start) >= minimal_task { targets.push(SnapTarget::new(top, 0)); }
                targets.push(SnapTarget::new(middle_position, 0));
                if maximum.wrapping_sub(end_inset).wrapping_sub(bottom.wrapping_add(divider)) >= minimal_task {
                    targets.push(SnapTarget::new(bottom, 0));
                }
            }
            2 => targets.push(SnapTarget::new(middle_position, 0)),
            3 => {
                let mut position = minimized_task_height.wrapping_add(insets[1]);
                if !horizontal {
                    if dock_side == 1 { position = position.wrapping_add(insets[0]); }
                    else if dock_side == 3 { position = width.wrapping_sub(position).wrapping_sub(insets[2]).wrapping_sub(divider); }
                }
                targets.push(SnapTarget::new(position, 0));
            }
            _ => (), // Original switch has no default target.
        }
        targets.push(SnapTarget::new(maximum, 2));
        let last = targets.len() - 2;
        let dismiss_end = targets.len() - 1;
        let middle = targets.len() / 2;
        targets[middle].is_middle = true;
        Ok(Arc::new(Self { _minimum_fling_velocity: minimum_fling_velocity,
            _minimum_dismiss_velocity: minimum_dismiss_velocity, _display_width: width, _display_height: height,
            _divider_size: divider, _horizontal: horizontal, _insets: insets, _snap_mode: snap_mode,
            free_snap, _fixed_ratio: fixed_ratio, _minimal_task: minimal_task,
            _minimized_task_height: minimized_task_height, targets, first: 1, last, dismiss_start: 0, dismiss_end, middle }))
    }
    fn positions(&self) -> [i32; 5] { [self.targets[self.first].position, self.targets[self.last].position,
        self.targets[self.dismiss_start].position, self.targets[self.dismiss_end].position, self.targets[self.middle].position] }
    fn non_dismissing_position(&self, position: i32) -> i32 {
        // Original snap(position,false) first returns a fresh FLAG_NONE target
        // only when BOTH distinct side targets exist and the position is between
        // them. The caller immediately consumes its immutable position member.
        if self.free_snap && self.first != self.middle && self.last != self.middle
            && self.targets[self.first].position < position
            && position < self.targets[self.last].position { return position; }
        let mut selected = 0;
        let mut minimum = f32::MAX;
        for (index, target) in self.targets.iter().enumerate() {
            let distance = position.wrapping_sub(target.position).wrapping_abs() as f32;
            if distance < minimum { selected = index; minimum = distance; }
        }
        if selected == self.dismiss_start { selected = self.first; }
        else if selected == self.dismiss_end { selected = self.last; }
        self.targets[selected].position
    }
    fn dismissing_fraction(&self, position: i32) -> f32 {
        let start_inset = if self._horizontal { self._insets[1] } else { self._insets[0] };
        let first = self.targets[self.first].position;
        let last = self.targets[self.last].position;
        if position < first { 1.0 - position.wrapping_sub(start_inset) as f32 / first.wrapping_sub(start_inset) as f32 }
        else if position > last { position.wrapping_sub(last) as f32 /
            self.targets[self.dismiss_end].position.wrapping_sub(last).wrapping_sub(self._divider_size) as f32 }
        else { 0.0 }
    }
}
// API: C:com.android.internal.policy.DividerSnapAlgorithm#<init>(android.content.res.Resources,int,int,int,boolean,android.graphics.Rect,int)
unsafe extern "C" fn retain(value: *const c_void) { Arc::increment_strong_count(value.cast::<DividerSnapAlgorithm>()); }
// API: C:com.android.internal.policy.DividerSnapAlgorithm#<init>(android.content.res.Resources,int,int,int,boolean,android.graphics.Rect,int)
unsafe extern "C" fn release(value: *const c_void) { drop(Arc::from_raw(value.cast::<DividerSnapAlgorithm>())); }
/// # Safety
/// The synchronous Resources API handle is null only for the real System Resources;
/// present separately represents a nullable Resources argument. All outputs are writable.
// API: C:com.android.internal.policy.DividerSnapAlgorithm#<init>(android.content.res.Resources,int,int,int,boolean,android.graphics.Rect,int)
#[no_mangle]
pub unsafe extern "C" fn native_divider_snap_algorithm_sdk_new(resources: *const c_void, present: bool,
    width: i32, height: i32, divider: i32, horizontal: bool,
    left: i32, top: i32, right: i32, bottom: i32, dock_side: i32, output: *mut Reference) -> *mut c_void {
    let result = if !present { Err(native_throwable_sdk::null_pointer_failure()) } else {
        DividerSnapAlgorithm::new(&crate::native_system_resources::resources_from_handle(resources), width, height, divider,
            horizontal, [left, top, right, bottom], dock_side)
    };
    match result { Ok(owner) => { output.write(unsafe { Reference::from_raw_parts(Arc::into_raw(owner).cast(), retain, release) }); std::ptr::null_mut() },
        Err(failure) => failure.into_owned_handle() }
}
/// Immediate original SnapTarget.position reads; identities stay in the Framework target list.
/// # Safety
/// value is this constructor's live issued owner and output has room for five ints.
// API: M:com.android.internal.policy.DividerSnapAlgorithm#getFirstSplitTarget(), M:com.android.internal.policy.DividerSnapAlgorithm#getLastSplitTarget(), M:com.android.internal.policy.DividerSnapAlgorithm#getDismissStartTarget(), M:com.android.internal.policy.DividerSnapAlgorithm#getDismissEndTarget(), M:com.android.internal.policy.DividerSnapAlgorithm#getMiddleTarget(), F:com.android.internal.policy.DividerSnapAlgorithm.SnapTarget#position
#[no_mangle]
pub unsafe extern "C" fn native_divider_snap_algorithm_sdk_positions(value: *const Reference, output: *mut i32) {
    std::ptr::copy_nonoverlapping((*(*value).as_ptr().cast::<DividerSnapAlgorithm>()).positions().as_ptr(), output, 5);
}
/// # Safety
/// value is the live constructor-issued policy object.
// API: M:com.android.internal.policy.DividerSnapAlgorithm#calculateNonDismissingSnapTarget(int), F:com.android.internal.policy.DividerSnapAlgorithm.SnapTarget#position
#[no_mangle]
pub unsafe extern "C" fn native_divider_snap_algorithm_sdk_non_dismissing_position(value: *const Reference, position: i32) -> i32 {
    (*(*value).as_ptr().cast::<DividerSnapAlgorithm>()).non_dismissing_position(position)
}
/// # Safety
/// value is the live constructor-issued policy object.
// API: M:com.android.internal.policy.DividerSnapAlgorithm#calculateDismissingFraction(int)
#[no_mangle]
pub unsafe extern "C" fn native_divider_snap_algorithm_sdk_dismissing_fraction(value: *const Reference, position: i32) -> f32 {
    (*(*value).as_ptr().cast::<DividerSnapAlgorithm>()).dismissing_fraction(position)
}
