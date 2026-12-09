// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original per-display legacy AppTransition ready gates and boot placement tail.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::window_manager::display_content::DisplayContent;
use crate::window_manager::wallpaper_controller::WallpaperController;
use crate::window_manager::wms_instance::WindowManagerService;
use crate::window_manager::activity_record::ActivityRecord;
use crate::window_manager::root_window_container::RootDisplayChild;
use crate::window_manager::display_area::{DisplayAreaObject, same_container};
use crate::window_manager::task::Task;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_window_container_token_client::WindowContainerIdentity;
use std::any::Any;
use std::sync::{Arc, Mutex, Weak};
use std::collections::VecDeque;

/// One DisplayContent-owned controller with the same WallpaperController Arc.
#[allow(dead_code)]
pub(in crate::window_manager) struct AppTransitionController {
    service: Weak<WindowManagerService>,
    display_content: Weak<DisplayContent>,
    wallpaper_controller: Arc<WallpaperController>,
    remote_animation_definition: Option<Arc<dyn Any + Send + Sync>>,
    // Original ArrayMap uses same-object identity hash order; no Record has
    // been added during construction before transition readiness is entered.
    temp_transition_reasons: Mutex<Vec<(Arc<ActivityRecord>, i32)>>,
    temp_transition_windows: Vec<Arc<dyn WindowContainerIdentity>>,
}

