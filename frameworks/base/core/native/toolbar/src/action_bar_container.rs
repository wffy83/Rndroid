// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/widget/ActionBarContainer.java
//   Copyright (C) 2010 The Android Open Source Project

//! The original ActionBarContainer FrameLayout and its background Drawable.
use super::{action_mode, r};
use crate::{
    native_frame_layout::FrameLayout,
    native_graphics_drawable::{new_action_bar_background, BackgroundDrawableCallback},
    native_graphics_outline::Outline,
    native_motion_event::MotionEvent,
    native_rect::Rect,
    native_view::{drawable_handle, with_drawable, ConstructorResources,
        DrawableReference, DrawingCanvas, MeasureSpec, View, ViewBinding, ViewContext, ViewGroup,
        ViewGroupLayout, ViewObject, ViewReadLoan, ViewReference},
};
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::XmlResourceParser;
use std::{ffi::c_void, sync::{Arc, Mutex, MutexGuard, PoisonError}};

type Result<T> = std::result::Result<T, CallbackFailure>;
const VISIBLE: i32 = 0;
const GONE: i32 = 8;
const OPAQUE: i32 = -1;
const UNKNOWN: i32 = 0;

#[derive(Clone, Copy)]
enum Background { Primary, Stacked, Split }

#[derive(Default)]
struct Fields {
    action: Option<ViewBinding>,
    contextual: Option<ViewBinding>,
    backgrounds: [Option<DrawableReference>; 3],
    transitioning: bool,
    height: i32,
}

pub(crate) struct ActionBarContainer {
    frame: Arc<FrameLayout>,
    fields: Mutex<Fields>,
    split: bool,
}

impl ActionBarContainer {
    pub(crate) unsafe fn new(
        context: Arc<dyn ViewContext>,
        ids: &ConstructorResources,
        mut parser: Option<&mut XmlResourceParser>,
        source_layout: u32,
    ) -> Result<Arc<Self>> {
        let frame = unsafe { FrameLayout::new_styled_with_class(
            context.clone(), crate::native_view::declaration_name!("com.android.internal.widget.ActionBarContainer"),
            ids, parser.as_deref_mut(), source_layout, None,
        )? };
        let split = frame.view().id() == r::SPLIT_ACTION_BAR as i32;
        let container = Arc::new(Self {
            frame, fields: Mutex::new(Fields { height: -1, ..Fields::default() }), split,
        });
        let allocation: Arc<dyn ViewObject> = container.clone();
        container.view().bind_allocation(&allocation);
        let background = new_action_bar_background(Arc::downgrade(&container))?;
        unsafe { container.view().set_background_drawable(Some(Arc::new(Mutex::new(background))))? };

        let theme = context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut attrs = match parser {
            Some(parser) => theme.obtain_styled_attributes_xml_classified(parser, &r::ACTIONBAR, 0, 0)?,
            None => theme.obtain_styled_attributes_null_classified(&r::ACTIONBAR, 0, 0)?,
        };
        let load = |index| crate::native_system_resources::styled_drawable(&attrs, index)
            .map(|drawable| drawable.map(|drawable| Arc::new(Mutex::new(drawable))));
        let primary = load(r::ACTIONBAR_BACKGROUND)?;
        let stacked = load(r::ACTIONBAR_BACKGROUNDSTACKED)?;
        let height = attrs.get_dimension_pixel_size(r::ACTIONBAR_HEIGHT, -1)?;
        let split_background = if split { load(r::ACTIONBAR_BACKGROUNDSPLIT)? } else { None };
        attrs.recycle_classified()?;
        {
            let mut fields = container.fields();
            fields.backgrounds = [primary, stacked, split_background];
            fields.height = height;
        }
        unsafe { container.update_drawing_flag()? };
        Ok(container)
    }

    fn fields(&self) -> MutexGuard<'_, Fields> {
        self.fields.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn view(&self) -> &Arc<View> { self.frame.view() }

    fn background(&self, slot: Background) -> Option<DrawableReference> {
        self.fields().backgrounds[slot as usize].clone()
    }

    fn main_child(&self, contextual: bool) -> Result<Option<ViewReference>> {
        let child = {
            let fields = self.fields();
            if contextual { fields.contextual.clone() } else { fields.action.clone() }
        };
        child.map(|child| child.rooted()).transpose()
    }

    unsafe fn update_drawing_flag(&self) -> Result<()> {
        let none = {
            let fields = self.fields();
            if self.split { fields.backgrounds[Background::Split as usize].is_none() }
            else {
                fields.backgrounds[Background::Primary as usize].is_none()
                    && fields.backgrounds[Background::Stacked as usize].is_none()
            }
        };
        unsafe { self.view().set_will_not_draw(none) }
    }

    fn split_bounds(&self) -> Rect {
        Rect { left: 0, top: 0, right: self.view().measured_width(), bottom: self.view().measured_height() }
    }

