// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/packages/SystemUI/src/com/android/systemui/battery/BatteryMeterView.java
// Copyright (C) 2021 The Android Open Source Project

//! BatteryMeterView for the collapsed status bar. The actual ImageView and
//! Drawable stay on MAIN; the shared controller owns the delivered battery state.
use crate::{
    accessorized_battery_drawable::AccessorizedBatteryDrawable,
    battery_controller::{BatteryController, BatteryStateChangeCallback},
    concurrency::executor_impl::ExecutorImpl,
    reference_component_providers::ReferenceSysUIProviders,
    settings::{user_tracker::UserTracker, user_tracker_impl::{Callback as UserCallback, UserTrackerImpl}},
    status_bar_content_insets_provider::ids,
    status_bar_window_controller::ids as framework_ids,
};
use native_application_abi::SourceBinding;
use native_configuration_client::Configuration;
use native_context_sdk::{ContentResolver, ContentUri, Context, Error, NativeContentObserverTransport};
use native_drawable_client::Drawable;
use native_handler_runtime::{CallbackFailure, Handler};
use native_image_view_client::ImageView;
use native_layout_inflater_client::LayoutInflater;
use native_linear_layout_client::LinearLayout;
use native_settingslib_themed_battery_drawable::ResourceValues;
use native_string_format_client::{Argument, format, format_percent};
use native_system_resources_client::{ResourceReadError, Resources, Theme, XmlParserSdkView, XmlResourceParser};
use native_throwable_sdk::null_pointer_failure;
use native_text_view_client::TextView;
use native_view_client::{
    ConstructorContext, OwnedView, View, ViewCallback, ViewCallbacks, ViewClass, ViewMember,
    ViewOverrides, ViewOwner, ViewResult, ViewWeak,
};
use std::{cell::{Cell, OnceCell, RefCell}, rc::Rc, sync::{Arc, Weak}};

pub(super) const NAME: &str = "com.android.systemui.battery.BatteryMeterView";
static CLASS: ViewClass<BatteryMeterView> = ViewClass::new();
const CENTER_VERTICAL_START: i32 = 0x0080_0013;
const SHOW_BATTERY_PERCENT: &str = "status_bar_show_battery_percent";
const BATTERY_ESTIMATES_LAST_UPDATE_TIME: &str = "battery_estimates_last_update_time";
const USER_CURRENT: i32 = -2;

#[derive(Clone, Copy)]
struct Colors { single: u32, background: u32, fill: u32 }

struct DualToneHandler {
    light: Colors,
    dark: Colors,
}
impl DualToneHandler {
    fn new(resources: &Resources, base: &Theme) -> Result<Self, CallbackFailure> {
        let mut styles = base.obtain_styled_attributes_null_classified(&[ids::LIGHT_ICON_THEME, ids::DARK_ICON_THEME], 0, 0)?;
        let light = styles.get_resource_id_classified(0, 0)?;
        let dark = styles.get_resource_id_classified(1, 0)?;
        styles.recycle_classified()?;
        let themed = |id| {
            let theme = resources.new_theme()?;
            theme.set_to(Some(base))?;
            if id != 0 { theme.apply_style(id as u32, true)?; }
            let mut array = theme.obtain_styled_attributes_null_classified(
                &[ids::SINGLE_TONE_COLOR, ids::ICON_BACKGROUND_COLOR, ids::ICON_FILL_COLOR], 0, 0)?;
            let colors = Colors { single: array.get_color(0, 0)? as u32,
                background: array.get_color(1, 0)? as u32, fill: array.get_color(2, 0)? as u32 };
            array.recycle_classified()?;
            Ok::<_, CallbackFailure>(colors)
        };
        Ok(Self { light: themed(light)?, dark: themed(dark)? })
    }

