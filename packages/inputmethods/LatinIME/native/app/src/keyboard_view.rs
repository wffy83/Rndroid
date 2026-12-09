// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: packages/inputmethods/LatinIME/java/src/com/android/inputmethod/keyboard/KeyboardView.java
// Copyright (C) 2010 The Android Open Source Project

//! LatinIME's original KeyboardView measurement and key drawing on the input-view owner.
use super::keyboard_builder::{fraction_value, Key, Keyboard};
use super::resource_ids as r;
use native_canvas_sdk::Canvas;
use native_drawable_client::{Drawable, StateArray};
use native_graphics_paint_client::Paint;
use native_handler_runtime::CallbackFailure;
use native_motion_event_client::BorrowedMotionEvent;
use native_system_resources_client::{ThemedTypedArray, XmlParserSdkView, XmlResourceParser};
use native_throwable_sdk::{class_cast_message, null_pointer_failure};
use native_typeface_client::Typeface;
use native_view_client::{
    ConstructorContext, DeclaredViewFactory, View, ViewCallback, ViewCallbacks, ViewClass,
    ViewOverrides, ViewResult,
};
use std::{cell::RefCell, collections::BTreeMap, sync::{Arc, Weak}};

const NAME: &str = "com.android.inputmethod.keyboard.MainKeyboardView";
static CLASS: ViewClass<MainKeyboardView> = ViewClass::new();
const NORMAL: usize = 1;
const FUNCTIONAL: usize = 2;
const STICKY_OFF: usize = 3;
const STICKY_ON: usize = 4;
const ACTION: usize = 5;
const SPACEBAR: usize = 6;
const STATE_CHECKABLE: u32 = 0x0101009f;
const STATE_CHECKED: u32 = 0x010100a0;
const STATE_ACTIVE: u32 = 0x010100a2;
const STATE_PRESSED: u32 = 0x010100a7;

const ALIGN_HINT_BOTTOM: i32 = 0x02;
const ALIGN_ICON_BOTTOM: i32 = 0x04;
const ALIGN_LABEL_OFF_CENTER: i32 = 0x08;
const FONT_MASK: i32 = 0x30;
const FONT_NORMAL: i32 = 0x10;
const FONT_MONOSPACE: i32 = 0x20;
const SIZE_MASK: i32 = 0x1c0;
const SIZE_LARGE_LETTER: i32 = 0x40;
const SIZE_LETTER: i32 = 0x80;
const SIZE_LABEL: i32 = 0xc0;
const SIZE_HINT_LABEL: i32 = 0x140;
const POPUP_HINT: i32 = 0x200;
const SHIFTED_LETTER_HINT: i32 = 0x400;
const HINT_LABEL: i32 = 0x800;
const AUTO_X_SCALE: i32 = 0x4000;
const AUTO_Y_SCALE: i32 = 0x8000;
const SHIFTED_LETTER_ACTIVATED: i32 = 0x20000;
const CUSTOM_ACTION_LABEL: i32 = 0x40000;
const FUNCTIONAL_TEXT_COLOR: i32 = 0x80000;
const KEEP_BACKGROUND_ASPECT_RATIO: i32 = 0x100000;

struct Size {
    dimension: i32,
    ratio: u32,
}

impl Size {
    fn read(attributes: &ThemedTypedArray, index: usize) -> Result<Self, CallbackFailure> {
        let mut size = Self { dimension: 0, ratio: 0 };
        match attributes.peek_value_kind_and_data(index)? {
            Some((5, _)) => size.dimension = attributes.get_dimension_pixel_size(index, 0)?,
            Some((6, data)) => size.ratio = data,
            _ => {}
        }
        Ok(size)
    }

    fn pixels(&self, height: i32) -> f32 {
        if self.dimension > 0 {
            self.dimension as f32
        } else {
            fraction_value(self.ratio, height).max(0.0).trunc()
        }
    }
}

