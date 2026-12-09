// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/packages/SystemUI/src/com/android/systemui/statusbar/NotificationListener.java
// Copyright (C) 2017 The Android Open Source Project

//! SystemUI's NotificationListener and the basic shade's active rows.
use crate::{resources, settings::user_tracker_impl::UserTrackerImpl};
use native_application_client::InwardApplicationContext;
use native_component_name_sdk::ComponentName;
use native_handler_runtime::CallbackFailure;
use native_notification_assistant_sdk::{
    ListenerServiceCallbacks, NotificationStats, RankingMap, SystemListener,
};
use native_notification_channel_sdk::NotificationChannel;
use native_status_bar_notification_sdk::StatusBarNotification;
use native_text_view_client::TextView;
use native_throwable_sdk::null_pointer_failure;
use native_view_client::{MainLocalBinding, MainLocalValue, MainValueFactory, View, ViewMember};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{Arc, atomic::{AtomicBool, Ordering}},
};

struct Fields {
    rows: ViewMember,
    empty: ViewMember,
    users: Arc<UserTrackerImpl>,
    system: RefCell<Option<SystemListener>>,
    shown: Cell<bool>,
    connected: Cell<bool>,
}

impl Fields {
    fn refresh(&self) -> Result<(), CallbackFailure> {
        if !self.shown.get() {
            return Ok(());
        }
        let notifications = if self.connected.get() {
            let system = self.system.borrow();
            match system.as_ref().map(SystemListener::get_active_notifications).transpose() {
                Ok(notifications) => notifications,
                Err(error) if native_binder_failure_sdk::is_remote_callback_failure(&error) => {
                    native_log_output::warning_record(native_log_output::MAIN, "NotificationListener",
                        &format!("Unable to read active notifications: {error}"));
                    None
                }
                Err(error) => return Err(error),
            }
        } else {
            None
        };
        let Some(notifications) = notifications else { return self.clear(); };
        let profiles = self.users.user_profiles()?;
        let rendered = self.rows.with_rooted(|root| {
            let rows = root.view();
            let context = rows.context()?;
            let density = rows.resources()?.ok_or_else(null_pointer_failure)?.density()
                .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
            let padding = (16.0 * density).round() as i32;
            rows.remove_all_views()?;
            let mut count = 0;
            for sbn in notifications {
                let user = sbn.user_id();
                if user != -1 && !profiles.iter().any(|profile| profile.id == user) {
                    continue;
                }
                let notification = sbn.notification();
                let (title, body) = unsafe {
                    notification.as_reference().read_view(|view| {
                        (view.content_title.owned(), view.content_text.owned())
                    })
                };
                let mut text = title.filter(|title| !title.is_empty())
                    .unwrap_or_else(|| sbn.package_name().encode_utf16().collect());
                if let Some(body) = body.filter(|body| !body.is_empty()) {
                    text.push(b'\n' as u16);
                    text.extend(body);
                }
                let row = TextView::new_styled(&context, None, 0)?;
                TextView::set_text(row.view(), Some(&text))?;
                TextView::set_text_size(row.view(), 2 /* SP */, 16.0)?;
                row.view().set_padding([padding; 4])?;
                rows.add_view_default(Some(row.view()))?;
                count += 1;
            }
            Ok(count)
        })?;
        self.empty.with_rooted(|empty| empty.view().set_visibility(if rendered == 0 { 0 } else { 8 }))
    }

    fn clear(&self) -> Result<(), CallbackFailure> {
        self.rows.with_rooted(|rows| rows.view().remove_all_views())?;
        self.empty.with_rooted(|empty| empty.view().set_visibility(8))
    }
}

struct Callbacks {
    owner: MainLocalBinding<Fields>,
    active: AtomicBool,
}

impl Callbacks {
    fn dispatch(&self, callback: impl FnOnce(&Fields) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        if self.active.load(Ordering::Acquire) { self.owner.with(callback) } else { Ok(()) }
    }
}