    fn colors(&self, intensity: f32) -> Colors {
        Colors {
            single: crate::dark_icon_dispatcher::argb(intensity, self.light.single, self.dark.single),
            background: crate::dark_icon_dispatcher::argb(intensity, self.light.background, self.dark.background),
            fill: crate::dark_icon_dispatcher::argb(intensity, self.light.fill, self.dark.fill),
        }
    }
}

struct Icon {
    image_view: ViewMember,
    drawable: Drawable,
    fields: Rc<AccessorizedBatteryDrawable>,
    colors: DualToneHandler,
}

struct Attachment {
    controller: Arc<BatteryController>,
    callback: Arc<dyn BatteryStateChangeCallback>,
    settings: PercentObservation,
}

struct PercentObservation {
    resolver: ContentResolver,
    observer: Arc<NativeContentObserverTransport>,
    users: Arc<UserTrackerImpl>,
    user_callback: Arc<dyn UserCallback>,
}

pub(super) struct BatteryMeterView {
    component: OnceCell<Weak<ReferenceSysUIProviders>>,
    icon: OnceCell<Icon>,
    source: OnceCell<ViewWeak<BatteryMeterView>>,
    attachment: RefCell<Option<Attachment>>,
    unknown_drawable: RefCell<Option<Drawable>>,
    percent_view: RefCell<Option<ViewMember>>,
    percent_available: Cell<bool>,
    percent_style: Cell<i32>,
    text_color: Cell<u32>,
    level: Cell<i32>,
    plugged: Cell<bool>,
    unknown: Cell<bool>,
    defender: Cell<bool>,
    shield_enabled: Cell<bool>,
}

