// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Layout and keys of the original KeyguardPINView. The pad solves the aligned,
//! bottom-packed Flow in keyguard_pin_view.xml on the existing ViewGroup.

use crate::resources as ids;
use native_handler_runtime::CallbackFailure;
use native_image_view_client::ImageView;
use native_layout_inflater_client::LayoutInflater;
use native_linear_layout_client::LinearLayout;
use native_motion_event_client::BorrowedMotionEvent;
use native_relative_layout_client::RelativeLayout;
use native_system_resources_client::{ResourceReadError, XmlParserSdkView, XmlResourceParser};
use native_text_view_client::TextView;
use native_throwable_sdk::{class_cast_message, illegal_argument_message, null_pointer_failure};
use native_view_client::{
    ConstructorContext, View, ViewCallback, ViewCallbacks, ViewClass, ViewOverrides, ViewResult,
};
use std::cell::Cell;

pub(super) const CONSTRAINT_LAYOUT: &str = "androidx.constraintlayout.widget.ConstraintLayout";
pub(super) const GUIDELINE: &str = "androidx.constraintlayout.widget.Guideline";
pub(super) const FLOW: &str = "com.android.keyguard.KeyguardPinFlowView";
pub(super) const ENTRY_ROW: &str = "com.android.keyguard.AlphaOptimizedRelativeLayout";
pub(super) const DIGIT: &str = "com.android.keyguard.NumPadKey";
pub(super) const BUTTON: &str = "com.android.keyguard.NumPadButton";
pub(super) const MESSAGE_VIEW: &str = "com.android.systemui.keyguard.bouncer.ui.BouncerMessageView";

const ANDROID_NS: &str = "http://schemas.android.com/apk/res/android";
const AUTO_NS: &str = "http://schemas.android.com/apk/res-auto";
const EXACTLY: i32 = 0x4000_0000;
const AT_MOST: i32 = i32::MIN;
const SIZE_MASK: i32 = 0x3fff_ffff;
const INVISIBLE: i32 = 4;
const GONE: i32 = 8;

type Result<T = ()> = std::result::Result<T, CallbackFailure>;

#[derive(Clone, Copy, Default)]
struct PadMeasure {
    left: i32,
    top: i32,
    row_top: i32,
    key_width: i32,
    key_height: i32,
    horizontal_gap: i32,
    vertical_gap: i32,
    columns: i32,
}

#[derive(Default)]
struct PinContainer(Cell<PadMeasure>);

struct PinFlow {
    children: Vec<u32>,
    columns: i32,
    horizontal_gap: u32,
    vertical_gap: u32,
}

fn parser(attrs: &XmlParserSdkView) -> Result<XmlResourceParser> {
    XmlResourceParser::from_sdk_view(attrs.clone()).map_err(|_| class_cast_message(None))
}

fn required_child(view: &View, id: u32) -> Result<ViewResult> {
    view.find_view_by_id(id as i32)?.ok_or_else(null_pointer_failure)
}

pub(super) fn accepts_layout(class: &str, attrs: &XmlParserSdkView) -> Result<bool> {
    let xml = parser(attrs)?;
    if xml.source_resource_id() != ids::KEYGUARD_PIN_VIEW {
        return Ok(false);
    }
    let expected_id = match class {
        CONSTRAINT_LAYOUT => ids::PIN_CONTAINER,
        GUIDELINE => ids::PIN_GUIDELINE,
        _ => return Ok(true),
    };
    let id = xml.attribute_resource_value_original(Some(ANDROID_NS), "id", 0)? as u32;
    Ok(id == expected_id)
}

fn invalid_layout(message: &str) -> CallbackFailure {
    illegal_argument_message(Some(&message.encode_utf16().collect::<Vec<_>>()))
}

fn size(mode: i32, pixels: i32) -> i32 {
    mode | pixels.clamp(0, SIZE_MASK)
}

