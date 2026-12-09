// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: packages/apps/Settings/src/com/android/settings/homepage/TopLevelSettings.java
// Copyright (C) 2018 The Android Open Source Project

//! TopLevelSettings & DashboardFragment preference inflation and binding from R.xml.top_level_settings.
use crate::{
    homepage_activity::SettingsHomepageActivity,
    homepage_resources as r,
    top_level_controllers::{self, ControllerContext, SummaryController, AVAILABLE},
};
use native_activity_client::Activity;
use native_drawable_client::Drawable;
use native_handler_runtime::CallbackFailure;
use native_image_view_client::ImageView;
use native_layout_inflater_client::LayoutInflater;
use native_linear_layout_client::LinearLayout;
use native_settings_app_sdk::NativeAppContextSettingsClient;
use native_system_resources_client::{Resources, Theme};
use native_text_view_client::TextView;
use native_utf16::{ascii_utf16, encode_utf16_in};
use native_view_client::{
    ClickAction, ClickListener, ConstructorContext, ScopedViewResult, View, ViewWeak,
};
use std::{cell::Cell, rc::{Rc, Weak}};

const TAG: [u16; 16] = ascii_utf16(b"TopLevelSettings");
const ANDROID_NS: &str = "http://schemas.android.com/apk/res/android";

/// One parsed top-level preference item from `R.xml.top_level_settings`.
struct TopLevelPreference {
    pub key: String,
    pub title: String,
    pub summary: Option<String>,
    pub icon_res: u32,
    pub order: i32,
    pub fragment: Option<String>,
    pub controller: Option<String>,
    pub summary_controller: Option<SummaryController>,
    pub xml_index: usize,
}

/// Real TopLevelSettings host mounted inside `R.id.main_content`.
pub struct TopLevelSettings {
    summaries: Vec<SummaryBinding>,
    first_update_pending: Cell<bool>,
}

struct SummaryBinding {
    controller: SummaryController,
    view: Option<ViewWeak>,
}

struct HomepageIcons<'a> {
    context: &'a ConstructorContext,
    resources_and_theme: Option<(Resources, Option<Theme>)>,
}

impl HomepageIcons<'_> {
    fn drawable(&mut self, id: u32) -> Result<Option<Drawable>, CallbackFailure> {
        // All rows in one mount use the same themed constructor Context.
        // Acquire it on the first icon and inflate an independent Drawable for each row.
        let (resources, theme) = match &mut self.resources_and_theme {
            Some(value) => value,
            slot @ None => {
                let resources = self.context.resources()?;
                let theme = self.context.theme()?;
                slot.insert((resources.ok_or_else(native_throwable_sdk::null_pointer_failure)?, theme))
            }
        };
        resources.drawable_for_density(id, 0, theme.as_ref())
    }
}

