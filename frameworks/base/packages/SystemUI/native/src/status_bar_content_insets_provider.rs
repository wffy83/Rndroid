// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/packages/SystemUI/src/com/android/systemui/statusbar/phone/StatusBarContentInsetsProvider.kt
// Copyright (C) 2021 The Android Open Source Project

//! Original StatusBarContentInsetsProvider.kt consumers of the geometry helpers.
//! MAIN owns calls and registrations, as in the source. Frame retains each
//! returned mutable Rect; cache hits retain that object rather than copy it.
use crate::{configuration_controller::{ConfigurationControllerImpl, ConfigurationListener},
    dump_manager::{Dumpable, DumpManager}, status_bar_content_insets_geometry as geometry};
use native_application_client::InwardApplicationContext;
use native_context_sdk::Context;
use native_display_info_sdk::CutoutReference;
use native_handler_runtime::CallbackFailure;
use native_rect_client::Rect;
use native_system_resources_client::Resources;
use std::{collections::VecDeque, sync::{Arc, Mutex, Weak}};

pub(super) mod ids { include!(concat!(env!("OUT_DIR"), "/systemui_status_bar_content_resource_ids.rs")); }

pub trait StatusBarContentInsetsChangedListener: Send + Sync {
    fn on_status_bar_content_insets_changed(&self) -> Result<(), CallbackFailure>;
}

#[derive(Clone)]
struct CacheKey { rotation: i32, display_size: [i32; 4], cutout: Option<CutoutReference> }
impl CacheKey {
    fn same(&self, other: &Self) -> bool {
        self.rotation == other.rotation && self.display_size == other.display_size && match (&self.cutout, &other.cutout) {
            (None, None) => true, (Some(a), Some(b)) => a.value_equals(b), _ => false,
        }
    }
}
struct Entry { key: CacheKey, area: Rect }
struct Fields {
    cache: VecDeque<Entry>,
    listeners: Vec<Arc<dyn StatusBarContentInsetsChangedListener>>,
    modifications: i32,
    privacy_dot_enabled: Option<bool>,
}

/// context / inward Application Context / display and resources / rooted per call.
/// configuration / inward weak member / same root-owned singleton / root lifetime.
/// cache / owned LRU members / actual Frame Rects and immutable cutouts / eviction or drop.
/// listeners / strong registrations / original insertion-ordered set / remove or drop.
/// ConfigurationController and DumpManager own this registration; no strong
/// registrant-to-manager back-edge is introduced. Calls retain the whole SysUI
/// component, which owns the same configuration singleton throughout each call.
pub struct StatusBarContentInsetsProvider {
    context: InwardApplicationContext,
    configuration: Weak<ConfigurationControllerImpl>,
    fields: Mutex<Fields>,
}
impl Dumpable for StatusBarContentInsetsProvider {}
impl StatusBarContentInsetsProvider {
    pub fn new(context: InwardApplicationContext, configuration: &Arc<ConfigurationControllerImpl>, dump: &DumpManager)
        -> Result<Arc<Self>, CallbackFailure> {
        let value = Arc::new(Self { context, configuration: Arc::downgrade(configuration),
            fields: Mutex::new(Fields { cache: VecDeque::new(), listeners: Vec::new(),
                modifications: 0, privacy_dot_enabled: None }) });
        configuration.add_callback(value.clone())?;
        dump.register_dumpable("StatusBarInsetsProvider", value.clone())?;
        Ok(value)
    }