fn construct_flow(context: &ConstructorContext, attrs: &XmlParserSdkView, name: &[u16]) -> Result<ViewResult> {
    let xml = parser(attrs)?;
    let resources = context.resources()?.ok_or_else(null_pointer_failure)?;
    let package = "com.android.systemui";
    let children = xml
        .attribute_value_original(Some(AUTO_NS), "constraint_referenced_ids")?
        .ok_or_else(|| invalid_layout("KeyguardPinFlowView requires referenced IDs"))?;
    let children = String::from_utf16_lossy(&children);
    let children: Vec<u32> = children
        .split(',')
        .map(|entry| {
            let id = resources
                .named_identifier(entry.trim(), "id", package)
                .map_err(ResourceReadError::into_callback_failure)?;
            if id == 0 {
                Err(invalid_layout("KeyguardPinFlowView references an unknown ID"))
            } else {
                Ok(id)
            }
        })
        .collect::<Result<_>>()?;
    let columns = xml
        .attribute_value_original(Some(AUTO_NS), "flow_maxElementsWrap")?
        .and_then(|text| String::from_utf16_lossy(&text).parse::<i32>().ok())
        .filter(|columns| *columns > 0)
        .ok_or_else(|| invalid_layout("KeyguardPinFlowView requires a positive row wrap"))?;
    let horizontal_gap = xml.attribute_resource_value_original(
        Some(AUTO_NS),
        "flow_horizontalGap",
        ids::NUM_PAD_KEY_MARGIN_END as i32,
    )? as u32;
    let vertical_gap = xml.attribute_resource_value_original(
        Some(AUTO_NS),
        "flow_verticalGap",
        ids::NUM_PAD_ENTRY_ROW_MARGIN_BOTTOM as i32,
    )? as u32;
    let fields = PinFlow {
        children,
        columns,
        horizontal_gap,
        vertical_gap,
    };
    let declaration = FLOW_CLASS.declare_inherited(fields, FLOW);
    View::new_subclass(context, Some(attrs), name, declaration)
}

fn with_flow<T>(parent: &View, f: impl FnOnce(&PinFlow) -> Result<T>) -> Result<T> {
    let flow = required_child(parent, ids::PIN_FLOW)?;
    let flow = FLOW_CLASS.own(flow)?.ok_or_else(|| class_cast_message(None))?;
    f(flow.fields())
}

fn measure_pin(parent: &View, width: i32, height: i32) -> Result<PadMeasure> {
    let resources = parent.resources()?.ok_or_else(null_pointer_failure)?;
    let dimension = |id| {
        resources
            .dimension(id)
            .map_err(ResourceReadError::into_callback_failure)
    };
    let ratio = resources
        .string(ids::NUM_PAD_KEY_RATIO)
        .map_err(ResourceReadError::into_callback_failure)?
        .parse::<f32>()
        .ok()
        .filter(|ratio| ratio.is_finite() && *ratio > 0.0)
        .ok_or_else(|| invalid_layout("Invalid PIN key ratio"))?;
    let entry = required_child(parent, ids::PIN_ENTRY_ROW)?;
    let [pad_left, pad_top, pad_right, pad_bottom] = parent.padding()?;
    let inner_width = (width - pad_left - pad_right).max(0);
    let inner_height = (height - pad_top - pad_bottom).max(0);
    entry
        .view()
        .measure(size(EXACTLY, inner_width), size(AT_MOST, inner_height))?;
    let entry_height = entry.view().measured_size()?[1];

    with_flow(parent, |flow| {
        let columns = flow.columns.min(flow.children.len() as i32);
        if columns == 0 {
            return Err(invalid_layout("KeyguardPinFlowView has no buttons"));
        }
        let rows = (flow.children.len() as i32 + columns - 1) / columns;
        let horizontal_gap = dimension(flow.horizontal_gap)?;
        let vertical_gap = dimension(flow.vertical_gap)?;
        let total_horizontal_gap = (columns - 1) * horizontal_gap;
        let total_vertical_gap = (rows - 1) * vertical_gap;
        let available_key_width = (inner_width - total_horizontal_gap).max(0) / columns;
        let available_key_height = (inner_height - entry_height - total_vertical_gap).max(0) / rows;
        let key_width = dimension(ids::NUM_PAD_KEY_WIDTH)?
            .min(available_key_width)
            .min((available_key_height as f32 * ratio).floor() as i32);
        let key_height = ((key_width as f32 / ratio).round() as i32).min(available_key_height);
        let grid_width = key_width * columns + total_horizontal_gap;
        let grid_height = key_height * rows + total_vertical_gap;
        let top = (inner_height - grid_height).max(0);
        for &id in &flow.children {
            required_child(parent, id)?
                .view()
                .measure(size(EXACTLY, key_width), size(EXACTLY, key_height))?;
        }
        // The Flow is a calculation helper, with no visible or interactive content.
        required_child(parent, ids::PIN_FLOW)?
            .view()
            .measure(size(EXACTLY, 0), size(EXACTLY, 0))?;
        Ok(PadMeasure {
            left: pad_left + (inner_width - grid_width).max(0) / 2,
            top: pad_top + top,
            row_top: pad_top + (top - entry_height).max(0) / 2,
            key_width,
            key_height,
            horizontal_gap,
            vertical_gap,
            columns,
        })
    })
}