struct Visuals {
    background: Drawable,
    functional_background: Option<Drawable>,
    spacebar_background: Option<Drawable>,
    padding: [i32; 4],
    spacebar_icon_width_ratio: f32,
    hint_padding: f32,
    shifted_hint_padding: f32,
    popup_hint: Option<Vec<u16>>,
    popup_hint_padding: f32,
    shadow_radius: f32,
    states: [[StateArray; 2]; 4],
    default_label_flags: i32,
    default_typeface: Option<Typeface>,
    normal_typeface: Typeface,
    bold_typeface: Typeface,
    monospace_typeface: Typeface,
    letter: Size,
    label: Size,
    large_letter: Size,
    hint_letter: Size,
    hint_label: Size,
    shifted_hint: Size,
    text_color: u32,
    shadow_color: u32,
    functional_color: u32,
    inactivated_color: u32,
    hint_letter_color: u32,
    hint_label_color: u32,
    shifted_hint_active_color: u32,
    shifted_hint_inactive_color: u32,
    label_offset: f32,
    hint_label_offset: f32,
    hint_vertical_adjustment: f32,
}

struct MainKeyboardView {
    visuals: RefCell<Option<Visuals>>,
    paint: RefCell<Option<Paint>>,
    keyboard: RefCell<Option<Arc<Keyboard>>>,
    listener: RefCell<Weak<super::latin_ime::LatinIME>>,
    pointers: RefCell<BTreeMap<i32, Option<usize>>>,
}

