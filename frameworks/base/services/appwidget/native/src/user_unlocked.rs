// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original LocalService.unlockUser -> handleUserUnlocked, on UserController's
//! already selected FgThread. All graph accesses use the original mLock.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::appwidget_service::{service_impl::{AppWidgetServiceImpl, Result, utf8}, service_state::{Provider, Widget}};
use native_framework::{native_binder_failure_sdk as failures, native_binder_process::BinderCallingIdentity,
    native_handler_runtime::CallbackFailure, native_intent::{ComponentName, Intent},
    native_throwable_sdk as throwable, native_trace_client as trace};
use std::{io, sync::Arc};
const TRACE_TAG: u64 = 1 << 6;
const LOCAL_SERVICE_NAME: &str = "android.appwidget.AppWidgetManagerInternal";
fn unpaired(message: &str) -> CallbackFailure {
    CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported, message))
}
impl AppWidgetServiceImpl {
    pub(in crate::appwidget_service) fn publish_local_service(self: &Arc<Self>) -> Result<()> {
        let result = native_framework::native_local_services::add_typed_service(
            LOCAL_SERVICE_NAME, self.clone());
        if result == 0 { Ok(()) } else { Err(throwable::illegal_state_message(Some(
            &"Overriding service registration".to_utf16_vec()))) }
    }

    pub(crate) fn local_service() -> Option<Arc<Self>> {
        native_framework::native_local_services::get_typed_service(LOCAL_SERVICE_NAME)
            .map(|service| service.downcast::<Self>().expect("AppWidgetManagerInternal provider type"))
    }

    /// Membership in the original getHostedWidgetPackages result, used by AccessibilitySecurityPolicy.
    pub(crate) fn hosts_widget_package(&self, uid: i32, package: &[u16]) -> bool {
        self.any_hosted_widget_package(uid, |hosted| hosted == package)
    }

    pub(crate) fn hosted_widget_packages(&self, uid: i32) -> Vec<Vec<u16>> {
        let mut packages = Vec::new();
        self.any_hosted_widget_package(uid, |package| {
            if !packages.iter().any(|name: &Vec<u16>| name == package) { packages.push(package.to_vec()); }
            false
        });
        packages
    }