    pub fn add_callback(&self, listener: Arc<dyn StatusBarContentInsetsChangedListener>) {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if fields.listeners.iter().any(|old| Arc::ptr_eq(old, &listener)) { return; }
        fields.listeners.push(listener); fields.modifications = fields.modifications.wrapping_add(1);
    }
    pub fn remove_callback(&self, listener: &Arc<dyn StatusBarContentInsetsChangedListener>) {
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.listeners.iter().position(|old| Arc::ptr_eq(old, listener)).map(|index| {
                fields.modifications = fields.modifications.wrapping_add(1);
                fields.listeners.remove(index)
            })
        };
        drop(retired);
    }
    fn notify_changed(&self) -> Result<(), CallbackFailure> {
        let (listeners, modifications) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.listeners.clone(), fields.modifications)
        };
        for listener in listeners {
            if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).modifications != modifications {
                return Err(native_throwable_sdk::concurrent_modification_failure());
            }
            listener.on_status_bar_content_insets_changed()?;
        }
        Ok(())
    }
    fn clear_cache(&self) -> Result<(), CallbackFailure> {
        let old = std::mem::take(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).cache);
        drop(old); self.notify_changed()
    }
    fn controller(&self) -> Result<Arc<ConfigurationControllerImpl>, CallbackFailure> {
        self.configuration.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn key(&self, rotation: i32, cutout: Option<CutoutReference>) -> Result<CacheKey, CallbackFailure> {
        let source = self.context.rooted()?;
        let context = Context::from_borrowed(source.as_abi());
        let display_size = resources(&context)?.configuration()?.window_max_bounds()?;
        Ok(CacheKey { rotation, display_size, cutout })
    }
    fn cache_position(&self, key: &CacheKey) -> Option<usize> {
        let size = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).cache.len();
        for index in 0..size {
            let other = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).cache[index].key.clone();
            if key.same(&other) { return Some(index); }
        }
        None
    }
    fn cached(&self, key: &CacheKey) -> Option<Rect> {
        let index = self.cache_position(key)?;
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let entry = fields.cache.remove(index).expect("MAIN cache membership did not change");
        let area = entry.area.clone(); fields.cache.push_back(entry); Some(area)
    }
    fn cache(&self, key: CacheKey, area: Rect) {
        let index = self.cache_position(&key);
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let replaced = index.and_then(|index| fields.cache.remove(index));
            fields.cache.push_back(Entry { key, area });
            let evicted = if fields.cache.len() > 16 { fields.cache.pop_front() } else { None };
            (replaced, evicted)
        };
        drop(retired);
    }
    fn privacy_dot_enabled(&self) -> Result<bool, CallbackFailure> {
        if let Some(value) = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).privacy_dot_enabled {
            return Ok(value);
        }
        let source = self.context.rooted()?;
        let context = Context::from_borrowed(source.as_abi());
        let value = resources(&context)?.boolean(ids::CONFIG_ENABLEPRIVACYDOT)
            .map_err(|error| error.into_callback_failure())?;
        Ok(*self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .privacy_dot_enabled.get_or_insert(value))
    }

    pub(crate) fn current_rotation_has_corner_cutout(&self) -> Result<bool, CallbackFailure> {
        let source = self.context.rooted()?;
        let context = Context::from_borrowed(source.as_abi());
        let display = context.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let Some(cutout) = display.cutout()? else { return Ok(false); };
        let [left, _, right, _] = cutout.bounding_rect_top();
        let mut size = [0; 2];
        display.real_size(&mut size)?;
        Ok(left <= 0 || right >= size[0])
    }

    pub fn content_area_for_rotation(&self, rotation: i32) -> Result<Rect, CallbackFailure> {
        let source = self.context.rooted()?;
        let context = Context::from_borrowed(source.as_abi());
        let cutout = context.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?.cutout()?;
        let key = self.key(rotation, cutout.clone())?;
        if let Some(value) = self.cached(&key) { return Ok(value); }
        let rotated = resources_for_rotation(&context, rotation)?;
        self.calculate_and_cache(rotation, cutout.as_ref(), &rotated, key)
    }
    fn calculate_and_cache(&self, rotation: i32, cutout: Option<&CutoutReference>,
        rotated: &Resources, key: CacheKey) -> Result<Rect, CallbackFailure> {
        let source = self.context.rooted()?;
        let context = Context::from_borrowed(source.as_abi());
        let current = exact_rotation(&context)?;
        let rounded = rotated.dimension(ids::ROUNDED_CORNER_CONTENT_PADDING)
            .map_err(|error| error.into_callback_failure())?;
        let min_dot = if self.privacy_dot_enabled()? { rotated.dimension(ids::ONGOING_APPOPS_DOT_MIN_PADDING)
            .map_err(|error| error.into_callback_failure())? } else { 0 };
        let dot_width = if self.privacy_dot_enabled()? { rotated.dimension(ids::ONGOING_APPOPS_DOT_DIAMETER)
            .map_err(|error| error.into_callback_failure())? } else { 0 };
        let rtl = self.controller()?.is_layout_rtl();
        let (left, right) = if rtl { (min_dot.max(rounded), rounded) } else { (rounded, min_dot.max(rounded)) };
        let bounds = resources(&context)?.configuration()?.window_max_bounds()?;
        let height = native_system_bar_utils_sdk::status_bar_height_for_rotation(&context, rotation)?;
        let rtl = self.controller()?.is_layout_rtl();
        let rectangles = cutout.map(CutoutReference::bounding_rectangles);
        let area = rect(geometry::calculate_insets(current, rotation, rectangles.as_deref(), bounds,
            height, left, right, rtl, dot_width))?;
        self.cache(key, area.clone()); Ok(area)
    }
    pub fn privacy_chip_bounds_for_rotation(&self, rotation: i32, cutout: Option<CutoutReference>)
        -> Result<Rect, CallbackFailure> {
        let source = self.context.rooted()?;
        let context = Context::from_borrowed(source.as_abi());
        let key = self.key(rotation, cutout)?;
        let area = match self.cached(&key) { Some(area) => area, None => self.content_area_for_rotation(rotation)? };
        let rotated = resources_for_rotation(&context, rotation)?;
        let dot = rotated.dimension(ids::ONGOING_APPOPS_DOT_DIAMETER).map_err(|error| error.into_callback_failure())?;
        let chip = rotated.dimension(ids::ONGOING_APPOPS_CHIP_MAX_WIDTH).map_err(|error| error.into_callback_failure())?;
        let rtl = self.controller()?.is_layout_rtl();
        rect(geometry::privacy_chip_bounds(area.values()?, dot, chip, rtl))
    }
    pub fn content_insets_for_rotation(&self, rotation: i32) -> Result<(i32, i32), CallbackFailure> {
        let source = self.context.rooted()?;
        let context = Context::from_borrowed(source.as_abi());
        let cutout = context.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?.cutout()?;
        let key = self.key(rotation, cutout.clone())?;
        let bounds = resources(&context)?.configuration()?.window_max_bounds()?;
        let (mut width, mut height) = (bounds[2].wrapping_sub(bounds[0]), bounds[3].wrapping_sub(bounds[1]));
        if !matches!(exact_rotation(&context)?, 0 | 2) { std::mem::swap(&mut width, &mut height); }
        let width = if matches!(rotation, 0 | 2) { width } else { height };
        let area = match self.cached(&key) {
            Some(area) => area,
            None => self.calculate_and_cache(rotation, cutout.as_ref(),
                &resources_for_rotation(&context, rotation)?, key)?,
        };
        let [left, _, right, _] = area.values()?; Ok((left, width.wrapping_sub(right)))
    }
    pub fn status_bar_padding_top(&self, rotation: Option<i32>) -> Result<i32, CallbackFailure> {
        let source = self.context.rooted()?;
        let context = Context::from_borrowed(source.as_abi());
        let res = match rotation { Some(rotation) => resources_for_rotation(&context, rotation)?,
            None => resources(&context)? };
        res.dimension(ids::STATUS_BAR_PADDING_TOP).map_err(|error| error.into_callback_failure())
    }
}
impl ConfigurationListener for StatusBarContentInsetsProvider {
    fn on_density_or_font_scale_changed(&self) -> Result<(), CallbackFailure> { self.clear_cache() }
    fn on_theme_changed(&self) -> Result<(), CallbackFailure> { self.clear_cache() }
    fn on_max_bounds_changed(&self) -> Result<(), CallbackFailure> { self.notify_changed() }
}

fn resources(context: &Context) -> Result<Resources, CallbackFailure> {
    context.context_resources().map_err(|error| error.into_callback_failure())?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)
}
fn exact_rotation(context: &Context) -> Result<i32, CallbackFailure> {
    let rotation = context.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?.rotation()?;
    Ok(match rotation { 1 | 2 | 3 => rotation, _ => 0 })
}
fn resources_for_rotation(context: &Context, rotation: i32) -> Result<Resources, CallbackFailure> {
    let orientation = match rotation { 0 | 2 => 1, 1 | 3 => 2,
        _ => return Err(native_throwable_sdk::illegal_argument_message(Some(
            &format!("Unknown rotation: {rotation}").encode_utf16().collect::<Vec<_>>()))), };
    let configuration = resources(context)?.configuration()?.copy_of()?;
    configuration.set_orientation(orientation)?;
    let rotated = context.create_configuration_context(Some(&configuration))
        .map_err(native_context_sdk::Error::into_callback_failure)?;
    resources(&rotated)
}
fn rect(bounds: [i32; 4]) -> Result<Rect, CallbackFailure> {
    let value = Rect::new()?; value.set(bounds)?; Ok(value)
}
