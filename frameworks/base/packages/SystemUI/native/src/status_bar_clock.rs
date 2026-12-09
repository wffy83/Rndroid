// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Clock's original TextView, localized time and width-stabilization behavior.
use crate::{
    command_queue::{CommandCallback, CommandQueue},
    broadcast_dispatcher::{BroadcastDispatcher, Registration},
    concurrency::executor_impl::{ExecutorImpl, Runnable},
    settings::{user_tracker::UserTracker, user_tracker_impl::{Callback as UserCallback, UserTrackerImpl}},
    status_bar_content_insets_provider::ids,
    tuner_service::TunableRegistration,
};
use native_application_abi::SourceBinding;
use native_configuration_client::Configuration;
use native_context_sdk::Context;
use native_handler_runtime::{CallbackFailure, Handler};
use native_locale_client::LocaleValue;
use native_simple_date_format_client::SimpleDateFormat;
use native_system_resources_client::{XmlParserSdkView, XmlResourceParser};
use native_text_view_client::TextView;
use native_time_zone_client::TimeZone;
use native_throwable_sdk::null_pointer_failure;
use native_view_client::{
    ConstructorContext, OwnedView, View, ViewCallback, ViewCallbacks, ViewClass, ViewOverrides,
    ViewOwner, ViewResult, ViewWeak,
};
use std::{cell::{Cell, OnceCell, RefCell}, ffi::c_void,
    sync::{Arc, Weak, atomic::{AtomicBool, Ordering}}};

pub(super) const NAME: &str = "com.android.systemui.statusbar.policy.Clock";
static CLASS: ViewClass<Clock> = ViewClass::new();
const AM_PM_GONE: i32 = 2;
const MARKER_START: u16 = 0xef00;
const MARKER_END: u16 = 0xef01;
const DISABLE_CLOCK: i32 = 0x0080_0000;
const TIME_ACTIONS: &[&str] = &[
    "android.intent.action.TIME_TICK",
    "android.intent.action.TIME_SET",
    "android.intent.action.TIMEZONE_CHANGED",
    "android.intent.action.CONFIGURATION_CHANGED",
];

pub(super) struct Bindings {
    pub(super) command_queue: Arc<CommandQueue>,
    pub(super) user_tracker: Arc<UserTrackerImpl>,
    pub(super) handler: Handler,
    pub(super) source: SourceBinding,
    pub(super) broadcasts: Arc<BroadcastDispatcher>,
    pub(super) component: Weak<crate::reference_component_providers::ReferenceSysUIProviders>,
}

pub(super) struct Clock {
    bindings: OnceCell<Bindings>,
    view: OnceCell<ViewWeak<Clock>>,
    callback: RefCell<Option<Arc<ClockCallback>>>,
    time_receiver: RefCell<Option<Arc<Registration>>>,
    icon_tuning: RefCell<Option<TunableRegistration>>,
    current_user: Cell<i32>,
    visible_by_policy: Cell<bool>,
    visible_by_user: Cell<bool>,
    am_pm_style: Cell<i32>,
    format: RefCell<ClockFormat>,
    measured_width: Cell<Option<(usize, i32)>>,
}

struct ClockCallback {
    view: ViewWeak<Clock>,
    executor: Arc<ExecutorImpl>,
    detached: AtomicBool,
}