impl ListenerServiceCallbacks for Callbacks {
    fn on_listener_connected(&self) -> Result<(), CallbackFailure> {
        self.dispatch(|fields| {
            fields.connected.set(true);
            fields.refresh()
        })
    }

    fn on_listener_disconnected(&self) -> Result<(), CallbackFailure> {
        self.dispatch(|fields| {
            fields.connected.set(false);
            fields.refresh()
        })
    }

    fn on_notification_posted(&self, _: Arc<StatusBarNotification>, _: Option<Arc<RankingMap>>)
        -> Result<(), CallbackFailure> { self.dispatch(Fields::refresh) }

    fn on_notification_removed(&self, _: Arc<StatusBarNotification>, _: Option<Arc<RankingMap>>,
        _: Option<NotificationStats>, _: i32) -> Result<(), CallbackFailure> {
        self.dispatch(Fields::refresh)
    }

    fn on_notification_ranking_update(&self, _: Option<Arc<RankingMap>>)
        -> Result<(), CallbackFailure> { self.dispatch(Fields::refresh) }

    fn on_notification_enqueued(&self, _: Arc<StatusBarNotification>, _: NotificationChannel,
        _: Option<Arc<RankingMap>>) -> Result<(), CallbackFailure> { Ok(()) }
}

pub(super) struct NotificationListener {
    fields: MainLocalValue<Fields>,
    callbacks: Arc<Callbacks>,
}

impl NotificationListener {
    pub(super) fn start(root: &View, application: &InwardApplicationContext,
        users: Arc<UserTrackerImpl>, values: &MainValueFactory) -> Result<Self, CallbackFailure> {
        let find = |id| root.find_view_by_id(id as i32)?.ok_or_else(null_pointer_failure);
        let fields = values.create_typed(Rc::new(Fields {
            rows: find(resources::BASIC_NOTIFICATION_LIST)?.into_member(),
            empty: find(resources::BASIC_EMPTY_SHADE)?.into_member(),
            users, system: RefCell::new(None), shown: Cell::new(false), connected: Cell::new(false),
        }))?;
        let callbacks = Arc::new(Callbacks {
            owner: fields.weak_binding(), active: AtomicBool::new(true),
        });
        let source = application.rooted()?;
        let package = native_context_sdk::Context::from_borrowed(source.as_abi()).package_name();
        let package: Vec<_> = package.encode_utf16().collect();
        let class: Vec<_> = "com.android.systemui.statusbar.NotificationListener".encode_utf16().collect();
        let component = ComponentName::new(Some(&package), Some(&class))?;
        match SystemListener::register(source.as_abi(), application.source_binding(), &component,
            -1 /* UserHandle.USER_ALL */, callbacks.clone()) {
            Ok(listener) => fields.with(|fields| {
                fields.system.replace(Some(listener));
                Ok(())
            })?,
            Err(error) if native_binder_failure_sdk::is_remote_callback_failure(&error) => {
                native_log_output::warning_record(native_log_output::MAIN, "NotificationListener",
                    &format!("Unable to register notification listener: {error}"));
                callbacks.active.store(false, Ordering::Release);
            }
            Err(error) => return Err(error),
        }
        Ok(Self { fields, callbacks })
    }

    pub(super) fn set_shown(&self, shown: bool) -> Result<(), CallbackFailure> {
        self.fields.with(|fields| {
            if fields.shown.replace(shown) == shown { return Ok(()); }
            if shown { fields.refresh() } else { fields.clear() }
        })
    }

    pub(super) fn stop(&self) -> Result<(), CallbackFailure> {
        self.callbacks.active.store(false, Ordering::Release);
        self.fields.with(|fields| {
            let listener = fields.system.borrow_mut().take();
            if let Some(listener) = listener { listener.unregister()?; }
            fields.clear()
        })
    }
}