fn layout_pin(parent: &View, geometry: PadMeasure) -> Result {
    // The group may have been kept GONE through its first traversal.
    if geometry.columns == 0 {
        return Ok(());
    }
    let entry = required_child(parent, ids::PIN_ENTRY_ROW)?;
    let [entry_width, entry_height] = entry.view().measured_size()?;
    let left = parent.padding()?[0];
    entry.view().layout([
        left,
        geometry.row_top,
        left + entry_width,
        geometry.row_top + entry_height,
    ])?;
    with_flow(parent, |flow| {
        for (index, &id) in flow.children.iter().enumerate() {
            let column = index as i32 % geometry.columns;
            let row = index as i32 / geometry.columns;
            let left = geometry.left + column * (geometry.key_width + geometry.horizontal_gap);
            let top = geometry.top + row * (geometry.key_height + geometry.vertical_gap);
            required_child(parent, id)?.view().layout([
                left,
                top,
                left + geometry.key_width,
                top + geometry.key_height,
            ])?;
        }
        Ok(())
    })
}

fn construct_digit(
    context: &ConstructorContext,
    attrs: &XmlParserSdkView,
    name: &[u16],
) -> Result<ViewResult> {
    let theme = context.theme()?.ok_or_else(null_pointer_failure)?;
    let mut parser = parser(attrs)?;
    let mut styled =
        theme.obtain_styled_attributes_xml_classified(&mut parser, &[ids::PIN_DIGIT_ATTR], ids::PIN_KEY_STYLE, 0)?;
    let digit = styled.get_integer(0, -1);
    styled.recycle_classified()?;
    let digit = digit?;
    let declaration = DIGIT_CLASS.declare::<DigitCallbacks>((), DIGIT).with_overlapping_rendering(false);
    let view = View::new_group_subclass(context, Some(attrs), ids::PIN_KEY_STYLE, name, declaration)?;
    view.view().set_focusable(true)?;
    LayoutInflater::from_context(context)?.inflate_with_attach(ids::PIN_KEY_LAYOUT, Some(view.view()), true)?;

    let value: Vec<_> = digit.to_string().encode_utf16().collect();
    let text = required_child(view.view(), ids::PIN_DIGIT_TEXT)?;
    TextView::set_text(text.view(), Some(&value))?;
    view.view().set_content_description(Some(&value))?;
    let letters = required_child(view.view(), ids::PIN_KLONDIKE_TEXT)?;
    if digit >= 0 {
        let resources = context.resources()?.ok_or_else(null_pointer_failure)?;
        let alphabet = resources
            .string_array_classified(ids::PIN_KLONDIKE)
            .map_err(ResourceReadError::into_callback_failure)?;
        if let Some(Some(legend)) = alphabet.get(digit as usize) {
            if !legend.is_empty() {
                let legend: Vec<_> = legend.encode_utf16().collect();
                TextView::set_text(letters.view(), Some(&legend))?;
            } else if letters.view().visibility()? != GONE {
                letters.view().set_visibility(INVISIBLE)?;
            }
        }
    }
    Ok(view)
}

fn measure_digit(view: &View, width: i32, height: i32) -> Result {
    let width = width & SIZE_MASK;
    let height = height & SIZE_MASK;
    for id in [ids::PIN_DIGIT_TEXT, ids::PIN_KLONDIKE_TEXT] {
        let child = required_child(view, id)?;
        if child.view().visibility()? != GONE {
            child.view().measure(size(AT_MOST, width), size(AT_MOST, height))?;
        }
    }
    view.set_measured_dimension(width, height)
}

fn layout_digit(view: &View, width: i32, height: i32) -> Result {
    let digit = required_child(view, ids::PIN_DIGIT_TEXT)?;
    let legend = required_child(view, ids::PIN_KLONDIKE_TEXT)?;
    let [digit_width, digit_height] = digit.view().measured_size()?;
    let has_legend = legend.view().visibility()? != GONE;
    let [legend_width, legend_height] = if has_legend {
        legend.view().measured_size()?
    } else {
        [0; 2]
    };
    let top = height / 2 - (digit_height + legend_height) / 2;
    let left = width / 2 - digit_width / 2;
    digit
        .view()
        .layout([left, top, left + digit_width, top + digit_height])?;
    if has_legend {
        let top = (top as f32 + digit_height as f32 - legend_height as f32 * 0.35) as i32;
        let left = width / 2 - legend_width / 2;
        legend
            .view()
            .layout([left, top, left + legend_width, top + legend_height])?;
    }
    Ok(())
}