impl Clock {
    pub(super) fn admit(view: ViewResult) -> Result<OwnedView<Self>, CallbackFailure> {
        CLASS.own(view)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))
    }

    pub(super) fn apply_tint(view: &OwnedView<Self>, color: u32) -> Result<(), CallbackFailure> {
        TextView::set_text_color(view.view(), color)
    }

    pub(super) fn construct(
        context: &ConstructorContext, attrs: Option<&XmlParserSdkView>,
        bindings: impl FnOnce() -> Result<Bindings, CallbackFailure>,
    ) -> Result<ViewResult, CallbackFailure> {
        let view = Self::admit(Self::new_view(context, attrs)?)?;
        let fields = view.fields();
        fields.bindings.set(bindings()?).map_err(|_| null_pointer_failure())?;
        fields.view.set(view.downgrade()?).map_err(|_| null_pointer_failure())?;
        let theme = context.theme()?.ok_or_else(null_pointer_failure)?;
        let mut styled = match attrs {
            Some(attrs) => {
                let mut parser = XmlResourceParser::from_sdk_view(attrs.clone())
                    .map_err(|_| native_throwable_sdk::class_cast_message(None))?;
                theme.obtain_styled_attributes_xml_classified(&mut parser, &[ids::CLOCK_AM_PM_STYLE], 0, 0)?
            }
            None => theme.obtain_styled_attributes_null_classified(&[ids::CLOCK_AM_PM_STYLE], 0, 0)?,
        };
        let style = styled.get_int(0, AM_PM_GONE);
        styled.recycle_classified()?;
        fields.am_pm_style.set(style?);
        Ok(view.into_result())
    }

    fn new_view(context: &ConstructorContext, attrs: Option<&XmlParserSdkView>)
        -> Result<ViewResult, CallbackFailure> {
        let fields = Self {
            bindings: OnceCell::new(),
            view: OnceCell::new(),
            callback: RefCell::new(None),
            time_receiver: RefCell::new(None),
            icon_tuning: RefCell::new(None),
            current_user: Cell::new(0),
            visible_by_policy: Cell::new(true),
            visible_by_user: Cell::new(true),
            am_pm_style: Cell::new(AM_PM_GONE),
            format: RefCell::new(ClockFormat::default()),
            measured_width: Cell::new(None),
        };
        TextView::new_styled_subclass(context, attrs, 0, &NAME.encode_utf16().collect::<Vec<_>>(),
            CLASS.declare::<ClockCallbacks>(fields, NAME))
    }

    fn on_attach(&self, view: &View) -> Result<(), CallbackFailure> {
        TextView::on_attached_to_window(view)?;
        let bindings = self.bindings.get().ok_or_else(null_pointer_failure)?;
        let attached = self.bind_to_owners(view, bindings);
        if attached.is_err() {
            if let Err(cleanup) = self.release_registrations(bindings) {
                native_log_output::warning_record(native_log_output::MAIN, "Clock",
                    &format!("Could not release callbacks after attach failed: {cleanup}"));
            }
        }
        attached
    }

    fn bind_to_owners(&self, view: &View, bindings: &Bindings) -> Result<(), CallbackFailure> {
        if self.callback.borrow().is_none() {
            let view_handler = view.handler()?.ok_or_else(null_pointer_failure)?;
            let callback = Arc::new(ClockCallback {
                view: self.view.get().ok_or_else(null_pointer_failure)?.clone(),
                executor: ExecutorImpl::new(&view_handler.queue(), bindings.source.clone()),
                detached: AtomicBool::new(false),
            });
            self.callback.replace(Some(callback.clone()));
            let receiver = callback.clone();
            let component = bindings.component.upgrade().ok_or_else(null_pointer_failure)?;
            let registration = bindings.broadcasts.register(TIME_ACTIONS, true,
                component.time_tick_executor()?, Arc::new(move |intent| receiver.dispatch_time(intent)))?;
            self.time_receiver.replace(Some(registration));
            let tunable = callback.clone();
            self.icon_tuning.replace(Some(component.tuner_service()?.add_tunable("icon_blacklist",
                Arc::new(move |value| tunable.with_view(|clock, view| clock.update_icon_tuning(view, value))))?));
            self.current_user.set(bindings.user_tracker.user_id()?);
            bindings.command_queue.add_callback(callback.clone())?;
            let callback: Arc<dyn UserCallback> = callback;
            bindings.user_tracker.add_callback(&callback,
                ExecutorImpl::new(&bindings.handler.queue(), bindings.source.clone()));
        }
        self.format.replace(ClockFormat::default());
        self.update_clock(view)?;
        self.update_visibility(view)
    }

    fn on_detach(&self, view: &View) -> Result<(), CallbackFailure> {
        let detached = view.on_detached_from_window_super();
        let released = self.bindings.get().map_or(Ok(()), |bindings| self.release_registrations(bindings));
        detached.and(released)
    }

    fn release_registrations(&self, bindings: &Bindings) -> Result<(), CallbackFailure> {
        let mut result = Ok(());
        if let Some(callback) = self.callback.take() {
            callback.detached.store(true, Ordering::Release);
            drop(self.icon_tuning.take());
            if let Some(receiver) = self.time_receiver.take() {
                result = bindings.broadcasts.unregister(receiver);
            }
            let command: Arc<dyn CommandCallback> = callback.clone();
            bindings.command_queue.remove_callback(&command);
            let user: Arc<dyn UserCallback> = callback;
            bindings.user_tracker.remove_callback(&user);
        }
        result
    }

    fn update_icon_tuning(&self, view: &View, value: Option<&str>) -> Result<(), CallbackFailure> {
        let hidden_slots = crate::status_bar_icon_tuning::icon_hide_list(value,
            || view.resources()?.ok_or_else(null_pointer_failure))?;
        self.visible_by_user.set(!hidden_slots.iter().any(|slot| slot.iter().copied().eq("clock".encode_utf16())));
        self.update_visibility(view)
    }

    fn update_visibility(&self, view: &View) -> Result<(), CallbackFailure> {
        view.set_visibility_super(if self.should_be_visible() { 0 } else { 8 })
    }

    fn should_be_visible(&self) -> bool {
        self.visible_by_policy.get() && self.visible_by_user.get()
    }

    fn update_clock(&self, view: &View) -> Result<(), CallbackFailure> {
        let millis = native_system_time_client::current_time_millis();
        let context = view.context()?;
        let resolver = context.content_resolver()?;
        let preference = native_settings_app_sdk::system_string_for_user(
            &resolver, "time_12_24", self.current_user.get())?;
        let resources = view.resources()?.ok_or_else(null_pointer_failure)?;
        let locale = resources.configuration()?.locale().ok_or_else(null_pointer_failure)?;
        let is_24_hour = is_24_hour_format(&locale, preference.as_deref())?;
        let (text, spoken) = self.format.borrow_mut().format(&locale, is_24_hour,
            false, self.am_pm_style.get(), millis)?;
        if TextView::text_string(view)?.as_units() != text {
            TextView::set_text(view, Some(&text))?;
        }
        view.set_content_description(Some(&spoken))
    }

    fn update_configuration(&self, view: &View) -> Result<(), CallbackFailure> {
        self.measured_width.set(None);
        if self.callback.borrow().is_some() {
            self.update_clock(view)?;
        }
        Ok(())
    }

    fn on_measure(&self, view: &View, width_spec: i32, height_spec: i32) -> Result<(), CallbackFailure> {
        TextView::on_measure(view, width_spec, height_spec)?;
        let chars = TextView::text_string(view)?.as_units().len();
        let [width, height] = view.measured_size()?;
        if let Some((previous, widest)) = self.measured_width.get() {
            if previous == chars && widest > width {
                return view.set_measured_dimension(widest, height);
            }
        }
        self.measured_width.set(Some((chars, width)));
        Ok(())
    }
}