impl AppTransitionController {
    fn group_count(display: &DisplayContent, group: u8) -> Result<usize, CallbackFailure> {
        if group == 2 { display.changing_transition_count() }
        else { display.app_transition_activity_count(group == 0) }
    }
    fn group_at(display: &DisplayContent, group: u8, index: usize)
        -> Result<Arc<dyn DisplayAreaObject>, CallbackFailure> {
        if group == 2 { display.changing_transition_at(index) }
        else { Ok(display.app_transition_activity_at(group == 0, index)?) }
    }
    fn activity(container: Arc<dyn DisplayAreaObject>)
        -> Result<Option<Arc<ActivityRecord>>, CallbackFailure> {
        if let Some(task) = container.clone().as_task() { task.top_non_finishing_activity() }
        else { Ok(container.as_activity_record()) }
    }
    fn parent(container: &Arc<dyn DisplayAreaObject>)
        -> Result<Option<Arc<dyn DisplayAreaObject>>, CallbackFailure> {
        match container.parent_for_ordering() {
            Some(parent) => parent.app_transition_target_parent(),
            None => Ok(None),
        }
    }
    // ArraySet uses the actual object's Native identity, including collision order.
    fn insert_container(set: &mut Vec<Arc<dyn DisplayAreaObject>>, value: Arc<dyn DisplayAreaObject>) {
        if set.iter().any(|entry| same_container(entry, &value)) { return; }
        let hash = Arc::as_ptr(&value).cast::<()>() as usize as i32;
        let index = set.partition_point(|entry| Arc::as_ptr(entry).cast::<()>() as usize as i32 <= hash);
        set.insert(index, value);
    }
    fn top_app(display: &DisplayContent, group: u8, ignore_invisible: bool)
        -> Result<Option<Arc<ActivityRecord>>, CallbackFailure> {
        let mut top: Option<Arc<ActivityRecord>> = None;
        let mut top_index = i32::MIN;
        for index in (0..Self::group_count(display, group)?).rev() {
            let Some(activity) = Self::activity(Self::group_at(display, group, index)?)? else { continue; };
            if ignore_invisible && !activity.is_visible() { continue; }
            let index = activity.prefix_order_index()?;
            if index > top_index { top_index = index; top = Some(activity); }
        }
        Ok(top)
    }
    fn task_view(container: &Arc<dyn DisplayAreaObject>) -> Result<bool, CallbackFailure> {
        if let Some(task) = container.clone().as_task() { return task.task_view_for_app_transition(); }
        Ok(match Self::parent(container)?.and_then(|parent| parent.as_task()) {
            Some(task) => task.remove_with_organizer_for_app_transition(),
            None => false,
        })
    }
    fn animation_targets(display: &DisplayContent, visible: bool)
        -> Result<Vec<Arc<dyn DisplayAreaObject>>, CallbackFailure> {
        let mut candidates = VecDeque::new();
        for index in 0..display.app_transition_activity_count(visible)? {
            let activity = display.app_transition_activity_at(visible, index)?;
            if activity.should_apply_app_transition(visible) {
                candidates.push_back(activity as Arc<dyn DisplayAreaObject>);
            }
        }
        let mut other_ancestors = Vec::new();
        for index in 0..display.app_transition_activity_count(!visible)? {
            let mut current = Some(display.app_transition_activity_at(!visible, index)? as Arc<dyn DisplayAreaObject>);
            while let Some(container) = current {
                Self::insert_container(&mut other_ancestors, container.clone());
                current = Self::parent(&container)?;
            }
        }
        let mut targets = Vec::new();
        while let Some(current) = candidates.pop_front() {
            let parent = Self::parent(&current)?;
            let mut siblings = vec![current.clone()];
            let mut promote = true;
            if Self::task_view(&current)? { continue; }
            let removing = match current.clone().as_task() {
                Some(task) => task.in_remove_task()?, None => false,
            };
            if parent.is_none() || !parent.as_ref().expect("nonnull parent").can_create_app_transition_target()
                || removing || display.is_changing_for_app_transition(parent.as_ref().expect("nonnull parent").as_ref())? {
                promote = false;
            } else {
                let parent = parent.as_ref().expect("nonnull parent");
                if other_ancestors.iter().any(|ancestor| same_container(ancestor, parent)) { promote = false; }
                if let Some(task) = current.clone().as_task() {
                    if task.adjacent_task_for_system_bars()?.is_some() { promote = false; }
                }
                let count = parent.animation_children()?.len();
                for index in 0..count {
                    let sibling = parent.animation_children()?.get(index).cloned()
                        .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
                    if let Some(index) = candidates.iter().position(|candidate| same_container(candidate, &sibling)) {
                        let sibling = candidates.remove(index).expect("same deque index");
                        if !Self::task_view(&sibling)? { siblings.push(sibling); }
                    } else if !same_container(&sibling, &current) && sibling.app_transition_visible()? {
                        promote = false;
                    }
                }
            }
            if promote { candidates.push_back(parent.expect("promotion has original parent")); }
            else { for sibling in siblings { Self::insert_container(&mut targets, sibling); } }
        }
        Ok(targets)
    }
    fn task_fragments_ready(&self, display: &DisplayContent) -> Result<bool, CallbackFailure> {
        if display.app_transition_for_launch()?.is_timeout() { return Ok(true); }
        let mut roots: Vec<Arc<Task>> = Vec::new();
        for group in 0..3 {
            for index in (0..Self::group_count(display, group)?).rev() {
                let container = Self::group_at(display, group, index)?;
                let root = if let Some(task) = container.clone().as_task() {
                    Some(task.root_task_for_launch_ticks().map_err(crate::window_manager::display_area::ordering_failure)?)
                } else {
                    container.as_activity_record().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                        .root_task_for_app_transition()?
                };
                if let Some(root) = root {
                    if !roots.iter().any(|old| Arc::ptr_eq(old, &root)) {
                        let hash = Arc::as_ptr(&root) as usize as i32;
                        let index = roots.partition_point(|old| Arc::as_ptr(old) as usize as i32 <= hash);
                        roots.insert(index, root);
                    }
                }
            }
        }
        for root in roots.into_iter().rev() {
            for leaf in root.leaf_task_fragments_top_down().map_err(crate::window_manager::display_area::ordering_failure)? {
                if !leaf.ready_for_app_transition()? { return Ok(false); }
            }
        }
        Ok(true)
    }
    fn defer_for_recents(&self, display: &DisplayContent) -> Result<bool, CallbackFailure> {
        for index in 0..display.app_transition_activity_count(true)? {
            if display.app_transition_activity_at(true, index)?.activity_type_for_task() == 3 { return Ok(false); }
        }
        let mut participants = Vec::new();
        for group in [0, 2] {
            for index in 0..Self::group_count(display, group)? {
                Self::insert_container(&mut participants, Self::group_at(display, group, index)?);
            }
        }
        let mut defer = false;
        for container in participants {
            if let Some(activity) = Self::activity(container)? {
                if !activity.is_animating(2, 8)? { return Ok(false); }
                defer = true;
            }
        }
        Ok(defer)
    }
    fn can_be_wallpaper_target(display: &DisplayContent, opening: bool) -> Result<bool, CallbackFailure> {
        for index in (0..display.app_transition_activity_count(opening)?).rev() {
            if display.app_transition_activity_at(opening, index)?.windows_can_be_wallpaper_target()? {
                return Ok(true);
            }
        }
        Ok(false)
    }
    fn old_wallpaper(&self, display: &DisplayContent)
        -> Result<Option<crate::window_manager::window_state::WindowStateReference>, CallbackFailure> {
        let target = self.wallpaper_controller.wallpaper_target_for_surface();
        let first = display.app_transition_for_launch()?.first_app_transition();
        // Original target discovery is evaluated even when wallpaperTarget is null.
        let opening = Self::animation_targets(display, true)?;
        let show = if let Some(target) = &target {
            target.window.has_wallpaper_for_window()
                || (matches!(first, 1 | 3) && !opening.is_empty()
                    && opening[0].clone().as_task().is_some()
                    && self.wallpaper_controller.is_wallpaper_visible_for_placement()
                        .map_err(crate::window_manager::display_area::ordering_failure)?)
        } else { false };
        let animating = if let Some(target) = &target {
            if target.window.is_animating(1 | 2, -1)? {
                let activity = target.window.activity_for_wallpaper()?;
                match activity {
                    Some(activity) => !display.activity_waiting_for_transition_start(&activity)?,
                    None => true,
                }
            } else { false }
        } else { false };
        Ok(if animating || !show { None } else { target })
    }
    fn target_type(target: Option<&Arc<dyn DisplayAreaObject>>) -> i32 {
        match target {
            Some(target) if target.clone().as_task().is_some() => 3,
            Some(target) if target.clone().as_activity_record().is_some() => 1,
            _ => 0,
        }
    }
    fn transit_compat(&self, display: &DisplayContent,
        wallpaper: Option<&crate::window_manager::window_state::WindowStateReference>,
        old_wallpaper: Option<&crate::window_manager::window_state::WindowStateReference>, skip: bool)
        -> Result<i32, CallbackFailure> {
        let transition = display.app_transition_for_launch()?;
        let top_open = Self::top_app(display, 0, false)?;
        let top_close = Self::top_app(display, 1, true)?;
        let open_wallpaper = Self::can_be_wallpaper_target(display, true)? && wallpaper.is_some();
        let close_wallpaper = Self::can_be_wallpaper_target(display, false)? && wallpaper.is_some();
        match transition.keyguard_transition() {
            7 => return Ok(if open_wallpaper { 21 } else { 20 }),
            8 => {
                if display.app_transition_activity_count(false)? != 0 { return Ok(6); }
                if display.app_transition_activity_count(true)? != 0
                    && display.app_transition_activity_at(true, 0)?.activity_type_for_task() == 5 { return Ok(33); }
                return Ok(22);
            }
            9 => return Ok(23),
            _ => (),
        }
        if top_open.as_ref().map_or(false, |app| app.activity_type_for_task() == 5) { return Ok(31); }
        if top_close.as_ref().map_or(false, |app| app.activity_type_for_task() == 5) { return Ok(32); }
        if skip { return Ok(-1); }
        let flags = transition.transit_flags();
        let first = transition.first_app_transition();
        if transition.contains_transit_request(6) && display.changing_transition_count()? != 0 {
            let kind = Self::target_type(Some(&display.changing_transition_at(0)?));
            return match kind {
                3 => Ok(27), 2 => Ok(30),
                _ => Err(native_throwable_sdk::illegal_state_message(Some(
                    &format!("TRANSIT_CHANGE with unrecognized changing type={kind}").to_utf16_vec()))),
            };
        }
        if flags & 0x10 != 0 { return Ok(26); }
        if first == 0 { return Ok(0); }
        if matches!(first, 1 | 2 | 3 | 4) {
            let mut all_open_visible = true;
            let mut translucent_open = display.app_transition_activity_count(true)? != 0;
            for index in (0..display.app_transition_activity_count(true)?).rev() {
                let activity = display.app_transition_activity_at(true, index)?;
                if !activity.is_visible() {
                    all_open_visible = false;
                    if activity.fills_parent_for_app_transition()? { translucent_open = false; }
                }
            }
            let mut translucent_close = display.app_transition_activity_count(false)? != 0;
            for index in (0..display.app_transition_activity_count(false)?).rev() {
                if display.app_transition_activity_at(false, index)?.fills_parent_for_app_transition()? {
                    translucent_close = false; break;
                }
            }
            if translucent_close && all_open_visible { return Ok(25); }
            if translucent_open && display.app_transition_activity_count(false)? == 0 { return Ok(24); }
        }
        if close_wallpaper && open_wallpaper {
            match first { 1 | 3 => return Ok(14), 2 | 4 => return Ok(15), _ => () }
        } else {
            if let Some(wallpaper) = old_wallpaper {
                if display.app_transition_activity_count(true)? != 0 {
                    if let Some(activity) = wallpaper.window.activity_for_wallpaper()? {
                        if !display.is_opening_activity(&activity)? && display.is_closing_activity(&activity)?
                            && top_close.as_ref().map_or(false, |top| Arc::ptr_eq(top, &activity)) { return Ok(12); }
                    }
                }
            }
            if let Some(wallpaper) = wallpaper {
                if wallpaper.window.is_visible() {
                    if let Some(activity) = wallpaper.window.activity_for_wallpaper()? {
                        if display.is_opening_activity(&activity)?
                            && top_open.as_ref().map_or(false, |top| Arc::ptr_eq(top, &activity)) { return Ok(13); }
                    }
                }
            }
        }
        let opening = Self::animation_targets(display, true)?;
        let closing = Self::animation_targets(display, false)?;
        let opening_type = Self::target_type(opening.first());
        let closing_type = Self::target_type(closing.first());
        if transition.contains_transit_request(3) && opening_type == 3 {
            return Ok(if top_open.as_ref().map_or(false, |top| top.activity_type_for_task() == 2) { 11 } else { 10 });
        }
        if transition.contains_transit_request(4) && closing_type == 3 { return Ok(11); }
        if transition.contains_transit_request(1) {
            match opening_type { 3 => return Ok(if flags & 0x20 != 0 { 16 } else { 8 }),
                1 => return Ok(6), 2 => return Ok(28), _ => () }
        }
        if transition.contains_transit_request(2) {
            match closing_type {
                3 => return Ok(9), 2 => return Ok(29),
                1 => {
                    for index in (0..display.app_transition_activity_count(false)?).rev() {
                        if display.app_transition_activity_at(false, index)?.visible_ignoring_keyguard_for_app_transition() {
                            return Ok(7);
                        }
                    }
                    return Ok(-1);
                }
                _ => (),
            }
        }
        if transition.contains_transit_request(5) && !opening.is_empty()
            && display.app_transition_activity_count(true)? != 0 { return Ok(18); }
        Ok(0)
    }
    fn highest_layout_activity(display: &DisplayContent,
        mut filter: impl FnMut(&Arc<ActivityRecord>) -> Result<bool, CallbackFailure>)
        -> Result<Option<Arc<ActivityRecord>>, CallbackFailure> {
        let mut best = None;
        let mut best_index = i32::MIN;
        for group in [1, 0, 2] {
            for index in 0..Self::group_count(display, group)? {
                let container = Self::group_at(display, group, index)?;
                let prefix = container.prefix_order_index()?;
                let Some(activity) = Self::activity(container)? else { continue; };
                if filter(&activity)? && prefix > best_index {
                    best_index = prefix;
                    best = Some(activity);
                }
            }
        }
        Ok(best)
    }
    fn animation_layout_activity(display: &DisplayContent, transit: i32, types: &[i32])
        -> Result<Option<Arc<ActivityRecord>>, CallbackFailure> {
        if let Some(activity) = Self::highest_layout_activity(display,
            |activity| activity.has_matching_remote_app_animation(transit, types))? { return Ok(Some(activity)); }
        if let Some(activity) = Self::highest_layout_activity(display, |activity|
            Ok(activity.fills_parent_for_app_transition()? && activity.find_main_window(true)?.is_some()))? {
            return Ok(Some(activity));
        }
        Self::highest_layout_activity(display, |activity| Ok(activity.find_main_window(true)?.is_some()))
    }
}

