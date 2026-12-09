// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Decor's real Insets policy and same content-root margin allocation. No
//! Controller/Window state is duplicated or inferred from empty Insets.
use super::{DecorView, Fields, resource_failure, unpaired};
use crate::native_frame_layout::LayoutParams;
use native_handler_runtime::{CallbackFailure, CallbackToken};
use native_utf16::EncodeUtf16 as _;
use crate::native_view::{ConstructorResources, LayoutParamsObject, QueuedActionRoot, QueuedViewAction, View, ViewLayoutParamsReference};
use crate::native_window_insets::WindowInsets;
use std::sync::{Arc, Mutex, Weak, atomic::Ordering::Relaxed};

const VISIBLE: i32 = 0;
const INVISIBLE: i32 = 4;

#[derive(Default)]
pub(super) struct ColorViewState {
    pub(super) view: Option<Arc<View>>,
    present: bool,
    visible: bool,
    color: u32,
    target_visibility: i32,
    divider_orientation: Option<(bool, bool)>,
}

#[derive(Clone, Copy)]
enum SystemBar { Status, Navigation }

impl SystemBar {
    fn state(self, fields: &mut Fields) -> &mut ColorViewState {
        match self {
            Self::Status => &mut fields.status_color,
            Self::Navigation => &mut fields.navigation_color,
        }
    }
    fn geometry(self, layout: ColorViewLayout) -> (i32, i32, i32, [i32; 4]) {
        let (vertical_gravity, horizontal_gravity, seascape_gravity) = match self {
            Self::Status => (48, 3, 5),
            Self::Navigation => (80, 5, 3),
        };
        let (width, height, gravity) = if layout.vertical {
            (layout.size, -1, if layout.seascape { seascape_gravity } else { horizontal_gravity })
        } else {
            (-1, layout.size, vertical_gravity)
        };
        let margins = if layout.seascape { [layout.side_margin, 0, 0, 0] }
            else { [0, 0, layout.side_margin, 0] };
        (width, height, gravity, margins)
    }
}

#[derive(Clone, Copy)]
struct ColorViewLayout {
    size: i32,
    vertical: bool,
    seascape: bool,
    side_margin: i32,
}

struct HideColorView {
    same: Weak<HideColorView>,
    view: Weak<View>,
    token: CallbackToken,
}

impl QueuedViewAction for HideColorView {
    fn callback_token(&self) -> CallbackToken { self.token }
    fn snapshot_root(&self) -> Result<Option<QueuedActionRoot>, CallbackFailure> {
        let runnable = self.same.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let view = self.view.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let source = view.reference()?.source_lease();
        Ok(Some(QueuedActionRoot::new(runnable, Some(source))))
    }
    unsafe fn run(&self) -> Result<(), CallbackFailure> {
        let view = self.view.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        view.set_alpha(1.0)?;
        view.set_visibility(INVISIBLE)
    }
}

