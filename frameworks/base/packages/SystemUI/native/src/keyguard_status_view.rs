// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Default Keyguard content used by the basic SystemUI validation profile.

use crate::{
    concurrency::executor_impl::ExecutorImpl,
    configuration_controller::{ConfigurationControllerImpl, ConfigurationListener},
    keyguard_state_controller::{self, KeyguardStateController},
    keyguard_update_monitor::{self, ClockEvents},
    reference_component_providers::ReferenceSysUIProviders,
    resources as ids,
    settings::{
        user_tracker::UserTracker,
        user_tracker_impl::{self, UserTrackerImpl},
    },
    status_bar_icon_controller::IconManager,
};
use native_configuration_client::Configuration;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use native_image_view_client::ImageView;
use native_locale_client::LocaleValue;
use native_simple_date_format_client::SimpleDateFormat;
use native_system_resources_client::{ResourceReadError, Resources, XmlParserSdkView};
use native_text_view_client::TextView;
use native_throwable_sdk::{class_cast_message, null_pointer_failure};
use native_view_client::{
    ConstructorContext, OwnedView, View, ViewClass, ViewMember, ViewResult, ViewWeak,
};
use std::{
    cell::{Cell, RefCell},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Weak,
    },
};

pub(super) const CLOCK: &str = "com.android.systemui.shared.clocks.AnimatableClockView";
const VISIBLE: i32 = 0;
const INVISIBLE: i32 = 4;

type Result<T = ()> = std::result::Result<T, CallbackFailure>;

struct Format {
    locale: LocaleValue,
    hour24: bool,
    visual: SimpleDateFormat,
    spoken: SimpleDateFormat,
}

impl Format {
    fn new(resources: &Resources, locale: LocaleValue, hour24: bool) -> Result<Self> {
        let skeleton = resources
            .text(if hour24 {
                ids::CLOCK_24HR_FORMAT
            } else {
                ids::CLOCK_12HR_FORMAT
            })
            .map_err(ResourceReadError::into_callback_failure)?;
        let pattern = native_icu_date_pattern_client::best_pattern(&locale, &skeleton)?;
        let spoken_pattern = if hour24 || skeleton.contains(&(b'a' as u16)) {
            pattern
        } else {
            // Patterns.update trims the CLDR day period when the selected 12h skeleton omits it.
            let filtered = String::from_utf16_lossy(&pattern).replace('a', "");
            filtered
                .trim_matches(|character| character <= ' ')
                .encode_utf16()
                .collect()
        };
        let spoken = SimpleDateFormat::new(Some(&spoken_pattern))?;
        let pattern: Vec<_> = (if hour24 { "HH\nmm" } else { "hh\nmm" }).encode_utf16().collect();
        let visual = SimpleDateFormat::new(Some(&pattern))?;
        Ok(Self {
            locale,
            hour24,
            visual,
            spoken,
        })
    }
}

#[derive(Default)]
struct ClockText(RefCell<Option<Format>>);

static CLOCK_CLASS: ViewClass<ClockText> = ViewClass::new();


pub(super) fn construct_clock(
    context: &ConstructorContext,
    attrs: &XmlParserSdkView,
    name: &[u16],
) -> Result<ViewResult> {
    let declaration = CLOCK_CLASS.declare_inherited(ClockText::default(), CLOCK);
    TextView::new_styled_subclass(context, Some(attrs), 0x01010084, name, declaration)
}

fn refresh_clock(view: &OwnedView<ClockText>, user: i32, reset_zone: bool) -> Result {
    let resources = view.view().resources()?.ok_or_else(null_pointer_failure)?;
    let locale = resources.configuration()?.locale().ok_or_else(null_pointer_failure)?;
    let resolver = view.view().context()?.content_resolver()?;
    let setting = native_settings_app_sdk::system_string_for_user(&resolver, "time_12_24", user)?;
    let hour24 = crate::status_bar_clock::is_24_hour_format(&locale, setting.as_deref())?;
    let millis = native_system_time_client::current_time_millis();
    let (visible, spoken) = {
        let mut formats = view.fields().0.borrow_mut();
        let same = formats
            .as_ref()
            .is_some_and(|format| format.locale == locale && format.hour24 == hour24);
        if reset_zone || !same {
            formats.replace(Format::new(&resources, locale, hour24)?);
        }
        let format = formats.as_mut().ok_or_else(null_pointer_failure)?;
        (format.visual.format(millis)?, format.spoken.format(millis)?)
    };
    if TextView::text_string(view.view())?.as_units() != visible {
        TextView::set_text(view.view(), Some(&visible))?;
    }
    view.view().set_content_description(Some(&spoken))
}

struct Callbacks {
    clock: ViewWeak<ClockText>,
    lock_icon: ViewWeak,
    users: Arc<UserTrackerImpl>,
    keyguard: Weak<KeyguardStateController>,
    active: AtomicBool,
    reset_zone: AtomicBool,
}

impl Callbacks {
    fn refresh_icon(&self) -> Result {
        if !self.active.load(Ordering::Acquire) {
            return Ok(());
        }
        let state = self.keyguard.upgrade().ok_or_else(null_pointer_failure)?.state();
        let show = state.showing && !state.occluded && !state.bouncer_showing && !state.going_away;
        self.lock_icon.with_rooted(|icon| {
                let view = icon.view();
                if show {
                    let drawable = view.context()?.drawable(if state.security.can_dismiss {
                        ids::KEYGUARD_UNLOCK_ICON
                    } else {
                        ids::KEYGUARD_LOCK_ICON
                    })?;
                    ImageView::set_drawable(view, drawable.as_ref())?;
                }
                view.set_visibility(if show { VISIBLE } else { INVISIBLE })
            })
    }
}

