// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DarkIconDispatcherImpl's original status-area receiver registry and tint dispatch.

use crate::{
    battery_meter_view::BatteryMeterView, status_bar_clock::Clock, status_bar_icon_view::StatusBarIconView,
};
use native_handler_runtime::CallbackFailure;
use native_rect_client::Rect;
use native_view_client::{OwnedView, View, ViewMember};
use std::sync::{Arc, Mutex, MutexGuard};

const DEFAULT_ICON_TINT: u32 = u32::MAX;

#[derive(Clone)]
enum Receiver {
    Clock(ViewMember<Clock>),
    Battery(ViewMember<BatteryMeterView>),
    Icon(ViewMember<StatusBarIconView>),
}

impl Receiver {
    fn identity(&self) -> usize {
        match self {
            Self::Clock(view) => view.identity(),
            Self::Battery(view) => view.identity(),
            Self::Icon(view) => view.identity(),
        }
    }
}

struct Fields {
    receivers: Vec<Receiver>,
    areas: Vec<Rect>,
    tint: u32,
    intensity: f32,
}

/// The component's shared dark receivers for the system-status icon group.
/// - receivers / inward owner members / actual declared views / unregister or component retirement.
/// - areas / owns original Rect references / layout/appearance updates or component retirement.
pub struct DarkIconDispatcher {
    fields: Mutex<Fields>,
}

impl DarkIconDispatcher {
    /// The original default tint is white, before the first appearance callback.
    pub fn new() -> Arc<Self> {
        Arc::new(Self { fields: Mutex::new(Fields {
            receivers: Vec::new(), areas: Vec::new(), tint: DEFAULT_ICON_TINT, intensity: 0.0,
        }) })
    }

    /// Register the same receiver before its first synchronous onDarkChanged delivery.
    fn add_receiver(&self, receiver: Receiver) {
        let identity = receiver.identity();
        let mut fields = self.lock();
        if !fields.receivers.iter().any(|candidate| candidate.identity() == identity) {
            fields.receivers.push(receiver);
        }
    }

    pub(super) fn add_clock(&self, clock: &OwnedView<Clock>) -> Result<(), CallbackFailure> {
        self.add_receiver(Receiver::Clock(clock.member()));
        self.apply_clock(clock)
    }

    pub(super) fn add_battery(&self, meter: &OwnedView<BatteryMeterView>) -> Result<(), CallbackFailure> {
        self.add_receiver(Receiver::Battery(meter.member()));
        self.apply_battery(meter)
    }

    pub(super) fn add_icon(&self, icon: &OwnedView<StatusBarIconView>) -> Result<(), CallbackFailure> {
        self.add_receiver(Receiver::Icon(icon.member()));
        self.apply_icon(icon)
    }

    /// Removes the same receiver before its view is detached.
    pub fn remove_receiver<T>(&self, member: &ViewMember<T>) {
        let retired = {
            let mut fields = self.lock();
            fields.receivers.iter().position(|candidate| candidate.identity() == member.identity())
                .map(|index| fields.receivers.remove(index))
        };
        drop(retired);
    }

    fn apply_clock(&self, clock: &OwnedView<Clock>) -> Result<(), CallbackFailure> {
        let (color, _) = self.appearance(clock)?;
        Clock::apply_tint(clock, color)
    }

    fn apply_battery(&self, meter: &OwnedView<BatteryMeterView>) -> Result<(), CallbackFailure> {
        let (_, intensity) = self.appearance(meter)?;
        meter.fields().update_colors(intensity)
    }

    /// Applies the current appearance immediately after an icon descriptor update.
    pub(super) fn apply_icon(&self, icon: &OwnedView<StatusBarIconView>) -> Result<(), CallbackFailure> {
        let (color, _) = self.appearance(icon)?;
        StatusBarIconView::apply_tint(icon, color)
    }

    fn appearance<T>(&self, receiver: &OwnedView<T>) -> Result<(u32, f32), CallbackFailure> {
        let (areas, tint, intensity) = {
            let identity = receiver.result().member().identity();
            let fields = self.lock();
            if !fields.receivers.iter().any(|candidate| candidate.identity() == identity) {
                return Err(native_throwable_sdk::null_pointer_failure());
            }
            (fields.areas.clone(), fields.tint, fields.intensity)
        };
        Ok(if in_tint_areas(&areas, receiver.view())? {
            (tint, intensity)
        } else {
            (DEFAULT_ICON_TINT, 0.0)
        })
    }

    /// Replaces the original tinted areas at the appearance callback.
    pub fn set_icons_dark_area(&self, areas: Option<&[Rect]>) -> Result<(), CallbackFailure> {
        let retired = {
            let mut fields = self.lock();
            if areas.is_none() && fields.areas.is_empty() { return Ok(()); }
            std::mem::replace(&mut fields.areas, areas.unwrap_or_default().to_vec())
        };
        drop(retired);
        self.apply_icon_tint()
    }

    /// Applies the color selected by the light-bar transition applier to each receiver.
    pub fn set_icon_tint(&self, tint: u32) -> Result<(), CallbackFailure> {
        self.lock().tint = tint;
        self.apply_icon_tint()
    }

    /// Original DarkIconDispatcherImpl.applyDarkIntensity, with the scope's actual two colors.
    pub fn apply_dark_intensity(&self, intensity: f32, light: u32, dark: u32)
        -> Result<(), CallbackFailure> {
        {
            let mut fields = self.lock();
            fields.intensity = intensity;
            fields.tint = argb(intensity, light, dark);
        }
        self.apply_icon_tint()
    }

    fn apply_icon_tint(&self) -> Result<(), CallbackFailure> {
        let mut index = 0;
        loop {
            let receiver = self.lock().receivers.get(index).cloned();
            let Some(receiver) = receiver else { break; };
            match receiver {
                Receiver::Clock(view) => self.apply_clock(&view.acquire_on_owner()?)?,
                Receiver::Battery(view) => self.apply_battery(&view.acquire_on_owner()?)?,
                Receiver::Icon(view) => self.apply_icon(&view.acquire_on_owner()?)?,
            }
            index += 1;
        }
        Ok(())
    }

    fn lock(&self) -> MutexGuard<'_, Fields> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

pub(crate) fn argb(fraction: f32, start: u32, end: u32) -> u32 {
    let part = |color: u32, shift: u32| ((color >> shift) & 0xff) as f32 / 255.0;
    let mix = |from, to| from + fraction * (to - from);
    let round = |value: f32| (value * 255.0 + 0.5).floor() as u32;
    let alpha = round(mix(part(start, 24), part(end, 24)));
    let color = |shift| {
        round(mix(part(start, shift).powf(2.2), part(end, shift).powf(2.2)).powf(1.0 / 2.2))
    };
    (alpha << 24) | (color(16) << 16) | (color(8) << 8) | color(0)
}

fn in_tint_areas(areas: &[Rect], view: &View) -> Result<bool, CallbackFailure> {
    if areas.is_empty() { return Ok(true); }
    let bounds = view.bounds()?;
    let width = bounds[2].wrapping_sub(bounds[0]);
    for area in areas {
        let [left, top, right, bottom] = area.values()?;
        if left >= right || top >= bottom { return Ok(true); }
        let mut position = [0, 0];
        view.location_on_screen(Some(&mut position))?;
        let view_left = position[0];
        let intersect_start = view_left.max(left);
        let intersect_end = view_left.wrapping_add(width).min(right);
        let overlap = intersect_end.wrapping_sub(intersect_start).max(0);
        if top <= 0 && overlap.wrapping_mul(2) > width { return Ok(true); }
    }
    Ok(false)
}