    fn any_hosted_widget_package(&self, uid: i32, mut matches: impl FnMut(&[u16]) -> bool) -> bool {
        let _lock = self.lock.enter();
        self.state.lock().widgets.iter().any(|widget| {
            let fields = widget.fields.lock();
            let host = fields.host.as_ref().and_then(std::sync::Weak::upgrade);
            let provider = fields.provider.as_ref().and_then(std::sync::Weak::upgrade);
            drop(fields);
            host.is_some_and(|host| host.fields.lock().id.uid == uid)
                && provider.is_some_and(|provider| matches(provider.fields.lock().id.component.package_utf16()))
        })
    }
    /// Restore the original unlocked group and send enable/update notifications
    /// on UserController's selected FgThread, preserving the original mLock.
    pub fn handle_user_unlocked(&self, user: i32) -> Result<()> {
        if self.profile_with_locked_parent(user)? { return Ok(()); }
        if !self.users()?.is_user_unlocking_or_unlocked(user).map_err(failures::status_to_callback_failure)? {
            return self.log(5, &format!("User {user} is no longer unlocked - exiting"));
        }
        let time = native_framework::native_system_clock_client::elapsed_realtime();
        {
            let _lock = self.lock.enter();
            trace::trace_begin(TRACE_TAG, Some("appwidget ensure"));
            self.ensure_group_loaded_locked(user, true)?;
            trace::trace_end(TRACE_TAG);
            trace::trace_begin(TRACE_TAG, Some("appwidget reload"));
            let parent = self.profile_parent(user)?;
            self.reload_masked_group(if parent == -10 { user } else { parent })?;
            trace::trace_end(TRACE_TAG);
            let count = self.state.lock().providers.len();
            for index in 0..count {
                let provider = self.provider_at(index)?;
                if provider.user_id() != user { continue; }
                if provider.fields.lock().widgets.is_empty() { continue; }
                let package = provider.fields.lock().id.component.package_utf16().to_vec();
                let name = format!("appwidget init {}", utf8(&package)?);
                trace::trace_begin(TRACE_TAG, Some(&name));
                let count = provider.fields.lock().widgets.len();
                for index in 0..count {
                    let widget = self.provider_widget_at(&provider, index)?;
                    widget.fields.lock().tracking_update = true;
                    let id = widget.fields.lock().id;
                    let name = format!("appwidget update-intent {}", self.provider_id_text(&provider)?);
                    trace::async_trace_begin(TRACE_TAG, Some(&name), id);
                    // Log.i, not Slog: the original explicitly selects MAIN.
                    let message = format!("Widget update scheduled on unlock {}", self.widget_text(&widget)?);
                    native_framework::native_log_output::info_nullable(native_framework::native_log_output::MAIN,
                        Some(&"AppWidgetServiceImpl".to_utf16_vec()),
                        Some(&message.to_utf16_vec()))?;
                }
                let ids = self.widget_ids(&provider)?;
                self.send_enable_and_update(&provider, ids.clone())?;
                self.register_periodic(&provider, &ids)?;
                trace::trace_end(TRACE_TAG);
            }
        }
        let elapsed = native_framework::native_system_clock_client::elapsed_realtime().wrapping_sub(time);
        self.log(4, &format!("Processing of handleUserUnlocked u{user} took {elapsed} ms"))
    }
    pub(in crate::appwidget_service) fn provider_widget_at(&self, provider: &Provider, index: usize) -> Result<crate::appwidget_service::service_state::WidgetLoan<'_>> {
        let (widget, count) = { let fields = provider.fields.lock();
            (fields.widgets.get(index).map(|entry| entry.widget.clone()), fields.widgets.len()) };
        self.widget_loan(widget.ok_or_else(|| self.index_failure(index, count))?)
    }
    pub(in crate::appwidget_service) fn widget_ids(&self, provider: &Provider) -> Result<Vec<i32>> {
        let count = provider.fields.lock().widgets.len();
        (0..count).map(|index| {
            let widget = self.provider_widget_at(provider, index)?;
            let id = widget.fields.lock().id;
            Ok(id)
        }).collect()
    }
    fn send_enable_and_update(&self, provider: &Provider, ids: Vec<i32>) -> Result<()> {
        let enabled = self.started.lock().combined_broadcast_enabled;
        let info = provider.fields.lock().info.clone();
        let combined = enabled && info.as_ref().map_or(false,
            |info| info.read(|fields| fields.extended_from_app_widget_provider));
        if !combined {
            self.send_widget_intent(provider, "android.appwidget.action.APPWIDGET_ENABLED", None, true)?;
            self.send_widget_intent(provider, "android.appwidget.action.APPWIDGET_UPDATE", Some(ids), true)
        } else {
            self.send_widget_intent(provider, "android.appwidget.action.APPWIDGET_ENABLE_AND_UPDATE", Some(ids), true)
        }
    }
    pub(in crate::appwidget_service) fn send_widget_intent(&self, provider: &Provider, action: &str, ids: Option<Vec<i32>>, interactive: bool) -> Result<()> {
        let component = provider.fields.lock().id.component.clone();
        let intent = Intent { action: Some(action.to_owned()),
            component: Some(ComponentName::new(utf8(component.package_utf16())?, utf8(component.class_utf16())?)),
            extra_app_widget_ids: ids.map(|ids| Some(Arc::new(ids))), ..Default::default() };
        let user = provider.user_id();
        let _identity = BinderCallingIdentity::clear();
        let options = if interactive { self.started.lock().interactive_broadcast.clone() } else { None };
        self.context.send_broadcast_as_user_options(intent, user, None, options)
    }
    pub(in crate::appwidget_service) fn register_periodic(&self, provider: &Arc<Provider>, _ids: &[i32]) -> Result<()> {
        // getInfoLocked is required even when the real XML/cache period is zero.
        let info = self.provider_info_locked(provider)?;
        let info = info.ok_or_else(throwable::null_pointer_failure)?;
        if info.read(|fields| fields.update_period_millis) > 0 {
            return Err(unpaired("AppWidget positive-period PendingIntent/Alarm path is not paired"));
        }
        Ok(())
    }
    pub(in crate::appwidget_service) fn reload_masked_group(&self, user: i32) -> Result<()> {
        let users = self.users()?;
        if !users.is_user_unlocking_or_unlocked(user).map_err(failures::status_to_callback_failure)? { return Ok(()); }
        let _lock = self.lock.enter();
        self.reload_masked_user(user)?;
        let profiles = users.enabled_profile_ids(user).map_err(failures::status_to_callback_failure)?;
        for profile in profiles { self.reload_masked_user(profile)?; }
        Ok(())
    }
    fn reload_masked_user(&self, user: i32) -> Result<()> {
        let _identity = BinderCallingIdentity::clear();
        let users = self.users()?;
        let info = users.get_user_info(user).map_err(failures::status_to_callback_failure)?;
        let locked = !users.is_user_unlocking_or_unlocked(user).map_err(failures::status_to_callback_failure)?;
        let quiet = info.ok_or_else(throwable::null_pointer_failure)?.flags & 0x80 != 0;
        let count = self.state.lock().providers.len();
        for index in 0..count {
            let provider = self.provider_at(index)?;
            if provider.user_id() != user { continue; }
            let mut changed = { let mut fields = provider.fields.lock();
                let changed = fields.masked_by_locked_profile != locked;
                fields.masked_by_locked_profile = locked; changed };
            changed |= { let mut fields = provider.fields.lock();
                let changed = fields.masked_by_quiet_profile != quiet;
                fields.masked_by_quiet_profile = quiet; changed };
            let package = provider.fields.lock().id.component.package_utf16().to_vec();
            let suspended = match self.package_manager()?.is_package_suspended_for_user(&utf8(&package)?, provider.user_id()) {
                Ok(value) => Some(value),
                Err(original) if native_framework::native_binder_death::is_remote_aidl_exception_status(&original) => {
                    let original = failures::status_to_callback_failure(original);
                    self.log_exception_units(6, &"Failed to query application info".to_utf16_vec(), &original)?;
                    None
                },
                Err(original) => {
                    let original = failures::status_to_callback_failure(original);
                    if throwable::has_catch_membership(&original, throwable::CatchMembership::IllegalArgument) {
                        Some(false)
                    } else { return Err(original); }
                },
            };
            if let Some(suspended) = suspended { changed |= { let mut fields = provider.fields.lock();
                let changed = fields.masked_by_suspended_package != suspended;
                fields.masked_by_suspended_package = suspended; changed }; }
            if changed {
                if provider.masked() { return Err(unpaired("AppWidget positive masked RemoteViews producer is not paired")); }
                let count = provider.fields.lock().widgets.len();
                for index in 0..count {
                    let widget = self.provider_widget_at(&provider, index)?;
                    let changed = widget.fields.lock().masked_views.take().is_some();
                    if changed { return Err(unpaired("AppWidget restored non-null masked views callback is not paired")); }
                }
            }
        }
        Ok(())
    }
    pub(in crate::appwidget_service) fn provider_id_text(&self, provider: &Provider) -> Result<String> {
        let id = provider.fields.lock().id.clone();
        Ok(format!("ProviderId{{user:{}, app:{}, cmp:ComponentInfo{{{}/{}}}}}", id.uid / 100_000, id.uid % 100_000,
            utf8(id.component.package_utf16())?, utf8(id.component.class_utf16())?))
    }
    pub(in crate::appwidget_service) fn widget_text(&self, widget: &Widget) -> Result<String> {
        let id = widget.fields.lock().id;
        let host = widget.host()?;
        let provider = widget.provider()?;
        let host = match host { None => "null".to_owned(), Some(host) => {
            let (id, zombie) = { let fields = host.fields.lock(); (fields.id.clone(), fields.zombie) };
            let package = id.package.as_deref().map(utf8).transpose()?.unwrap_or_else(|| "null".to_owned());
            format!("Host{{HostId{{user:{}, app:{}, hostId:{}, pkg:{package}}}{}}}", id.uid / 100_000, id.uid % 100_000, id.id, if zombie { " Z" } else { "" })
        } };
        let provider = match provider { None => "null".to_owned(), Some(provider) => {
            let text = self.provider_id_text(&provider)?;
            let zombie = provider.fields.lock().zombie;
            format!("Provider{{{text}{}}}", if zombie { " Z" } else { "" })
        } };
        Ok(format!("AppWidgetId{{{id}:{host}:{provider}}}"))
    }
}
