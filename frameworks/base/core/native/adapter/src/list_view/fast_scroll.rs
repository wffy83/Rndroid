// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/AbsListView.java
//   Copyright (C) 2006 The Android Open Source Project
// frameworks/base/core/java/android/widget/FastScroller.java
//   Copyright (C) 2008 The Android Open Source Project

//! AbsListView's fast scroll state, gestures, and overlay decorations.
mod animations;
mod decor;
mod sections;

use super::{
    input::{InputAction, Kind},
    r,
    scroll_listener::{IDLE, TOUCH_SCROLL},
    ListView, Result,
};
use crate::{
    native_handler_runtime_owner::uptime_millis,
    native_input_event::InputEvent,
    native_motion_event::MotionEvent,
    native_view::{object_owner::check_ui_owner, ViewObject},
    native_view_configuration::ViewConfiguration,
};
use decor::{Decor, SCROLLBAR_DEFAULT};
use sections::SectionData;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

const HIDE_DELAY: i32 = 1_500;
const MIN_PAGES: i32 = 4;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Hidden,
    Visible,
    Dragging,
}

struct State {
    in_layout: bool,
    phase: Phase,
    enabled: bool,
    always_visible: bool,
    long_list: bool,
    item_counts: [i32; 2],
    first_visible: i32,
    fraction: f32,
    armed: Option<(f32, u64)>,
    scroll_completed: bool,
    section: i32,
    showing_preview: bool,
    sections: SectionData,
    sections_dirty: bool,
    sections_revision: u64,
}

pub(super) struct FastScroller {
    decor: Decor,
    match_drag: bool,
    state: Mutex<State>,
}