impl BatteryMeterView {
    pub(super) fn admit(view: ViewResult) -> Result<OwnedView<Self>, CallbackFailure> {
        CLASS.own(view)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))
    }

    pub(super) fn construct(context: &ConstructorContext, attrs: Option<&XmlParserSdkView>,
        component: impl FnOnce() -> Result<Weak<ReferenceSysUIProviders>, CallbackFailure>)
        -> Result<ViewResult, CallbackFailure> {
        let view = Self::create_view(context, attrs)?;
        let fields = view.fields();
        let component = component()?;
        let resolver = component.upgrade().ok_or_else(null_pointer_failure)?.battery_meter_resolver()?;
        fields.component.set(component).map_err(|_| null_pointer_failure())?;
        fields.update_show_percent(view.view(), &resolver)?;
        Ok(view.into_result())
    }

    fn create_view(context: &ConstructorContext, attrs: Option<&XmlParserSdkView>)
        -> Result<OwnedView<Self>, CallbackFailure> {
        let fields = Self {
            component: OnceCell::new(), icon: OnceCell::new(), source: OnceCell::new(),
            attachment: RefCell::new(None), unknown_drawable: RefCell::new(None),
            percent_view: RefCell::new(None), percent_available: Cell::new(false), percent_style: Cell::new(0),
            text_color: Cell::new(0), level: Cell::new(0), plugged: Cell::new(false),
            unknown: Cell::new(false), defender: Cell::new(false), shield_enabled: Cell::new(false),
        };
        let declaration = CLASS.declare::<BatteryCallbacks>(fields, NAME).with_overlapping_rendering(false);
        let view = Self::admit(LinearLayout::new_subclass(
            context, attrs, &NAME.encode_utf16().collect::<Vec<_>>(), declaration)?)?;
        let fields = view.fields();
        LinearLayout::set_orientation(view.view(), 0)?;
        LinearLayout::set_gravity(view.view(), CENTER_VERTICAL_START)?;
        let resources = view.view().resources()?.ok_or_else(null_pointer_failure)?;
        let theme = context.theme()?.ok_or_else(null_pointer_failure)?;
        let color = resources.color_with_theme(ids::BATTERY_FRAME_COLOR, Some(&theme))
            .map_err(ResourceReadError::into_callback_failure)?;
        let (frame_color, percent_style) = read_styles(&theme, attrs, color)?;
        fields.percent_style.set(percent_style);
        fields.percent_available.set(resources.boolean(framework_ids::BATTERY_PERCENT_AVAILABLE)
            .map_err(ResourceReadError::into_callback_failure)?);
        let (drawable, drawable_fields) = unsafe { AccessorizedBatteryDrawable::new(
            battery_resources(&resources, &theme, frame_color)?,
            &resources.text(ids::BATTERY_SHIELD_PATH).map_err(ResourceReadError::into_callback_failure)?,
        ) }?;

        let image = ImageView::new(context)?;
        ImageView::set_drawable(image.view(), Some(&drawable))?;
        let params = LinearLayout::layout_params(
            dim(&resources, ids::BATTERY_ICON_WIDTH)?, dim(&resources, ids::BATTERY_ICON_HEIGHT)?)?;
        let bottom = resources.dimension_offset(ids::BATTERY_MARGIN_BOTTOM).map_err(ResourceReadError::into_callback_failure)?;
        params.set_margin_fields([0, 0, 0, bottom])?;
        view.view().add_view(Some(image.view()), -1, &params)?;
        fields.source.set(view.downgrade()?).map_err(|_| null_pointer_failure())?;
        fields.icon.set(Icon { image_view: image.into_member(), drawable, fields: drawable_fields,
            colors: DualToneHandler::new(&resources, &theme)? }).map_err(|_| null_pointer_failure())?;
        fields.update_colors(0.0)?;
        view.view().set_clip_children(false)?;
        view.view().set_clip_to_padding(false)?;
        Ok(view)
    }

    fn icon(&self) -> Result<&Icon, CallbackFailure> { self.icon.get().ok_or_else(null_pointer_failure) }

    fn on_attached(&self, view: &View) -> Result<(), CallbackFailure> {
        view.on_attached_to_window_super()?;
        let component = self.component.get().and_then(Weak::upgrade).ok_or_else(null_pointer_failure)?;
        let resources = view.resources()?.ok_or_else(null_pointer_failure)?;
        self.shield_enabled.set(resources.boolean(ids::BATTERY_SHIELD_ENABLED)
            .map_err(ResourceReadError::into_callback_failure)?);
        let controller = component.battery_controller()?;
        let meter = self.source.get().ok_or_else(null_pointer_failure)?.clone();
        let resolver = component.battery_meter_resolver()?;
        let (users, handler, source) = component.battery_meter_observer_dependencies()?;
        let callback: Arc<dyn BatteryStateChangeCallback> = Arc::new(MeterCallback {
            view: meter.clone(), handler: handler.clone(),
        });
        if let Err(error) = controller.add_callback(callback.clone()) {
            controller.remove_callback(&callback);
            return Err(error);
        }
        let settings = PercentObservation::register(meter, resolver.clone(), users, handler, source);
        let settings = match settings {
            Ok(settings) => settings,
            Err(error) => {
                controller.remove_callback(&callback);
                return Err(error);
            }
        };
        self.attachment.replace(Some(Attachment { controller, callback, settings }));
        self.update_show_percent(view, &resolver)?;
        self.scale_views(view)
    }

    fn on_detached(&self, view: &View) -> Result<(), CallbackFailure> {
        view.on_detached_from_window_super()?;
        if let Some(attachment) = self.attachment.take() {
            attachment.controller.remove_callback(&attachment.callback);
            attachment.settings.unregister()?;
        }
        Ok(())
    }

    fn scale_views(&self, view: &View) -> Result<(), CallbackFailure> {
        let icon = self.icon()?;
        let resources = view.resources()?.ok_or_else(null_pointer_failure)?;
        let scale = resources.float(ids::STATUS_BAR_ICON_SCALE_FACTOR).map_err(ResourceReadError::into_callback_failure)?;
        let width = dim(&resources, ids::BATTERY_ICON_WIDTH)? as f32 * scale;
        let height = dim(&resources, ids::BATTERY_ICON_HEIGHT)? as f32 * scale;
        let shield = self.shield_enabled.get() && self.defender.get();
        let (full_width, full_height) = AccessorizedBatteryDrawable::full_size(width, height, shield);
        let top = if shield {
            java_round(full_height - height).wrapping_sub(dim(&resources, ids::BATTERY_EXTRA_SPACING)?)
        } else { 0 };
        let params = LinearLayout::layout_params(java_round(full_width), java_round(full_height))?;
        params.set_margin_fields([0, top, 0, dim(&resources, ids::BATTERY_MARGIN_BOTTOM)?])?;
        icon.fields.set_display_shield(shield);
        icon.image_view.with_rooted(|image| image.view().set_layout_params(Some(&params)))?;
        icon.drawable.invalidate_self()
    }

    fn set_unknown(&self, view: &View, unknown: bool) -> Result<(), CallbackFailure> {
        if self.unknown.replace(unknown) == unknown { return Ok(()); }
        self.update_description(view)?;
        let icon = self.icon()?;
        let selected = if unknown {
            let existing = self.unknown_drawable.borrow().clone();
            match existing {
                Some(drawable) => drawable,
                None => {
                    let resources = view.resources()?.ok_or_else(null_pointer_failure)?;
                    let theme = view.context()?.theme()?;
                    let drawable = resources.drawable_for_density(ids::BATTERY_UNKNOWN_DRAWABLE, 0, theme.as_ref())?
                        .ok_or_else(null_pointer_failure)?;
                    self.unknown_drawable.replace(Some(drawable.clone()));
                    unsafe { drawable.set_tint(self.text_color.get()) }?;
                    drawable
                }
            }
        } else { icon.drawable.clone() };
        icon.image_view.with_rooted(|view| ImageView::set_drawable(view.view(), Some(&selected)))?;
        let resolver = self.attachment.borrow().as_ref().map(|attachment| attachment.settings.resolver.clone());
        if let Some(resolver) = resolver { self.update_show_percent(view, &resolver)?; }
        Ok(())
    }

    fn update_show_percent(&self, view: &View, resolver: &ContentResolver) -> Result<(), CallbackFailure> {
        let enabled = native_settings_app_sdk::system_int_for_user(
            &resolver.resolver_client(), SHOW_BATTERY_PERCENT, 0, USER_CURRENT)? != 0;
        let should_show = enabled && self.percent_available.get() && !self.unknown.get();
        let current = self.percent_view.borrow().clone();
        match (should_show, current) {
            (true, None) => {
                let inflater = LayoutInflater::from_context(&view.context()?)?;
                let percent = inflater.inflate(ids::BATTERY_PERCENT_VIEW, None)?;
                if self.percent_style.get() != 0 {
                    TextView::set_text_appearance(percent.view(), self.percent_style.get())?;
                }
                if self.text_color.get() != 0 {
                    TextView::set_text_color(percent.view(), self.text_color.get())?;
                }
                self.write_percent_text(percent.view())?;
                self.update_description(view)?;
                let params = LinearLayout::layout_params(-2, -1)?;
                view.add_view(Some(percent.view()), -1, &params)?;
                self.percent_view.replace(Some(percent.into_member()));
            }
            (false, Some(percent)) => {
                percent.with_rooted(|percent| view.remove_view(Some(percent.view())))?;
                self.percent_view.take();
            }
            _ => {}
        }
        Ok(())
    }

    fn write_percent_text(&self, percent: &View) -> Result<(), CallbackFailure> {
        let text = format_percent(f64::from(self.level.get() as f32 / 100.0_f32))?;
        if TextView::text_string(percent)?.as_units() != text.as_slice() {
            TextView::set_text(percent, Some(&text))?;
        }
        Ok(())
    }

    fn update_percent_text(&self, view: &View) -> Result<(), CallbackFailure> {
        if self.unknown.get() {
            return Ok(());
        }
        let percent = self.percent_view.borrow().clone();
        if let Some(percent) = percent {
            percent.with_rooted(|percent| self.write_percent_text(percent.view()))?;
        }
        self.update_description(view)
    }

    fn update_description(&self, view: &View) -> Result<(), CallbackFailure> {
        let resources = view.resources()?.ok_or_else(null_pointer_failure)?;
        let id = if self.unknown.get() { ids::BATTERY_UNKNOWN_DESCRIPTION }
            else if self.defender.get() { ids::BATTERY_PAUSED_DESCRIPTION }
            else if self.plugged.get() { ids::BATTERY_CHARGING_DESCRIPTION }
            else { ids::BATTERY_LEVEL_DESCRIPTION };
        let text = resources.text(id).map_err(ResourceReadError::into_callback_failure)?;
        let text = if self.unknown.get() { text }
            else { format(&text, &[Argument::Integer(Some(self.level.get()))])? };
        view.set_content_description(Some(&text))
    }

    pub(super) fn update_colors(&self, intensity: f32) -> Result<(), CallbackFailure> {
        let icon = self.icon()?;
        let colors = icon.colors.colors(intensity);
        icon.fields.set_colors(colors.fill, colors.background, colors.single);
        icon.drawable.invalidate_self()?;
        self.text_color.set(colors.single);
        let percent = self.percent_view.borrow().clone();
        if let Some(percent) = percent {
            percent.with_rooted(|percent| TextView::set_text_color(percent.view(), colors.single))?;
        }
        let unknown = self.unknown_drawable.borrow().clone();
        if let Some(unknown) = unknown { unsafe { unknown.set_tint(colors.single) }?; }
        Ok(())
    }
}

