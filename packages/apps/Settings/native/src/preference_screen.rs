// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SubSettings' DashboardFragment page: the original PreferenceScreen XML inflated into the
//! theme's Preference row layouts (SettingsLib settingslib_preference, androidx
//! preference_category_material, preference_widget_switch), with each entry's original
//! controller availability and state updates.
//!
//! Local deviation (BACKLOG): rows are laid out in a NestedScrollView/LinearLayout rather than
//! PreferenceFragmentCompat's RecyclerView adapter, as on the homepage. Preference types other
//! than Preference/PreferenceCategory/SwitchPreference are not rendered; a destination fragment
//! that is not a ported page does not open.
use crate::homepage_resources as r;
use crate::homepage_views::{AppBarScrollCoordinator, NestedScrollView};
use crate::sub_controllers::{self, ControllerContext};
use crate::sub_settings::SubSettings;
use native_activity_client::Activity;
use native_button_client::{CheckedChangeAction, CompoundButton};
use native_drawable_client::Drawable;
use native_handler_runtime::CallbackFailure;
use native_image_view_client::ImageView;
use native_layout_inflater_client::LayoutInflater;
use native_linear_layout_client::LinearLayout;
use native_progress_bar_client::ProgressBar;
use native_settings_app_sdk::NativeAppContextSettingsClient;
use native_system_resources_client::Resources;
use native_text_view_client::TextView;
use native_utf16::{ascii_utf16, encode_utf16_in};
use native_view_client::{
    ClickAction, ClickListener, ConstructorContext, ScopedViewResult, View, ViewWeak,
};
use std::{
    rc::{Rc, Weak},
    sync::{Arc, Mutex},
};

const TAG: [u16; 11] = ascii_utf16(b"SubSettings");
const ANDROID_NS: &str = "http://schemas.android.com/apk/res/android";
const VISIBLE: i32 = 0;
const GONE: i32 = 8;

/// One ported Settings page: the fragment class SubSettingLauncher names, its preference
/// XML and its Instrumentable metrics category.
pub struct PageDefinition {
    /// The original fragment class name.
    pub fragment: &'static str,
    /// R.xml preference screen of that fragment.
    pub xml: u32,
    /// The fragment's getMetricsCategory().
    pub metrics_category: i32,
}

/// The ported DashboardFragment / RadioButtonPickerFragment pages.
pub fn page_definition(fragment: &str) -> Option<PageDefinition> {
    match fragment {
        "com.android.settings.system.SystemDashboardFragment" => Some(PageDefinition {
            fragment: "com.android.settings.system.SystemDashboardFragment",
            xml: r::XML_SYSTEM_DASHBOARD_FRAGMENT,
            metrics_category: 744, /* SETTINGS_SYSTEM_CATEGORY */
        }),
        "com.android.settings.datetime.DateTimeSettings" => Some(PageDefinition {
            fragment: "com.android.settings.datetime.DateTimeSettings",
            xml: r::XML_DATE_TIME_PREFS,
            metrics_category: 38, /* DATE_TIME */
        }),
        "com.android.settings.DisplaySettings" => Some(PageDefinition {
            fragment: "com.android.settings.DisplaySettings",
            xml: r::XML_DISPLAY_SETTINGS,
            metrics_category: 46, /* SETTINGS_DISPLAY_CATEGORY */
        }),
        "com.android.settings.display.ScreenTimeoutSettings" => Some(PageDefinition {
            fragment: "com.android.settings.display.ScreenTimeoutSettings",
            xml: r::XML_SCREEN_TIMEOUT_SETTINGS,
            metrics_category: 1852, /* SCREEN_TIMEOUT */
        }),
        "com.android.settings.deviceinfo.aboutphone.MyDeviceInfoFragment" => Some(PageDefinition {
            fragment: "com.android.settings.deviceinfo.aboutphone.MyDeviceInfoFragment",
            xml: r::XML_MY_DEVICE_INFO,
            metrics_category: 40, /* DEVICEINFO */
        }),
        "com.android.settings.deviceinfo.firmwareversion.FirmwareVersionSettings" => Some(PageDefinition {
            fragment: "com.android.settings.deviceinfo.firmwareversion.FirmwareVersionSettings",
            xml: r::XML_FIRMWARE_VERSION,
            metrics_category: 1247, /* DIALOG_FIRMWARE_VERSION */
        }),
        "com.android.settings.fuelgauge.batteryusage.PowerUsageSummary" => Some(PageDefinition {
            fragment: "com.android.settings.fuelgauge.batteryusage.PowerUsageSummary",
            xml: r::XML_POWER_USAGE_SUMMARY,
            metrics_category: 1263, /* FUELGAUGE_POWER_USAGE_SUMMARY_V2 */
        }),
        "com.android.settings.fuelgauge.batterysaver.BatterySaverSettings" => Some(PageDefinition {
            fragment: "com.android.settings.fuelgauge.batterysaver.BatterySaverSettings",
            xml: r::XML_BATTERY_SAVER_SETTINGS,
            metrics_category: 1881, /* OPEN_BATTERY_SAVER */
        }),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Category,
    Preference,
    Switch,
    Radio,
    /// SettingsLib FooterPreference.
    Footer,
    /// SettingsLib MainSwitchPreference.
    MainSwitch,
    /// SettingsLib UsageProgressBarPreference.
    UsageProgress,
}

struct Item {
    kind: Kind,
    key: String,
    title: Option<String>,
    summary: Option<String>,
    icon_res: u32,
    order: i32,
    insertion: usize,
    selectable: bool,
    fragment: Option<String>,
    controller: Option<String>,
    children: Vec<Item>,
}

/// The parsed screen and its title for updateActivityTitleWithScreenTitle.
pub struct PageModel {
    title: Option<String>,
    items: Vec<Item>,
}

impl PageModel {
    /// PreferenceScreen android:title.
    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }
}