impl TopLevelSettings {
    /// Parses `R.xml.top_level_settings`, filters via real availability controllers,
    /// inflates `R.layout.homepage_preference` rows into `main_content`, and binds icons/titles/summaries.
    pub fn mount(
        owner: &SettingsHomepageActivity,
        constructor_context: &ConstructorContext,
        inflater: &LayoutInflater,
        main_content: &View,
        settings_client: Option<&NativeAppContextSettingsClient>,
        restoring: bool,
    ) -> Result<Self, CallbackFailure> {
        let activity = &owner.base;
        let resources = activity
            .resources()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;

        let is_demo_user = activity
            .user_manager()
            .ok()
            .flatten()
            .and_then(|um| um.is_demo_user().ok())
            .unwrap_or(false);

        let is_safety_center_enabled = settings_client
            .and_then(|s| s.secure_int("safety_center_is_enabled", 0).ok())
            .map_or(false, |v| v != 0);

        let ctrl_ctx = ControllerContext {
            activity,
            resources: &resources,
            settings: settings_client,
        };

        let mut preferences =
            parse_top_level_xml(&ctrl_ctx, is_demo_user, is_safety_center_enabled, restoring)?;
        // Each XML index is unique, including across preferences with equal order.
        preferences.sort_unstable_by_key(|p| (p.order, p.xml_index));

        // Resolve Utils.getHomepageIconColor(context) -> ?android:attr/textColorPrimary.
        let icon_tint = resolve_homepage_icon_color(constructor_context).unwrap_or(0xFF1F_1F1F);

        // Create a vertical LinearLayout container inside R.id.main_content.
        let list_container = LinearLayout::new(constructor_context)?;
        LinearLayout::set_orientation(list_container.view(), 1)?; // VERTICAL
        let list_lp = LinearLayout::layout_params(-1, -2)?; // MATCH_PARENT, WRAP_CONTENT
        main_content.add_view(Some(list_container.view()), -1, &list_lp)?;

        let visible_preferences = preferences.len();
        let mut summaries = Vec::new();
        let mut icons = HomepageIcons { context: constructor_context, resources_and_theme: None };
        for pref in preferences {
            let row = { inflater.inflate_with_attach(
                r::LAYOUT_HOMEPAGE_PREFERENCE,
                Some(list_container.view()),
                false,
            ) }?;
            let summary = bind_preference_row(
                &mut icons,
                row.view(),
                pref,
                icon_tint,
                owner,
            )?;
            list_container.view().add_view_default(Some(row.view()))?;
            if let Some(summary) = summary {
                summaries.push(summary);
            }
        }

        let msg: Vec<u16> = format!(
            "Mounted TopLevelSettings with {} visible preferences from R.xml.top_level_settings",
            visible_preferences
        )
        .encode_utf16()
        .collect();
        let _ = native_log_output::println(4, Some(&TAG), Some(&msg));

        Ok(Self { summaries, first_update_pending: Cell::new(!restoring) })
    }

    /// Refreshes live dynamic summaries on `onResume` (e.g., Battery %, Storage free, Location).
    pub fn resume(
        &self,
        activity: &Activity,
        settings_client: Option<&NativeAppContextSettingsClient>,
    ) -> Result<(), CallbackFailure> {
        let initial_update = self.first_update_pending.replace(false);
        let result = self.update_summaries(activity, settings_client);
        if initial_update {
            // A fresh Activity does its first controller reads here. Retain the
            // original initial failure path and the existing later retry behavior.
            result
        } else {
            Ok(())
        }
    }

    fn update_summaries(
        &self,
        activity: &Activity,
        settings_client: Option<&NativeAppContextSettingsClient>,
    ) -> Result<(), CallbackFailure> {
        let Some(resources) = activity.resources()? else {
            return Ok(());
        };
        let ctrl_ctx = ControllerContext {
            activity,
            resources: &resources,
            settings: settings_client,
        };
        let mut text_buffer = [0; 64];
        for binding in &self.summaries {
            let Some(summary) = binding.controller.summary(&ctrl_ctx)? else {
                continue;
            };
            if let Some(weak) = &binding.view {
                if let Ok(view_res) = weak.rooted() {
                    let units = encode_utf16_in(&summary, &mut text_buffer);
                    TextView::set_text(view_res.view(), Some(&units))?;
                    view_res.view().set_visibility(0)?;
                }
            }
        }
        Ok(())
    }
}

fn preference_attribute_text(
    mut attribute: native_system_resources_client::XmlResourceAttribute,
) -> Option<String> {
    // XmlBlock returns rawValue before trying typed-value coercion.
    attribute.raw_value.take().or_else(|| attribute.value_classified().ok().flatten())
}