impl PercentObservation {
    fn register(view: ViewWeak<BatteryMeterView>, resolver: ContentResolver, users: Arc<UserTrackerImpl>,
        handler: Handler, source: SourceBinding) -> Result<Self, CallbackFailure> {
        let setting_uri = ContentUri::from_uri(&native_settings_app_sdk::system_content_uri()
            .with_appended_path(Some(&SHOW_BATTERY_PERCENT.encode_utf16().collect::<Vec<_>>())))
            .map_err(Error::into_callback_failure)?;
        let estimate_uri = ContentUri::from_uri(
            &native_settings_app_sdk::global_uri_for(BATTERY_ESTIMATES_LAST_UPDATE_TIME))
            .map_err(Error::into_callback_failure)?;

        let callback_view = view.clone();
        let callback_handler = handler.clone();
        let callback_resolver = resolver.clone();
        let callback_source = source.clone();
        let callback_estimate_uri = estimate_uri.clone();
        let observer = NativeContentObserverTransport::new_fallible_handler_rooted(handler.clone(),
            Arc::new(move || {
                let root = callback_source.rooted_shared().ok_or_else(null_pointer_failure)?;
                let view = callback_view.clone();
                let handler = callback_handler.clone();
                let resolver = callback_resolver.clone();
                let estimate_uri = callback_estimate_uri.clone();
                Ok(Arc::new(move |change| {
                    let _root = &root;
                    with_attached_meter(&view, &handler, |meter, view| {
                        meter.update_show_percent(view, &resolver)?;
                        if change.uris.contains(&estimate_uri) {
                            meter.update_percent_text(view)?;
                        }
                        Ok(())
                    })
                }))
            }), source.reference()).map_err(Error::into_callback_failure)?;
        let user = users.user_id()?;
        resolver.register_content_observer_for_user(&setting_uri, false, observer.clone(), user)
            .map_err(Error::into_callback_failure)?;
        if let Err(error) = resolver.register_content_observer(&estimate_uri, false, observer.clone()) {
            let _ = resolver.unregister_content_observer(&observer);
            return Err(error.into_callback_failure());
        }
        let user_callback: Arc<dyn UserCallback> = Arc::new(PercentUserCallback {
            view, handler: handler.clone(), resolver: resolver.clone(), observer: observer.clone(), setting_uri,
        });
        users.add_callback(&user_callback, ExecutorImpl::new(&handler.queue(), source));
        Ok(Self { resolver, observer, users, user_callback })
    }