impl FastScroller {
    unsafe fn new(list: &ListView, style: u32) -> Result<Arc<Self>> {
        let item_counts = [list.base.group().child_count() as i32, list.base.count()];
        let host = list.base.view();
        let context = host
            .context()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let decor = unsafe { Decor::new(list, style)? };
        let scroller = Arc::new(Self {
            decor,
            match_drag: context.application_target_sdk()? >= 11,
            state: Mutex::new(State {
                in_layout: false,
                phase: Phase::Hidden,
                enabled: false,
                always_visible: false,
                long_list: false,
                item_counts,
                first_visible: 0,
                fraction: 0.0,
                armed: None,
                scroll_completed: true,
                section: -1,
                showing_preview: false,
                sections: SectionData::default(),
                sections_dirty: true,
                sections_revision: 0,
            }),
        });
        let overlay = unsafe { host.overlay()? };
        unsafe {
            scroller.decor.layout(list)?;
            scroller
                .decor
                .transition(list, Phase::Hidden, false, false)?;
            scroller.decor.attach(&overlay)?;
        }
        let initialized = scroller.reload_sections(list)
            .and_then(|_| unsafe { scroller.update_long_list(list, item_counts) });
        if let Err(failure) = initialized {
            unsafe { scroller.decor.remove(&overlay); }
            return Err(failure);
        }
        Ok(scroller)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn enabled(&self) -> bool {
        let state = self.state();
        state.enabled && (state.always_visible || state.long_list)
    }

    fn always_visible(&self) -> bool {
        self.state().always_visible
    }

    fn on_sections_changed(&self) {
        // The active drag can still use its sections. The adapter sentinel is
        // checked when starting another drag or computing the thumb from rows.
        self.state().sections_dirty = true;
    }

    fn on_adapter_replaced(&self) {
        let retired = {
            let mut state = self.state();
            state.sections_dirty = true;
            state.sections_revision = state.sections_revision.wrapping_add(1);
            state.scroll_completed = true;
            state.section = -1;
            std::mem::take(&mut state.sections)
        };
        drop(retired);
    }

    unsafe fn configure(&self, list: &ListView, peek: bool) -> Result<()> {
        let always = self.always_visible();
        if !self.enabled() {
            let dragging = {
                let mut state = self.state();
                state.armed = None;
                state.phase == Phase::Dragging
            };
            if dragging {
                unsafe { self.release_intercept(list)? };
            }
            unsafe { self.set_phase(list, Phase::Hidden)? };
        } else if always || peek {
            unsafe { self.set_phase(list, Phase::Visible)? };
        }
        unsafe {
            list.base.view().resolve_padding()?;
            self.schedule_hide(list)
        }
    }

    unsafe fn set_phase(&self, list: &ListView, phase: Phase) -> Result<()> {
        list.cancel_fast_scroll_hide()?;
        let phase = if phase == Phase::Hidden && self.always_visible() {
            Phase::Visible
        } else {
            phase
        };
        let section = {
            let state = self.state();
            if state.phase == phase { return Ok(()); }
            state.section
        };
        let dragging = phase == Phase::Dragging;
        let preview = dragging && unsafe { self.refresh_preview(list, section)? };
        unsafe { self.decor.transition(list, phase, preview, true)? };
        {
            let mut state = self.state();
            state.showing_preview = preview;
            state.phase = phase;
        }
        unsafe { self.decor.set_dragging(dragging) }
    }

    unsafe fn schedule_hide(&self, list: &ListView) -> Result<()> {
        list.cancel_fast_scroll_hide()?;
        if !self.always_visible()
            && self.enabled()
            && self.state().phase == Phase::Visible
            && list.base.view().is_attached_to_window()
        {
            unsafe { list.schedule_press(Kind::FastScrollHide, HIDE_DELAY)? };
        }
        Ok(())
    }

    unsafe fn update_long_list(&self, list: &ListView, [visible, total]: [i32; 2]) -> Result<()> {
        let changed = {
            let mut state = self.state();
            let long_list = visible > 0 && total / visible >= MIN_PAGES;
            std::mem::replace(&mut state.long_list, long_list) != long_list
        };
        if changed {
            unsafe { self.configure(list, false)? };
        }
        Ok(())
    }

    unsafe fn on_item_counts_changed(&self, list: &ListView, counts: [i32; 2]) -> Result<()> {
        let old = std::mem::replace(&mut self.state().item_counts, counts);
        if old != counts {
            let [visible, total] = counts;
            let first = list.base.first_visible_position();
            unsafe {
                self.update_thumb_from_items(list, first, visible, total)?;
                self.update_long_list(list, counts)?;
            }
        }
        Ok(())
    }

    unsafe fn update_thumb_from_items(&self, list: &ListView, first: i32, visible: i32, total: i32)
        -> Result<()> {
        if total > visible && self.state().phase != Phase::Dragging {
            if let Some(fraction) = self.progress_from_items(list, first, visible, total)? {
                self.state().fraction = fraction;
                unsafe { self.decor.set_progress(fraction)? };
            }
        }
        Ok(())
    }

    unsafe fn update(&self, list: &ListView, first: i32, visible: i32, total: i32) -> Result<()> {
        if !self.enabled() {
            return unsafe { self.set_phase(list, Phase::Hidden) };
        }
        unsafe { self.update_thumb_from_items(list, first, visible, total)?; }
        let show = {
            let mut state = self.state();
            state.scroll_completed = true;
            let changed = std::mem::replace(&mut state.first_visible, first) != first;
            changed && state.phase != Phase::Dragging
        };
        if show {
            unsafe {
                self.set_phase(list, Phase::Visible)?;
                self.schedule_hide(list)?;
            }
        }
        Ok(())
    }

    unsafe fn layout(&self, list: &ListView) -> Result<()> {
        if std::mem::replace(&mut self.state().in_layout, true) {
            return Ok(());
        }
        // Resolving host padding can dispatch another RTL change during layout.
        let result = unsafe { self.decor.layout(list) }.and_then(|()| {
            let fraction = self.state().fraction;
            unsafe { self.decor.set_progress(fraction) }
        });
        self.state().in_layout = false;
        result
    }

    fn inside(&self, x: f32, y: f32) -> bool {
        let geometry = self.decor.geometry();
        let [left, top, right, bottom] = geometry.thumb.map(|coordinate| coordinate as f32);
        let adjust = (self.decor.minimum_touch_target as f32 - (right - left)).max(0.0);
        let x_inside = if geometry.right_side {
            x >= left - adjust
        } else {
            x <= right + adjust
        };
        let adjust = (self.decor.minimum_touch_target as f32 - (bottom - top)).max(0.0) / 2.0;
        let middle = self.state().fraction * geometry.range + geometry.offset;
        let radius = (bottom - top) / 2.0 + adjust;
        x_inside && (geometry.track_exists || (y >= middle - radius && y <= middle + radius))
    }

    fn fraction_at(&self, y: f32) -> f32 {
        let geometry = self.decor.geometry();
        if geometry.range <= 0.0 {
            0.0
        } else {
            ((y - geometry.offset) / geometry.range).clamp(0.0, 1.0)
        }
    }

    unsafe fn move_thumb(&self, list: &ListView, y: f32, force: bool) -> Result<()> {
        let fraction = self.fraction_at(y);
        self.state().fraction = fraction;
        unsafe { self.decor.set_progress(fraction)?; }
        if force || self.state().scroll_completed {
            unsafe { self.scroll_to_fraction(list, fraction)?; }
        }
        Ok(())
    }

    unsafe fn scroll_to_fraction(&self, list: &ListView, fraction: f32) -> Result<()> {
        let reload = {
            let mut state = self.state();
            state.scroll_completed = false;
            state.sections_dirty && state.sections.adapter.is_none()
        };
        if reload && !self.reload_sections(list)? {
            return Ok(());
        }
        let revision = self.state().sections_revision;
        let (position, section) = self.drag_target(fraction, list.base.count())?;
        if self.state().sections_revision != revision {
            return Ok(());
        }
        list.set_selection_from_top(position, 0)?;
        let previous = {
            let mut state = self.state();
            if state.sections_revision != revision {
                return Ok(());
            }
            let changed = std::mem::replace(&mut state.section, section) != section;
            changed.then_some(state.showing_preview)
        };
        if let Some(previously_showing) = previous {
            let show = unsafe { self.refresh_preview(list, section)? };
            if show != previously_showing {
                unsafe { self.decor.transition(list, Phase::Dragging, show, true)?; }
                self.state().showing_preview = show;
            }
        }
        Ok(())
    }

    unsafe fn refresh_preview(
        &self,
        list: &ListView,
        section: i32,
    ) -> Result<bool> {
        let label = self.section_label(section)?;
        let show = label
            .as_ref()
            .map(|label| label.text().len())
            .transpose()?
            .unwrap_or(0)
            > 0;
        unsafe { self.decor.set_preview(list, label)? };
        Ok(show)
    }

    unsafe fn begin_drag(&self, list: &ListView) -> Result<()> {
        self.state().armed = None;
        unsafe { self.set_phase(list, Phase::Dragging)? };
        let reload = {
            let state = self.state();
            state.sections_dirty || state.sections.adapter.is_none()
        };
        if reload {
            self.reload_sections(list)?;
        }
        unsafe { list.request_disallow_intercept_touch_event(true)? };
        list.report_scroll_state(TOUCH_SCROLL)?;
        // FastScroller cancels the host fling through the actual list touch entry.
        let cancel = MotionEvent::obtain_single(0, 0, 3, 0.0, 0.0, 0);
        unsafe { list.on_touch_event_super(&cancel)? };
        cancel.recycle()
    }

    unsafe fn release_intercept(&self, list: &ListView) -> Result<()> {
        unsafe { list.request_disallow_intercept_touch_event(false)? };
        list.report_scroll_state(IDLE)
    }

    unsafe fn intercept(&self, list: &ListView, event: &MotionEvent) -> Result<bool> {
        if !self.enabled() {
            return Ok(false);
        }
        match event.action_masked() {
            0 => {
                let point = event.point(0)?;
                if !self.inside(point.x, point.y) {
                    return Ok(false);
                }
                if !unsafe { list.base.view().is_in_scrolling_container()? } {
                    return Ok(true);
                }
                self.state().armed = Some((
                    point.y,
                    uptime_millis()
                        .saturating_add(ViewConfiguration::tap_timeout() as u64),
                ));
            }
            2 => {
                let point = event.point(0)?;
                if !self.inside(point.x, point.y) {
                    self.state().armed = None;
                } else {
                    let pending = self.state().armed;
                    if let Some((initial_y, _)) = pending.filter(|(_, deadline)| {
                        *deadline <= uptime_millis()
                    }) {
                        unsafe {
                            self.begin_drag(list)?;
                            self.scroll_to_fraction(list, self.fraction_at(initial_y))?;
                        }
                        return unsafe { self.touch(list, event) };
                    }
                }
            }
            1 | 3 => self.state().armed = None,
            _ => {}
        }
        Ok(false)
    }

    unsafe fn touch(&self, list: &ListView, event: &MotionEvent) -> Result<bool> {
        if !self.enabled() {
            return Ok(false);
        }
        let armed = self.state().armed;
        match event.action_masked() {
            0 => {
                let point = event.point(0)?;
                if self.inside(point.x, point.y)
                    && !unsafe { list.base.view().is_in_scrolling_container()? }
                {
                    unsafe { self.begin_drag(list)? };
                    return Ok(true);
                }
            }
            2 => {
                let y = event.point(0)?.y;
                let start = armed
                    .is_some_and(|(initial_y, _)| (initial_y - y).abs() > list.touch_slop as f32);
                if start {
                    unsafe { self.begin_drag(list)? };
                }
                if self.state().phase == Phase::Dragging {
                    unsafe { self.move_thumb(list, y, false)? };
                    return Ok(true);
                }
            }
            1 => {
                if armed.is_some() {
                    unsafe {
                        self.begin_drag(list)?;
                        self.move_thumb(list, event.point(0)?.y, true)?;
                    }
                }
                self.state().armed = None;
                if self.state().phase == Phase::Dragging {
                    unsafe {
                        self.release_intercept(list)?;
                        self.set_phase(list, Phase::Visible)?;
                        self.schedule_hide(list)?;
                    }
                    return Ok(true);
                }
            }
            3 => self.state().armed = None,
            _ => {}
        }
        Ok(false)
    }

    unsafe fn detach(&self, list: &ListView) -> Result<()> {
        let dragging = {
            let mut state = self.state();
            let dragging = state.phase == Phase::Dragging;
            state.phase = Phase::Hidden;
            state.armed = None;
            state.showing_preview = false;
            dragging
        };
        let hide = list.cancel_fast_scroll_hide();
        let release = if dragging {
            unsafe { self.release_intercept(list) }
        } else {
            Ok(())
        };
        let animations = self.decor.cancel_animations();
        hide.and(release)
            .and(animations)
            .and(unsafe { self.decor.transition(list, Phase::Hidden, false, false) })
            .and(unsafe { self.decor.set_dragging(false) })
    }
}

impl ListView {
    fn fast_scroll_flags(&self) -> (bool, bool) {
        let state = self.state();
        (state.fast_scroll_enabled, state.fast_scroll_always_visible)
    }