impl Visuals {
    unsafe fn read(context: &ConstructorContext, attributes: &XmlParserSdkView)
        -> Result<Self, CallbackFailure> {
        let theme = context.theme()?.ok_or_else(null_pointer_failure)?;
        let mut parser = XmlResourceParser::from_sdk_view(attributes.clone()).map_err(|_| class_cast_message(None))?;
        let mut view = theme.obtain_styled_attributes_xml_classified(&mut parser, &r::KB_VIEW,
            r::KEYBOARD_VIEW_STYLE_ATTR, r::KEYBOARD_VIEW_STYLE)?;
        let mut key = theme.obtain_styled_attributes_xml_classified(&mut parser, &r::KEY,
            r::KEYBOARD_VIEW_STYLE_ATTR, r::KEYBOARD_VIEW_STYLE)?;
        let result = (|| {
            let background = read_drawable(&view, r::KB_VIEW_KEY_BACKGROUND)?
                .ok_or_else(null_pointer_failure)?;
            let mut padding = [0; 4];
            background.padding(&mut padding)?;
            let default_typeface = match key.get_int(r::KEY_TYPEFACE, -1)? {
                -1 => None,
                style => Some(Typeface::default_from_style(style)?),
            };
            let color = |index| key.get_color(index, 0).map(|value| value as u32);
            let ratio = |index| {
                Ok::<_, CallbackFailure>(match key.peek_value_kind_and_data(index)? {
                    Some((6, data)) => fraction_value(data, 1),
                    _ => 0.0,
                })
            };
            Ok(Self {
                background, padding, default_typeface,
                functional_background: read_drawable(&view, r::KB_VIEW_FUNCTIONAL_BACKGROUND)?,
                spacebar_background: read_drawable(&view, r::KB_VIEW_SPACEBAR_BACKGROUND)?,
                spacebar_icon_width_ratio: view.get_float_classified(r::KB_VIEW_SPACEBAR_ICON_WIDTH_RATIO, 1.0)?,
                hint_padding: view.get_dimension_classified(r::KB_VIEW_HINT_PADDING, 0.0)?,
                shifted_hint_padding: view.get_dimension_classified(r::KB_VIEW_SHIFTED_HINT_PADDING, 0.0)?,
                popup_hint: view.get_string_units_classified(r::KB_VIEW_POPUP_HINT)?,
                popup_hint_padding: view.get_dimension_classified(r::KB_VIEW_POPUP_HINT_PADDING, 0.0)?,
                shadow_radius: view.get_float_classified(r::KB_VIEW_TEXT_SHADOW_RADIUS, -1.0)?,
                states: [
                    [StateArray::new(&[])?, StateArray::new(&[STATE_PRESSED])?],
                    [StateArray::new(&[STATE_CHECKABLE])?,
                        StateArray::new(&[STATE_CHECKABLE, STATE_PRESSED])?],
                    [StateArray::new(&[STATE_CHECKABLE, STATE_CHECKED])?,
                        StateArray::new(&[STATE_CHECKABLE, STATE_CHECKED, STATE_PRESSED])?],
                    [StateArray::new(&[STATE_ACTIVE])?,
                        StateArray::new(&[STATE_ACTIVE, STATE_PRESSED])?],
                ],
                default_label_flags: key.get_int(r::KEY_KEY_LABEL_FLAGS, 0)?,
                normal_typeface: Typeface::default_from_style(0)?,
                bold_typeface: Typeface::default_from_style(1)?,
                monospace_typeface: Typeface::create(Some(&"monospace".encode_utf16().collect::<Vec<_>>()), 0)?,
                letter: Size::read(&key, r::KEY_LETTER_SIZE)?,
                label: Size::read(&key, r::KEY_LABEL_SIZE)?,
                large_letter: Size::read(&key, r::KEY_LARGE_LETTER_SIZE)?,
                hint_letter: Size::read(&key, r::KEY_HINT_LETTER_SIZE)?,
                hint_label: Size::read(&key, r::KEY_HINT_LABEL_SIZE)?,
                shifted_hint: Size::read(&key, r::KEY_SHIFTED_HINT_SIZE)?,
                text_color: color(r::KEY_TEXT_COLOR)?,
                shadow_color: color(r::KEY_SHADOW_COLOR)?,
                functional_color: color(r::KEY_FUNCTIONAL_COLOR)?,
                inactivated_color: color(r::KEY_INACTIVATED_COLOR)?,
                hint_letter_color: color(r::KEY_HINT_LETTER_COLOR)?,
                hint_label_color: color(r::KEY_HINT_LABEL_COLOR)?,
                shifted_hint_active_color: color(r::KEY_SHIFTED_HINT_ACTIVE_COLOR)?,
                shifted_hint_inactive_color: color(r::KEY_SHIFTED_HINT_INACTIVE_COLOR)?,
                label_offset: ratio(r::KEY_LABEL_OFFSET)?,
                hint_label_offset: ratio(r::KEY_HINT_LABEL_OFFSET)?,
                hint_vertical_adjustment: ratio(r::KEY_HINT_VERTICAL_ADJUSTMENT)?,
            })
        })();
        let recycle_view = view.recycle_classified();
        let recycle_key = key.recycle_classified();
        let result = result?;
        recycle_view?;
        recycle_key?;
        Ok(result)
    }

    fn label_size(&self, flags: i32, label: &str, height: i32) -> f32 {
        let size = match flags & SIZE_MASK {
            SIZE_LARGE_LETTER => &self.large_letter,
            SIZE_LETTER => &self.letter,
            SIZE_LABEL => &self.label,
            SIZE_HINT_LABEL => &self.hint_label,
            _ if label.chars().count() == 1 => &self.letter,
            _ => &self.label,
        };
        size.pixels(height)
    }

    fn text_color(&self, flags: i32) -> u32 {
        if flags & FUNCTIONAL_TEXT_COLOR != 0 {
            self.functional_color
        } else if flags & SHIFTED_LETTER_ACTIVATED != 0 {
            self.inactivated_color
        } else {
            self.text_color
        }
    }

