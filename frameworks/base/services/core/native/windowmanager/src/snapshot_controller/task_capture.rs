// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! WMS's TaskSnapshotController and AbsAppSnapshotController capture on the original global lock.

use super::{TaskSnapshotController, CONFIG_NAVBARNEEDSSCRIM, SYSTEM_BAR_BACKGROUND_SEMI_TRANSPARENT};
use crate::window_manager::{activity_record::ActivityRecord, display_area::{DisplayAreaObject, ordering_failure},
    task::Task, window_state::{WindowState, WindowStateReference}};
use native_framework::{
    native_activity_task_manager_framework::task_snapshot::TaskSnapshot,
    native_canvas::BaseCanvas, native_handler_runtime::CallbackFailure, Paint,
    native_hardware_buffer::{RGBA_8888, RGB_565}, native_intent::component_reference::ComponentReference,
    native_rect::Rect, native_render_node::RenderNode, native_surface_control_client::capture_layers,
    native_system_clock_client,
};
use native_utf16::EncodeUtf16 as _;
use std::{sync::Arc, time::{SystemTime, UNIX_EPOCH}};

type Result<T> = std::result::Result<T, CallbackFailure>;
const ACTIVITY_TYPE_HOME: i32 = 2;
const STATUS_BARS: i32 = 1;
const NAVIGATION_BARS: i32 = 2;
const CAPTION_BAR: i32 = 4;
const TRANSLUCENT_STATUS: i32 = 0x0400_0000;
const TRANSLUCENT_NAVIGATION: i32 = 0x0800_0000;
const DRAW_BAR_BACKGROUNDS: i32 = i32::MIN;
const FORCE_DRAW_BAR_BACKGROUNDS: i32 = 1 << 15;
const LIGHT_STATUS_BARS: i32 = 1 << 3;
const LIGHT_NAVIGATION_BARS: i32 = 1 << 4;

impl TaskSnapshotController {
    pub(in crate::window_manager) fn capture_snapshot(&self, task: &Task, allow_home: bool)
        -> Result<Option<Arc<TaskSnapshot>>> {
        if allow_home && task.activity_type_for_launch() == ACTIVITY_TYPE_HOME {
            return self.capture_real(task);
        }
        let top = task.top_most_activity_for_ordering()?;
        if !matches!(task.activity_type_for_launch(), 0 | 1 | 4) { return Ok(None); }
        if let Some(top) = top {
            if top.should_use_app_theme_snapshot()? {
                return self.capture_app_theme(task, &top);
            }
        }
        self.capture_real(task)
    }

    fn ready_to_snapshot(&self, task: &Task) -> Result<Option<(Arc<ActivityRecord>, WindowStateReference)>> {
        let service = task.service_for_app_animation()?;
        if !service.policy_for_display_content().map_err(CallbackFailure::new)?.is_screen_on()? {
            return Ok(None);
        }
        let mut selected = None;
        for activity in task.activities_top_to_bottom().map_err(ordering_failure)? {
            if activity.can_capture_task_snapshot()? {
                selected = Some(activity);
                break;
            }
        }
        let Some(activity) = selected else { return Ok(None); };
        if activity.with_container_for_removal(|container|
            container.committed_reparent_to_animation_leash())? {
            return Ok(None);
        }
        let Some(window) = activity.find_main_window(true)? else { return Ok(None); };
        if activity.has_fixed_rotation_transform()? { return Ok(None); }
        Ok(Some((activity, window)))
    }

    pub(in crate::window_manager) fn snapshot_ime_from_attached_task(&self, task: &Task)
        -> Result<Option<capture_layers::CapturedLayers>> {
        if self.ready_to_snapshot(task)?.is_none() || task.surface_control().is_none() {
            return Ok(None);
        }
        let display = task.display_for_app_animation()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let Some(window) = display.input_method_window_for_insets().filter(|window| window.is_visible())
            else { return Ok(None); };
        let crop = window.parent_frame_for_ime_snapshot();
        let surface = window.surface_control().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let format = if self.persist_info.use_16_bit_format { RGB_565 } else { RGBA_8888 };
        capture_layers::capture_layers_excluding(&surface, crop, 1.0, format, &[])
    }

