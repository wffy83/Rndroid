// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original android.widget.CompoundButton and android.widget.Switch on the same
//! TextView/View allocation. Thumb and track drawables are standard Framework
//! Drawable instances styled via android.R.attr.switchStyle.
use super::{
    compound_button::{state_description_string, CompoundButtonState},
    r,
};
use crate::native_spannable::{TextLease, TextRef};
use crate::native_text_view::{TextView, TextViewParentMethods};
use crate::native_view::{
    with_drawable, ConstructorResources, DrawableReference, DrawableState, DrawingCanvas,
    ViewContext, ViewObject, ViewReadLoan, ViewReference,
};
use native_color_state_list_client::ColorStateList;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::{ThemedTypedArray, XmlResourceParser};
use native_utf16::EncodeUtf16 as _;
use std::ffi::c_void;
use std::sync::{Arc, Mutex};

const GRAVITY_VERTICAL_MASK: i32 = 0x70;
const GRAVITY_TOP: i32 = 0x30;
const GRAVITY_CENTER_VERTICAL: i32 = 0x10;
const GRAVITY_BOTTOM: i32 = 0x50;

struct SwitchFields {
    thumb_position: f32,
    thumb_drawable: Option<DrawableReference>,
    track_drawable: Option<DrawableReference>,
    thumb_tint_list: Option<ColorStateList>,
    has_thumb_tint: bool,
    track_tint_list: Option<ColorStateList>,
    has_track_tint: bool,
    switch_min_width: i32,
    switch_padding: i32,
    _split_track: bool,
    _show_text: bool,
    text_on: Option<TextRef>,
    text_off: Option<TextRef>,
    _thumb_text_padding: i32,
    switch_width: i32,
    switch_height: i32,
    thumb_width: i32,
    switch_left: i32,
    switch_top: i32,
    switch_right: i32,
    switch_bottom: i32,
}

impl Default for SwitchFields {
    fn default() -> Self {
        Self {
            thumb_position: 0.0,
            thumb_drawable: None,
            track_drawable: None,
            thumb_tint_list: None,
            has_thumb_tint: false,
            track_tint_list: None,
            has_track_tint: false,
            switch_min_width: 0,
            switch_padding: 0,
            _split_track: false,
            _show_text: false,
            text_on: None,
            text_off: None,
            _thumb_text_padding: 0,
            switch_width: 0,
            switch_height: 0,
            thumb_width: 0,
            switch_left: 0,
            switch_top: 0,
            switch_right: 0,
            switch_bottom: 0,
        }
    }
}

struct SwitchMethods {
    compound: CompoundButtonState,
    fields: Mutex<SwitchFields>,
}