    unsafe fn draw_background(&self, canvas: &Canvas, kind: usize, flags: i32,
        width: i32, height: i32, pressed: bool) -> Result<(), CallbackFailure> {
        let (background, state) = match kind {
            FUNCTIONAL => (self.functional_background.as_ref().unwrap_or(&self.background), 0),
            SPACEBAR => (self.spacebar_background.as_ref().unwrap_or(&self.background), 0),
            STICKY_OFF => (&self.background, 1),
            STICKY_ON => (&self.background, 2),
            ACTION => (&self.background, 3),
            NORMAL | 0 => (&self.background, 0),
            _ => return Err(native_throwable_sdk::array_index_out_of_bounds_message(None)),
        };
        background.set_state(Some(&self.states[state][usize::from(pressed)]))?;
        let [left, top, right, bottom] = self.padding;
        let bounds = if (flags | self.default_label_flags) & KEEP_BACKGROUND_ASPECT_RATIO != 0
            && flags & CUSTOM_ACTION_LABEL == 0 {
            let intrinsic_width = background.intrinsic_width()? as f32;
            let intrinsic_height = background.intrinsic_height()? as f32;
            let scale = (width as f32 / intrinsic_width).min(height as f32 / intrinsic_height);
            let w = (intrinsic_width * scale) as i32;
            let h = (intrinsic_height * scale) as i32;
            let x = (width - w) / 2;
            let y = (height - h) / 2;
            [x, y, x + w, y + h]
        } else {
            [-left, -top, width + right, height + bottom]
        };
        background.set_bounds(bounds)?;
        background.draw(canvas)
    }

    unsafe fn draw_key(&self, canvas: &Canvas, paint: &mut Paint, keyboard: &Keyboard,
        key: &Key, padding: [i32; 2], pressed: bool) -> Result<(), CallbackFailure> {
        let Some(spec) = &key.spec else { return Ok(()); };
        let bounds = key.draw_bounds;
        let left = bounds.left + key.visual_insets.0;
        let width = bounds.right - key.visual_insets.1 - left;
        let height = bounds.bottom - bounds.top;
        let flags = key.label_flags;
        let save = canvas.save()?;
        let result = (|| {
            canvas.translate((left + padding[0]) as f32, (bounds.top + padding[1]) as f32)?;
            self.draw_background(canvas, key.background as usize, flags, width, height, pressed)?;
            let center_x = width as f32 / 2.0;
            let center_y = height as f32 / 2.0;
            let mut label_x = center_x;
            let mut label_baseline = center_y;
            if let Some(label) = &spec.label {
                let typeface = match flags & FONT_MASK {
                    FONT_NORMAL => Some(&self.normal_typeface),
                    FONT_MONOSPACE => Some(&self.monospace_typeface),
                    _ => self.default_typeface.as_ref(),
                };
                paint.set_typeface(typeface)?;
                let size = self.label_size(flags, label, height);
                paint.set_text_size(size);
                let (char_width, char_height) = glyph_bounds(paint, b'M')?;
                label_baseline += char_height / 2.0;
                let centered = flags & ALIGN_LABEL_OFF_CENTER == 0;
                if !centered {
                    label_x += self.label_offset * char_width;
                }
                let label: Vec<u16> = label.encode_utf16().collect();
                if flags & AUTO_X_SCALE != 0 {
                    let ratio = (width as f32 * 0.9 / paint.measure_string(Some(&label))?).min(1.0);
                    if flags & AUTO_Y_SCALE != 0 {
                        paint.set_text_size(size * ratio);
                    } else {
                        paint.set_text_scale_x(ratio);
                    }
                }
                paint.set_color(self.text_color(flags));
                if self.shadow_radius > 0.0 {
                    paint.set_shadow_layer(self.shadow_radius, 0.0, 0.0, self.shadow_color)?;
                }
                let label_result = draw_text(canvas, paint, &label, label_x, label_baseline, centered);
                let clear_shadow = paint.clear_shadow_layer();
                paint.set_text_scale_x(1.0);
                label_result?;
                clear_shadow?;
            }
            if let Some(hint) = &key.hint {
                let hint: Vec<u16> = hint.encode_utf16().collect();
                self.draw_hint(canvas, paint, &hint, flags, width, height, label_x, label_baseline)?;
            }
            if let Some(icon) = spec.icon.as_deref().filter(|_| spec.label.is_none())
                .and_then(|name| keyboard.icons.get(name)) {
                let icon = Drawable::from_callback(icon);
                let icon_width = if spec.code == ' ' as i32 && icon.is_nine_patch()? {
                    (width as f32 * self.spacebar_icon_width_ratio) as i32
                } else {
                    icon.intrinsic_width()?.min(width)
                };
                let icon_height = icon.intrinsic_height()?;
                let x = (width - icon_width) / 2;
                let y = if flags & ALIGN_ICON_BOTTOM != 0 { height - icon_height }
                    else { (height - icon_height) / 2 };
                icon.set_bounds([x, y, x + icon_width, y + icon_height])?;
                icon.draw(canvas)?;
            }
            if flags & POPUP_HINT != 0 && !key.more_keys.is_empty() {
                if let Some(text) = self.popup_hint.as_deref().filter(|text| !text.is_empty()) {
                    paint.set_typeface(self.default_typeface.as_ref())?;
                    paint.set_text_size(self.hint_letter.pixels(height));
                    paint.set_color(self.hint_label_color);
                    let (letter_width, _) = glyph_bounds(paint, b'M')?;
                    draw_text(canvas, paint, text, width as f32 - self.hint_padding - letter_width / 2.0,
                        height as f32 - self.popup_hint_padding, true)?;
                }
            }
            Ok(())
        })();
        let restore = canvas.restore_to_count(save);
        result.and(restore)
    }