    fn unregister(self) -> Result<(), CallbackFailure> {
        self.users.remove_callback(&self.user_callback);
        self.resolver.unregister_content_observer(&self.observer).map_err(Error::into_callback_failure)
    }
}

struct PercentUserCallback {
    view: ViewWeak<BatteryMeterView>,
    handler: Handler,
    resolver: ContentResolver,
    observer: Arc<NativeContentObserverTransport>,
    setting_uri: ContentUri,
}

impl UserCallback for PercentUserCallback {
    fn on_user_changed(&self, user: i32, _: &Context) -> Result<(), CallbackFailure> {
        with_attached_meter(&self.view, &self.handler, |meter, view| {
            self.resolver.unregister_content_observer(&self.observer).map_err(Error::into_callback_failure)?;
            self.resolver.register_content_observer_for_user(&self.setting_uri, false, self.observer.clone(), user)
                .map_err(Error::into_callback_failure)?;
            meter.update_show_percent(view, &self.resolver)
        })
    }
}

fn with_attached_meter(view: &ViewWeak<BatteryMeterView>, handler: &Handler,
    callback: impl FnOnce(&BatteryMeterView, &View) -> Result<(), CallbackFailure>)
    -> Result<(), CallbackFailure> {
    if !view.is_alive() {
        return Ok(());
    }
    let view = view.upgrade(&ViewOwner::on_handler(handler)?)?;
    let meter = view.fields();
    let attached = meter.attachment.borrow().is_some();
    if attached { callback(meter, view.view()) } else { Ok(()) }
}