    unsafe fn update_background(&self, slot: Background, background: Option<DrawableReference>) -> Result<()> {
        if let Some(old) = self.background(slot) {
            with_drawable(&old, |drawable| { drawable.set_callback(None); Ok(()) })?;
            self.view().unschedule_drawable_all(&old)?;
        }
        let retired = std::mem::replace(&mut self.fields().backgrounds[slot as usize], background.clone());
        drop(retired);
        if let Some(background) = background {
            let callback: Arc<dyn BackgroundDrawableCallback> = self.view().clone();
            with_drawable(&background, |drawable| { drawable.set_callback(Some(callback)); Ok(()) })?;
            let bounds = match slot {
                Background::Primary => self.main_child(false)?.map(|child| bounds(child.view())),
                Background::Split if self.split => Some(self.split_bounds()),
                _ => None,
            };
            if let Some(bounds) = bounds {
                with_drawable(&background, |drawable| drawable.set_bounds(bounds))?;
            }
        }
        self.update_drawing_flag()?;
        self.view().invalidate()
    }

    pub(crate) unsafe fn set_primary_background(&self, background: Option<DrawableReference>) -> Result<()> {
        self.update_background(Background::Primary, background)
    }

    pub(crate) unsafe fn set_stacked_background(&self, background: Option<DrawableReference>) -> Result<()> {
        self.update_background(Background::Stacked, background)
    }

    pub(crate) unsafe fn set_split_background(&self, background: Option<DrawableReference>) -> Result<()> {
        self.update_background(Background::Split, background)
    }

    pub(crate) fn set_transitioning(&self, transitioning: bool) -> Result<()> {
        self.fields().transitioning = transitioning;
        self.frame.group().set_descendant_focusability(if transitioning { 0x60000 } else { 0x40000 })
    }

    fn drawn_background(&self) -> Option<DrawableReference> {
        self.background(if self.split { Background::Split } else { Background::Primary })
    }

    pub(crate) unsafe fn draw_bar_background(&self, canvas: &DrawingCanvas<'_>) -> Result<()> {
        if let Some(background) = self.drawn_background() {
            with_drawable(&background, |drawable| drawable.draw(canvas))?;
        }
        Ok(())
    }

    pub(crate) fn background_outline(&self, outline: &Arc<Outline>) -> Result<()> {
        if let Some(background) = self.drawn_background() {
            unsafe { with_drawable(&background, |drawable| drawable.get_outline(outline))?; }
        }
        Ok(())
    }

    pub(crate) fn background_opacity(&self) -> Result<i32> {
        if !self.split && !self.main_child(false)?.is_some_and(|child| {
            child.view().visibility() != GONE && child.view().measured_height() != 0
        }) { return Ok(UNKNOWN); }
        if let Some(background) = self.drawn_background() {
            if unsafe { with_drawable(&background, |drawable| drawable.opacity())? } == OPAQUE {
                return Ok(OPAQUE);
            }
        }
        Ok(UNKNOWN)
    }

    unsafe fn measure(&self, width: i32, mut height: i32, read: Option<&ViewReadLoan<'_>>) -> Result<()> {
        let (action, limit) = { let fields = self.fields(); (fields.action.is_some(), fields.height) };
        if !action && MeasureSpec::mode(height) == MeasureSpec::AT_MOST && limit >= 0 {
            height = MeasureSpec::make(limit.min(MeasureSpec::size(height)), MeasureSpec::AT_MOST);
        }
        self.frame.on_measure_super_in_read(self, width, height, read)
    }
}

fn bounds(view: &View) -> Rect {
    let [left, top, right, bottom] = view.bounds();
    Rect { left, top, right, bottom }
}

