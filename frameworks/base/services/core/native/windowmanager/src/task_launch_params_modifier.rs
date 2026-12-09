// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/wm/TaskLaunchParamsModifier.java
// Copyright (C) 2015 The Android Open Source Project

//! TaskLaunchParamsModifier's original Home request path. It consumes the same concrete
//! Record, Task and TaskDisplayArea retained by the original Starter/LaunchParamsController.

#[cfg(target_os = "android")]
use native_framework::native_package_manager_internal_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::window_manager::activity_record::ActivityRecord;
use crate::window_manager::display_area::TaskDisplayArea;
use crate::window_manager::root_window_container::RootWindowContainer;
use crate::window_manager::task::Task;
use crate::native_activity_task_manager::launch_params::{LaunchParams, LaunchRequest, ModifierResult, Phase};
use crate::native_activity_task_manager::ActivityTaskManagerAuthority;
use native_framework::native_activity_options::ActivityOptionsReference;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_rect::Rect;
use native_package_manager_internal_client::ActivityWindowLayoutReference;
use std::sync::Arc;

fn diagnostic(message: impl Into<String>) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message.into()))
}

// Original onCalculate arguments plus its containing Root/ATMS fields, without a new carrier.
#[allow(clippy::too_many_arguments)]
pub(in crate::window_manager) fn calculate(root: &RootWindowContainer, service: &ActivityTaskManagerAuthority,
    task: Option<&Arc<Task>>, activity: Option<&Arc<ActivityRecord>>,
    options: Option<&ActivityOptionsReference>, request: Option<LaunchRequest>, phase: Phase,
    current: &LaunchParams) -> Result<ModifierResult, CallbackFailure> {
    // The original modifier calls getRootActivity twice when non-null. These calls have no
    // intervening callback, but both read the same live hierarchy rather than a task-ID map.
    let root_activity = match task {
        Some(task) => match task.root_activity_for_launch()? {
            Some(_) => task.root_activity_for_launch()?,
            None => activity.cloned(),
        },
        None => activity.cloned(),
    };
    let Some(record) = root_activity else { return Ok(ModifierResult::Skip); };
    let activity = activity.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let parsed = options.map(native_framework::native_activity_options::home_options_from_reference);
    let mut area = parsed.as_ref().and_then(|options| options.task_display_area.as_ref())
        .map(TaskDisplayArea::from_remote_token).transpose()?.flatten();
    // This original makeBasic/fromBundle object has no feature-ID/caller-display setters.
    // Its real launch-display value is still queried when a valid token upgraded to null.
    if area.is_none() {
        if let Some(display_id) = parsed.as_ref().map(|options| options.launch_display_id)
            .filter(|id| *id != -1) {
            area = root.launch_display_content(display_id)?.map(|content|
                content.default_task_display_area()).transpose().map_err(diagnostic)?;
        }
    }
    if area.is_none() {
        if let Some(task) = task { area = task.display_area_for_launch()?; }
    }
    if area.is_none() {
        area = current.preferred_area.as_ref().map(|area| Arc::clone(area)
            .into_wms_display_area().downcast::<TaskDisplayArea>()
            .map_err(|_| diagnostic("LaunchParams preferred area concrete type mismatch"))).transpose()?;
    }
    let capabilities = service.windowing_capabilities().map_err(CallbackFailure::new)?;
    if area.as_ref().map(|area| area.display_id_for_options()).transpose()?
        .map_or(false, |id| !capabilities.supports_multi_display && id != 0) {
        area = Some(root.default_launch_area()?);
    }
    if let Some(selected) = area.as_ref() {
        if activity.activity_type_for_task() == 2
            && !root.can_start_home_on_launch_area(&activity.info_value(), selected)? {
            area = Some(root.default_launch_area()?);
        }
    }
    let mut area = match area {
        Some(area) => area,
        None => root.fallback_launch_area(activity, request)?,
    };
    let area_config = area.configuration_pair().map_err(diagnostic)?.0;
    let area_mode = area_config.window.windowing_mode;
    let mut result = LaunchParams { preferred_area: Some(area.clone()), ..LaunchParams::default() };
    if phase == Phase::Display { return Ok(ModifierResult::Continue(result)); }

    let mut launch_mode = parsed.as_ref().map_or(0, |options| options.launch_windowing_mode);
    // Request.sourceRecord is the original null on this internal Home setter chain.
    if launch_mode == 0 {
        if let Some(task) = task {
            let task_area = task.display_area_for_launch()?;
            if task_area.as_ref().map_or(false, |task_area| Arc::ptr_eq(task_area, &area))
                && !task.root_task_for_launch_ticks().map_err(diagnostic)?
                    .reparent_leaf_task_if_relaunch()? {
                launch_mode = task.windowing_mode_for_launch()?;
            }
        }
    }
    let layout = record.info_value().activity_window_layout;
    let fullscreen_bounds = capabilities.supports_freeform_window_management
        && ((area_mode == 1 && launch_mode == 0) || launch_mode == 1);
    let freeform_policy = capabilities.supports_freeform_window_management
        && ((area_mode == 5 && launch_mode == 0) || launch_mode == 5);
    let can_apply_layout = layout.is_some() && (freeform_policy || fullscreen_bounds);
    let mut initial_bounds = false;
    // canUseActivityOptionsLaunchBounds first rejects Home's real null launch-bounds field;
    // it never supplies an empty Rect as a replacement for a missing owner capability.
    if can_apply_layout {
        result.bounds = current.bounds;
        layout_bounds(&record, &area, layout.as_ref().expect("layout guard"), &mut result.bounds)?;
        if !result.bounds.is_empty() {
            if freeform_policy { launch_mode = 5; }
            initial_bounds = true;
        }
    }
    let mut fully_resolved = false;
    let display = area.display_id_for_options()?;
    if !current.is_empty() && !initial_bounds
        && current.preferred_area.as_ref().map(|area| area.display_id()).transpose()?
            .map_or(true, |id| id == display) {
        if current.windowing_mode != 0 && area_mode == 5 {
            launch_mode = current.windowing_mode;
            fully_resolved = launch_mode != 5;
        }
        if !current.bounds.is_empty() {
            result.bounds = current.bounds;
            fully_resolved = true;
        }
    }
    if area_mode == 5 && launch_mode != 2 {
        return Err(diagnostic("Freeform unresizable policy receiver is not paired on this Home path"));
    }
    result.windowing_mode = if launch_mode == area_mode { 0 } else { launch_mode };
    if phase == Phase::WindowingMode { return Ok(ModifierResult::Continue(result)); }
    // STEP 3's organizer search is skipped by the original nonnull Home option TDA token,
    // even if that token has since expired. Never substitute the selected area's new token.
    let resolved_mode = if launch_mode != 0 { launch_mode } else { area_mode };
    if parsed.as_ref().and_then(|options| options.task_display_area.as_ref()).is_none() {
        let mut activity_type = record.activity_type_for_task();
        if activity_type == 0 {
            activity_type = task.map_or(0, |task| task.activity_type_for_launch());
        }
        if activity_type == 0 {
            activity_type = parsed.as_ref().map_or(0, |options| options.launch_activity_type);
        }
        if activity_type == 0 { activity_type = 1; }
        if let Some(replacement) = root.launch_root_display_area(&area, resolved_mode, activity_type)? {
            if !Arc::ptr_eq(&replacement, &area) {
                let mode = replacement.configuration_pair().map_err(diagnostic)?.0.window.windowing_mode;
                result.windowing_mode = if launch_mode == mode { 0 } else { launch_mode };
                if initial_bounds && freeform_policy {
                    result.bounds = Rect::default();
                    layout_bounds(&record, &replacement, layout.as_ref().expect("layout guard"),
                        &mut result.bounds)?;
                    initial_bounds = !result.bounds.is_empty();
                }
            }
            area = replacement;
        }
    }
    result.preferred_area = Some(area.clone());
    if phase == Phase::DisplayArea { return Ok(ModifierResult::Continue(result)); }
    if fully_resolved {
        if resolved_mode == 5 {
            let same_area = current.preferred_area.as_ref().map(|previous|
                Arc::clone(previous).into_wms_display_area().downcast::<TaskDisplayArea>()
                    .map(|previous| Arc::ptr_eq(&previous, &area)))
                .transpose().map_err(|_| diagnostic("LaunchParams area type mismatch"))?
                .unwrap_or(false);
            if !same_area { fit_bounds(root, &area, layout.as_ref(), &mut result.bounds)?; }
            avoid_conflict(&area, &mut result.bounds)?;
        }
    } else {
        task_bounds(root, &record, &area, layout.as_ref(), resolved_mode,
            initial_bounds, &mut result.bounds)?;
    }
    Ok(ModifierResult::Continue(result))
}