    fn fast_scroller(&self) -> Option<Arc<FastScroller>> {
        self.state().fast_scroller.clone()
    }

    pub(super) unsafe fn initialize_fast_scroll(&self) -> Result<()> {
        let (requested, always) = self.fast_scroll_flags();
        if requested || always {
            self.state().fast_scroll_enabled = true;
            unsafe { self.apply_fast_scroll(false, true)? };
            if always {
                unsafe { self.apply_fast_scroll(true, true)? };
            }
        }
        Ok(())
    }

    pub(super) unsafe fn apply_fast_scroll(&self, always: bool, value: bool) -> Result<()> {
        let scroller = match self.fast_scroller() {
            Some(existing) => existing,
            None if !always && value => {
                let style = self.state().fast_scroll_style;
                let created = unsafe { FastScroller::new(self, style)? };
                self.state().fast_scroller = Some(created.clone());
                created
            }
            None => return self.base.view().resolve_padding(),
        };
        if always {
            scroller.state().always_visible = value;
        } else {
            scroller.state().enabled = value;
        }
        unsafe { scroller.configure(self, !always)? };
        if !always {
            unsafe { scroller.layout(self)? };
        }
        Ok(())
    }

    unsafe fn apply_or_post_fast_scroll(&self, always: bool, value: bool) -> Result<()> {
        let view = self.base.view();
        if check_ui_owner(view).is_ok() {
            return unsafe { self.apply_fast_scroll(always, value) };
        }
        let action = InputAction::new(self.same.clone(), Kind::SetFastScroll { always, value });
        unsafe { view.reference()?.post_queued_action(action, 0) }?;
        Ok(())
    }