struct MeterCallback {
    view: ViewWeak<BatteryMeterView>,
    handler: Handler,
}

impl BatteryStateChangeCallback for MeterCallback {
    fn level_changed(&self, level: i32, plugged: bool, _charging: bool) -> Result<(), CallbackFailure> {
        let view = self.view.upgrade(&ViewOwner::on_handler(&self.handler)?)?;
        let meter = view.fields();
        let icon = meter.icon()?;
        icon.fields.set_level(level, plugged);
        icon.drawable.invalidate_self()?;
        meter.plugged.set(plugged);
        meter.level.set(level);
        meter.update_percent_text(view.view())
    }

    fn power_save_changed(&self, power_save: bool) -> Result<(), CallbackFailure> {
        let view = self.view.upgrade(&ViewOwner::on_handler(&self.handler)?)?;
        let icon = view.fields().icon()?;
        icon.fields.set_power_save(power_save);
        icon.drawable.invalidate_self()
    }

    fn unknown_state_changed(&self, unknown: bool) -> Result<(), CallbackFailure> {
        let view = self.view.upgrade(&ViewOwner::on_handler(&self.handler)?)?;
        view.fields().set_unknown(view.view(), unknown)
    }

    fn defender_changed(&self, defender: bool) -> Result<(), CallbackFailure> {
        let view = self.view.upgrade(&ViewOwner::on_handler(&self.handler)?)?;
        let meter = view.fields();
        if meter.defender.replace(defender) != defender {
            meter.update_description(view.view())?;
            meter.scale_views(view.view())?;
        }
        Ok(())
    }
}

fn read_styles(theme: &Theme, attrs: Option<&XmlParserSdkView>, fallback: u32)
    -> Result<(u32, i32), CallbackFailure> {
    let attributes = [ids::BATTERY_FRAME_COLOR_ATTR, ids::BATTERY_PERCENT_TEXT_APPEARANCE_ATTR];
    let mut array = match attrs {
        Some(xml) => {
            let mut parser = XmlResourceParser::from_sdk_view(xml.clone())
                .map_err(|_| native_throwable_sdk::class_cast_message(None))?;
            theme.obtain_styled_attributes_xml_classified(&mut parser, &attributes, 0, 0)?
        }
        None => theme.obtain_styled_attributes_null_classified(&attributes, 0, 0)?,
    };
    let color = array.get_color(0, fallback as i32)?;
    let style = array.get_resource_id_classified(1, 0)?;
    array.recycle_classified()?;
    Ok((color as u32, style))
}

