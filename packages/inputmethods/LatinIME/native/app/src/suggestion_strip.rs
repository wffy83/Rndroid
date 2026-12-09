// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The SuggestionStripView hierarchy in the LatinIME input view.
use super::resource_ids as r;
use native_handler_runtime::CallbackFailure;
use native_image_view_client::ImageView;
use native_layout_inflater_client::LayoutInflater;
use native_relative_layout_client::RelativeLayout;
use native_system_resources_client::{XmlParserSdkView, XmlResourceParser};
use native_throwable_sdk::{class_cast_message, null_pointer_failure};
use native_view_client::{ConstructorContext, ViewClass, ViewResult};

pub(super) const NAME: &str = "com.android.inputmethod.latin.suggestions.SuggestionStripView";
const VISIBLE: i32 = 0;
const INVISIBLE: i32 = 4;

static CLASS: ViewClass<()> = ViewClass::new();

pub(super) fn construct(context: &ConstructorContext, attributes: &XmlParserSdkView,
    name: &[u16]) -> Result<ViewResult, CallbackFailure> {
    let declaration = CLASS.declare_inherited((), NAME);
    let strip = RelativeLayout::new_subclass(context, Some(attributes),
        r::SUGGESTION_STRIP_STYLE_ATTR as i32, name, declaration)?;

    let inflater = LayoutInflater::from_context(context)?;
    inflater.inflate(r::SUGGESTIONS_STRIP_LAYOUT, Some(strip.view()))?;
    let suggestions = strip.view().find_view_by_id(r::SUGGESTIONS_STRIP as i32)?
        .ok_or_else(null_pointer_failure)?;
    let voice = strip.view().find_view_by_id(r::SUGGESTIONS_STRIP_VOICE_KEY as i32)?
        .ok_or_else(null_pointer_failure)?;
    let notice = strip.view().find_view_by_id(r::IMPORTANT_NOTICE_STRIP as i32)?
        .ok_or_else(null_pointer_failure)?;
    suggestions.view().set_visibility(VISIBLE)?;
    notice.view().set_visibility(INVISIBLE)?;

    let theme = context.theme()?.ok_or_else(null_pointer_failure)?;
    let mut parser = XmlResourceParser::from_sdk_view(attributes.clone()).map_err(|_| class_cast_message(None))?;
    let mut keyboard = theme.obtain_styled_attributes_xml_classified(
        &mut parser, &r::KB, r::SUGGESTION_STRIP_STYLE_ATTR, r::SUGGESTION_STRIP_STYLE)?;
    let icon = keyboard.drawable(r::KB_ICON_SHORTCUT_KEY);
    let recycled = keyboard.recycle_classified();
    let icon = icon?;
    recycled?;
    ImageView::set_drawable(voice.view(), icon.as_ref())?;
    Ok(strip)
}

pub(super) fn set_visibility(strip: &ViewResult, visible: bool, fullscreen: bool,
    voice_enabled: bool) -> Result<(), CallbackFailure> {
    const GONE: i32 = 8;
    strip.view().set_visibility(if visible { VISIBLE } else if fullscreen { GONE } else { INVISIBLE })?;
    let voice = strip.view().find_view_by_id(r::SUGGESTIONS_STRIP_VOICE_KEY as i32)?
        .ok_or_else(null_pointer_failure)?;
    voice.view().set_visibility(if voice_enabled { VISIBLE } else { INVISIBLE })
}

pub(super) fn clear(strip: &ViewResult) -> Result<(), CallbackFailure> {
    let suggestions = strip.view().find_view_by_id(r::SUGGESTIONS_STRIP as i32)?
        .ok_or_else(null_pointer_failure)?;
    suggestions.view().remove_all_views()?;
    suggestions.view().set_visibility(VISIBLE)?;
    let notice = strip.view().find_view_by_id(r::IMPORTANT_NOTICE_STRIP as i32)?
        .ok_or_else(null_pointer_failure)?;
    notice.view().set_visibility(INVISIBLE)
}