fn resolve_text(
    resources: &Resources,
    attr: &native_system_resources_client::XmlResourceAttribute,
) -> Option<String> {
    if attr.data_type == 1 && attr.data != 0 {
        resources.string(attr.data).ok()
    } else {
        attr.value_classified().ok().flatten()
    }
}

fn kind_for_tag(tag: &str) -> Option<Kind> {
    let simple = tag.rsplit('.').next().unwrap_or(tag);
    match simple {
        "PreferenceCategory" => Some(Kind::Category),
        "SwitchPreference"
        | "SwitchPreferenceCompat"
        | "RestrictedSwitchPreference"
        | "PrimarySwitchPreference" => Some(Kind::Switch),
        "Preference"
        | "RestrictedPreference"
        | "DarkModePreference"
        | "ValidatedEditTextPreference"
        | "PhoneNumberSummaryPreference" => Some(Kind::Preference),
        "FooterPreference" => Some(Kind::Footer),
        "MainSwitchPreference" => Some(Kind::MainSwitch),
        "UsageProgressBarPreference" => Some(Kind::UsageProgress),
        _ => None,
    }
}

/// PreferenceInflater over the original XML, with PreferenceGroup's orderingAsAdded ordering
/// and each controller's availability (DashboardFragment.updatePreferenceStates).
pub fn parse(
    resources: &Resources,
    xml: u32,
    ctx: &ControllerContext<'_>,
) -> Result<PageModel, CallbackFailure> {
    let mut parser = resources
        .xml(xml)
        .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
    let mut title = None;
    // Stack of open groups; index 0 is the PreferenceScreen.
    let mut stack: Vec<Vec<Item>> = vec![Vec::new()];
    let mut open: Vec<Option<Item>> = Vec::new();
    let mut depth_skip: Option<usize> = None;
    let mut depth = 0usize;
    let mut insertion = 0usize;
    loop {
        let event = parser
            .next_event_classified()
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
        match event.event_type {
            1 => break, // END_DOCUMENT
            2 => {
                depth += 1;
                if depth_skip.is_some() {
                    continue;
                }
                let tag = event.name.clone().unwrap_or_default();
                let attrs = parser
                    .attributes_classified()
                    .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
                if depth == 1 {
                    for attr in &attrs {
                        if attr.namespace.as_deref() == Some(ANDROID_NS) && attr.name == "title" {
                            title = resolve_text(resources, attr);
                        }
                    }
                    continue;
                }
                let Some(kind) = kind_for_tag(&tag) else {
                    // <intent>, <extra> and preference types this renderer does not port.
                    if tag != "intent" && tag != "extra" {
                        let _ = native_log_output::println(
                            4,
                            Some(&TAG),
                            Some(
                                &format!("Preference type {tag} is not ported")
                                    .encode_utf16()
                                    .collect::<Vec<_>>(),
                            ),
                        );
                    }
                    depth_skip = Some(depth);
                    continue;
                };
                let mut item = Item {
                    kind,
                    key: String::new(),
                    title: None,
                    summary: None,
                    icon_res: 0,
                    order: i32::MAX,
                    insertion,
                    selectable: true,
                    fragment: None,
                    controller: None,
                    children: Vec::new(),
                };
                insertion += 1;
                let mut visible = true;
                for attr in &attrs {
                    let android = attr.namespace.as_deref() == Some(ANDROID_NS);
                    match (android, attr.name.as_str()) {
                        (true, "key") => {
                            item.key = attr.value_classified().ok().flatten().unwrap_or_default()
                        }
                        (true, "title") => item.title = resolve_text(resources, attr),
                        (true, "summary") => item.summary = resolve_text(resources, attr),
                        (true, "icon") if attr.data_type == 1 => item.icon_res = attr.data,
                        (true, "order") if attr.data_type == 16 || attr.data_type == 17 => {
                            item.order = attr.data as i32
                        }
                        (true, "selectable") => item.selectable = attr.data != 0,
                        (true, "fragment") => item.fragment = attr.value_classified().ok().flatten(),
                        (false, "controller") => {
                            item.controller = attr.value_classified().ok().flatten()
                        }
                        (false, "isPreferenceVisible") => {
                            visible = if attr.data_type == 1 && attr.data != 0 {
                                resources.boolean(attr.data).unwrap_or(true)
                            } else {
                                attr.data != 0
                            };
                        }
                        _ => {}
                    }
                }
                if let Some(controller) = item.controller.as_deref() {
                    visible = visible && sub_controllers::is_available(controller, ctx)?;
                    if let Some(summary) = sub_controllers::summary(controller, ctx)? {
                        item.summary = Some(summary);
                    }
                }
                visible = visible && sub_controllers::is_key_available(&item.key, ctx)?;
                if item.kind == Kind::Footer {
                    // FooterPreference.init: setOrder(ORDER_FOOTER), setSelectable(false).
                    item.order = i32::MAX - 1;
                    item.selectable = false;
                }
                if let Some(selectable) = crate::firmware_version::selectable(&item.key) {
                    item.selectable = selectable;
                }
                if let Some(summary) = &item.summary {
                    if resources.string(r::STR_SUMMARY_PLACEHOLDER).ok().as_ref() == Some(summary) {
                        item.summary = None;
                    }
                }
                if !visible {
                    depth_skip = Some(depth);
                    continue;
                }
                if kind == Kind::Category {
                    stack.push(Vec::new());
                    open.push(Some(item));
                } else {
                    stack.last_mut().expect("screen group").push(item);
                    open.push(None);
                }
            }
            3 => {
                // END_TAG
                if let Some(skip) = depth_skip {
                    if depth == skip {
                        depth_skip = None;
                    }
                    depth -= 1;
                    continue;
                }
                if depth >= 2 {
                    if let Some(Some(mut category)) = open.pop() {
                        let mut children = stack.pop().expect("category group");
                        sort_group(&mut children);
                        if !children.is_empty() {
                            category.children = children;
                            stack.last_mut().expect("screen group").push(category);
                        }
                    }
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    parser.close();
    let mut items = stack.pop().unwrap_or_default();
    if xml == r::XML_SCREEN_TIMEOUT_SETTINGS {
        let entries = resources
            .string_array_classified(r::ARRAY_SCREEN_TIMEOUT_ENTRIES)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
        let values = resources
            .string_array_classified(r::ARRAY_SCREEN_TIMEOUT_VALUES)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
        for (idx, (entry, value)) in entries.into_iter().zip(values.into_iter()).enumerate() {
            if let (Some(label), Some(ms)) = (entry, value) {
                items.push(Item {
                    kind: Kind::Radio,
                    key: format!("timeout:{ms}"),
                    title: Some(label),
                    summary: None,
                    icon_res: 0,
                    order: idx as i32,
                    insertion: idx,
                    selectable: true,
                    fragment: None,
                    controller: None,
                    children: Vec::new(),
                });
            }
        }
    }
    sort_group(&mut items);
    Ok(PageModel { title, items })
}

/// Preference.compareTo: order (orderingAsAdded assigns insertion order to unordered
/// entries), then title.
fn sort_group(items: &mut [Item]) {
    items.sort_by(|a, b| {
        let order = |item: &Item| {
            if item.order == i32::MAX {
                item.insertion as i64
            } else {
                item.order as i64
            }
        };
        order(a).cmp(&order(b)).then_with(|| a.title.cmp(&b.title))
    });
}

struct BoundRow {
    kind: Kind,
    key: String,
    controller: Option<String>,
    default_summary: Option<String>,
    selectable: bool,
    row_view: ViewWeak,
    title_view: Option<ViewWeak>,
    summary_view: Option<ViewWeak>,
    switch_view: Option<ViewWeak>,
    progress_view: Option<ViewWeak>,
    main_switch_background: Option<Rc<MainSwitchBackground>>,
}

/// The original MainSwitchBar owns these three drawables through the row's lifetime.
struct MainSwitchBackground {
    frame: ViewWeak,
    on: Option<Drawable>,
    off: Option<Drawable>,
    disabled: Option<Drawable>,
}

impl MainSwitchBackground {
    fn update(&self, checked: bool, enabled: bool) -> Result<(), CallbackFailure> {
        let background = if !enabled {
            &self.disabled
        } else if checked {
            &self.on
        } else {
            &self.off
        };
        self.frame.with_rooted(|frame| frame.view().set_background(background.as_ref()))?;
        Ok(())
    }
}

impl CheckedChangeAction for MainSwitchBackground {
    fn checked_changed(&self, button: &ScopedViewResult<'_>, checked: bool) -> Result<(), CallbackFailure> {
        self.update(checked, true)?;
        // MainSwitchBar's first listener feeds the checked value back to its Switch.
        CompoundButton::set_checked(button.view(), checked)
    }
}

struct PageController {
    settings: Option<NativeAppContextSettingsClient>,
    rows: Mutex<Vec<BoundRow>>,
}

impl PageController {
    fn refresh_all(&self, activity: &Activity) -> Result<(), CallbackFailure> {
        let Some(resources) = activity.resources()? else {
            return Ok(());
        };
        let ctx = ControllerContext {
            activity,
            resources: &resources,
            settings: self.settings.as_ref(),
        };
        let rows = self
            .rows
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for row in rows.iter() {
            if row.kind == Kind::Category || row.kind == Kind::Footer {
                continue;
            }
            if row.kind == Kind::UsageProgress {
                refresh_usage_progress(row, &ctx)?;
                continue;
            }
            let state = sub_controllers::state(
                row.controller.as_deref(),
                &row.key,
                row.default_summary.as_deref(),
                matches!(row.kind, Kind::Switch | Kind::Radio | Kind::MainSwitch),
                &ctx,
            )?;
            let clickable = state.enabled && row.selectable;
            let _ = row.row_view.with_rooted(|view| {
                view.view().set_enabled(state.enabled)?;
                view.view().set_clickable(clickable)?;
                Ok(())
            })?;
            let title_text = crate::fuelgauge::title(&row.key, &ctx);
            if let Some(title) = &row.title_view {
                let _ = title.with_rooted(|view| {
                    view.view().set_enabled(state.enabled)?;
                    if let Some(text) = &title_text {
                        set_preference_text(view.view(), text)?;
                    }
                    Ok(())
                })?;
            }
            if let Some(summary) = &row.summary_view {
                let _ = summary.with_rooted(|view| {
                    view.view().set_enabled(state.enabled)?;
                    match state.summary.as_deref().filter(|t| !t.is_empty()) {
                        Some(text) => {
                            set_preference_text(view.view(), text)?;
                            view.view().set_visibility(VISIBLE)?;
                        }
                        None => view.view().set_visibility(GONE)?,
                    }
                    Ok(())
                })?;
            }
            if let (Some(switch_weak), Some(checked)) = (&row.switch_view, state.checked) {
                let _ = switch_weak.with_rooted(|view| {
                    view.view().set_enabled(state.enabled)?;
                    CompoundButton::set_checked(view.view(), checked)
                })?;
            }
            if let Some(background) = &row.main_switch_background {
                // MainSwitchBar.setEnabled also updates an unchanged or disabled switch's frame.
                background.update(state.checked == Some(true), state.enabled)?;
            }
        }
        Ok(())
    }
}

/// UsageProgressBarPreference.onBindViewHolder with BatteryHeaderPreferenceController's values.
fn refresh_usage_progress(row: &BoundRow, ctx: &ControllerContext<'_>) -> Result<(), CallbackFailure> {
    let header = crate::fuelgauge::battery_header(ctx)?;
    // Without a battery broadcast, displayPreference's "Loading..." bottom summary remains.
    let loading = ctx.resources.string(r::STR_SETTINGS_LICENSE_ACTIVITY_LOADING).ok();
    let (usage, bottom, percent) = match &header {
        Some(header) => (header.usage_summary.as_str(), header.bottom_summary.as_deref(), header.percent),
        None => ("", loading.as_deref(), -1),
    };
    if let Some(title) = &row.title_view {
        let _ = title.with_rooted(|view| {
            set_preference_text(view.view(), usage)
        })?;
    }
    if let Some(summary) = &row.summary_view {
        let _ = summary.with_rooted(|view| match bottom.filter(|text| !text.is_empty()) {
            Some(text) => {
                set_preference_text(view.view(), text)?;
                view.view().set_visibility(VISIBLE)
            }
            None => view.view().set_visibility(GONE),
        })?;
    }
    if let Some(progress) = &row.progress_view {
        let _ = unsafe { progress.with_rooted(|view| {
            if percent < 0 {
                ProgressBar::set_indeterminate(view.view(), true)
            } else {
                ProgressBar::set_indeterminate(view.view(), false)?;
                ProgressBar::set_progress(view.view(), percent)
            }
        }) }?;
    }
    Ok(())
}

/// A mounted page; the row click payloads live with their listeners.
pub struct MountedPage {
    _model: PageModel,
    controller: Arc<PageController>,
}

impl MountedPage {
    /// DashboardFragment.onResume -> updatePreferenceStates.
    pub fn refresh(&self, activity: &Activity) -> Result<(), CallbackFailure> {
        self.controller.refresh_all(activity)
    }
}

/// PreferenceFragmentCompat.onCreate: resolve R.attr.preferenceTheme on the Activity's
/// Theme (falling back to R.style.PreferenceThemeOverlay) and apply it with force=false.
fn apply_preference_theme(activity: &Activity) -> Result<(), CallbackFailure> {
    if let Some(theme) = activity.theme()? {
        let mut ta =
            theme.obtain_styled_attributes_null_classified(&[r::ATTR_PREFERENCE_THEME], 0, 0)?;
        let resolved = ta.get_resource_id_classified(0, 0)? as u32;
        ta.recycle_classified()?;
        let style_id = if resolved != 0 {
            resolved
        } else {
            r::STYLE_PREFERENCE_THEME_OVERLAY
        };
        theme.apply_style(style_id, false)?;
    }
    Ok(())
}

/// switchToFragment: mount the page into R.id.main_content.
pub fn mount(
    owner: &SubSettings,
    context: &ConstructorContext,
    inflater: &LayoutInflater,
    main_content: &View,
    page: &PageDefinition,
    model: PageModel,
    coordinator: Arc<AppBarScrollCoordinator>,
    settings: Option<NativeAppContextSettingsClient>,
) -> Result<MountedPage, CallbackFailure> {
    apply_preference_theme(owner.base())?;
    let scroll = NestedScrollView::new_programmatic(context, coordinator)?;
    main_content.add_view(
        Some(scroll.view()),
        -1,
        &native_frame_layout_client::FrameLayout::layout_params(-1, -1)?,
    )?;
    let list = LinearLayout::new(context)?;
    LinearLayout::set_orientation(list.view(), 1)?;
    scroll.view().add_view(
        Some(list.view()),
        -1,
        &native_frame_layout_client::FrameLayout::layout_params(-1, -2)?,
    )?;

    let controller = Arc::new(PageController {
        settings,
        rows: Mutex::new(Vec::new()),
    });

    fn add(
        owner: &SubSettings,
        context: &ConstructorContext,
        inflater: &LayoutInflater,
        list: &View,
        page: &PageDefinition,
        controller: &Arc<PageController>,
        items: &[Item],
    ) -> Result<(), CallbackFailure> {
        for item in items {
            bind_row(owner, context, inflater, list, page, controller, item)?;
            add(owner, context, inflater, list, page, controller, &item.children)?;
        }
        Ok(())
    }
    add(owner, context, inflater, list.view(), page, &controller, &model.items)?;
    controller.refresh_all(owner.base())?;
    Ok(MountedPage {
        _model: model,
        controller,
    })
}

fn set_preference_text(view: &View, text: &str) -> Result<(), CallbackFailure> {
    let mut buffer = [0; 64];
    let units = encode_utf16_in(text, &mut buffer);
    TextView::set_text(view, Some(&units))
}

fn bind_row(
    owner: &SubSettings,
    context: &ConstructorContext,
    inflater: &LayoutInflater,
    list: &View,
    page: &PageDefinition,
    page_controller: &Arc<PageController>,
    item: &Item,
) -> Result<(), CallbackFailure> {
    let layout = match item.kind {
        Kind::Category => r::LAYOUT_PREFERENCE_CATEGORY_MATERIAL,
        Kind::Preference | Kind::Switch => r::LAYOUT_SETTINGSLIB_PREFERENCE,
        Kind::Radio => r::LAYOUT_PREFERENCE_SELECTOR_WITH_WIDGET,
        Kind::Footer => r::LAYOUT_PREFERENCE_FOOTER,
        Kind::MainSwitch => r::LAYOUT_SETTINGSLIB_MAIN_SWITCH_LAYOUT,
        Kind::UsageProgress => r::LAYOUT_PREFERENCE_USAGE_PROGRESS_BAR,
    };
    let row = inflater.inflate_with_attach(layout, Some(list), false)?;
    let view = row.view();
    match item.kind {
        Kind::MainSwitch => return bind_main_switch(owner, inflater, list, page, page_controller, item, &row),
        Kind::UsageProgress => return bind_usage_progress(list, page_controller, item, &row),
        _ => {}
    }
    if item.kind == Kind::Radio {
        if let Some(extra) = view.find_view_by_id(r::ID_SELECTOR_EXTRA_WIDGET_CONTAINER as i32)? {
            extra.view().set_visibility(GONE)?;
        }
    }
    // Preference.onBindViewHolder: icon, icon_frame (iconSpaceReserved is false), title, summary.
    // FooterPreference.init: settingslib_ic_info_outline_24 when no icon is declared.
    let icon_res = if item.icon_res == 0 && item.kind == Kind::Footer {
        r::DRAWABLE_SETTINGSLIB_IC_INFO_OUTLINE_24
    } else {
        item.icon_res
    };
    let icon = if icon_res != 0 {
        context.drawable(icon_res)?
    } else {
        None
    };
    if let Some(icon_view) = view.find_view_by_id(r::ANDROID_ID_ICON)? {
        if let Some(icon) = &icon {
            ImageView::set_drawable(icon_view.view(), Some(icon))?;
        }
        icon_view
            .view()
            .set_visibility(if icon.is_some() { VISIBLE } else { GONE })?;
    }
    if let Some(frame) = view.find_view_by_id(r::ID_ICON_FRAME as i32)? {
        frame
            .view()
            .set_visibility(if icon.is_some() { VISIBLE } else { GONE })?;
    }
    let mut title_weak = None;
    if let Some(title) = view.find_view_by_id(r::ANDROID_ID_TITLE)? {
        let text = item.title.as_deref().unwrap_or("");
        set_preference_text(title.view(), text)?;
        title
            .view()
            .set_visibility(if text.is_empty() { GONE } else { VISIBLE })?;
        title_weak = Some(title.weak_binding()?);
    }
    let mut summary_weak = None;
    if let Some(summary) = view.find_view_by_id(r::ANDROID_ID_SUMMARY)? {
        match item.summary.as_deref().filter(|text| !text.is_empty()) {
            Some(text) => {
                set_preference_text(summary.view(), text)?;
                summary.view().set_visibility(VISIBLE)?;
            }
            None => summary.view().set_visibility(GONE)?,
        }
        summary_weak = Some(summary.weak_binding()?);
    }
    let mut switch_weak = None;
    if let Some(widget) = view.find_view_by_id(r::ANDROID_ID_WIDGET_FRAME)? {
        match item.kind {
            Kind::Switch => {
                { inflater.inflate_with_attach(
                    r::LAYOUT_PREFERENCE_WIDGET_SWITCH,
                    Some(widget.view()),
                    true,
                ) }?;
                widget.view().set_visibility(VISIBLE)?;
                if let Some(sw) = widget.view().find_view_by_id(r::ANDROID_ID_SWITCH_WIDGET)? {
                    switch_weak = Some(sw.weak_binding()?);
                }
            }
            Kind::Radio => {
                { inflater.inflate_with_attach(
                    r::LAYOUT_PREFERENCE_WIDGET_RADIOBUTTON,
                    Some(widget.view()),
                    true,
                ) }?;
                widget.view().set_visibility(VISIBLE)?;
                if let Some(rb) = widget.view().find_view_by_id(r::ANDROID_ID_CHECKBOX)? {
                    switch_weak = Some(rb.weak_binding()?);
                }
            }
            _ => {
                widget.view().set_visibility(GONE)?;
            }
        }
    }
    if item.kind != Kind::Category && item.selectable {
        view.set_clickable(true)?;
        view.set_focusable(true)?;
        set_row_click(view, owner, page, page_controller, item, switch_weak.clone())?;
    } else {
        view.set_clickable(false)?;
    }

    page_controller
        .rows
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push(BoundRow {
            kind: item.kind,
            key: item.key.clone(),
            controller: item.controller.clone(),
            default_summary: item.summary.clone(),
            selectable: item.selectable,
            row_view: row.weak_binding()?,
            title_view: title_weak,
            summary_view: summary_weak,
            switch_view: switch_weak,
            progress_view: None,
            main_switch_background: None,
        });

    list.add_view_default(Some(view))?;
    Ok(())
}

fn set_row_click(view: &View, owner: &SubSettings, page: &PageDefinition,
    page_controller: &Arc<PageController>, item: &Item, switch_view: Option<ViewWeak>)
    -> Result<(), CallbackFailure> {
    let payload = Rc::new(RowClick {
        activity: owner.weak(),
        page_controller: Arc::downgrade(page_controller),
        kind: item.kind,
        key: item.key.clone(),
        fragment: item.fragment.clone(),
        controller: item.controller.clone(),
        switch_view,
        source_metrics_category: page.metrics_category,
    });
    // The Window owns this row. Its listener borrows the same Activity for
    // dispatch without creating a strong path back to the Window.
    let source = owner.base().inward_source().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let listener = ClickListener::new(payload).with_activity(source.field_source());
    view.set_click_listener(Some(&listener))
}

/// MainSwitchPreference.onBindViewHolder over settingslib_main_switch_layout, with the
/// MainSwitchBar constructor's settingslib_main_switch_bar content.
fn bind_main_switch(owner: &SubSettings, inflater: &LayoutInflater, list: &View,
    page: &PageDefinition, page_controller: &Arc<PageController>, item: &Item,
    row: &native_view_client::ViewResult) -> Result<(), CallbackFailure> {
    let bar = row.view().find_view_by_id(r::ID_SETTINGSLIB_MAIN_SWITCH_BAR as i32)?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    inflater.inflate_with_attach(r::LAYOUT_SETTINGSLIB_MAIN_SWITCH_BAR, Some(bar.view()), true)?;
    bar.view().set_focusable(true)?;
    bar.view().set_clickable(true)?;
    let title = bar.view().find_view_by_id(r::ID_SWITCH_TEXT as i32)?;
    if let Some(title) = &title {
        set_preference_text(title.view(), item.title.as_deref().unwrap_or(""))?;
    }
    let switch = bar.view().find_view_by_id(r::ANDROID_ID_SWITCH_WIDGET)?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let frame = bar.view().find_view_by_id(r::ID_FRAME as i32)?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let context = bar.view().context()?;
    let background = Rc::new(MainSwitchBackground {
        frame: frame.weak_binding()?,
        on: context.drawable(r::DRAWABLE_SETTINGSLIB_SWITCH_BAR_BG_ON)?,
        off: context.drawable(r::DRAWABLE_SETTINGSLIB_SWITCH_BAR_BG_OFF)?,
        disabled: context.drawable(r::DRAWABLE_SETTINGSLIB_SWITCH_BAR_BG_DISABLED)?,
    });
    bar.view().set_visibility(VISIBLE)?;
    CompoundButton::set_checked_change_action(switch.view(), Some(background.clone()))?;
    let switch_weak = Some(switch.weak_binding()?);
    // MainSwitchBar.performClick toggles its Switch; the preference then calls its listener.
    set_row_click(bar.view(), owner, page, page_controller, item, switch_weak.clone())?;
    page_controller.rows.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(BoundRow {
        kind: item.kind,
        key: item.key.clone(),
        controller: item.controller.clone(),
        default_summary: None,
        selectable: true,
        row_view: bar.weak_binding()?,
        title_view: title.map(|view| view.weak_binding()).transpose()?,
        summary_view: None,
        switch_view: switch_weak,
        progress_view: None,
        main_switch_background: Some(background),
    });
    list.add_view_default(Some(row.view()))?;
    Ok(())
}

/// UsageProgressBarPreference: the header row with its usage/bottom summaries and ProgressBar.
fn bind_usage_progress(list: &View, page_controller: &Arc<PageController>, item: &Item,
    row: &native_view_client::ViewResult) -> Result<(), CallbackFailure> {
    let view = row.view();
    let usage = view.find_view_by_id(r::ID_USAGE_SUMMARY as i32)?;
    if let Some(usage) = &usage {
        // enlargeFontOfNumber's AbsoluteSizeSpan(64dp) applies to the whole summary here.
        TextView::set_text_size(usage.view(), 1 /* COMPLEX_UNIT_DIP */, 64.0)?;
    }
    if let Some(custom) = view.find_view_by_id(r::ID_CUSTOM_CONTENT as i32)? {
        custom.view().remove_all_views()?;
        custom.view().set_visibility(GONE)?;
    }
    let bottom = view.find_view_by_id(r::ID_BOTTOM_SUMMARY as i32)?;
    let progress = view.find_view_by_id(r::ANDROID_ID_PROGRESS)?;
    view.set_clickable(false)?;
    page_controller.rows.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(BoundRow {
        kind: item.kind,
        key: item.key.clone(),
        controller: item.controller.clone(),
        default_summary: None,
        selectable: false,
        row_view: row.weak_binding()?,
        title_view: usage.map(|view| view.weak_binding()).transpose()?,
        summary_view: bottom.map(|view| view.weak_binding()).transpose()?,
        switch_view: None,
        progress_view: progress.map(|view| view.weak_binding()).transpose()?,
        main_switch_background: None,
    });
    list.add_view_default(Some(view))?;
    Ok(())
}

struct RowClick {
    activity: Weak<SubSettings>,
    page_controller: std::sync::Weak<PageController>,
    kind: Kind,
    key: String,
    fragment: Option<String>,
    controller: Option<String>,
    switch_view: Option<ViewWeak>,
    source_metrics_category: i32,
}

impl ClickAction for RowClick {
    fn click(&self, _view: &ScopedViewResult<'_>) -> Result<(), CallbackFailure> {
        let (Some(owner), Some(page_controller)) = (self.activity.upgrade(), self.page_controller.upgrade())
            else { return Ok(()); };
        let activity = owner.base();
        // TwoStatePreference.onClick: toggle Switch before controller dispatch; Radio selects true.
        let new_checked = match self.kind {
            Kind::Switch | Kind::MainSwitch => {
                if let Some(switch_weak) = &self.switch_view {
                    let mut next = None;
                    let _ = switch_weak.with_rooted(|sw| {
                        let toggled = !CompoundButton::is_checked(sw.view())?;
                        CompoundButton::set_checked(sw.view(), toggled)?;
                        next = Some(toggled);
                        Ok(())
                    })?;
                    next
                } else {
                    None
                }
            }
            Kind::Radio => Some(true),
            _ => None,
        };

        // DashboardFragment.onPreferenceTreeClick: controllers first.
        if let Some(resources) = activity.resources()? {
            let ctx = ControllerContext {
                activity,
                resources: &resources,
                settings: page_controller.settings.as_ref(),
            };
            if { sub_controllers::handle_click(
                self.controller.as_deref(),
                &self.key,
                new_checked,
                &ctx,
            ) }? {
                page_controller.refresh_all(activity)?;
                return Ok(());
            }
        }
        // If a SwitchPreference has no ported click controller, restore persisted state so UI never lies.
        if matches!(self.kind, Kind::Switch | Kind::MainSwitch) {
            page_controller.refresh_all(activity)?;
        }
        // PreferenceFragmentCompat: a fragment preference → SettingsActivity.onPreferenceStartFragment.
        if let Some(fragment) = self.fragment.as_deref() {
            if page_definition(fragment).is_some() {
                return { crate::sub_setting_launcher::launch(
                    activity,
                    fragment,
                    self.source_metrics_category,
                    false,
                ) };
            }
        }
        let message = format!(
            "Preference key={} destination={:?} is not ported",
            self.key, self.fragment
        );
        let _ = native_log_output::println(
            4,
            Some(&TAG),
            Some(&message.encode_utf16().collect::<Vec<_>>()),
        );
        Ok(())
    }
}