fn parse_top_level_xml(
    ctrl_ctx: &ControllerContext<'_>,
    is_demo_user: bool,
    is_safety_center_enabled: bool,
    restoring: bool,
) -> Result<Vec<TopLevelPreference>, CallbackFailure> {
    let resources = ctrl_ctx.resources;
    let mut parser = resources
        .xml(r::XML_TOP_LEVEL_SETTINGS)
        .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;

    let mut result = Vec::new();
    let mut xml_index = 0usize;
    let mut summary_placeholder = None;

    loop {
        let event = parser
            .next_event_classified()
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
        if event.event_type == 1 {
            break; // END_DOCUMENT
        }
        if event.event_type != 2 {
            continue; // only START_TAG
        }
        let Some(tag_name) = event.name.as_deref() else {
            continue;
        };
        if !tag_name.ends_with("HomepagePreference") {
            continue;
        }

        let attrs = parser
            .attributes_classified()
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;

        let mut key = String::new();
        let mut title = String::new();
        let mut summary: Option<String> = None;
        let mut icon_res = 0u32;
        let mut order = i32::MAX;
        let mut fragment: Option<String> = None;
        let mut controller: Option<String> = None;
        let mut visible = true;

        for attr in attrs {
            let is_android = attr.namespace.as_deref() == Some(ANDROID_NS);
            match (is_android, attr.name.as_str()) {
                (true, "key") => {
                    if let Some(v) = preference_attribute_text(attr) {
                        key = v;
                    }
                }
                (true, "title") => {
                    if attr.data_type == 1 && attr.data != 0 {
                        title = resources.string(attr.data).unwrap_or_default();
                    } else if let Some(v) = preference_attribute_text(attr) {
                        title = v;
                    }
                }
                (true, "summary") => {
                    if attr.data_type == 1 && attr.data != 0 {
                        summary = resources.string(attr.data).ok();
                    } else if let Some(v) = preference_attribute_text(attr) {
                        summary = Some(v);
                    }
                }
                (true, "icon") => {
                    if attr.data_type == 1 && attr.data != 0 {
                        icon_res = attr.data;
                    }
                }
                (true, "order") => {
                    if attr.data_type == 16 || attr.data_type == 17 {
                        order = attr.data as i32;
                    } else if let Some(v) = preference_attribute_text(attr) {
                        if let Ok(parsed) = v.parse::<i32>() {
                            order = parsed;
                        }
                    }
                }
                (true, "fragment") => {
                    if let Some(v) = preference_attribute_text(attr) {
                        fragment = Some(v);
                    }
                }
                (false, "controller") => {
                    if let Some(v) = preference_attribute_text(attr) {
                        controller = Some(v);
                    }
                }
                (false, "isPreferenceVisible") => {
                    if attr.data_type == 1 && attr.data != 0 {
                        visible = resources.boolean(attr.data).unwrap_or(true);
                    } else if attr.data_type == 18 {
                        visible = attr.data != 0;
                    }
                }
                _ => {}
            }
        }

        if !visible {
            continue;
        }
        if let Some(ctrl_name) = controller.as_deref() {
            if top_level_controllers::availability_status(
                ctrl_name, resources, is_demo_user, is_safety_center_enabled,
            ) != AVAILABLE {
                continue;
            }
        }
        let summary_controller = controller.as_deref().and_then(SummaryController::from_name);
        // DashboardFragment binds summaries on resume. The saved-state path
        // also updates the preferences during creation before restoring dialogs.
        if restoring {
            if let Some(controller) = summary_controller {
                if let Some(live) = controller.summary(ctrl_ctx)? {
                    summary = Some(live);
                }
            }
        }

        // Never leave the literal summary_placeholder ("…") visible if no live summary resolved.
        if let Some(text) = summary.as_deref() {
            let placeholder = summary_placeholder
                .get_or_insert_with(|| resources.string(r::STR_SUMMARY_PLACEHOLDER).ok());
            if placeholder.as_deref() == Some(text) {
                summary = None;
            }
        }

        result.push(TopLevelPreference {
            key,
            title,
            summary,
            icon_res,
            order,
            fragment,
            controller,
            summary_controller,
            xml_index,
        });
        xml_index += 1;
    }

    parser.close();
    Ok(result)
}

fn resolve_homepage_icon_color(context: &ConstructorContext) -> Option<u32> {
    let theme = context.theme().ok().flatten()?;
    let mut ta = theme
        .obtain_styled_attributes_null_classified(&[r::ANDROID_ATTR_TEXT_COLOR_PRIMARY], 0, 0)
        .ok()?;
    let color = ta.get_color(0, 0xFF1F_1F1Fu32 as i32).ok()? as u32;
    let _ = ta.recycle_classified();
    Some(color)
}