fn orientation_from_bounds(bounds: Rect) -> i32 {
    if bounds.width() > bounds.height() { 0 } else { 1 }
}

fn resolve_orientation(record: &ActivityRecord, area: &TaskDisplayArea, bounds: Rect)
    -> Result<i32, CallbackFailure> {
    let mut orientation = match record.info_value().activity_screen_orientation {
        5 | 14 => 14,
        0 | 6 | 8 | 11 => 0,
        1 | 7 | 9 | 12 => 1,
        _ => -1,
    };
    if orientation == 14 {
        orientation = if bounds.is_empty() {
            match area.configuration_pair().map_err(diagnostic)?.0.orientation {
                2 => 0, 1 => 1, _ => -1,
            }
        } else { orientation_from_bounds(bounds) };
    }
    if orientation == -1 {
        orientation = if bounds.is_empty() { 1 } else { orientation_from_bounds(bounds) };
    }
    Ok(orientation)
}

fn center(area: &TaskDisplayArea, width: i32, height: i32, bounds: &mut Rect)
    -> Result<(), CallbackFailure> {
    if bounds.is_empty() { *bounds = area.stable_rect().map_err(diagnostic)?; }
    let left = bounds.left.wrapping_add(bounds.right).wrapping_shr(1).wrapping_sub(width / 2);
    let top = bounds.top.wrapping_add(bounds.bottom).wrapping_shr(1).wrapping_sub(height / 2);
    *bounds = Rect { left, top, right: left.wrapping_add(width), bottom: top.wrapping_add(height) };
    Ok(())
}