impl CommandCallback for ClockCallback {
    fn disable(&self, display_id: i32, state1: i32, _state2: i32, _animate: bool)
        -> Result<(), CallbackFailure> {
        let target = self.view.upgrade(&ViewOwner::on_handler(self.executor.handler())?)?;
        let view = target.view();
        let display = view.display()?.ok_or_else(null_pointer_failure)?;
        if display.id() != display_id {
            return Ok(());
        }
        let clock = target.fields();
        let visible = state1 & DISABLE_CLOCK == 0;
        if clock.visible_by_policy.replace(visible) != visible {
            clock.update_visibility(view)?;
        }
        Ok(())
    }
}

impl ClockCallback {
    fn with_view(&self, call: impl FnOnce(&Clock, &View) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        if self.detached.load(Ordering::Acquire) { return Ok(()); }
        let view = self.view.upgrade(&ViewOwner::on_handler(self.executor.handler())?)?;
        call(view.fields(), view.view())
    }

    fn dispatch_time(self: &Arc<Self>, intent: &native_context_sdk::Intent) -> Result<(), CallbackFailure> {
        if self.detached.load(Ordering::Acquire) { return Ok(()); }
        if intent.action.as_deref() == Some("android.intent.action.TIMEZONE_CHANGED") {
            let same_intent = native_context_sdk::ReceivedIntent::from_delivery(intent).ok_or_else(null_pointer_failure)?;
            let zone = same_intent.string_extra("time-zone")?.ok_or_else(null_pointer_failure)?;
            let callback = self.clone();
            self.executor.execute(Runnable::new(move || {
                callback.with_view(|clock, _| {
                    let zone = TimeZone::get(&zone)
                        .map_err(native_time_zone_client::into_callback_failure)?;
                    clock.format.borrow_mut().set_time_zone(zone)
                })
            }))?;
        }
        let callback = self.clone();
        self.executor.execute(Runnable::new(move || {
            callback.with_view(|clock, view| clock.update_clock(view))
        }))
    }
}

impl UserCallback for ClockCallback {
    fn on_user_changed(&self, user: i32, _context: &Context) -> Result<(), CallbackFailure> {
        self.with_view(|clock, view| {
            clock.current_user.set(user);
            clock.update_clock(view)
        })
    }
}

#[derive(Default)]
struct ClockFormat {
    pattern_key: Option<(LocaleValue, bool, bool)>,
    pattern: Vec<u16>,
    spoken: Option<SimpleDateFormat>,
    displayed: Option<SimpleDateFormat>,
    time_zone: Option<TimeZone>,
}

impl ClockFormat {
    fn set_time_zone(&mut self, zone: TimeZone) -> Result<(), CallbackFailure> {
        if let Some(format) = self.displayed.as_mut() { format.set_time_zone(&zone)?; }
        if let Some(format) = self.spoken.as_mut() { format.set_time_zone(&zone)?; }
        self.time_zone = Some(zone);
        Ok(())
    }