impl AppTransitionController {
    fn fail(message: &'static str) -> CallbackFailure {
        crate::window_manager::display_area::ordering_failure(message)
    }
    fn apply_animations(&self, display: &Arc<DisplayContent>, transit: i32,
        params: Option<&native_framework::native_window_manager_layout_params::WindowAttributes>, voice: bool)
        -> Result<(), CallbackFailure> {
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let recents = service.has_recents_animation_controller();
        if transit == -1 || (display.app_transition_activity_count(true)? == 0
            && display.app_transition_activity_count(false)? == 0) {
            if recents { return Err(Self::fail("actual RecentsAnimationController.sendTasksAppeared is not paired")); }
            return Ok(());
        }
        if matches!(transit, 6 | 7 | 18) {
            let mut closing_letterboxes = Vec::new();
            for index in 0..display.app_transition_activity_count(false)? {
                let app = display.app_transition_activity_at(false, index)?;
                if app.are_bounds_letterboxed_for_window()? {
                    let insets = app.letterbox_insets_for_app_transition()?;
                    closing_letterboxes.push((app, insets));
                }
            }
            for index in 0..display.app_transition_activity_count(true)? {
                let app = display.app_transition_activity_at(true, index)?;
                if app.are_bounds_letterboxed_for_window()? {
                    let opening_insets = app.letterbox_insets_for_app_transition()?;
                    for (closing, insets) in &closing_letterboxes {
                        if opening_insets == *insets {
                            app.set_needs_letterboxed_app_animation();
                            closing.set_needs_letterboxed_app_animation();
                        }
                    }
                }
            }
        }
        let opening = Self::animation_targets(display, true)?;
        let closing = Self::animation_targets(display, false)?;
        for (visible, targets) in [(true, opening), (false, closing)] {
            for target in targets {
                // Preserve the original descendants list. A nullable adapter
                // does not publish it into SurfaceAnimator's source collection.
                let mut sources: Vec<Arc<dyn DisplayAreaObject>> = Vec::new();
                for index in 0..display.app_transition_activity_count(visible)? {
                    let app = display.app_transition_activity_at(visible, index)?;
                    let mut parent = Self::parent(&(app.clone() as Arc<dyn DisplayAreaObject>))?;
                    while let Some(current) = parent {
                        if same_container(&current, &target) { sources.push(app.clone()); break; }
                        parent = Self::parent(&current)?;
                    }
                }
                self.observe("WindowContainer.applyAnimation", &format!("target_local=0x{:x} transit={transit} enter={visible} sources={}",
                    Arc::as_ptr(&target).cast::<()>() as usize, sources.len()), ||
                    self.apply_animation_target(&target, params, transit, visible, voice, &sources))?;
            }
        }
        if recents { return Err(Self::fail("actual RecentsAnimationController.sendTasksAppeared is not paired")); }
        for visible in [true, false] {
            for index in 0..display.app_transition_activity_count(visible)? {
                display.app_transition_activity_at(visible, index)?.clear_override_task_transition();
            }
        }
        if service.accessibility_has_display_magnifiers().map_err(Self::fail_owned)? {
            return Err(Self::fail("actual AccessibilityController.onAppWindowTransition is not paired"));
        }
        Ok(())
    }
    fn fail_owned(message: String) -> CallbackFailure { crate::window_manager::display_area::ordering_failure(message) }
    fn cancel_target(container: &Arc<dyn DisplayAreaObject>) -> Result<(), CallbackFailure> {
        if let Some(activity) = container.clone().as_activity_record() { activity.cancel_app_transition_animation() }
        else if let Some(task) = container.clone().as_task() { task.cancel_app_transition_animation() }
        else { Err(Self::fail("actual app animation target cancellation owner is not paired")) }
    }
    fn animation_attr(transit: i32, enter: bool) -> i32 {
        use native_framework::native_system_resources_client::styleables::*;
        let pair = match transit {
            6 | 24 | 28 => (WINDOWANIMATION_ACTIVITYOPENENTERANIMATION, WINDOWANIMATION_ACTIVITYOPENEXITANIMATION),
            7 | 25 | 29 => (WINDOWANIMATION_ACTIVITYCLOSEENTERANIMATION, WINDOWANIMATION_ACTIVITYCLOSEEXITANIMATION),
            8 => (WINDOWANIMATION_TASKOPENENTERANIMATION, WINDOWANIMATION_TASKOPENEXITANIMATION),
            9 => (WINDOWANIMATION_TASKCLOSEENTERANIMATION, WINDOWANIMATION_TASKCLOSEEXITANIMATION),
            10 => (WINDOWANIMATION_TASKTOFRONTENTERANIMATION, WINDOWANIMATION_TASKTOFRONTEXITANIMATION),
            11 => (WINDOWANIMATION_TASKTOBACKENTERANIMATION, WINDOWANIMATION_TASKTOBACKEXITANIMATION),
            13 => (WINDOWANIMATION_WALLPAPEROPENENTERANIMATION, WINDOWANIMATION_WALLPAPEROPENEXITANIMATION),
            12 => (WINDOWANIMATION_WALLPAPERCLOSEENTERANIMATION, WINDOWANIMATION_WALLPAPERCLOSEEXITANIMATION),
            14 => (WINDOWANIMATION_WALLPAPERINTRAOPENENTERANIMATION, WINDOWANIMATION_WALLPAPERINTRAOPENEXITANIMATION),
            15 => (WINDOWANIMATION_WALLPAPERINTRACLOSEENTERANIMATION, WINDOWANIMATION_WALLPAPERINTRACLOSEEXITANIMATION),
            16 => (WINDOWANIMATION_LAUNCHTASKBEHINDSOURCEANIMATION, WINDOWANIMATION_LAUNCHTASKBEHINDTARGETANIMATION),
            31 => (WINDOWANIMATION_DREAMACTIVITYOPENENTERANIMATION, WINDOWANIMATION_DREAMACTIVITYOPENEXITANIMATION),
            32 => return if enter { 0 } else { WINDOWANIMATION_DREAMACTIVITYCLOSEEXITANIMATION as i32 },
            _ => return 0,
        };
        if enter { pair.0 as i32 } else { pair.1 as i32 }
    }
    fn apply_animation_target(&self, container: &Arc<dyn DisplayAreaObject>,
        params: Option<&native_framework::native_window_manager_layout_params::WindowAttributes>,
        transit: i32, enter: bool, voice: bool,
        sources: &[Arc<dyn DisplayAreaObject>]) -> Result<bool, CallbackFailure> {
        let activity = container.clone().as_activity_record();
        let task = container.clone().as_task();
        if let Some(activity) = &activity {
            if !activity.prepare_app_animation_request() { return Ok(false); }
        }
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if service.transition_animation_disabled()? { Self::cancel_target(container)?; return Ok(false); }
        native_framework::native_trace_client::trace_begin(1 << 5, Some("WC#applyAnimation"));
        let result = (|| {
            let display = if let Some(activity) = &activity { activity.display_for_app_animation()? }
                else if let Some(task) = &task { task.display_for_app_animation()?.ok_or_else(native_throwable_sdk::null_pointer_failure)? }
                else { return Err(Self::fail("actual app animation target geometry owner is not paired")); };
            if !display.ok_to_animate_for_activity(false, false)? { return Self::cancel_target(container); }
            if let Some(task) = &task {
                if !enter && !matches!(task.activity_type_for_launch(), 2 | 3) {
                    let layering_task = display.ime_layering_window().map(|window| -> Result<_, CallbackFailure> {
                        window.activity_record()?.map(|record| record.task_for_info().map_err(Self::fail_owned))
                            .transpose().map(Option::flatten)
                    }).transpose()?.flatten();
                    if layering_task.as_ref().map_or(false, |layering| Arc::ptr_eq(layering, task))
                        && matches!(transit, 9 | 11) {
                        display.show_ime_screenshot()?;
                    }
                }
            }
            let transition = display.app_transition_for_launch()?;
            let clip_after = transition.clips_after_app_animation();
            // getAnimationAdapter reads bounds, TaskTransitionSpec and position
            // before loadAnimation's TaskView/organizer nullable branches.
            let mut bounds = if let Some(activity) = &activity { activity.app_animation_bounds()? }
                else { task.as_ref().expect("Task target").bounds_for_metrics()? };
            if task.is_some() && matches!(transit, 8 | 9 | 10 | 11 | 16)
                && service.has_task_transition_spec_for_app_animation() {
                return Err(Self::fail("actual TaskTransitionSpec rounded-corner animation bounds are not paired"));
            }
            let position = match &task { Some(task) => task.app_animation_position()?, None => (0, 0) };
            bounds.right = bounds.right.wrapping_sub(bounds.left);
            bounds.bottom = bounds.bottom.wrapping_sub(bounds.top);
            bounds.left = 0; bounds.top = 0;
            let _local_size = (bounds.right, bounds.bottom);
            if matches!(transit, 27 | 30) && enter && display.is_changing_for_app_transition(container.as_ref())? {
                return Err(Self::fail("actual changing WindowChangeAnimationSpec adapter is not paired"));
            }
            if let Some(activity) = &activity { activity.set_app_animation_bounds_layer(clip_after)?; }
            else { task.as_ref().expect("Task target").set_app_animation_bounds_layer(clip_after)?; }
            if Self::task_view(container)? { return Ok(()); }
            if let Some(task) = &task {
                if task.is_organized_for_input() && !matches!(task.windowing_mode_for_launch()?, 1 | 5 | 6) { return Ok(()); }
            }
            let info = display.display_info_for_policy().map_err(Self::fail_owned)?;
            let mut frame = native_framework::native_rect::Rect { left: 0, top: 0, right: info.app_width, bottom: info.app_height };
            let _display_frame = native_framework::native_rect::Rect { left: 0, top: 0, right: info.logical_width, bottom: info.logical_height };
            let mut insets = native_framework::native_rect::Rect::default();
            let mut stable = native_framework::native_rect::Rect::default();
            let mut surface = native_framework::native_rect::Rect::default();
            if let Some(activity) = &activity { activity.app_animation_frames(&mut frame, &mut insets, &mut stable, &mut surface)?; }
            else { task.as_ref().expect("Task target").app_animation_frames(&mut frame, &mut insets, &mut stable, &mut surface)?; }
            let behind = if let Some(activity) = &activity { activity.launch_task_behind() }
                else { task.as_ref().expect("Task target").launch_task_behind_for_app_animation()? };
            let enter = if behind { false } else { enter };
            let display_config = display.configuration_pair_for_child().map_err(Self::fail_owned)?.0;
            let (_ui_mode, _orientation) = (display_config.ui_mode, display_config.orientation);
            let _freeform = container.window_configuration_for_ordering()?.windowing_mode == 5;
            let customize = if activity.is_some() { true } else {
                let task = task.as_ref().expect("Task target");
                task.is_embedded_fragment()? && task.match_parent_bounds()?
            };
            if matches!(transit, 22 | 33 | 26) { return Ok(()); }
            if (matches!(transit, 20 | 21) && enter) || (transit == 23 && !enter)
                || transit == 18 || matches!(transit, 27 | 30)
                || (voice && matches!(transit, 6 | 8 | 10 | 7 | 9 | 11)) {
                self.diagnostic("loadAnimation.special", "unimplemented", &format!("transit={transit} enter={enter} voice={voice}"), None);
                return Err(Self::fail("actual special app transition Animation creation/execution is not paired"));
            }
            let attr = Self::animation_attr(transit, enter);
            if attr == 0 { self.diagnostic("loadAnimation", "nullable", &format!("transit={transit} enter={enter} attr=0"), None); return Ok(()); }
            if let Some(activity) = &activity {
                use native_framework::native_system_resources_client::styleables::*;
                let open = attr == WINDOWANIMATION_ACTIVITYOPENENTERANIMATION as i32 || attr == WINDOWANIMATION_ACTIVITYOPENEXITANIMATION as i32;
                let close = attr == WINDOWANIMATION_ACTIVITYCLOSEENTERANIMATION as i32 || attr == WINDOWANIMATION_ACTIVITYCLOSEEXITANIMATION as i32;
                if open || close {
                    let above = attr == WINDOWANIMATION_ACTIVITYOPENEXITANIMATION as i32 || attr == WINDOWANIMATION_ACTIVITYCLOSEENTERANIMATION as i32;
                    if activity.app_transition_custom_source(above)?.map_or(false, |source| source.has_custom_app_transition(open)) {
                        return Err(Self::fail("actual CustomAppTransition Animation loader is not paired"));
                    }
                }
            }
            let selected = self.observe("loadAnimation.selectResource", &format!("transit={transit} enter={enter} attr={attr} customize={customize}"), ||
                transition.app_animation_attr_resource(params, attr, transit, customize))?;
            match selected {
                None => { self.diagnostic("loadAnimation", "nullable", &format!("transit={transit} enter={enter} attr={attr} resource=None"), None); Ok(()) }
                Some(selected) => {
                    let animation = self.observe("loadAnimationSafely",
                        &format!("transit={transit} enter={enter} attr={attr} resource=0x{:x} context_identity=UNKNOWN context_source=same_AttributeCache_Entry", selected.resource_id),
                        || transition.load_selected_app_animation(&selected))?;
                    let Some(animation) = animation else { return Ok(()); };
                    animation.restrict_duration(3000)?;
                    animation.initialize(frame.right.wrapping_sub(frame.left),
                        frame.bottom.wrapping_sub(frame.top), info.app_width, info.app_height)?;
                    animation.scale_current_duration(service.transition_animation_scale_for_container());
                    let multi_window = !matches!(container.window_configuration_for_ordering()?.windowing_mode, 0 | 1);
                    let radius = if multi_window { 0.0 } else { display.corner_radius_for_app_animation()? };
                    // This real transition selected a Task target. AR's bounds
                    // layer/registry override is not replaced by Task's superclass.
                    let task = task.as_ref().ok_or_else(|| Self::fail(
                        "actual ActivityRecord positive animation bounds/registry path is not paired"))?;
                    let spec = crate::window_manager::window_animation_spec::WindowAnimationSpec::new(animation.clone(),
                        position, bounds, transition.can_skip_first_app_animation_frame(),
                        if clip_after { 0 } else { 1 }, radius);
                    let adapter = crate::window_manager::local_animation_adapter::LocalAnimationAdapter::new(spec,
                        &service.surface_animation_runner_for_container()?, task);
                    let flags = transition.transit_flags();
                    let boost = animation.z_adjustment() == 1 || matches!(transit, 7 | 9 | 12 | 15 | 25 | 26);
                    task.with_app_animation_state(|state| {
                        state.set_app_animation_transit(transit, flags, boost);
                        state.add_app_animation_sources(sources);
                    })?;
                    let mut background = None;
                    if matches!(transit, 8 | 9 | 10 | 11 | 16)
                        && container.window_configuration_for_ordering()?.windowing_mode == 1 {
                        let color = display.display_policy_for_insets().map_err(Self::fail_owned)?
                            .task_animation_background_color()?;
                        if let Some(area) = task.display_area_for_info().map_err(Self::fail_owned)? {
                            if color != 0 {
                                area.set_animation_background_color(color, false)?;
                                background = Some(crate::window_manager::surface_animator::BackgroundClear::new(&area));
                            }
                        }
                    }
                    if animation.show_backdrop() && task.is_embedded_fragment()?
                        && matches!(transit, 28 | 29 | 30) {
                        return Err(Self::fail("actual embedded TaskFragment animation backdrop supplier is not paired"));
                    }
                    let finished = background.as_ref().map(|callback| callback.clone()
                        as Arc<dyn crate::window_manager::display_area::AnimationFinishedCallback>);
                    let cancelled = background.map(|callback| callback
                        as Arc<dyn crate::window_manager::display_area::AnimationCancelledCallback>);
                    // The original IAnimationStarter evaluates its outer
                    // arguments, then the builder's lambda reads them again.
                    let _outer_transaction = task.pending_transaction()?;
                    let _outer_hidden = !container.app_transition_visible()?;
                    task.app_animation_owner()?.start(task.pending_transaction()?, adapter,
                        !container.app_transition_visible()?, 1, finished, cancelled)?;
                    if animation.show_wallpaper() { display.add_pending_layout_changes(4); }
                    Ok(())
                }
            }
        })();
        native_framework::native_trace_client::trace_end(1 << 5);
        result?;
        container.is_self_animating(0, -1)
    }
    /// Timeout precedes the rotation/app/specs/unknown/wallpaper gates. An
    /// undrawn actual opening Activity is a real defer, never invented readiness.
    fn transition_good_to_go(&self, display: &Arc<DisplayContent>, opening: bool)
        -> Result<bool, CallbackFailure> {
        let transition = display.app_transition_for_launch()?;
        if native_framework::native_protolog_owner::wm_debug_app_transitions_enabled() {
            return Err(Self::fail("AppTransitionController enabled readiness ProtoLog is not paired"));
        }
        if transition.is_timeout() { return Ok(true); }
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let default = service.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?
            .default_display_content().map_err(crate::window_manager::display_area::ordering_failure)?;
        if default.has_rotation_animation_for_transition() {
            return Err(Self::fail("AppTransitionController ScreenRotationAnimation readiness receiver is not paired"));
        }
        {
            let group = if opening { 0 } else { 2 };
            let count = Self::group_count(display, group)?;
            for index in 0..count {
                let Some(activity) = Self::activity(Self::group_at(display, group, index)?)? else { continue; };
                let all_drawn = activity.all_drawn_for_app_transition() && !activity.is_relaunching_for_window();
                if !all_drawn && !activity.starting_displayed_for_app_transition()
                    && !activity.starting_moved_for_app_transition() { return Ok(false); }
                if !all_drawn {
                    return Err(Self::fail("AppTransitionController actual Splash/Snapshot starting-data reason receiver is not paired"));
                }
                let mut reasons = self.temp_transition_reasons.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if let Some((_, reason)) = reasons.iter_mut().find(|(record, _)| Arc::ptr_eq(record, &activity)) {
                    *reason = 2;
                } else {
                    let hash = Arc::as_ptr(&activity) as usize as i32;
                    let index = reasons.partition_point(|(record, _)| Arc::as_ptr(record) as usize as i32 <= hash);
                    reasons.insert(index, (activity, 2));
                }
            }
        }
        if transition.is_fetching_specs() { return Ok(false); }
        if !display.unknown_app_visibilities_resolved()? { return Ok(false); }
        if self.wallpaper_controller.is_wallpaper_visible_for_placement()
            .map_err(crate::window_manager::display_area::ordering_failure)?
            && !self.wallpaper_controller.wallpaper_transition_ready()? {
            return Ok(false);
        }
        Ok(true)
    }
    fn diagnostic(&self, operation: &str, phase: &str, values: &str, failure: Option<&CallbackFailure>) {
        if !crate::window_manager::window_surface_placer::placement_diagnostics_enabled() { return; }
        let display = self.display_content.upgrade();
        let service = self.service.upgrade();
        let sequence = service.as_ref().map(|service| service.transaction_sequence_for_window());
        native_framework::native_log_output::info_record(3, "NativeWindowDiag",
            &format!("DIAG transition owner=AppTransitionController operation={operation} phase={phase} controller_local=0x{:x} display={:?} sequence={sequence:?} {values} {}",
                self as *const Self as usize, display.as_ref().map(|display| display.display_id_for_root()),
                crate::window_manager::window_surface_placer::placement_failure_fields(failure)));
    }
    fn observe<T>(&self, operation: &str, values: &str,
        call: impl FnOnce() -> Result<T, CallbackFailure>) -> Result<T, CallbackFailure> {
        self.diagnostic(operation, "enter", values, None);
        let result = call();
        self.diagnostic(operation, "return", values, result.as_ref().err());
        result
    }
    pub(in crate::window_manager) fn handle_app_transition_ready(&self) -> Result<(), CallbackFailure> {
        if crate::window_manager::window_surface_placer::placement_diagnostics_enabled() {
            let values = self.display_content.upgrade().map(|display|
                display.app_transition_participants_diagnostic()).unwrap_or_else(|| "participants=UNKNOWN".to_owned());
            self.diagnostic("handleAppTransitionReady", "enter", &values, None);
        }
        let result = self.handle_app_transition_ready_body();
        self.diagnostic("handleAppTransitionReady", "return", "", result.as_ref().err());
        result
    }
    fn handle_app_transition_ready_body(&self) -> Result<(), CallbackFailure> {
        let retired = std::mem::take(&mut *self.temp_transition_reasons.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner));
        drop(retired);
        let display = self.display_content.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !self.transition_good_to_go(&display, true)? || !self.transition_good_to_go(&display, false)? {
            return Ok(());
        }
        let transition = display.app_transition_for_launch()?;
        if !self.task_fragments_ready(&display)? || self.defer_for_recents(&display)? { return Ok(()); }
        native_framework::native_trace_client::trace_begin(1 << 5, Some("AppTransitionReady"));
        display.for_all_windows_top_to_bottom(&mut |window| {
            window.retained_window_reference().window.cleanup_animating_exit_window()?;
            Ok(false)
        })?;
        display.clear_no_animation_transition_tokens()?;
        transition.remove_timeout()?;
        display.clear_wallpaper_may_change();
        for index in 0..display.app_transition_activity_count(true)? {
            display.app_transition_activity_at(true, index)?.clear_animating_flags_for_app_transition()?;
        }
        for index in 0..display.changing_transition_count()? {
            if let Some(activity) = Self::activity(display.changing_transition_at(index)?)? {
                activity.clear_animating_flags_for_app_transition()?;
            }
        }
        self.wallpaper_controller.adjust_windows_for_app_transition()?;
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let atm = service.activity_task_manager_for_display_window_settings().map_err(CallbackFailure::new)?;
        if atm.is_monitoring_back_transition()? {
            return Err(Self::fail("AppTransitionController monitored BackNavigation targets receiver is not paired"));
        }
        let wallpaper = self.wallpaper_controller.wallpaper_target_for_surface();
        let old_wallpaper = self.old_wallpaper(&display)?;
        let transit = self.observe("getTransitCompatType", "", || self.transit_compat(
            &display, wallpaper.as_ref(), old_wallpaper.as_ref(), display.skip_app_transition_animation()))?;
        display.clear_skip_app_transition_animation();
        self.diagnostic("getTransitCompatType", "selected", &format!("transit={transit}"), None);
        let mut activity_types = Vec::new();
        for group in 0..3 {
            for index in (0..Self::group_count(&display, group)?).rev() {
                let container = Self::group_at(&display, group, index)?;
                let kind = match container.clone().as_task() {
                    Some(task) => task.activity_type_for_launch(),
                    None => container.as_activity_record().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                        .activity_type_for_task(),
                };
                if !activity_types.contains(&kind) { activity_types.push(kind); activity_types.sort_unstable(); }
            }
        }
        let layout_activity = Self::animation_layout_activity(&display, transit, &activity_types)?;
        let top_opening = Self::top_app(&display, 0, false)?;
        let top_closing = Self::top_app(&display, 1, false)?;
        let top_changing = Self::top_app(&display, 2, false)?;
        let layout_params = match &layout_activity {
            Some(activity) => activity.find_main_window(true)?.map(|window| window.window.attributes.clone()),
            None => None,
        };
        if transition.has_animation_override() || self.remote_animation_definition.is_some() {
            return Err(Self::fail("AppTransitionController actual remote-animation override receiver is not paired"));
        }
        // Same original SurfaceFreezer and sync transaction, after no matching
        // TaskFragment remote override. No copy of the freezer or its leash.
        for index in (0..display.changing_transition_count()?).rev() {
            if let Some(task) = display.changing_transition_at(index)?.as_task() {
                if task.is_embedded_fragment()? {
                    task.unfreeze_for_child_visibility()?;
                }
            }
        }
        let mut voice = false;
        for opening in [false, true] {
            for index in (0..display.app_transition_activity_count(opening)?).rev() {
                if display.app_transition_activity_at(opening, index)?.voice_interaction_for_app_transition() {
                    voice = true; break;
                }
            }
            if voice { break; }
        }
        let runner = service.surface_animation_runner_for_container()?;
        runner.defer_starting_animations();
        let applied = (|| {
            self.observe("applyAnimations", &format!("transit={transit}"), ||
                self.apply_animations(&display, transit, layout_params.as_deref(), voice))?;
            for index in 0..display.app_transition_activity_count(false)? {
                let activity = display.app_transition_activity_at(false, index)?;
                let values = format!("record_local=0x{:x} visible=false", Arc::as_ptr(&activity) as usize);
                self.observe("closing.commitVisibility", &values, || activity.commit_app_transition_visibility(false))?;
                self.observe("closing.updateReportedVisibility", &values, || activity.update_reported_visibility_for_removal())?;
                self.observe("closing.finishStartingWindow", &values, || activity.finish_closing_app_transition())?;
            }
            for index in 0..display.app_transition_activity_count(true)? {
                let activity = display.app_transition_activity_at(true, index)?;
                let values = format!("record_local=0x{:x} visible=true", Arc::as_ptr(&activity) as usize);
                self.observe("opening.commitVisibility", &values, || activity.commit_app_transition_visibility(true))?;
                let animating = crate::window_manager::display_area::app_transition_animating_container(
                    activity.clone() as Arc<dyn DisplayAreaObject>, 1)?;
                let receives_finish = match animating {
                    Some(container) => container.app_transition_has_source(&activity)?,
                    None => false,
                };
                if !receives_finish { display.add_no_animation_notify_token(&activity.token)?; }
                self.observe("opening.updateReportedVisibility", &values, || activity.update_reported_visibility_for_removal())?;
                self.observe("opening.showAllWindows", &values, || activity.show_app_transition_windows())?;
            }
            for index in 0..display.changing_transition_count()? {
                let container = display.changing_transition_at(index)?;
                self.observe("changing.applyAnimation", &format!("target_local=0x{:x} transit={transit}", Arc::as_ptr(&container).cast::<()>() as usize), ||
                    self.apply_animation_target(&container, None, transit, true, false, &[]))?;
            }
            self.observe("handleClosingChangingContainers", "", || display.handle_closing_changing_containers_without_participants())?;
            self.observe("setLastAppTransition", &format!("transit={transit}"), ||
                transition.set_last_app_transition(transit, top_opening.as_ref(), top_closing.as_ref(), top_changing.as_ref()))?;
            self.observe("goodToGo", &format!("transit={transit}"), || transition.good_to_go(transit, top_opening.as_ref()))
            // Original postAnimationCallback sees the null callback: no post.
        })();
        // Original finally: override clearing precedes runner continuation;
        // a continuation failure replaces a pending body failure.
        transition.clear_animation_override();
        self.diagnostic("clearOverride.finally", "return", "", None);
        self.observe("continueStartingAnimations.finally", "", || runner.continue_starting_animations())?;
        let layout_redo = applied?;
        self.observe("SnapshotController.onTransitionStarting", "", || service.snapshot_controller_for_activity()?.on_transition_starting(&display))?;
        self.observe("clearParticipants", "", || display.finish_app_transition_participant_sets())?;
        display.set_layout_needed_for_policy();
        self.observe("computeImeTarget", "update=true", || display.compute_ime_target(true))?;
        let count = self.temp_transition_reasons.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        atm.notify_activity_transition_starting(count, &mut |index| {
            let (record, reason) = self.temp_transition_reasons.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).get(index).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            let record: Arc<dyn crate::native_activity_task_manager::ActivityMetricsRecord> = record;
            Ok((record, reason))
        })?;
        native_framework::native_trace_client::trace_end(1 << 5);
        display.mark_layout_change_for_placement(layout_redo | 1 | 2);
        Ok(())
    }
    /// Keeps the already-created mWallpaperControllerLocked, not a new owner.
    pub(in crate::window_manager) fn new(service: &Arc<WindowManagerService>,
        display_content: &Arc<DisplayContent>, wallpaper: Arc<WallpaperController>)
        -> Arc<Self> {
        Arc::new(Self { service: Arc::downgrade(service),
            display_content: Arc::downgrade(display_content),
            wallpaper_controller: wallpaper,
            remote_animation_definition: None,
            temp_transition_reasons: Mutex::new(Vec::new()),
            temp_transition_windows: Vec::new() })
    }
}