fn default_freeform_size(record: &ActivityRecord, area: &TaskDisplayArea,
    layout: Option<&ActivityWindowLayoutReference>, orientation: i32, stable: Rect)
    -> Result<(i32, i32), CallbackFailure> {
    let density = area.configuration_pair().map_err(diagnostic)?.0.density_dpi as f32 / 160.0;
    let (width_dp, height_dp) = if orientation == 0 { (1064, 600) } else { (412, 732) };
    let freeform_width = (width_dp as f32 * density + 0.5) as i32;
    let freeform_height = (height_dp as f32 * density + 0.5) as i32;
    let (min_width, min_height) = layout.map_or((-1, -1), |layout|
        layout.values(|fields| (fields.min_width, fields.min_height)));
    let portrait_height = stable.width().min(stable.height());
    let other = stable.width().max(stable.height());
    if other == 0 {
        let message: Vec<u16> = "/ by zero".to_utf16_vec();
        return Err(native_throwable_sdk::arithmetic_message(Some(&message)));
    }
    let portrait_width = portrait_height.wrapping_mul(portrait_height).wrapping_div(other);
    let (max_width, max_height) = if orientation == 0 { (portrait_height, portrait_width) }
        else { (portrait_width, portrait_height) };
    let width = max_width.min(freeform_width.max(min_width));
    let height = max_height.min(freeform_height.max(min_height));
    let aspect = width.max(height) as f32 / width.min(height) as f32;
    let min_aspect = record.min_aspect_ratio()?;
    // The earlier CompatChanges/resource call may reenter. Read the current same Info here,
    // not an ActivityInfo value captured before getMinAspectRatio's original callbacks.
    let max_aspect = record.info_value().activity_max_aspect_ratio;
    let mut width = width;
    let mut height = height;
    if min_aspect >= 1.0 && aspect < min_aspect {
        if orientation == 0 { height = (width as f32 / min_aspect + 0.5) as i32; }
        else { width = (height as f32 / min_aspect + 0.5) as i32; }
    } else if max_aspect >= 1.0 && aspect > max_aspect {
        if orientation == 0 { height = (width as f32 / max_aspect + 0.5) as i32; }
        else { width = (height as f32 / max_aspect + 0.5) as i32; }
    }
    Ok((width, height))
}