    unsafe fn draw_hint(&self, canvas: &Canvas, paint: &mut Paint, hint: &[u16], flags: i32,
        width: i32, height: i32, label_x: f32, label_baseline: f32) -> Result<(), CallbackFailure> {
        let (size, color) = if flags & HINT_LABEL != 0 {
            (&self.hint_label, self.hint_label_color)
        } else if flags & SHIFTED_LETTER_HINT != 0 {
            let color = if flags & SHIFTED_LETTER_ACTIVATED != 0 {
                self.shifted_hint_active_color
            } else {
                self.shifted_hint_inactive_color
            };
            (&self.shifted_hint, color)
        } else {
            (&self.hint_letter, self.hint_letter_color)
        };
        paint.set_typeface(Some(&self.bold_typeface))?;
        paint.set_text_size(size.pixels(height));
        paint.set_color(color);
        let (char_width, char_height) = glyph_bounds(paint, b'M')?;
        let (x, baseline, centered) = if flags & HINT_LABEL != 0 {
            let baseline = if (flags | self.default_label_flags) & ALIGN_HINT_BOTTOM != 0 {
                label_baseline
            } else {
                (height as f32 + char_height) / 2.0
            };
            (label_x + self.hint_label_offset * char_width, baseline, false)
        } else if flags & SHIFTED_LETTER_HINT != 0 {
            (width as f32 - self.shifted_hint_padding - char_width / 2.0, -paint.font_metrics().top, true)
        } else {
            let (digit_width, _) = glyph_bounds(paint, b'8')?;
            let hint_width = paint.measure_string(Some(hint))?;
            (width as f32 - self.hint_padding - digit_width.max(hint_width) / 2.0,
                -paint.font_metrics().ascent, true)
        };
        draw_text(canvas, paint, hint, x, baseline + self.hint_vertical_adjustment * char_height, centered)
    }
}

fn glyph_bounds(paint: &Paint, character: u8) -> Result<(f32, f32), CallbackFailure> {
    let [left, top, right, bottom] = paint.string_bounds(&[u16::from(character)])?;
    Ok(((right - left) as f32, (bottom - top) as f32))
}

unsafe fn draw_text(canvas: &Canvas, paint: &mut Paint, text: &[u16], x: f32, y: f32,
    centered: bool) -> Result<(), CallbackFailure> {
    let x = if centered { x - paint.measure_string(Some(text))? / 2.0 } else { x };
    canvas.draw_string(text, x, y, paint)
}

fn read_drawable(attributes: &ThemedTypedArray, index: usize)
    -> Result<Option<Drawable>, CallbackFailure> {
    attributes.drawable(index)
}

