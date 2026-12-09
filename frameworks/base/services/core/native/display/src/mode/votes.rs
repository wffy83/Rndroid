// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DisplayModeDirector's original Vote/Summary/selection, using logical mode IDs.
//! VotesStorage remains an independent monitor; no DMS or SurfaceFlinger state lives here.
use native_framework::native_display_mode::Mode;
use native_framework::native_display_info::RefreshRateRange;
use native_monitor_client::Monitor;
use std::{collections::BTreeMap, sync::{Arc, Mutex}};

const TOLERANCE: f32 = 0.01;

/// Original DesiredDisplayModeSpecs, deliberately distinct from SF's config-ID value.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DesiredDisplayModeSpecs {
    pub base_mode_id: i32,
    pub allow_group_switching: bool,
    /// Physical min/max followed by render min/max.
    pub primary: [f32; 4],
    /// Same order, with the original app-request priority cutoff.
    pub app_request: [f32; 4],
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Vote {
    width: i32,
    height: i32,
    physical: RefreshRateRange,
    render: RefreshRateRange,
    disable_switching: bool,
    base_rate: f32,
}
impl Default for Vote {
    fn default() -> Self {
        Self { width: -1, height: -1,
            physical: RefreshRateRange::new(0.0, f32::INFINITY),
            render: RefreshRateRange::new(0.0, f32::INFINITY),
            disable_switching: false, base_rate: 0.0 }
    }
}
impl Vote {
    pub(super) fn physical(min: f32, max: f32) -> Self {
        Self { physical: RefreshRateRange::new(min, max), disable_switching: min == max,
            ..Self::default() }
    }
    pub(super) fn render(min: f32, max: f32) -> Self {
        Self { render: RefreshRateRange::new(min, max), ..Self::default() }
    }
    pub(super) fn size(width: i32, height: i32) -> Self {
        Self { width, height, ..Self::default() }
    }
    pub(super) fn disable_switching() -> Self {
        Self { disable_switching: true, ..Self::default() }
    }
    pub(super) fn base_rate(base_rate: f32) -> Self {
        Self { base_rate, ..Self::default() }
    }
}

pub(super) struct VotesStorage {
    monitor: Monitor,
    votes: Mutex<BTreeMap<i32, BTreeMap<i32, Vote>>>,
}
impl VotesStorage {
    pub(super) fn new() -> Self { Self { monitor: Monitor::new(), votes: Mutex::new(BTreeMap::new()) } }
    /// The caller notifies Director only after this original storage monitor is released.
    /// Even removal of an absent vote is a notification in the original implementation.
    pub(super) fn update(&self, display: i32, priority: i32, vote: Option<Vote>) -> bool {
        if !(0..=14).contains(&priority) {
            native_framework::native_log_output::warning_record(3, "VotesStorage",
                &format!("Received a vote with an invalid priority, ignoring: priority={priority}, vote={vote:?}"));
            return false;
        }
        let _monitor = self.monitor.enter();
        let mut storage = self.votes.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let votes = storage.entry(display).or_default();
        match vote { Some(vote) => { votes.insert(priority, vote); }, None => { votes.remove(&priority); } }
        true
    }
    pub(super) fn get(&self, display: i32) -> BTreeMap<i32, Vote> {
        let _monitor = self.monitor.enter();
        let storage = self.votes.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut result = storage.get(&display).cloned().unwrap_or_default();
        if let Some(global) = storage.get(&-1) {
            for (priority, vote) in global { result.entry(*priority).or_insert(*vote); }
        }
        result
    }
}