fn task_bounds(root: &RootWindowContainer, record: &ActivityRecord, area: &TaskDisplayArea,
    layout: Option<&ActivityWindowLayoutReference>, mode: i32, has_initial: bool, bounds: &mut Rect)
    -> Result<(), CallbackFailure> {
    if mode != 5 && mode != 1 { return Ok(()); }
    let orientation = resolve_orientation(record, area, *bounds)?;
    if orientation != 0 && orientation != 1 {
        let message: Vec<u16> = format!("Orientation must be one of portrait or landscape, but it's {orientation}")
            .to_utf16_vec();
        return Err(native_throwable_sdk::illegal_state_message(Some(&message)));
    }
    let stable = area.stable_rect().map_err(diagnostic)?;
    let (width, height) = default_freeform_size(record, area, layout, orientation, stable)?;
    let mut default = Rect { left: 0, top: 0, right: width, bottom: height };
    let size_matches = default.width().wrapping_sub(bounds.width()).wrapping_abs() < 2
        && default.height().wrapping_sub(bounds.height()).wrapping_abs() < 2;
    if has_initial || size_matches {
        if orientation != orientation_from_bounds(*bounds) {
            center(area, bounds.height(), bounds.width(), bounds)?;
        }
    } else {
        fit_bounds(root, area, layout, &mut default)?;
        *bounds = Rect::default();
        center(area, default.width(), default.height(), bounds)?;
    }
    avoid_conflict(area, bounds)
}

fn layout_bounds(record: &ActivityRecord, area: &TaskDisplayArea, layout: &ActivityWindowLayoutReference,
    bounds: &mut Rect) -> Result<(), CallbackFailure> {
    let (horizontal, vertical, specified) = layout.values(|fields| {
        (fields.gravity & 7, fields.gravity & 0x70,
            fields.width >= 0 || fields.width_fraction >= 0.0
                || fields.height >= 0 || fields.height_fraction >= 0.0)
    });
    if !specified && horizontal == 0 && vertical == 0 { *bounds = Rect::default(); return Ok(()); }
    let stable = area.stable_rect().map_err(diagnostic)?;
    let (width, height) = if !specified {
        if bounds.is_empty() {
            // getLayoutBounds needs the same Root for its nested fit/RTL query.
            let root = area.root_for_launch()?;
            task_bounds(&root, record, area, Some(layout), 5, false, bounds)?;
        }
        (bounds.width(), bounds.height())
    } else {
        layout.values(|fields| {
            let mut width = stable.width();
            if fields.width > 0 && fields.width < width { width = fields.width; }
            else if fields.width_fraction > 0.0 && fields.width_fraction < 1.0 {
                width = (width as f32 * fields.width_fraction) as i32;
            }
            let mut height = stable.height();
            if fields.height > 0 && fields.height < height { height = fields.height; }
            else if fields.height_fraction > 0.0 && fields.height_fraction < 1.0 {
                height = (height as f32 * fields.height_fraction) as i32;
            }
            (width, height)
        })
    };
    let fraction_x = match horizontal { 3 => 0.0, 5 => 1.0, _ => 0.5 };
    let fraction_y = match vertical { 0x30 => 0.0, 0x50 => 1.0, _ => 0.5 };
    let left = stable.left.wrapping_add((fraction_x * stable.width().wrapping_sub(width) as f32) as i32);
    let top = stable.top.wrapping_add((fraction_y * stable.height().wrapping_sub(height) as f32) as i32);
    *bounds = Rect { left, top, right: left.wrapping_add(width), bottom: top.wrapping_add(height) };
    Ok(())
}