impl DecorView {
    pub(super) unsafe fn apply_window_insets(&self, insets: Option<Arc<WindowInsets>>)
        -> Result<Option<Arc<WindowInsets>>, CallbackFailure> {
        let window = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .window.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .upgrade().ok_or_else(|| unpaired("released actual Decor Window"))?;
        let attrs = window.attributes();
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).floating_insets = [0; 4];
        let mut insets = insets.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if attrs.flags.load(Relaxed) & 0x100 == 0 {
            if attrs.height.load(Relaxed) == -2 {
                let edges = insets.system_window_insets().values();
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).floating_insets[1] = edges[1];
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).floating_insets[3] = edges[3];
                insets = Arc::new(insets.inset([0, edges[1], 0, edges[3]])?);
            }
            // Original re-read mWindow.getAttributes().width follows inset().
            if window.attributes().width.load(Relaxed) == -2 {
                let edges = insets.system_window_insets().values();
                // Original Java uses TOP/BOTTOM for these floating fields.
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).floating_insets[0] = edges[1];
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).floating_insets[2] = edges[3];
                insets = Arc::new(insets.inset([edges[0], 0, edges[2], 0])?);
            }
        }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).frame_offsets =
            insets.system_window_insets().values();
        let insets = self.update_color_views(Some(insets), true)?;
        let insets = self.update_action_mode_status_guard(insets)?;
        if self.view().foreground().is_some() { self.drawable_changed()?; }
        Ok(insets)
    }

    unsafe fn bar_color(&self, navigation: bool, appearance: i32) -> Result<u32, CallbackFailure> {
        let window = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).window.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.upgrade()
            .ok_or_else(|| unpaired("released original Decor Window"))?;
        let flags = window.attributes().flags.load(Relaxed);
        let phone = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).phone_window_fields
            .upgrade().ok_or_else(|| unpaired("released same PhoneWindow fields"))?;
        let (color, contrast) = {
            let fields = phone.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if navigation { (fields.navigation_bar_color as u32, fields.ensure_navigation_bar_contrast) }
            else { (fields.status_bar_color as u32, fields.ensure_status_bar_contrast) }
        };
        let (translucent, light, ty) = if navigation { (0x0800_0000, 16, 2) } else { (0x0400_0000, 8, 1) };
        let suppress = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_suppress_scrim_types;
        Ok(if flags & translucent != 0 { self.semi_transparent_bar_color }
            else if flags & i32::MIN == 0 { 0xff00_0000 }
            else if contrast && suppress & ty == 0 && color >> 24 == 0 {
                if appearance & light != 0 { 0xe6ff_ffff } else { self.semi_transparent_bar_color }
            } else { color })
    }

    unsafe fn update_color_view(&self, bar: SystemBar, color: u32, divider: u32,
        layout: ColorViewLayout, animate: bool, flags: i32, requested: i32)
        -> Result<(), CallbackFailure> {
        let navigation = matches!(bar, SystemBar::Navigation);
        let (insets_type, translucent_flag) = if navigation { (2, 0x0800_0000) }
            else { (1, 0x0400_0000) };
        let force = self.force_window_draws_bar_backgrounds;
        let (current, resized, show, show_view) = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let present = (requested & insets_type != 0 || fields.last_should_always_consume_system_bars)
                && (flags & i32::MIN != 0 || force);
            let show = present && color >> 24 != 0 && (flags & translucent_flag == 0 || force);
            let resized = fields.backdrop_frame_renderer.is_some();
            let show_view = show && !resized && !fields.has_caption && layout.size > 0;
            let state = bar.state(&mut fields);
            state.present = present;
            (state.view.clone(), resized, show, show_view)
        };
        let visibility = if show_view { VISIBLE } else { INVISIBLE };
        let (width, height, gravity, margins) = bar.geometry(layout);
        let (view, changed) = match current {
            None if show_view => {
                let view = View::new_context(self.view().context().cloned(),
                    &"android.view.View".to_utf16_vec(), &ConstructorResources::framework())?;
                let allocation: Arc<dyn crate::native_view::ViewObject> = view.clone();
                view.bind_allocation(&allocation);
                bar.state(&mut self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
                    .view = Some(view.clone());
                self.set_color_view_background(bar, &view, color, divider, layout)?;
                let (name, id) = if navigation { ("android:navigation:background", 0x0102_0030) }
                    else { ("android:status:background", 0x0102_002f) };
                view.set_transition_name(Some(Arc::new(name.to_utf16_vec())));
                view.set_id(id);
                view.set_visibility(INVISIBLE)?;
                bar.state(&mut self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
                    .target_visibility = VISIBLE;
                let params = LayoutParams::new(width, height);
                params.set_frame_gravity(gravity)?;
                params.margin_fields().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .set_absolute_margin_fields(margins);
                self.group().add_view(Some(allocation), -1, params)?;
                self.update_color_view_translations()?;
                (Some(view), true)
            }
            None => (None, false),
            Some(view) => {
                let changed = {
                    let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    let target = &mut bar.state(&mut fields).target_visibility;
                    let changed = *target != visibility;
                    *target = visibility;
                    changed
                };
                let Some(ViewLayoutParamsReference::Group(params)) = view.layout_params() else {
                    return Err(native_throwable_sdk::null_pointer_failure());
                };
                let margin_fields = params.margin_fields().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if params.base().size() != (width, height) || params.frame_gravity() != Some(gravity)
                    || margin_fields.margins() != margins {
                    params.base().set_width(width);
                    params.base().set_height(height);
                    params.set_frame_gravity(gravity)?;
                    margin_fields.set_absolute_margin_fields(margins);
                    view.set_layout_params(Some(params))?;
                }
                if show_view {
                    self.set_color_view_background(bar, &view, color, divider, layout)?;
                }
                (Some(view), changed)
            }
        };
        if let Some(view) = view.filter(|_| changed) {
            let animator = view.animate()?;
            animator.cancel()?;
            if animate && !resized {
                if show_view {
                    if view.visibility() != VISIBLE {
                        view.set_visibility(VISIBLE)?;
                        view.set_alpha(0.0)?;
                    }
                    animator.alpha(1.0)?;
                    animator.set_interpolator(self.show_interpolator.clone());
                } else {
                    animator.alpha(0.0)?;
                    animator.set_interpolator(self.hide_interpolator.clone());
                    let action = Arc::new_cyclic(|same| HideColorView {
                        same: same.clone(), view: Arc::downgrade(&view), token: CallbackToken::new(),
                    });
                    animator.with_native_end_action(Some(action));
                }
                animator.set_duration(i64::from(self.bar_enter_exit_duration))?;
            } else {
                view.set_alpha(1.0)?;
                view.set_visibility(visibility)?;
            }
        }
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let state = bar.state(&mut fields);
        state.visible = show;
        state.color = color;
        Ok(())
    }

    unsafe fn set_color_view_background(&self, bar: SystemBar, view: &Arc<View>, color: u32,
        divider: u32, layout: ColorViewLayout) -> Result<(), CallbackFailure> {
        let orientation = (layout.vertical, layout.seascape);
        let existing = bar.state(&mut self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
            .divider_orientation;
        if divider == 0 {
            bar.state(&mut self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
                .divider_orientation = None;
            return view.set_background_color(color);
        }
        if existing == Some(orientation) {
            let background = view.background().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let handle = background.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_native_handle();
            let layer = crate::native_graphics_drawable::borrow_instance(handle);
            let inset = layer.layer_drawable_at(1).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let fill = inset.borrowed().inset_drawable().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            fill.borrowed().set_color(color)?;
            let line = layer.layer_drawable_at(0).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            return line.borrowed().set_color(divider);
        }
        let context = view.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let resources = context.view_resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let density = crate::native_system_resources::density_for_resources(&resources)
            .map_err(resource_failure)?;
        let width = (density + 0.5).floor() as i32;
        let edges = match orientation {
            (false, _) => [0, width, 0, 0],
            (true, false) => [width, 0, 0, 0],
            (true, true) => [0, 0, width, 0],
        };
        let fill = crate::native_graphics_drawable::new_color_instance(color)?;
        let inset = crate::native_graphics_drawable::new_inset_instance(&fill, edges)?;
        let line = crate::native_graphics_drawable::new_color_instance(divider)?;
        let background = crate::native_graphics_drawable::new_layer_instance(&[&line, &inset])?;
        view.set_background_drawable(Some(Arc::new(Mutex::new(background))))?;
        bar.state(&mut self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
            .divider_orientation = Some(orientation);
        Ok(())
    }

    pub(super) unsafe fn update_color_view_translations(&self) -> Result<(), CallbackFailure> {
        let (scroll, status, navigation) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.root_scroll_y, fields.status_color.view.clone(), fields.navigation_color.view.clone())
        };
        if let Some(view) = status { view.set_translation_y(scroll.max(0) as f32)?; }
        if let Some(view) = navigation { view.set_translation_y(scroll.min(0) as f32)?; }
        Ok(())
    }

    pub(in crate::native_phone_window) unsafe fn update_color_views(&self, mut insets: Option<Arc<WindowInsets>>, animate: bool)
        -> Result<Option<Arc<WindowInsets>>, CallbackFailure> {
        let window = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).window.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.upgrade()
            .ok_or_else(|| unpaired("released same Decor Window"))?;
        let attrs = window.attributes();
        let sys_ui = attrs.system_ui_visibility.load(Relaxed) | self.view().window_system_ui_visibility();
        let requested = self.pending_insets_controller.requested_visible_types();
        let phone = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).phone_window_fields
            .upgrade().ok_or_else(|| unpaired("released actual PhoneWindow"))?;
        let floating = phone.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_floating;
        if !floating || window.attributes().window_type.load(Relaxed) == 2011 {
            let flags = attrs.flags.load(Relaxed);
            let mut disallow_animate = !self.view().is_laid_out();
            {
                let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                disallow_animate |= (fields.last_window_flags ^ flags) & i32::MIN != 0;
                fields.last_window_flags = flags;
            }
            let root = self.view().get_view_root_impl()?;
            let appearance = match &root {
                Some(root) => root.window_attributes().attributes().insets_flags.appearance.load(Relaxed),
                None => self.pending_insets_controller.system_bars_appearance(),
            };
            if let Some(insets) = &insets {
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_should_always_consume_system_bars =
                    insets.should_always_consume_system_bars();
                let mode = self.configuration()?.window.windowing_mode;
                let ty = attrs.window_type.load(Relaxed);
                let clear = flags & 0x200 != 0 && ty != 2013 && ty != 2010 && (mode == 0 || mode == 1);
                let stable = insets.get_insets_ignoring_visibility(519)?;
                let system = if clear && !self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_should_always_consume_system_bars {
                    crate::native_graphics_insets::Insets::none()
                } else { crate::native_graphics_insets::Insets::min(&insets.get_insets(519 | 128), &stable) };
                let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                fields.last_insets = system.values();
                let stable_edges = stable.values().map(|value| value != 0);
                disallow_animate |= fields.last_stable_insets != stable_edges;
                fields.last_stable_insets = stable_edges;
                fields.last_suppress_scrim_types = insets.suppress_scrim_types();
            }
            let last = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_insets;
            let nav_right = last[3] == 0 && last[2] > 0;
            let nav_left = last[3] == 0 && last[0] > 0;
            let nav_size = if nav_right { last[2] } else if nav_left { last[0] } else { last[3] };
            let divider = phone.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .navigation_bar_divider_color as u32;
            let animate = animate && !disallow_animate;
            self.update_color_view(SystemBar::Navigation, self.bar_color(true, appearance)?, divider,
                ColorViewLayout { size: nav_size, vertical: nav_right || nav_left, seascape: nav_left, side_margin: 0 },
                animate, flags, requested)?;
            let legacy = window.attributes().flags.load(Relaxed) & i32::MIN == 0;
            let old = {
                let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let old = fields.draw_legacy_navigation_bar_background;
                fields.draw_legacy_navigation_bar_background = legacy;
                old
            };
            if old != legacy {
                let handled = window.on_draw_legacy_navigation_bar_background_changed(legacy)?;
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).draw_legacy_navigation_bar_background_handled = handled;
                if let Some(root) = &root { root.request_invalidate_root_render_node(); }
            }
            let nav_present = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .navigation_color.present;
            let status_margin = if nav_present && nav_right { last[2] }
                else if nav_present && nav_left { last[0] } else { 0 };
            self.update_color_view(SystemBar::Status, self.bar_color(false, appearance)?, 0,
                ColorViewLayout { size: last[1], vertical: false, seascape: nav_present && nav_left,
                    side_margin: status_margin }, animate, flags, requested)?;
            if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).has_caption {
                return Err(unpaired("Decor actual Caption background/shade Insets"));
            }
        }
        let hide_navigation = sys_ui & 2 != 0 || requested & 2 == 0;
        let decor_fits = phone.lock().unwrap_or_else(std::sync::PoisonError::into_inner).decor_fits_system_windows;
        let flags = attrs.flags.load(Relaxed);
        let (last, handled, always) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.last_insets, fields.draw_legacy_navigation_bar_background_handled, fields.last_should_always_consume_system_bars)
        };
        let force_nav = ((self.force_window_draws_bar_backgrounds || handled) && flags & i32::MIN == 0
            && sys_ui & 0x200 == 0 && decor_fits && !hide_navigation) || (always && hide_navigation);
        let consume_nav = (flags & i32::MIN != 0 && sys_ui & 0x200 == 0 && decor_fits && !hide_navigation) || force_nav;
        let fullscreen = sys_ui & 4 != 0 || flags & 0x400 != 0 || requested & 1 == 0;
        let consume_status = (sys_ui & 0x400 == 0 && decor_fits && flags & 0x100 == 0 && flags & 0x10000 == 0
            && self.force_window_draws_bar_backgrounds && last[1] != 0) || (always && fullscreen);
        let consumed = [if consume_nav { last[0] } else { 0 }, if consume_status { last[1] } else { 0 },
            if consume_nav { last[2] } else { 0 }, if consume_nav { last[3] } else { 0 }];
        let content = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).content_root.clone();
        if let Some(content) = content {
            let params = content.inherited_view().layout_params();
            if let Some(ViewLayoutParamsReference::Group(params)) = params {
                if let Some(margins) = params.margin_fields() {
                    if margins.margins() != consumed {
                        margins.set_absolute_margin_fields(consumed);
                        content.inherited_view().set_layout_params(Some(params))?;
                        if insets.is_none() { self.view().request_apply_insets()?; }
                    }
                    if let Some(value) = insets { insets = Some(Arc::new(value.inset(consumed)?)); }
                }
            }
        }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).background_insets =
            if force_nav && !hide_navigation && !handled { [last[0], 0, last[2], last[3]] } else { [0; 4] };
        self.update_background_drawable()?;
        Ok(insets)
    }
}