    pub(super) unsafe fn set_fast_scroll_enabled(&self, enabled: bool) -> Result<()> {
        let previous = std::mem::replace(&mut self.state().fast_scroll_enabled, enabled);
        if previous != enabled {
            unsafe { self.apply_or_post_fast_scroll(false, enabled)? };
        }
        Ok(())
    }

    pub(super) unsafe fn set_fast_scroll_always_visible(&self, always: bool) -> Result<()> {
        if self.fast_scroll_flags().1 == always {
            return Ok(());
        }
        if always {
            unsafe { self.set_fast_scroll_enabled(true)? };
        }
        self.state().fast_scroll_always_visible = always;
        unsafe { self.apply_or_post_fast_scroll(true, always) }
    }

    pub(super) fn is_fast_scroll_enabled(&self) -> bool {
        self.fast_scroller()
            .map_or_else(|| self.fast_scroll_flags().0, |scroller| scroller.enabled())
    }

    pub(super) fn is_fast_scroll_always_visible(&self) -> bool {
        self.fast_scroller().map_or_else(
            || {
                let (enabled, always) = self.fast_scroll_flags();
                enabled && always
            },
            |scroller| scroller.enabled() && scroller.always_visible(),
        )
    }

    pub(crate) fn fast_scroller_width(&self) -> i32 {
        self.fast_scroller()
            .filter(|scroller| scroller.enabled())
            .map_or(0, |scroller| scroller.decor.width())
    }