/// The pad consumes the ConstraintLayout and Guideline tags only in PIN's
/// actual subtree. Other layouts keep their own declaring classes.
pub(super) fn construct(
    class: &'static str,
    name: &[u16],
    context: &ConstructorContext,
    attrs: &XmlParserSdkView,
) -> Result<ViewResult> {
    match class {
        CONSTRAINT_LAYOUT => {
            let declaration = CONSTRAINT_CLASS.declare::<PinCallbacks>(PinContainer::default(), class);
            View::new_group_subclass(context, Some(attrs), 0, name, declaration)
        }
        GUIDELINE => {
            let declaration = GUIDELINE_CLASS.declare_inherited((), class);
            let view = View::new_subclass(context, Some(attrs), name, declaration)?;
            view.view().set_visibility(GONE)?;
            Ok(view)
        }
        FLOW => construct_flow(context, attrs, name),
        ENTRY_ROW => {
            let declaration = ROW_CLASS.declare_inherited((), class).with_overlapping_rendering(false);
            RelativeLayout::new_subclass(context, Some(attrs), 0, name, declaration)
        }
        DIGIT => construct_digit(context, attrs, name),
        BUTTON => {
            let declaration = BUTTON_CLASS.declare_inherited((), class).with_overlapping_rendering(false);
            let view = ImageView::new_styled_subclass(context, Some(attrs), name, declaration)?;
            view.view().set_focusable(true)?;
            if view.view().background()?.is_none() {
                let background = context.drawable(ids::PIN_KEY_BACKGROUND)?;
                view.view().set_background(background.as_ref())?;
            }
            Ok(view)
        }
        MESSAGE_VIEW => {
            let declaration = MESSAGE_CLASS.declare::<MessageCallbacks>((), class);
            let view = LinearLayout::new_subclass(context, Some(attrs), name, declaration)?;
            LayoutInflater::from_context(context)?.inflate_with_attach(
                ids::BOUNCER_MESSAGE_LAYOUT, Some(view.view()), true,
            )?;
            Ok(view)
        }
        _ => unreachable!("PIN class selected by declaration table"),
    }
}

static CONSTRAINT_CLASS: ViewClass<PinContainer> = ViewClass::new();
static FLOW_CLASS: ViewClass<PinFlow> = ViewClass::new();
static GUIDELINE_CLASS: ViewClass<()> = ViewClass::new();
static ROW_CLASS: ViewClass<()> = ViewClass::new();
pub(super) static DIGIT_CLASS: ViewClass<()> = ViewClass::new();
pub(super) static BUTTON_CLASS: ViewClass<()> = ViewClass::new();
static MESSAGE_CLASS: ViewClass<()> = ViewClass::new();


struct PinCallbacks;

impl ViewOverrides<PinContainer> for PinCallbacks {
    const CALLBACKS: ViewCallbacks<PinContainer> = ViewCallbacks {
        on_measure: Some(measure_pin_callback),
        on_layout: Some(|entry, _, _, _, _, _| layout_pin(entry.view(), entry.fields().0.get())),
        ..ViewCallbacks::INHERITED
    };
}

fn measure_pin_callback(entry: ViewCallback<'_, PinContainer>, width: i32, height: i32) -> Result {
    let width = width & SIZE_MASK;
    let height = height & SIZE_MASK;
    let geometry = measure_pin(entry.view(), width, height)?;
    entry.fields().0.set(geometry);
    entry.view().set_measured_dimension(width, height)
}

struct DigitCallbacks;

impl ViewOverrides<()> for DigitCallbacks {
    const CALLBACKS: ViewCallbacks<()> = ViewCallbacks {
        on_measure: Some(|entry, width, height| measure_digit(entry.view(), width, height)),
        on_layout: Some(|entry, _, left, top, right, bottom| layout_digit(entry.view(), right - left, bottom - top)),
        on_touch_event: Some(digit_touch),
        ..ViewCallbacks::INHERITED
    };
}

fn digit_touch(entry: ViewCallback<'_, ()>, event: BorrowedMotionEvent<'_>) -> Result<bool> {
    let view = entry.view();
    if event.action_masked()? == 0 {
        view.perform_haptic_feedback(1, 1)?;
    }
    view.super_on_touch_event(event)
}

struct MessageCallbacks;

impl ViewOverrides<()> for MessageCallbacks {
    const CALLBACKS: ViewCallbacks<()> = ViewCallbacks {
        on_finish_inflate: Some(disable_unused_messages),
        ..ViewCallbacks::INHERITED
    };
}

fn disable_unused_messages(entry: ViewCallback<'_, ()>) -> Result {
    let view = entry.view();
    required_child(view, ids::BOUNCER_PRIMARY_MESSAGE)?.view().set_visibility(GONE)?;
    required_child(view, ids::BOUNCER_SECONDARY_MESSAGE)?.view().set_visibility(GONE)
}