struct Summary {
    physical_min: f32, physical_max: f32, render_min: f32, render_max: f32,
    width: i32, height: i32, disable_switching: bool, base_rate: f32,
}
impl Default for Summary {
    fn default() -> Self { Self { physical_min: 0.0, physical_max: f32::INFINITY,
        render_min: 0.0, render_max: f32::INFINITY, width: -1, height: -1,
        disable_switching: false, base_rate: 0.0 } }
}
// Java Math.min/max propagate NaNs and preserve the original signed-zero ordering. Rust's
// f32::min/max instead ignore a single NaN; do not substitute them in vote aggregation.
pub(super) fn minimum(a: f32, b: f32) -> f32 {
    if a.is_nan() { return a; }
    if a == 0.0 && b == 0.0 && b.is_sign_negative() { return b; }
    if a <= b { a } else { b }
}
pub(super) fn maximum(a: f32, b: f32) -> f32 {
    if a.is_nan() { return a; }
    if a == 0.0 && b == 0.0 && a.is_sign_negative() { return b; }
    if a >= b { a } else { b }
}
fn summarize(votes: &BTreeMap<i32, Vote>, low: i32, high: i32) -> Summary {
    let mut summary = Summary::default();
    for priority in (low..=high).rev() {
        let Some(vote) = votes.get(&priority) else { continue; };
        summary.physical_min = maximum(summary.physical_min, maximum(vote.physical.min, vote.render.min));
        summary.physical_max = minimum(summary.physical_max, vote.physical.max);
        summary.render_min = maximum(summary.render_min, vote.render.min);
        summary.render_max = minimum(summary.render_max, minimum(vote.render.max, vote.physical.max));
        if summary.height == -1 && summary.width == -1 && vote.height > 0 && vote.width > 0 {
            summary.width = vote.width;
            summary.height = vote.height;
        }
        if !summary.disable_switching && vote.disable_switching { summary.disable_switching = true; }
        if summary.base_rate == 0.0 && vote.base_rate > 0.0 { summary.base_rate = vote.base_rate; }
    }
    summary
}
fn within(a: f32, b: f32) -> bool { a >= b - TOLERANCE && a <= b + TOLERANCE }
fn render_achievable(rate: f32, summary: &Summary) -> bool {
    // Java performs the quotient/subtraction as float, then promotes it for Math.ceil.
    // Rust float->int casts have the same NaN=0 and saturating JLS conversion here.
    let divisor = ((rate / summary.render_max - TOLERANCE) as f64).ceil() as i32;
    rate / divisor as f32 >= summary.render_min - TOLERANCE
}
fn filter(modes: &[Arc<Mode>], summary: &Summary, frame_rate_override: bool) -> Vec<Arc<Mode>> {
    if summary.render_min > summary.render_max + TOLERANCE { return Vec::new(); }
    let mut available = Vec::new();
    let mut missing_base_rate = summary.base_rate > 0.0;
    for mode in modes {
        if mode.width() != summary.width || mode.height() != summary.height { continue; }
        let rate = mode.refresh_rate();
        if rate < summary.physical_min - TOLERANCE || rate > summary.physical_max + TOLERANCE { continue; }
        if !frame_rate_override && (rate < summary.render_min - TOLERANCE || rate > summary.render_max + TOLERANCE) { continue; }
        if !render_achievable(rate, summary) { continue; }
        available.push(mode.clone());
        if within(rate, summary.base_rate) { missing_base_rate = false; }
    }
    if missing_base_rate { Vec::new() } else { available }
}
fn disable_physical(summary: &mut Summary, rate: f32) {
    summary.physical_min = rate;
    summary.physical_max = rate;
    summary.render_max = minimum(summary.render_max, rate);
}
fn disable_render(summary: &mut Summary, rate: f32) {
    summary.render_min = summary.render_max;
    if !render_achievable(rate, summary) { summary.render_min = rate; summary.render_max = rate; }
}
fn ranges(summary: &Summary) -> [f32; 4] {
    // Original final result constructs new RefreshRateRange objects (not raw summary fields).
    let physical = RefreshRateRange::new(summary.physical_min, summary.physical_max);
    let render = RefreshRateRange::new(summary.render_min, summary.render_max);
    [physical.min, physical.max, render.min, render.max]
}
pub(super) fn select(display: i32, modes: Option<&[Arc<Mode>]>, default: Option<&Arc<Mode>>,
    votes: &BTreeMap<i32, Vote>, switching: i32, respect_app: bool, frame_rate_override: bool)
    -> DesiredDisplayModeSpecs {
    let (Some(modes), Some(default)) = (modes, default) else {
        native_framework::native_log_output::error_record(3, "DisplayModeDirector",
            &format!("Asked about unknown display, returning empty display mode specs!(id={display})"));
        return DesiredDisplayModeSpecs::default();
    };
    let (low, high) = if respect_app { (4, 6) } else { (0, 14) };
    let mut primary = Summary::default();
    let mut available = vec![default.clone()];
    for priority in low..=high {
        primary = summarize(votes, priority, high);
        if primary.width == -1 || primary.height == -1 {
            primary.width = default.width();
            primary.height = default.height();
        }
        available = filter(modes, &primary, frame_rate_override);
        if !available.is_empty() { break; }
    }
    let mut app = summarize(votes, 4, 14);
    app.physical_min = minimum(app.physical_min, primary.physical_min);
    app.physical_max = maximum(app.physical_max, primary.physical_max);
    app.render_min = minimum(app.render_min, primary.render_min);
    app.render_max = maximum(app.render_max, primary.render_max);
    let preferred = if primary.base_rate > 0.0 { primary.base_rate } else { default.refresh_rate() };
    let base = available.iter().find(|mode| within(preferred, mode.refresh_rate())).or_else(|| available.first());
    let Some(base) = base else {
        native_framework::native_log_output::warning_record(3, "DisplayModeDirector",
            &format!("Can't find a set of allowed modes which satisfies the votes. Falling back to the default mode. Display = {display}, votes = {votes:?}, supported modes = {modes:?}"));
        let rate = default.refresh_rate();
        return DesiredDisplayModeSpecs { base_mode_id: default.id(), allow_group_switching: false,
            primary: [rate; 4], app_request: [rate; 4] };
    };
    let mode_switching_disabled = switching == 0 || switching == 3;
    if mode_switching_disabled || primary.disable_switching {
        let rate = base.refresh_rate();
        disable_physical(&mut primary, rate);
        if mode_switching_disabled {
            disable_physical(&mut app, rate);
            disable_render(&mut primary, rate);
            if switching == 0 { disable_render(&mut app, rate); }
        }
    }
    DesiredDisplayModeSpecs { base_mode_id: base.id(), allow_group_switching: switching == 2,
        primary: ranges(&primary), app_request: ranges(&app) }
}