pub(super) struct KeyboardViewFactory;

impl DeclaredViewFactory for KeyboardViewFactory {
    fn construct(
        name: &[u16],
        context: Option<&ConstructorContext>,
        attributes: Option<&XmlParserSdkView>,
    ) -> Result<Option<ViewResult>, CallbackFailure> {
        let input_view = name.iter().copied().eq(super::input_view::NAME.encode_utf16());
        let suggestion_strip = name.iter().copied().eq(super::suggestion_strip::NAME.encode_utf16());
        if !input_view && !suggestion_strip && !name.iter().copied().eq(NAME.encode_utf16()) {
            return Ok(None);
        }
        let context = context.ok_or_else(null_pointer_failure)?;
        let attributes = attributes.ok_or_else(null_pointer_failure)?;
        if input_view {
            return super::input_view::construct(context, attributes, name).map(Some);
        }
        if suggestion_strip {
            return super::suggestion_strip::construct(context, attributes, name).map(Some);
        }

        let fields = MainKeyboardView {
            visuals: RefCell::new(None),
            paint: RefCell::new(None),
            keyboard: RefCell::new(None),
            listener: RefCell::new(Weak::new()),
            pointers: RefCell::new(BTreeMap::new()),
        };
        let declaration = CLASS.declare::<KeyboardCallbacks>(fields, NAME);
        let view = View::new_styled_subclass(
            context, Some(attributes), r::KEYBOARD_VIEW_STYLE_ATTR, name, declaration,
        )?;
        let original = CLASS.borrow(&view)?.ok_or_else(|| class_cast_message(None))?;
        // The constructor supplies the same owner thread and XML cursor used by the View.
        *original.fields().visuals.borrow_mut() = Some(unsafe { Visuals::read(context, attributes)? });
        let mut paint = Paint::new(0)?;
        paint.set_anti_alias(true);
        *original.fields().paint.borrow_mut() = Some(paint);
        Ok(Some(view))
    }
}

pub(super) fn bind_listener(view: &ViewResult, owner: Weak<super::latin_ime::LatinIME>,
    accelerated: bool) -> Result<(), CallbackFailure> {
    let view = CLASS.borrow(view)?.ok_or_else(|| class_cast_message(None))?;
    view.fields().listener.replace(owner);
    if accelerated {
        view.view().set_layer_type(2, None)?;
    }
    Ok(())
}

pub(super) fn closing(view: &ViewResult) -> Result<(), CallbackFailure> {
    let view = CLASS.borrow(view)?.ok_or_else(|| class_cast_message(None))?;
    view.fields().release_pointers(view.view())
}

pub(super) fn set_keyboard(view: &ViewResult, keyboard: Arc<Keyboard>)
    -> Result<(), CallbackFailure> {
    let view = CLASS.borrow(view)?.ok_or_else(|| class_cast_message(None))?;
    view.fields().release_pointers(view.view())?;
    let previous = view.fields().keyboard.replace(Some(keyboard));
    drop(previous);
    view.view().invalidate()?;
    view.view().request_layout()
}

impl MainKeyboardView {
    fn release_pointers(&self, view: &View) -> Result<(), CallbackFailure> {
        let active = {
            let mut pointers = self.pointers.borrow_mut();
            let active = !pointers.is_empty();
            pointers.clear();
            active
        };
        if active { view.invalidate()?; }
        Ok(())
    }