struct PreferenceClickPayload {
    key: String,
    fragment: Option<String>,
    controller: Option<String>,
    activity: Weak<SettingsHomepageActivity>,
}

impl ClickAction for PreferenceClickPayload {
    fn click(&self, _view: &ScopedViewResult<'_>) -> Result<(), CallbackFailure> {
        let Some(owner) = self.activity.upgrade() else { return Ok(()); };
        let activity = &owner.base;
        if let Some(controller) = self.controller.as_deref() {
            if let Some(resources) = activity.resources()? {
                let ctrl_ctx = ControllerContext {
                    activity,
                    resources: &resources,
                    settings: None,
                };
                if top_level_controllers::handle_click(controller, &ctrl_ctx)? {
                    return Ok(());
                }
            }
        }
        // onPreferenceTreeClick → onPreferenceStartFragment: SubSettingLauncher with
        // setTitleRes(-1) and setIsSecondLayerPage(true) for a ported destination page.
        if let Some(fragment) = self.fragment.as_deref() {
            if crate::preference_screen::page_definition(fragment).is_some() {
                return { crate::sub_setting_launcher::launch(activity, fragment,
                    35 /* DASHBOARD_SUMMARY */, true) };
            }
        }
        let target = self.fragment.as_deref().unwrap_or(self.key.as_str());
        let msg: Vec<u16> = format!(
            "TopLevelSettings clicked key={} destination={} (destination page not ported)",
            self.key, target
        )
        .encode_utf16()
        .collect();
        let _ = native_log_output::println(4, Some(&TAG), Some(&msg));
        Ok(())
    }
}

fn bind_preference_row(
    icons: &mut HomepageIcons<'_>,
    row: &View,
    pref: TopLevelPreference,
    icon_tint: u32,
    owner: &SettingsHomepageActivity,
) -> Result<Option<SummaryBinding>, CallbackFailure> {
    row.with_found_view_by_id(r::ANDROID_ID_ICON, |icon_view| {
        let Some(icon_view) = icon_view else { return Ok(()); };
        if pref.icon_res != 0 {
            if let Some(drawable) = icons.drawable(pref.icon_res)? {
                let mutated = drawable.mutate()?;
                unsafe { mutated.set_tint(icon_tint) }?;
                ImageView::set_drawable(icon_view.view(), Some(&mutated))?;
                icon_view.view().set_visibility(0)?;
            }
        } else {
            icon_view.view().set_visibility(8)?;
        }
        Ok(())
    })?;

    let mut text_buffer = [0; 64];
    row.with_found_view_by_id(r::ANDROID_ID_TITLE, |title_view| {
        if let Some(title_view) = title_view {
            let units = encode_utf16_in(&pref.title, &mut text_buffer);
            TextView::set_text(title_view.view(), Some(&units))?;
        }
        Ok(())
    })?;

    let summary_view = row.with_found_view_by_id(r::ANDROID_ID_SUMMARY, |summary_view| {
        let Some(summary_view) = summary_view else { return Ok(None); };
        let binding = pref.summary_controller.map(|_| summary_view.weak_binding()).transpose()?;
        if let Some(summary) = pref.summary.as_deref().filter(|summary| !summary.is_empty()) {
            let units = encode_utf16_in(summary, &mut text_buffer);
            TextView::set_text(summary_view.view(), Some(&units))?;
            summary_view.view().set_visibility(0)?;
        } else {
            summary_view.view().set_visibility(8)?;
        }
        Ok(binding)
    })?;

    let summary = pref.summary_controller.map(|controller|
        SummaryBinding { controller, view: summary_view });

    // Install click listener
    row.set_clickable(true)?;
    row.set_focusable(true)?;
    let payload = Rc::new(PreferenceClickPayload {
        key: pref.key,
        fragment: pref.fragment,
        controller: pref.controller,
        activity: owner.weak(),
    });
    let source = owner.base.inward_source().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let listener = ClickListener::new(payload).with_activity(source.field_source());
    row.set_click_listener(Some(&listener))?;

    Ok(summary)
}