    pub(super) unsafe fn set_fast_scroll_style(&self, style: u32) -> Result<()> {
        self.state().fast_scroll_style = style;
        if let Some(scroller) = self.fast_scroller() {
            unsafe {
                scroller.decor.set_style(self, style)?;
                scroller.layout(self)?;
            }
        }
        Ok(())
    }

    pub(super) unsafe fn layout_fast_scroll(&self) -> Result<()> {
        if let Some(scroller) = self.fast_scroller() {
            unsafe { scroller.layout(self)? };
        }
        Ok(())
    }

    pub(super) unsafe fn fast_scroll_layout_direction_changed(&self, direction: i32) -> Result<()> {
        if let Some(scroller) = self.fast_scroller() {
            let position = self.base.view().scrollbar_style_and_position().1;
            if position == SCROLLBAR_DEFAULT && scroller.decor.geometry().right_side != (direction != 1) {
                unsafe { scroller.layout(self)? };
            }
        }
        Ok(())
    }

    pub(super) unsafe fn fast_scroll_items_laid_out(&self) -> Result<()> {
        if let Some(scroller) = self.fast_scroller() {
            let counts = [self.base.group().child_count() as i32, self.base.count()];
            unsafe { scroller.on_item_counts_changed(self, counts)?; }
        }
        Ok(())
    }

    pub(super) fn invalidate_fast_scroll_sections(&self) {
        if let Some(scroller) = self.fast_scroller() {
            scroller.on_sections_changed();
        }
    }

    pub(super) fn retire_fast_scroll_sections(&self) {
        if let Some(scroller) = self.fast_scroller() {
            scroller.on_adapter_replaced();
        }
    }

    pub(super) unsafe fn notify_fast_scroll(&self) -> Result<()> {
        if let Some(scroller) = self.fast_scroller() {
            unsafe {
                scroller.update(
                    self,
                    self.base.first_visible_position(),
                    self.base.group().child_count() as i32,
                    self.base.count(),
                )?
            };
        }
        Ok(())
    }

    pub(super) unsafe fn hide_fast_scroll(&self) -> Result<()> {
        if let Some(scroller) = self.fast_scroller() {
            if !scroller.always_visible() && scroller.state().phase == Phase::Visible {
                unsafe { scroller.set_phase(self, Phase::Hidden)? };
            }
        }
        Ok(())
    }

    pub(super) unsafe fn detach_fast_scroll(&self) -> Result<()> {
        if let Some(scroller) = self.fast_scroller() {
            unsafe { scroller.detach(self)? };
        }
        Ok(())
    }

    pub(super) unsafe fn attach_fast_scroll(&self) -> Result<()> {
        if let Some(scroller) = self.fast_scroller() {
            unsafe { scroller.configure(self, false)? };
        }
        Ok(())
    }

    pub(super) unsafe fn intercept_fast_scroll(&self, event: &MotionEvent) -> Result<bool> {
        match self.fast_scroller() {
            Some(scroller) => unsafe { scroller.intercept(self, event) },
            None => Ok(false),
        }
    }

    pub(super) unsafe fn hover_fast_scroll(&self, event: &MotionEvent) -> Result<()> {
        let Some(scroller) = self.fast_scroller() else { return Ok(()); };
        if matches!(event.action_masked(), 7 | 9) && scroller.enabled()
            && scroller.state().phase == Phase::Hidden
        {
            let point = event.point(0)?;
            if scroller.inside(point.x, point.y) {
                unsafe {
                    scroller.set_phase(self, Phase::Visible)?;
                    scroller.schedule_hide(self)?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn fast_scroll_has_pointer(&self, event: &MotionEvent) -> Result<bool> {
        let Some(scroller) = self.fast_scroller() else { return Ok(false); };
        if scroller.state().phase == Phase::Dragging {
            return Ok(true);
        }
        let point = event.point(0)?;
        Ok(scroller.inside(point.x, point.y))
    }

    pub(super) unsafe fn touch_fast_scroll(&self, event: &MotionEvent) -> Result<bool> {
        match self.fast_scroller() {
            Some(scroller) => unsafe { scroller.touch(self, event) },
            None => Ok(false),
        }
    }
}