impl keyguard_update_monitor::ClockCallback for Callbacks {
    fn on_time_changed(&self) -> Result {
        if !self.active.load(Ordering::Acquire) {
            return Ok(());
        }
        let user = self.users.user_id()?;
        let reset_zone = self.reset_zone.swap(false, Ordering::AcqRel);
        refresh_clock(&self.clock.upgrade_on_owner()?, user, reset_zone)
    }

    fn on_time_zone_changed(&self) {
        self.reset_zone.store(true, Ordering::Release);
    }
}

impl user_tracker_impl::Callback for Callbacks {
    fn on_user_changed(&self, _user: i32, _context: &Context) -> Result {
        keyguard_update_monitor::ClockCallback::on_time_changed(self)
    }
}

impl ConfigurationListener for Callbacks {
    fn on_config_changed(&self, _configuration: &Configuration) -> Result {
        keyguard_update_monitor::ClockCallback::on_time_changed(self)
    }
}

impl keyguard_state_controller::Callback for Callbacks {
    fn on_showing_changed(&self) -> Result {
        self.refresh_icon()
    }
    fn on_unlocked_changed(&self) -> Result {
        self.refresh_icon()
    }
    fn on_bouncer_showing_changed(&self) -> Result {
        self.refresh_icon()
    }
    fn on_going_away_changed(&self) -> Result {
        self.refresh_icon()
    }
}

/// Component-owned subscriptions for the concrete default lockscreen subtree.
/// MAIN retains the existing Views inward. Event deliveries have weak View
/// handles and become inert before any of the window removals can reenter.
pub(crate) struct KeyguardStatusView {
    component: Weak<ReferenceSysUIProviders>,
    clocks: Arc<ClockEvents>,
    config: Arc<ConfigurationControllerImpl>,
    main: Arc<ExecutorImpl>,
    callbacks: Arc<Callbacks>,
    header: ViewMember,
    icons: RefCell<Option<Arc<dyn IconManager>>>,
    attached: Cell<bool>,
}

impl KeyguardStatusView {
    pub(crate) fn new(
        component: &Arc<ReferenceSysUIProviders>,
        root: &View,
        clocks: Arc<ClockEvents>,
        users: Arc<UserTrackerImpl>,
        keyguard: &Arc<KeyguardStateController>,
        config: Arc<ConfigurationControllerImpl>,
        main: Arc<ExecutorImpl>,
    ) -> Result<Self> {
        let find = |id| root.find_view_by_id(id as i32)?.ok_or_else(null_pointer_failure);
        let clock = CLOCK_CLASS.own(find(ids::KEYGUARD_DEFAULT_CLOCK)?)?
            .ok_or_else(|| class_cast_message(None))?.downgrade()?;
        let lock_icon = find(ids::KEYGUARD_LOCK_ICON_VIEW)?.weak_binding()?;
        let header = find(ids::KEYGUARD_HEADER)?.into_member();
        Ok(Self {
            component: Arc::downgrade(component),
            clocks,
            config,
            main,
            header,
            callbacks: Arc::new(Callbacks {
                clock,
                lock_icon,
                users,
                keyguard: Arc::downgrade(keyguard),
                active: AtomicBool::new(false),
                reset_zone: AtomicBool::new(true),
            }),
            icons: RefCell::new(None),
            attached: Cell::new(false),
        })
    }

    pub(crate) fn attach(&self) -> Result {
        if self.attached.replace(true) {
            return Ok(());
        }
        let bound = (|| {
            self.callbacks.active.store(true, Ordering::Release);
            let component = self.component.upgrade().ok_or_else(null_pointer_failure)?;
            let header = self.header.rooted()?;
            let manager = component.attach_collapsed_status_icons(header.view())?;
            drop(header);
            self.icons.replace(Some(manager));
            let keyguard = self.callbacks.keyguard.upgrade().ok_or_else(null_pointer_failure)?;
            keyguard.add_callback(self.callbacks.clone())?;
            self.callbacks.refresh_icon()?;
            self.clocks
                .register_callback(&(self.callbacks.clone() as Arc<dyn keyguard_update_monitor::ClockCallback>))?;
            self.config.add_callback(self.callbacks.clone())?;
            self.callbacks.users.add_callback(
                &(self.callbacks.clone() as Arc<dyn user_tracker_impl::Callback>),
                self.main.clone(),
            );
            Ok(())
        })();
        if bound.is_err() {
            if let Err(error) = self.detach() {
                native_log_output::warning_record(
                    native_log_output::MAIN,
                    "KeyguardStatusView",
                    &format!("Could not release a partially attached lockscreen: {error}"),
                );
            }
        }
        bound
    }

    pub(crate) fn detach(&self) -> Result {
        if !self.attached.replace(false) {
            return Ok(());
        }
        self.callbacks.active.store(false, Ordering::Release);
        self.callbacks.reset_zone.store(true, Ordering::Release);
        self.callbacks
            .users
            .remove_callback(&(self.callbacks.clone() as Arc<dyn user_tracker_impl::Callback>));
        self.config
            .remove_callback(&(self.callbacks.clone() as Arc<dyn ConfigurationListener>));
        self.clocks
            .remove_callback(&(self.callbacks.clone() as Arc<dyn keyguard_update_monitor::ClockCallback>));
        let state = self.callbacks.keyguard.upgrade().map_or(Ok(()), |keyguard| {
            keyguard.remove_callback(&(self.callbacks.clone() as Arc<dyn keyguard_state_controller::Callback>))
        });
        let icons = self.icons.borrow_mut().take();
        let icons = match (icons, self.component.upgrade()) {
            (Some(manager), Some(component)) => component
                .status_bar_icon_controller()
                .and_then(|controller| controller.remove_icon_group(&manager)),
            _ => Ok(()),
        };
        state.and(icons)
    }
}