    fn capture_real(&self, task: &Task) -> Result<Option<Arc<TaskSnapshot>>> {
        let Some((activity, window)) = self.ready_to_snapshot(task)? else { return Ok(None); };
        let Some(surface) = task.surface_control() else { return Ok(None); };
        let Some(display) = task.display_for_app_animation()? else { return Ok(None); };
        let system_bars = system_bar_insets(&window)?;
        let letterbox = activity.letterbox_insets_for_app_transition()?;
        let fills_parent = activity.fills_parent_for_app_transition()?;
        let window_translucent = window.is_translucent_for_snapshot();
        let format = if self.persist_info.use_16_bit_format && fills_parent
            && !(window_translucent && window.has_wallpaper_for_window()) {
            RGB_565
        } else {
            RGBA_8888
        };

        let ime = display.input_method_window_for_insets();
        let ime_surface = ime.as_ref().and_then(|window| window.surface_control());
        let exclude_ime = ime_surface.is_some() && !display.should_ime_attached_to_app()?;
        let nav = display.display_policy_for_insets().map_err(ordering_failure)?
            .navigation_bar().and_then(|window| window.surface_control());
        let mut excluded = Vec::with_capacity(2);
        if exclude_ime { excluded.extend(ime_surface.as_deref()); }
        excluded.extend(nav.as_deref());
        let has_ime_surface = !exclude_ime && ime.is_some_and(|window| window.is_visible());

        let bounds = task.bounds_for_metrics()?;
        let crop = Rect { left: 0, top: 0, right: bounds.width(), bottom: bounds.height() };
        let (configuration, _) = task.configuration_pair().map_err(ordering_failure)?;
        let rotation = display.display_rotation_for_configuration()
            .map_err(ordering_failure)?.rotation_for_configuration();
        let top_activity = activity.activity_component_for_input_sink()?;
        let appearance = task_appearance(task)?;
        let id = wall_time();
        let Some(captured) = capture_layers::capture_layers_excluding(
            &surface, crop, self.high_res_snapshot_scale, format, &excluded)? else { return Ok(None); };
        if captured.buffer.width()? <= 1 || captured.buffer.height()? <= 1 { return Ok(None); }
        Ok(Some(Arc::new(TaskSnapshot {
            id,
            capture_time: native_system_clock_client::elapsed_realtime_nanos(),
            top_activity: Some(ComponentReference::from_component_name(&top_activity)),
            buffer: Some(captured.buffer),
            color_space_id: captured.color_space.id(),
            orientation: configuration.orientation,
            rotation,
            task_size: Some([crop.width(), crop.height()]),
            letterbox_insets: Some(letterbox),
            content_insets: Some(add_insets(system_bars, letterbox)),
            low_resolution: false,
            real_snapshot: true,
            windowing_mode: configuration.window.windowing_mode,
            appearance,
            translucent: format == RGBA_8888 && (!fills_parent || window_translucent),
            has_ime_surface,
        })))
    }

    fn capture_app_theme(&self, task: &Task, activity: &ActivityRecord)
        -> Result<Option<Arc<TaskSnapshot>>> {
        let Some(window) = activity.find_main_window(true)? else { return Ok(None); };
        let Some(display) = task.display_for_app_animation()? else { return Ok(None); };
        let policy = display.display_policy_for_insets().map_err(ordering_failure)?;
        let description = task.description_for_snapshot()?;
        let bounds = task.bounds_for_metrics()?;
        let system_bars = system_bar_insets(&window)?;
        let letterbox = activity.letterbox_insets_for_app_transition()?;
        let [width, height] = [bounds.width(), bounds.height()]
            .map(|size| (size as f32 * self.high_res_snapshot_scale) as i32);
        let (semi_transparent, nav_scrim) = policy.snapshot_bar_resources(
            SYSTEM_BAR_BACKGROUND_SEMI_TRANSPARENT, CONFIG_NAVBARNEEDSSCRIM)?;
        let (flags, private_flags, appearance) = window.flags_for_snapshot();
        let decorator = SystemBarBackground {
            flags,
            force: private_flags & FORCE_DRAW_BAR_BACKGROUNDS != 0,
            visible_types: window.requested_visible_types(),
            status_color: bar_color(flags, TRANSLUCENT_STATUS, semi_transparent,
                description.status_bar_color() as u32,
                appearance & LIGHT_STATUS_BARS != 0, description.ensure_status_bar_contrast_when_transparent()),
            navigation_color: bar_color(flags, TRANSLUCENT_NAVIGATION, semi_transparent,
                description.navigation_bar_color() as u32, appearance & LIGHT_NAVIGATION_BARS != 0,
                description.ensure_navigation_bar_contrast_when_transparent() && nav_scrim),
        };
        let bitmap = unsafe {
            let name = "SnapshotController".to_utf16_vec();
            let node = RenderNode::create(Some(&name), None)?;
            node.set_bounds(0, 0, width, height);
            node.set_clip_to_bounds(false);
            let canvas = node.begin_recording(width, height)?;
            let draw = (|| {
                canvas.draw_color(description.background_color() as u32 | 0xff00_0000)?;
                decorator.draw(&*canvas, [width, height], system_bars, self.high_res_snapshot_scale)
            })();
            node.end_recording()?;
            draw?;
            native_framework::native_bitmap::Bitmap::from_recorded_node(&node, width, height)?
        };
        let Some(bitmap) = bitmap else { return Ok(None); };
        let configuration = window.configuration_for_window()?;
        let (task_configuration, _) = task.configuration_pair().map_err(ordering_failure)?;
        let color_space_id = bitmap.color_space()?.map_or(0, |space| space.id().max(0));
        Ok(Some(Arc::new(TaskSnapshot {
            id: wall_time(),
            capture_time: native_system_clock_client::elapsed_realtime_nanos(),
            top_activity: Some(ComponentReference::from_component_name(&activity.activity_component_for_input_sink()?)),
            buffer: Some(bitmap.hardware_buffer()?),
            color_space_id,
            orientation: configuration.orientation,
            rotation: configuration.window.rotation,
            task_size: Some([bounds.width(), bounds.height()]),
            content_insets: Some(add_insets(system_bars, letterbox)),
            letterbox_insets: Some(letterbox),
            low_resolution: false,
            real_snapshot: false,
            windowing_mode: task_configuration.window.windowing_mode,
            appearance: task_appearance(task)?,
            translucent: false,
            has_ime_surface: false,
        })))
    }
}