impl ViewObject for ActionBarContainer {
    fn native_action_bar_container(&self) -> Option<&Self> { Some(self) }
    fn accessibility_class_name(&self) -> &'static [u16] { self.frame.accessibility_class_name() }
    fn declaration_name(&self) -> Result<&'static [u16]> {
        Ok(crate::native_view::declaration_name!("com.android.internal.widget.ActionBarContainer"))
    }
    fn inherited_view(&self) -> Arc<View> { self.view().clone() }
    fn inherited_group(&self) -> Option<Arc<ViewGroup>> { Some(self.frame.group().clone()) }
    fn frame_layout_superclass(&self) -> Option<&FrameLayout> { Some(&self.frame) }
    fn group_layout(&self) -> Option<&dyn ViewGroupLayout> { Some(self.frame.as_ref()) }
    fn should_delay_child_pressed_state_super(&self) -> bool { false }
    fn has_transient_state(&self) -> bool { self.frame.group().has_transient_state() }
    fn on_set_alpha(&self, alpha: i32) -> Result<bool> { self.frame.on_set_alpha(alpha) }
    fn resolve_layout_params(&self) -> Result<()> { self.frame.resolve_layout_params() }
    fn resolve_layout_params_in_read(&self, read: &ViewReadLoan<'_>) -> Result<()> { self.frame.resolve_layout_params_in_read(read) }

    fn on_finish_inflate(&self) -> Result<()> {
        self.frame.on_finish_inflate()?;
        let root = self.view().reference()?;
        let action = root.find_view_by_id(r::ACTION_BAR as i32)?.map(|child| child.inward_binding());
        let contextual = root.find_view_by_id(r::ACTION_CONTEXT_BAR as i32)?.map(|child| child.inward_binding());
        let retired = {
            let mut fields = self.fields();
            (std::mem::replace(&mut fields.action, action), std::mem::replace(&mut fields.contextual, contextual))
        };
        drop(retired);
        Ok(())
    }

    unsafe fn on_measure(&self, width: i32, height: i32) -> Result<()> { self.measure(width, height, None) }

    unsafe fn on_measure_in_read(&self, width: i32, height: i32, read: &ViewReadLoan<'_>) -> Result<()> {
        self.measure(width, height, Some(read))
    }

    unsafe fn on_layout(&self, changed: bool, left: i32, top: i32, right: i32, bottom: i32) -> Result<()> {
        self.frame.on_layout(changed, left, top, right, bottom)?;
        let Some(background) = self.drawn_background() else { return Ok(()); };
        let bounds = if self.split {
            self.split_bounds()
        } else {
            let action = self.main_child(false)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if action.view().visibility() == VISIBLE { bounds(action.view()) }
            else {
                self.main_child(true)?.filter(|child| child.view().visibility() == VISIBLE)
                    .map_or(Rect::default(), |child| bounds(child.view()))
            }
        };
        with_drawable(&background, |drawable| drawable.set_bounds(bounds))?;
        self.view().invalidate()
    }

    unsafe fn on_intercept_touch_event(&self, event: &MotionEvent) -> Result<bool> {
        if self.fields().transitioning { return Ok(true); }
        self.frame.on_intercept_touch_event_super(event)
    }

    unsafe fn on_touch_event_super(&self, event: &MotionEvent) -> Result<bool> {
        self.frame.on_touch_event_super(event)?;
        Ok(true)
    }

    unsafe fn on_hover_event(&self, event: &MotionEvent) -> Result<bool> {
        self.frame.on_hover_event(event)?;
        Ok(true)
    }

    unsafe fn start_primary_action_mode_for_child(&self, _: &ViewReference,
        _: Arc<dyn action_mode::Callback>) -> Result<Option<Arc<action_mode::StandaloneActionMode>>> {
        Ok(None)
    }

    unsafe fn on_visibility_set(&self, visibility: i32) -> Result<()> {
        for slot in [Background::Primary, Background::Stacked, Background::Split] {
            if let Some(background) = self.background(slot) {
                with_drawable(&background, |drawable| drawable.set_visible(visibility == VISIBLE, false))?;
            }
        }
        Ok(())
    }

    unsafe fn drawable_state_changed(&self, read: Option<&ViewReadLoan<'_>>) -> Result<()> {
        self.frame.group().drawable_state_changed_super(self, read)?;
        let state = self.view().drawable_state()?;
        let mut changed = false;
        for slot in [Background::Primary, Background::Stacked, Background::Split] {
            if let Some(background) = self.background(slot) {
                changed |= with_drawable(&background, |drawable| {
                    if !drawable.is_stateful()? { return Ok(false); }
                    drawable.set_state(state.clone())
                })?;
            }
        }
        if changed { self.view().invalidate()?; }
        Ok(())
    }

    unsafe fn jump_drawables_to_current_state(&self, read: Option<&ViewReadLoan<'_>>) -> Result<()> {
        self.frame.jump_drawables_to_current_state(read)?;
        for slot in [Background::Primary, Background::Stacked, Background::Split] {
            if let Some(background) = self.background(slot) {
                with_drawable(&background, |drawable| drawable.jump_to_current_state())?;
            }
        }
        Ok(())
    }

    unsafe fn on_resolve_drawables(&self, direction: i32) -> Result<()> {
        for slot in [Background::Primary, Background::Stacked, Background::Split] {
            if let Some(background) = self.background(slot) {
                with_drawable(&background, |drawable| drawable.set_layout_direction(direction == 1))?;
            }
        }
        Ok(())
    }

    unsafe fn verify_drawable(&self, who: *const c_void) -> Result<bool> {
        Ok(self.drawn_background().is_some_and(|background| drawable_handle(&background) == who)
            || self.view().verify_drawable(who))
    }

    unsafe fn invalidate_drawable(&self, who: *const c_void) -> Result<()> {
        if self.verify_drawable(who)? { self.view().invalidate_verified_drawable(who)?; }
        Ok(())
    }
}