impl SwitchMethods {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            compound: CompoundButtonState::default(),
            fields: Mutex::new(SwitchFields::default()),
        })
    }

    unsafe fn apply_tint(
        drawable: &DrawableReference,
        tint_list: Option<ColorStateList>,
        has_tint: bool,
        state: Option<DrawableState>,
    ) -> Result<(), CallbackFailure> {
        if !has_tint {
            return Ok(());
        }
        with_drawable(drawable, |d| d.set_tint_list(tint_list))?;
        if with_drawable(drawable, |d| d.is_stateful())? {
            with_drawable(drawable, |d| d.set_state(state))?;
        }
        Ok(())
    }

    unsafe fn init_attributes(
        &self,
        owner: &TextView,
        context: &dyn ViewContext,
        parser: Option<&mut XmlResourceParser>,
        style: [u32; 2],
    ) -> Result<(), CallbackFailure> {
        let view = owner.inherited_view();
        let theme = context
            .view_theme()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;

        let mut parser = parser;
        self.compound
            .initialize(owner, context, parser.as_deref_mut(), style)?;

        // Switch attributes.
        let mut attrs: ThemedTypedArray = match parser {
            Some(p) => {
                theme.obtain_styled_attributes_xml_classified(p, &r::SWITCH, style[0], style[1])?
            }
            None => {
                theme.obtain_styled_attributes_null_classified(&r::SWITCH, style[0], style[1])?
            }
        };
        let thumb = crate::native_system_resources::styled_drawable(&attrs, r::SWITCH_THUMB)?
            .map(|d| Arc::new(Mutex::new(d)));
        let track = crate::native_system_resources::styled_drawable(&attrs, r::SWITCH_TRACK)?
            .map(|d| Arc::new(Mutex::new(d)));
        let show_text = attrs.get_boolean_classified(r::SWITCH_SHOWTEXT, true)?;
        let text_on = crate::native_system_resources::styled_text(&attrs, r::SWITCH_TEXTON)?;
        let text_off = crate::native_system_resources::styled_text(&attrs, r::SWITCH_TEXTOFF)?;
        let thumb_text_padding = attrs.get_dimension_pixel_size(r::SWITCH_THUMBTEXTPADDING, 0)?;
        let switch_min_width = attrs.get_dimension_pixel_size(r::SWITCH_SWITCHMINWIDTH, 0)?;
        let switch_padding = attrs.get_dimension_pixel_size(r::SWITCH_SWITCHPADDING, 0)?;
        let split_track = attrs.get_boolean_classified(r::SWITCH_SPLITTRACK, false)?;
        let thumb_tint = attrs.get_color_state_list(r::SWITCH_THUMBTINT)?;
        let track_tint = attrs.get_color_state_list(r::SWITCH_TRACKTINT)?;
        attrs.recycle_classified()?;

        let callback: Arc<dyn crate::native_graphics_drawable::BackgroundDrawableCallback> =
            view.clone();
        if let Some(d) = &thumb {
            with_drawable(d, |drawable| {
                drawable.set_callback(Some(callback.clone()));
                Ok(())
            })?;
        }
        if let Some(d) = &track {
            with_drawable(d, |drawable| {
                drawable.set_callback(Some(callback.clone()));
                Ok(())
            })?;
        }

        let has_thumb_tint = thumb_tint.is_some();
        let has_track_tint = track_tint.is_some();
        {
            let mut fields = self
                .fields
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.thumb_drawable = thumb.clone();
            fields.track_drawable = track.clone();
            fields.thumb_tint_list = thumb_tint.clone();
            fields.has_thumb_tint = has_thumb_tint;
            fields.track_tint_list = track_tint.clone();
            fields.has_track_tint = has_track_tint;
            fields.switch_min_width = switch_min_width;
            fields.switch_padding = switch_padding;
            fields._split_track = split_track;
            fields._show_text = show_text;
            fields.text_on = text_on.as_ref().map(TextLease::resident);
            fields.text_off = text_off.as_ref().map(TextLease::resident);
            fields._thumb_text_padding = thumb_text_padding;
        }

        let state = view.drawable_state()?;
        if let Some(d) = &thumb {
            Self::apply_tint(d, thumb_tint, has_thumb_tint, state.clone())?;
        }
        if let Some(d) = &track {
            Self::apply_tint(d, track_tint, has_track_tint, state)?;
        }

        <TextView as ViewObject>::refresh_drawable_state(owner)?;
        self.compound.set_checked(owner, self.compound.is_checked())
    }

    unsafe fn thumb_scroll_range(&self) -> Result<i32, CallbackFailure> {
        let (track, switch_width, thumb_width) = {
            let fields = self
                .fields
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (
                fields.track_drawable.clone(),
                fields.switch_width,
                fields.thumb_width,
            )
        };
        let Some(track) = track else {
            return Ok(0);
        };
        let mut padding = crate::native_graphics_drawable::Insets::default();
        with_drawable(&track, |d| d.get_padding(&mut padding))?;
        Ok(switch_width
            .wrapping_sub(thumb_width)
            .wrapping_sub(padding.left)
            .wrapping_sub(padding.right)
            .max(0))
    }
}