fn system_bar_insets(window: &WindowState) -> Result<Rect> {
    let state = window.insets_state_with_requested_visibility()?;
    let [left, top, right, bottom] = state.calculate_insets(
        window.frame_for_policy(), STATUS_BARS | NAVIGATION_BARS | CAPTION_BAR, false);
    Ok(Rect { left, top, right, bottom })
}

fn task_appearance(task: &Task) -> Result<i32> {
    for activity in task.activities_top_to_bottom().map_err(ordering_failure)? {
        if activity.find_main_window(true)?.is_some_and(|window| window.is_fullscreen_for_snapshot()) {
            return Ok(activity.top_fullscreen_opaque_window_for_snapshot()?
                .map_or(0, |window| window.flags_for_snapshot().2));
        }
    }
    Ok(0)
}

fn add_insets(a: Rect, b: Rect) -> Rect {
    Rect { left: a.left.wrapping_add(b.left), top: a.top.wrapping_add(b.top),
        right: a.right.wrapping_add(b.right), bottom: a.bottom.wrapping_add(b.bottom) }
}

fn wall_time() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(time) => time.as_millis() as i64,
        Err(before_epoch) => -(before_epoch.duration().as_millis() as i64),
    }
}

fn bar_color(flags: i32, translucent: i32, semi: u32, color: u32, light: bool, scrim: bool) -> u32 {
    if flags & translucent != 0 { return semi; }
    if flags & DRAW_BAR_BACKGROUNDS == 0 { return 0xff00_0000; }
    if scrim && color >> 24 == 0 { if light { 0xe6ff_ffff } else { semi } }
    else { color }
}

struct SystemBarBackground {
    flags: i32,
    force: bool,
    visible_types: i32,
    status_color: u32,
    navigation_color: u32,
}

impl SystemBarBackground {
    fn visible(&self, inset_type: i32, translucent: i32, color: u32) -> bool {
        self.visible_types & inset_type != 0 && color >> 24 != 0
            && (self.force || self.flags & DRAW_BAR_BACKGROUNDS != 0)
            && (self.force || self.flags & translucent == 0)
    }

    unsafe fn draw(&self, canvas: &impl BaseCanvas, size: [i32; 2], insets: Rect, scale: f32)
        -> Result<()> {
        let [width, height] = size.map(|value| value as f32);
        let [left, top, right, bottom] = [insets.left, insets.top, insets.right, insets.bottom]
            .map(|value| (value as f32 * scale) as i32 as f32);
        if top > 0.0 && self.visible(STATUS_BARS, TRANSLUCENT_STATUS, self.status_color) {
            draw_bar(canvas, [0.0, 0.0, width - right, top], self.status_color)?;
        }
        if self.visible(NAVIGATION_BARS, TRANSLUCENT_NAVIGATION, self.navigation_color) {
            let rect = if bottom == 0.0 && right > 0.0 {
                [width - right, 0.0, width, height]
            } else if bottom == 0.0 && left > 0.0 {
                [0.0, 0.0, left, height]
            } else {
                [0.0, height - bottom, width, height]
            };
            if rect[0] < rect[2] && rect[1] < rect[3] {
                draw_bar(canvas, rect, self.navigation_color)?;
            }
        }
        Ok(())
    }
}

unsafe fn draw_bar(canvas: &impl BaseCanvas, rect: [f32; 4], color: u32) -> Result<()> {
    let mut paint = Paint::new(0)?;
    paint.set_color(color);
    canvas.draw_rect(Some(rect), Some(&mut paint))
}