    fn on_touch(&self, view: &View, event: BorrowedMotionEvent<'_>)
        -> Result<bool, CallbackFailure> {
        let Some(keyboard) = self.keyboard.borrow().clone() else { return Ok(false); };
        const DOWN: i32 = 0;
        const UP: i32 = 1;
        const MOVE: i32 = 2;
        const CANCEL: i32 = 3;
        const POINTER_DOWN: i32 = 5;
        const POINTER_UP: i32 = 6;
        let action = event.action_masked()?;
        if action == CANCEL {
            self.release_pointers(view)?;
            return Ok(true);
        }
        match action {
            DOWN | POINTER_DOWN => {
                if action == DOWN { self.release_pointers(view)?; }
                let index = event.action_index()?;
                let hit = hit_key(&keyboard, view, event, index)?;
                self.pointers.borrow_mut().insert(event.pointer_id(index)?, hit);
                view.invalidate()?;
            }
            MOVE => {
                let count = event.pointer_count()?;
                let mut changed = false;
                for index in 0..count {
                    let id = event.pointer_id(index)?;
                    let hit = hit_key(&keyboard, view, event, index)?;
                    if let Some(active) = self.pointers.borrow_mut().get_mut(&id) {
                        changed |= *active != hit;
                        *active = hit;
                    }
                }
                if changed { view.invalidate()?; }
            }
            UP | POINTER_UP => {
                let index = event.action_index()?;
                let id = event.pointer_id(index)?;
                let active = self.pointers.borrow_mut().remove(&id).is_some();
                if active {
                    view.invalidate()?;
                    if let Some(key) = hit_key(&keyboard, view, event, index)?
                        .and_then(|index| keyboard.keys[index].spec.as_ref()) {
                        let listener = self.listener.borrow().upgrade().ok_or_else(null_pointer_failure)?;
                        listener.on_software_key(key, event.event_time()?)?;
                    }
                }
                if action == UP { self.release_pointers(view)?; }
            }
            _ => {}
        }
        Ok(true)
    }
}

fn hit_key(keyboard: &Keyboard, view: &View, event: BorrowedMotionEvent<'_>, index: i32)
    -> Result<Option<usize>, CallbackFailure> {
    let [_, _, left, top, _, _] = view.geometry()?;
    let x = (event.x(index)? as i32).wrapping_sub(left);
    let y = (event.y(index)? as i32).wrapping_sub(top);
    Ok(keyboard.key_at(x, y))
}

struct KeyboardCallbacks;

impl ViewOverrides<MainKeyboardView> for KeyboardCallbacks {
    const CALLBACKS: ViewCallbacks<MainKeyboardView> = ViewCallbacks {
        on_touch_event: Some(|callback, event| {
            callback.fields().on_touch(callback.view(), event)
        }),
        on_measure: Some(measure),
        on_draw: Some(draw),
        ..ViewCallbacks::INHERITED
    };
}

fn measure(callback: ViewCallback<'_, MainKeyboardView>, width_spec: i32, height_spec: i32)
    -> Result<(), CallbackFailure> {
    let view = callback.view();
    let keyboard = callback.fields().keyboard.borrow().clone();
    let Some(keyboard) = keyboard else {
        return view.on_measure_super(width_spec, height_spec);
    };
    let [_, _, left, top, right, bottom] = view.geometry()?;
    view.set_measured_dimension(keyboard.width + left + right, keyboard.height + top + bottom)
}

fn draw(callback: ViewCallback<'_, MainKeyboardView>, canvas: &Canvas)
    -> Result<(), CallbackFailure> {
    let fields = callback.fields();
    let keyboard = fields.keyboard.borrow().clone();
    let Some(keyboard) = keyboard else { return Ok(()); };

    let [_, _, left, top, _, _] = callback.view().geometry()?;
    let mut paint = fields.paint.borrow_mut();
    let paint = paint.as_mut().ok_or_else(null_pointer_failure)?;
    let visuals = fields.visuals.borrow();
    let visuals = visuals.as_ref().ok_or_else(null_pointer_failure)?;
    let pointers = fields.pointers.borrow();
    for (index, key) in keyboard.keys.iter().enumerate() {
        let pressed = pointers.values().any(|hit| *hit == Some(index));
        // The current View draw callback lends its Canvas on the same Looper
        // as the key Drawables and Paint initialized by this class.
        unsafe { visuals.draw_key(canvas, paint, &keyboard, key, [left, top], pressed)?; }
    }
    Ok(())
}