impl TextViewParentMethods for SwitchMethods {
    fn accessibility_class_name(&self) -> &'static [u16] {
        crate::native_view::declaration_name!("android.widget.Switch")
    }
    fn compound_button(&self) -> Option<&CompoundButtonState> {
        Some(&self.compound)
    }

    unsafe fn compound_state_description(
        &self,
        owner: &TextView,
        checked: bool,
    ) -> Result<TextLease, CallbackFailure> {
        let styled = {
            let fields = self
                .fields
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if checked {
                fields.text_on.clone()
            } else {
                fields.text_off.clone()
            }
        };
        if let Some(text) = styled {
            return Ok(text.rooted());
        }
        let resource = if checked {
            r::CAPITAL_ON
        } else {
            r::CAPITAL_OFF
        };
        unsafe { state_description_string(owner, resource) }
    }

    unsafe fn compound_checked_changed(&self, owner: &TextView) -> Result<(), CallbackFailure> {
        let checked = unsafe { owner.checked_with_default(|| self.compound.is_checked())? };
        self.fields
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .thumb_position = if checked { 1.0 } else { 0.0 };
        owner.inherited_view().invalidate()
    }

    fn declaration_name(&self) -> Result<&'static [u16], CallbackFailure> {
        Ok(crate::native_view::declaration_name!(
            "android.widget.Switch"
        ))
    }
    fn supports_auto_size(&self) -> bool {
        false
    }
    fn is_button(&self) -> bool {
        true
    }

    fn extra_compound_padding(&self, owner: &TextView) -> Result<[i32; 4], CallbackFailure> {
        let (switch_width, switch_padding) = {
            let fields = self
                .fields
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.switch_width, fields.switch_padding)
        };
        let has_text = owner
            .text()
            .ok()
            .and_then(|text| text.text().len().ok())
            .unwrap_or(0)
            > 0;
        let extra = switch_width.wrapping_add(if has_text { switch_padding } else { 0 });
        let mut padding = self.compound.padding(owner)?;
        let end = if owner.inherited_view().layout_direction()? == 1 {
            0
        } else {
            2
        };
        padding[end] = padding[end].wrapping_add(extra);
        Ok(padding)
    }

    unsafe fn measure_text_view(
        &self,
        owner: &TextView,
        spec: [i32; 2],
        read: &ViewReadLoan<'_>,
    ) -> Result<(), CallbackFailure> {
        let (thumb, track, switch_min_width) = {
            let fields = self
                .fields
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (
                fields.thumb_drawable.clone(),
                fields.track_drawable.clone(),
                fields.switch_min_width,
            )
        };
        let mut padding = crate::native_graphics_drawable::Insets::default();
        let (thumb_width, thumb_height) = if let Some(thumb) = &thumb {
            with_drawable(thumb, |d| d.get_padding(&mut padding))?;
            let w = with_drawable(thumb, |d| d.intrinsic_width())?
                .wrapping_sub(padding.left)
                .wrapping_sub(padding.right)
                .max(0);
            let h = with_drawable(thumb, |d| d.intrinsic_height())?.max(0);
            (w, h)
        } else {
            (0, 0)
        };
        padding = crate::native_graphics_drawable::Insets::default();
        let track_height = if let Some(track) = &track {
            with_drawable(track, |d| d.get_padding(&mut padding))?;
            with_drawable(track, |d| d.intrinsic_height())?.max(0)
        } else {
            0
        };
        let switch_width = switch_min_width.max(
            thumb_width
                .saturating_mul(2)
                .saturating_add(padding.left)
                .saturating_add(padding.right),
        );
        let switch_height = track_height.max(thumb_height);
        {
            let mut fields = self
                .fields
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.thumb_width = thumb_width;
            fields.switch_width = switch_width;
            fields.switch_height = switch_height;
        }
        owner.measure_text_super(spec[0], spec[1], read)?;
        let view = owner.inherited_view();
        if view.measured_height() < switch_height {
            view.set_measured_dimension(owner, view.measured_width_and_state(), switch_height)?;
        }
        Ok(())
    }

    unsafe fn layout_text_view(
        &self,
        owner: &TextView,
        _changed: bool,
        _bounds: [i32; 4],
        read: &ViewReadLoan<'_>,
    ) -> Result<(), CallbackFailure> {
        owner.layout_text_super_public(read)?;
        let view = owner.inherited_view();
        let [pad_left, pad_top, pad_right, pad_bottom] = view.padding();
        let width = view.width();
        let height = view.height();
        let rtl = view.layout_direction()? == 1;
        let (switch_width, switch_height) = {
            let fields = self
                .fields
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.switch_width, fields.switch_height)
        };
        let (switch_left, switch_right) = if rtl {
            let left = pad_left;
            (left, left.wrapping_add(switch_width))
        } else {
            let right = width.wrapping_sub(pad_right);
            (right.wrapping_sub(switch_width), right)
        };
        let (switch_top, switch_bottom) = match owner.gravity() & GRAVITY_VERTICAL_MASK {
            GRAVITY_CENTER_VERTICAL => {
                let top = (pad_top + height - pad_bottom) / 2 - switch_height / 2;
                (top, top.wrapping_add(switch_height))
            }
            GRAVITY_BOTTOM => {
                let bottom = height.wrapping_sub(pad_bottom);
                (bottom.wrapping_sub(switch_height), bottom)
            }
            GRAVITY_TOP | _ => (pad_top, pad_top.wrapping_add(switch_height)),
        };
        let mut fields = self
            .fields
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.switch_left = switch_left;
        fields.switch_top = switch_top;
        fields.switch_right = switch_right;
        fields.switch_bottom = switch_bottom;
        Ok(())
    }

    unsafe fn draw_text_view(
        &self,
        owner: &TextView,
        canvas: &DrawingCanvas<'_>,
        read: &ViewReadLoan<'_>,
    ) -> Result<(), CallbackFailure> {
        let (
            switch_left,
            switch_top,
            switch_right,
            switch_bottom,
            thumb_width,
            thumb_position,
            track,
            thumb,
        ) = {
            let fields = self
                .fields
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (
                fields.switch_left,
                fields.switch_top,
                fields.switch_right,
                fields.switch_bottom,
                fields.thumb_width,
                fields.thumb_position,
                fields.track_drawable.clone(),
                fields.thumb_drawable.clone(),
            )
        };

        let rtl = owner.inherited_view().layout_direction()? == 1;
        let pos = if rtl {
            1.0 - thumb_position
        } else {
            thumb_position
        };
        let scroll_range = self.thumb_scroll_range()?;
        let thumb_offset = (pos * scroll_range as f32 + 0.5) as i32;
        let mut thumb_initial_left = switch_left.wrapping_add(thumb_offset);

        let mut padding = crate::native_graphics_drawable::Insets::default();
        if let Some(track) = &track {
            with_drawable(track, |d| d.get_padding(&mut padding))?;
            thumb_initial_left = thumb_initial_left.wrapping_add(padding.left);
            with_drawable(track, |d| {
                d.set_bounds(crate::native_graphics_drawable::Rect {
                    left: switch_left,
                    top: switch_top,
                    right: switch_right,
                    bottom: switch_bottom,
                })
            })?;
        }

        if let Some(thumb) = &thumb {
            padding = crate::native_graphics_drawable::Insets::default();
            with_drawable(thumb, |d| d.get_padding(&mut padding))?;
            let thumb_left = thumb_initial_left.wrapping_sub(padding.left);
            let thumb_right = thumb_initial_left
                .wrapping_add(thumb_width)
                .wrapping_add(padding.right);
            with_drawable(thumb, |d| {
                d.set_bounds(crate::native_graphics_drawable::Rect {
                    left: thumb_left,
                    top: switch_top,
                    right: thumb_right,
                    bottom: switch_bottom,
                })
            })?;
        }

        self.compound.draw(owner, canvas, read)?;
        if let Some(track) = &track {
            with_drawable(track, |d| d.draw(canvas))?;
        }
        if let Some(thumb) = &thumb {
            with_drawable(thumb, |d| d.draw(canvas))?;
        }
        Ok(())
    }

    fn create_drawable_state(
        &self,
        owner: &TextView,
        extra_space: i32,
    ) -> Result<Option<DrawableState>, CallbackFailure> {
        self.compound.create_drawable_state(owner, extra_space)
    }

    unsafe fn drawable_state_changed(
        &self,
        owner: &TextView,
        source: Option<&ViewReadLoan<'_>>,
    ) -> Result<(), CallbackFailure> {
        self.compound.drawable_state_changed(owner, source)?;
        let view = owner.inherited_view();
        let state = view.drawable_state_in_source(source)?;
        let (thumb, track) = {
            let fields = self
                .fields
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.thumb_drawable.clone(), fields.track_drawable.clone())
        };
        let mut changed = false;
        if let Some(thumb) = &thumb {
            if with_drawable(thumb, |d| d.is_stateful())? {
                changed |= with_drawable(thumb, |d| d.set_state(state.clone()))?;
            }
        }
        if let Some(track) = &track {
            if with_drawable(track, |d| d.is_stateful())? {
                changed |= with_drawable(track, |d| d.set_state(state))?;
            }
        }
        if changed {
            view.invalidate()?;
        }
        Ok(())
    }

    unsafe fn jump_drawables_to_current_state(
        &self,
        owner: &TextView,
        source: Option<&ViewReadLoan<'_>>,
    ) -> Result<(), CallbackFailure> {
        self.compound.jump(owner, source)?;
        let (thumb, track) = {
            let fields = self
                .fields
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.thumb_drawable.clone(), fields.track_drawable.clone())
        };
        if let Some(thumb) = &thumb {
            with_drawable(thumb, |d| d.jump_to_current_state())?;
        }
        if let Some(track) = &track {
            with_drawable(track, |d| d.jump_to_current_state())?;
        }
        Ok(())
    }

    unsafe fn verify_drawable(
        &self,
        owner: &TextView,
        who: *const c_void,
    ) -> Result<bool, CallbackFailure> {
        if self.compound.verify_drawable(owner, who)? {
            return Ok(true);
        }
        let (thumb, track) = {
            let fields = self
                .fields
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.thumb_drawable.clone(), fields.track_drawable.clone())
        };
        let matches = |d: &Option<DrawableReference>| {
            d.as_ref().map_or(false, |d| {
                d.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .as_native_handle()
                    == who
            })
        };
        Ok(matches(&thumb) || matches(&track))
    }

    unsafe fn perform_click(&self, owner: &TextView) -> Result<bool, CallbackFailure> {
        self.compound.perform_click(owner)
    }
}

/// Original android.widget.Switch constructor on the canonical TextView/View allocation.
pub struct Switch;

impl Switch {
    /// Original Switch(Context, AttributeSet) XML constructor with switchStyle.
    /// # Safety
    /// Same live Context/parser, serialized View allocation and complete source through RETURN.
    pub unsafe fn new_xml(
        context: Arc<dyn ViewContext>,
        ids: &ConstructorResources,
        parser: &mut XmlResourceParser,
        source: u32,
    ) -> Result<(Arc<TextView>, ViewReference), CallbackFailure> {
        let methods = SwitchMethods::new();
        let (widget, reference) = TextView::new_styled_with_parent(
            context.clone(),
            ids,
            Some(parser),
            source,
            [r::SWITCHSTYLE, 0],
            &"android.widget.Switch".to_utf16_vec(),
            (None, methods.clone()),
        )?;
        methods.init_attributes(&widget, context.as_ref(), Some(parser), [r::SWITCHSTYLE, 0])?;
        Ok((widget, reference))
    }
}