fn battery_resources(resources: &Resources, theme: &Theme, frame_color: u32)
    -> Result<ResourceValues, CallbackFailure> {
    let levels = resources.typed_array(ids::BATTERY_COLOR_LEVELS).map_err(ResourceReadError::into_callback_failure)?;
    let colors = resources.typed_array(ids::BATTERY_COLOR_VALUES).map_err(ResourceReadError::into_callback_failure)?;
    let mut level_colors = Vec::new();
    for index in 0..levels.length().map_err(ResourceReadError::into_callback_failure)? {
        let level = levels.integer(index, 0).map_err(ResourceReadError::into_callback_failure)?;
        let color = if colors.value_type(index).map_err(ResourceReadError::into_callback_failure)? == 2 {
            let attribute = colors.theme_attribute(index, 0).map_err(ResourceReadError::into_callback_failure)?;
            let mut value = theme.obtain_styled_attributes_null_classified(&[attribute], 0, 0)?;
            let color = value.get_color(0, 0)?;
            value.recycle_classified()?;
            color as u32
        } else { colors.color(index, 0).map_err(ResourceReadError::into_callback_failure)? };
        level_colors.push((level, color));
    }
    levels.recycle().map_err(ResourceReadError::into_callback_failure)?;
    colors.recycle().map_err(ResourceReadError::into_callback_failure)?;
    let text = |id| resources.text(id).map_err(ResourceReadError::into_callback_failure);
    Ok(ResourceValues {
        paths: [
            text(framework_ids::BATTERY_PERIMETER_PATH)?,
            text(framework_ids::BATTERY_ERROR_PERIMETER_PATH)?,
            text(framework_ids::BATTERY_FILL_MASK)?,
            text(framework_ids::BATTERY_BOLT_PATH)?,
            text(framework_ids::BATTERY_POWERSAVE_PATH)?,
        ],
        level_colors,
        frame_color,
        error_color: resources.color_with_theme(ids::BATTERY_SAVER_COLOR, Some(theme))
            .map_err(ResourceReadError::into_callback_failure)?,
        density: resources.density().map_err(ResourceReadError::into_callback_failure)?,
        dual_tone: resources.boolean(framework_ids::BATTERY_DUAL_TONE).map_err(ResourceReadError::into_callback_failure)?,
    })
}

fn dim(resources: &Resources, id: u32) -> Result<i32, CallbackFailure> {
    resources.dimension(id).map_err(ResourceReadError::into_callback_failure)
}

fn java_round(value: f32) -> i32 { (value + 0.5).floor() as i32 }

struct BatteryCallbacks;

impl ViewOverrides<BatteryMeterView> for BatteryCallbacks {
    const CALLBACKS: ViewCallbacks<BatteryMeterView> = ViewCallbacks {
        on_attached_to_window: Some(|entry| entry.fields().on_attached(entry.view())),
        on_detached_from_window: Some(|entry| entry.fields().on_detached(entry.view())),
        on_configuration_changed: Some(configuration_changed),
        ..ViewCallbacks::INHERITED
    };
}

fn configuration_changed(entry: ViewCallback<'_, BatteryMeterView>, _configuration: Option<&Configuration>)
    -> Result<(), CallbackFailure> {
    let fields = entry.fields();
    let view = entry.view();
    let resources = view.resources()?.ok_or_else(null_pointer_failure)?;
    fields.icon()?.fields.set_density(resources.density().map_err(ResourceReadError::into_callback_failure)?);
    fields.scale_views(view)
}
