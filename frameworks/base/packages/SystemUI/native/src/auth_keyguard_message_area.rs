// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/packages/SystemUI/src/com/android/keyguard/AuthKeyguardMessageArea.kt
// Copyright (C) 2022 The Android Open Source Project

//! Original AuthKeyguardMessageArea for non-credential Keyguard messages.
use crate::status_bar_content_insets_provider::ids;
use native_color_state_list_client::ColorStateList;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::{XmlParserSdkView, XmlResourceParser};
use native_text_view_client::TextView;
use native_throwable_sdk::{class_cast_message, null_pointer_failure};
use native_view_client::{ConstructorContext, OwnedView, View, ViewCallback, ViewCallbacks, ViewClass, ViewOverrides, ViewResult, ViewWeak};
use std::cell::{Cell, RefCell};

pub(crate) const NAME: &str = "com.android.keyguard.AuthKeyguardMessageArea";
const VISIBLE: i32 = 0;
const INVISIBLE: i32 = 4;
const GONE: i32 = 8;
const LAYER_TYPE_HARDWARE: i32 = 2;
const TEXT_SIZE: u32 = 0x01010095;
type Result<T> = std::result::Result<T, CallbackFailure>;

static CLASS: ViewClass<AuthKeyguardMessageArea> = ViewClass::new();

pub(crate) struct AuthKeyguardMessageArea {
    // Only the current original notification field is retained. Its parent
    // allocation belongs to ViewRoot and must not be kept alive by a child.
    container: RefCell<Option<ViewWeak>>,
    top_margin: Cell<i32>,
    message: RefCell<Option<Vec<u16>>>,
    visible: Cell<bool>,
    disabled: Cell<bool>,
    style: u32,
}

impl AuthKeyguardMessageArea {
    fn update(&self, view: &View) -> Result<()> {
        if self.disabled.get() {
            return view.set_visibility(GONE);
        }
        // TextView may deliver a text-change or visibility callback. The loan of
        // the original message field ends before entering either callback.
        let message = self.message.borrow().clone();
        let visible = self.visible.get() && message.as_ref().is_some_and(|message| !message.is_empty());
        view.set_visibility(if visible { VISIBLE } else { INVISIBLE })?;
        TextView::set_text(view, message.as_deref())?;
        TextView::set_text_colors(view, Some(&ColorStateList::value_of(0xffffffff)))
    }

    fn on_configuration_changed(&self, view: &View) -> Result<()> {
        let Some(binding) = self.container.borrow().clone() else { return Ok(()); };
        let container = binding.rooted()?;
        let resources = view.resources()?.ok_or_else(null_pointer_failure)?;
        let display = view.context()?.display()?.ok_or_else(null_pointer_failure)?;
        let cutout = display.cutout()?;
        let margin = native_system_bar_utils_sdk::status_bar_height(&resources, cutout.as_ref())?;
        if self.top_margin.replace(margin) == margin { return Ok(()); }
        let params = container.view().layout_params()?.ok_or_else(null_pointer_failure)?;
        let mut margins = params.margins()?;
        margins[1] = margin;
        params.set_margin_fields(margins)?;
        container.view().set_layout_params(Some(&params))
    }
}

pub(crate) fn admit(view: ViewResult) -> Result<OwnedView<AuthKeyguardMessageArea>> {
    CLASS.own(view)?.ok_or_else(|| class_cast_message(None))
}

pub(crate) fn construct(context: &ConstructorContext, attrs: &XmlParserSdkView)
    -> Result<ViewResult> {
    let parser = XmlResourceParser::from_sdk_view(attrs.clone()).map_err(|_| class_cast_message(None))?;
    let style = parser.attribute_resource_value_original(None, "style", 0)? as u32;
    let fields = AuthKeyguardMessageArea {
        container: RefCell::new(None), top_margin: Cell::new(0), message: RefCell::new(None),
        visible: Cell::new(false), disabled: Cell::new(false), style,
    };
    let view = admit(TextView::new_styled_subclass(context, Some(attrs), 0x01010084,
        &NAME.encode_utf16().collect::<Vec<_>>(), CLASS.declare::<Callbacks>(fields, NAME))?)?;
    view.view().set_layer_type(LAYER_TYPE_HARDWARE, None)?;
    view.fields().update(view.view())?;
    Ok(view.into_result())
}

pub(crate) fn set_message(view: &OwnedView<AuthKeyguardMessageArea>, message: Option<&[u16]>) -> Result<()> {
    let fields = view.fields();
    let message = message.filter(|text| !text.is_empty()).map(<[u16]>::to_vec);
    drop(fields.message.replace(message));
    fields.update(view.view())
}

pub(crate) fn set_visible(view: &OwnedView<AuthKeyguardMessageArea>, visible: bool) -> Result<()> {
    let fields = view.fields();
    if fields.visible.replace(visible) != visible {
        fields.update(view.view())?;
    }
    Ok(())
}

pub(crate) fn disable(view: &OwnedView<AuthKeyguardMessageArea>) -> Result<()> {
    view.fields().disabled.set(true);
    view.fields().update(view.view())
}

pub(crate) fn on_theme_changed(view: &OwnedView<AuthKeyguardMessageArea>) -> Result<()> {
    view.fields().update(view.view())
}

pub(crate) fn on_density_or_font_scale_changed(view: &OwnedView<AuthKeyguardMessageArea>) -> Result<()> {
    let theme = view.view().context()?.theme()?.ok_or_else(null_pointer_failure)?;
    let mut array = theme.obtain_styled_attributes_null_classified(&[TEXT_SIZE], 0, view.fields().style)?;
    let size = array.get_dimension_pixel_size(0, 0)?;
    TextView::set_text_size(view.view(), 0, size as f32)?;
    array.recycle_classified()
}

pub(crate) fn on_configuration_changed(view: &OwnedView<AuthKeyguardMessageArea>) -> Result<()> {
    view.fields().on_configuration_changed(view.view())
}

struct Callbacks;

impl ViewOverrides<AuthKeyguardMessageArea> for Callbacks {
    const CALLBACKS: ViewCallbacks<AuthKeyguardMessageArea> = ViewCallbacks {
        on_attached_to_window: Some(attached),
        on_detached_from_window: Some(detached),
        ..ViewCallbacks::INHERITED
    };
}

fn attached(entry: ViewCallback<'_, AuthKeyguardMessageArea>) -> Result<()> {
    let view = entry.view();
    TextView::on_attached_to_window(view)?;
    let container = view.root_view()?.view().find_view_by_id(ids::KEYGUARD_MESSAGE_AREA_CONTAINER as i32)?;
    let binding = container.map(|result| result.weak_binding()).transpose()?;
    let retired = entry.fields().container.replace(binding);
    drop(retired);
    Ok(())
}

fn detached(entry: ViewCallback<'_, AuthKeyguardMessageArea>) -> Result<()> {
    entry.view().on_detached_from_window_super()?;
    let retired = entry.fields().container.take();
    drop(retired);
    Ok(())
}