fn fit_bounds(root: &RootWindowContainer, area: &TaskDisplayArea,
    layout: Option<&ActivityWindowLayoutReference>, bounds: &mut Rect) -> Result<(), CallbackFailure> {
    let direction = (root.global_configuration_for_launch()?.screen_layout & 0xc0) >> 6;
    let mut stable = area.stable_rect().map_err(diagnostic)?;
    let density = area.configuration_pair().map_err(diagnostic)?.0.density_dpi as f32 / 160.0;
    let margin = (27.0 * density + 0.5) as i32;
    stable.left = stable.left.wrapping_add(margin);
    stable.top = stable.top.wrapping_add(margin);
    stable.right = stable.right.wrapping_sub(margin);
    stable.bottom = stable.bottom.wrapping_sub(margin);
    if stable.width() < bounds.width() || stable.height() < bounds.height() {
        let height_ratio = stable.width() as f32 / bounds.width() as f32;
        let width_ratio = stable.height() as f32 / bounds.height() as f32;
        let ratio = if height_ratio.is_nan() || width_ratio.is_nan() { f32::NAN }
            else { height_ratio.min(width_ratio) };
        let (min_width, min_height) = layout.map_or((-1, -1), |layout|
            layout.values(|fields| (fields.min_width, fields.min_height)));
        let width = min_width.max((bounds.width() as f32 * ratio) as i32);
        let height = min_height.max((bounds.height() as f32 * ratio) as i32);
        if stable.width() < width || stable.height() < height {
            let left = if direction == 2 { stable.right.wrapping_sub(width) } else { stable.left };
            *bounds = Rect { left, top: stable.top, right: left.wrapping_add(width),
                bottom: stable.top.wrapping_add(height) };
            return Ok(());
        }
        bounds.right = bounds.left.wrapping_add(width);
        bounds.bottom = bounds.top.wrapping_add(height);
    }
    let dx = if bounds.right > stable.right { stable.right.wrapping_sub(bounds.right) }
        else if bounds.left < stable.left { stable.left.wrapping_sub(bounds.left) } else { 0 };
    let dy = if bounds.top < stable.top { stable.top.wrapping_sub(bounds.top) }
        else if bounds.bottom > stable.bottom { stable.bottom.wrapping_sub(bounds.bottom) } else { 0 };
    offset(bounds, dx, dy);
    Ok(())
}

fn contains(available: Rect, bounds: Rect) -> bool {
    !available.is_empty() && available.left <= bounds.left && available.top <= bounds.top
        && available.right >= bounds.right && available.bottom >= bounds.bottom
}

fn offset(bounds: &mut Rect, dx: i32, dy: i32) {
    bounds.left = bounds.left.wrapping_add(dx);
    bounds.right = bounds.right.wrapping_add(dx);
    bounds.top = bounds.top.wrapping_add(dy);
    bounds.bottom = bounds.bottom.wrapping_add(dy);
}

fn conflict(tasks: &[Rect], bounds: Rect) -> bool {
    tasks.iter().any(|task| {
        let left = task.left.wrapping_sub(bounds.left).wrapping_abs() < 4;
        let top = task.top.wrapping_sub(bounds.top).wrapping_abs() < 4;
        let right = task.right.wrapping_sub(bounds.right).wrapping_abs() < 4;
        let bottom = task.bottom.wrapping_sub(bounds.bottom).wrapping_abs() < 4;
        (left || right) && (top || bottom)
    })
}

fn avoid_conflict(area: &TaskDisplayArea, bounds: &mut Rect) -> Result<(), CallbackFailure> {
    let tasks = area.freeform_child_bounds_for_launch()?;
    let available = area.configuration_pair().map_err(diagnostic)?.0.window.bounds;
    if !contains(available, *bounds) || !conflict(&tasks, *bounds) { return Ok(()); }
    let x = bounds.left.wrapping_add(bounds.right).wrapping_shr(1);
    let first_x = available.left.wrapping_mul(2).wrapping_add(available.right) / 3;
    let second_x = available.left.wrapping_add(available.right.wrapping_mul(2)) / 3;
    let y = bounds.top.wrapping_add(bounds.bottom).wrapping_shr(1);
    let first_y = available.top.wrapping_mul(2).wrapping_add(available.bottom) / 3;
    let second_y = available.top.wrapping_add(available.bottom.wrapping_mul(2)) / 3;
    let directions: &[(i32, i32)] = if x < first_x { &[(1, 0)] }
        else if x > second_x { &[(-1, 0)] }
        else if y < first_y || y > second_y { &[(1, 0), (-1, 0)] }
        else { &[(1, 1), (-1, -1)] };
    for (x_direction, y_direction) in directions {
        let dx = x_direction * (available.width() / 16).max(1);
        let dy = y_direction * (available.height() / 16).max(1);
        let mut candidate = *bounds;
        while conflict(&tasks, candidate) && contains(available, candidate) {
            offset(&mut candidate, dx, dy);
        }
        if !conflict(&tasks, candidate) && contains(available, candidate) {
            *bounds = candidate;
            break;
        }
    }
    Ok(())
}