    fn format(&mut self, locale: &LocaleValue, is_24_hour: bool, seconds: bool, am_pm_style: i32, millis: i64)
        -> Result<(Vec<u16>, Vec<u16>), CallbackFailure> {
        if !self.pattern_key.as_ref().is_some_and(|(key, hour, sec)|
            key == locale && *hour == is_24_hour && *sec == seconds) {
            let skeleton: Vec<u16> = match (is_24_hour, seconds) {
                (true, true) => "Hms",
                (true, false) => "Hm",
                (false, true) => "hms",
                (false, false) => "hm",
            }.encode_utf16().collect();
            let pattern = native_icu_date_pattern_client::best_pattern(locale, &skeleton)?;
            let locale_changed = self.pattern_key.as_ref().is_some_and(|(previous, _, _)| previous != locale);
            if self.spoken.is_none() || self.pattern != pattern || locale_changed {
                let mut spoken = SimpleDateFormat::new(Some(&pattern))?;
                let visible_pattern = if am_pm_style == AM_PM_GONE {
                    mark_day_period(&pattern)
                } else {
                    pattern.clone()
                };
                let mut displayed = SimpleDateFormat::new(Some(&visible_pattern))?;
                if let Some(zone) = &self.time_zone {
                    spoken.set_time_zone(zone)?;
                    displayed.set_time_zone(zone)?;
                }
                self.pattern = pattern;
                self.displayed = Some(displayed);
                self.spoken = Some(spoken);
            }
            self.pattern_key = Some((locale.clone(), is_24_hour, seconds));
        }
        let mut text = self.displayed.as_mut().ok_or_else(null_pointer_failure)?.format(millis)?;
        if am_pm_style == AM_PM_GONE {
            if let (Some(start), Some(end)) = (text.iter().position(|unit| *unit == MARKER_START),
                text.iter().position(|unit| *unit == MARKER_END)) {
                if end > start { text.drain(start..=end); }
            }
        }
        let spoken = self.spoken.as_mut().ok_or_else(null_pointer_failure)?.format(millis)?;
        Ok((text, spoken))
    }
}

fn mark_day_period(pattern: &[u16]) -> Vec<u16> {
    let mut quoted = false;
    for (index, &unit) in pattern.iter().enumerate() {
        if unit == b'\'' as u16 {
            quoted = !quoted;
        } else if !quoted && unit == b'a' as u16 {
            let mut start = index;
            while start > 0 && matches!(pattern[start - 1],
                0x0009..=0x000d | 0x001c..=0x0020 | 0x1680 | 0x2000..=0x2006
                | 0x2008..=0x200a | 0x2028 | 0x2029 | 0x205f | 0x3000) {
                start -= 1;
            }
            let mut marked = Vec::with_capacity(pattern.len() + 2);
            marked.extend_from_slice(&pattern[..start]);
            marked.push(MARKER_START);
            marked.extend_from_slice(&pattern[start..=index]);
            marked.push(MARKER_END);
            marked.extend_from_slice(&pattern[index + 1..]);
            return marked;
        }
    }
    pattern.to_vec()
}

pub(crate) fn is_24_hour_format(locale: &LocaleValue, setting: Option<&str>) -> Result<bool, CallbackFailure> {
    extern "C" {
        fn native_date_format_sdk_is_24_hour_format(locale: *const c_void,
            preference_present: bool, preference_24_hour: bool, output: *mut bool) -> *mut c_void;
    }
    let mut value = false;
    let failure = unsafe { native_date_format_sdk_is_24_hour_format(locale.as_raw(),
        setting.is_some(), setting == Some("24"), &mut value) };
    if failure.is_null() { Ok(value) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}

struct ClockCallbacks;

impl ViewOverrides<Clock> for ClockCallbacks {
    const CALLBACKS: ViewCallbacks<Clock> = ViewCallbacks {
        on_measure: Some(|entry, width, height| entry.fields().on_measure(entry.view(), width, height)),
        set_visibility: Some(set_visibility),
        on_attached_to_window: Some(|entry| entry.fields().on_attach(entry.view())),
        on_detached_from_window: Some(|entry| entry.fields().on_detach(entry.view())),
        on_configuration_changed: Some(configuration_changed),
        ..ViewCallbacks::INHERITED
    };
}

fn set_visibility(entry: ViewCallback<'_, Clock>, visibility: i32) -> Result<(), CallbackFailure> {
    if visibility == 0 && !entry.fields().should_be_visible() {
        return Ok(());
    }
    entry.view().set_visibility_super(visibility)
}

fn configuration_changed(entry: ViewCallback<'_, Clock>, _configuration: Option<&Configuration>)
    -> Result<(), CallbackFailure> {
    entry.fields().update_configuration(entry.view())
}
