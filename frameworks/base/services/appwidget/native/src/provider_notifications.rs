// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original provider updates and SaveStateRunnable.
//! The task lives on android.bg, owns the same service before queue admission,
//! and never captures itself through the service's retained Handler field.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::appwidget_service::{service_impl::{AppWidgetServiceImpl, Result, utf8},
    service_state::{ProviderId, Widget, string_hash}};
use native_framework::{native_binder_failure_sdk as failures,
    native_binder_process::calling_uid, native_handler_runtime::{CallbackFailure, CallbackToken},
    native_intent::Utf16ComponentName, native_throwable_sdk as throwable};
use std::{collections::HashSet, io, sync::Arc};

impl AppWidgetServiceImpl {
    pub(in crate::appwidget_service) fn on_package_changed(self: &Arc<Self>, package: &str, user: i32) -> Result<()> {
        let _lock = self.lock.enter();
        if !self.users()?.is_user_unlocking_or_unlocked(user).map_err(failures::status_to_callback_failure)?
            || self.profile_with_locked_parent(user)? {
            return Ok(());
        }
        self.ensure_group_loaded_locked(user, false)?;
        if self.update_package_providers_locked(package, user)? {
            self.save_group_async(user)?;
            self.schedule_group_providers_changed_locked(user)?;
            let restore_finished = self.started.lock().backup_restore_controller.as_ref()
                .ok_or_else(throwable::null_pointer_failure)?.has_system_restore_finished;
            if restore_finished {
                return Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                    "AppWidget completed restore notification is not paired")));
            }
        }
        Ok(())
    }

    fn update_package_providers_locked(self: &Arc<Self>, package: &str, user: i32) -> Result<bool> {
        const EXTERNAL_STORAGE: i32 = 0x0004_0000;
        let package_units = package.to_utf16_vec();
        let mut keep = HashSet::new();
        let mut updated = false;
        for receiver in self.query_receivers(Some(package), None, user)? {
            if receiver.application_flags & EXTERNAL_STORAGE != 0
                || receiver.component.package_utf16() != package_units.as_slice() {
                continue;
            }
            let id = ProviderId {
                uid: receiver.application_resources.uid,
                component: receiver.component.clone(),
            };
            let provider = self.state.lock().provider(&id);
            let Some(provider) = provider else {
                if self.add_provider_locked(receiver)? {
                    keep.insert(id);
                    updated = true;
                }
                continue;
            };
            if let Some(info) = self.partial_provider_info(&id, receiver, Some(&provider))? {
                keep.insert(id);
                provider.set_info(info, false);
                let count = provider.fields.lock().widgets.len();
                if count > 0 {
                    let ids = self.widget_ids(&provider)?;
                    // Successful register_periodic calls have no published alarm to cancel.
                    self.register_periodic(&provider, &ids)?;
                    for index in 0..count {
                        let widget = self.provider_widget_at(&provider, index)?;
                        let retired = widget.fields.lock().views.take();
                        drop(retired);
                        self.schedule_provider_changed_locked(&widget)?;
                    }
                    self.send_widget_intent(&provider,
                        "android.appwidget.action.APPWIDGET_UPDATE", Some(ids), false)?;
                }
            }
            updated = true;
        }
        let count = self.state.lock().providers.len();
        for index in (0..count).rev() {
            let provider = self.provider_at(index)?;
            let remove = {
                let fields = provider.fields.lock();
                fields.id.uid / 100_000 == user
                    && fields.id.component.package_utf16() == package_units.as_slice()
                    && !keep.contains(&fields.id)
            };
            if remove {
                self.delete_provider_locked(&provider)?;
                updated = true;
            }
        }
        Ok(updated)
    }

    pub(in crate::appwidget_service) fn add_widget_locked(&self, widget: Arc<Widget>) -> Result<()> {
        self.state.lock().widgets.push(widget.clone());
        let provider = widget.provider()?;
        let Some(provider) = provider else { return Ok(()); };
        let (user, package) = { let fields = provider.fields.lock();
            (fields.id.uid / 100_000, fields.id.component.package_utf16().to_vec()) };
        {
            let mut packages = self.widget_packages.lock();
            let entries = packages.entry(user).or_default();
            let hash = string_hash(&package);
            if !entries.iter().any(|(other_hash, other)| *other_hash == hash && *other == package) {
                let index = entries.partition_point(|(other_hash, _)| *other_hash <= hash);
                entries.insert(index, (hash, package));
            }
        }
        if provider.masked() {
            // loadGroup creates these three mask bits false. A later positive
            // mask requires its real RemoteViews producer, never a fake clear.
            return Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                "AppWidget positive provider-mask RemoteViews producer is not paired")));
        }
        widget.fields.lock().masked_views = None;
        Ok(())
    }
    pub(in crate::appwidget_service) fn notify_provider_inheritance(self: &Arc<Self>,
        components: Option<&[Option<Utf16ComponentName>]>) -> Result<()> {
        let user = calling_uid() as i32 / 100_000;
        let Some(components) = components else { return Ok(()); };
        // Original entire permissions loop precedes mLock and all mutations.
        // A null element returns immediately, it is not skipped.
        for component in components {
            let Some(component) = component else { return Ok(()); };
            let appops = self.started.lock().appops.clone();
            let appops = appops.ok_or_else(throwable::null_pointer_failure)?;
            appops.check_package(calling_uid() as i32, &utf8(component.package_utf16())?)
                .map_err(|error| failures::status_to_callback_failure(error.into_status()))?;
        }
        let _lock = self.lock.enter();
        self.ensure_group_loaded_locked(user, true)?;
        for component in components {
            let component = component.as_ref().ok_or_else(throwable::null_pointer_failure)?;
            let provider = self.state.lock().provider(&ProviderId {
                uid: calling_uid() as i32, component: component.clone() });
            let Some(provider) = provider else { return Ok(()); };
            let info = provider.fields.lock().info.clone();
            let Some(info) = info else { return Ok(()); };
            info.write(|fields| fields.extended_from_app_widget_provider = true);
        }
        // Empty is still a real notification and still posts the persistence task.
        self.save_group_async(user)
    }
    pub(in crate::appwidget_service) fn save_group_async(self: &Arc<Self>, user: i32) -> Result<()> {
        let handler = self.started.lock().save_handler.clone();
        let handler = handler.ok_or_else(throwable::null_pointer_failure)?;
        let task = Arc::new(SaveStateRunnable { service: self.clone(), user, token: CallbackToken::new() });
        // Original Handler.post ignores its boolean, including queue rejection. The same
        // public Message carries/recycles this named Runnable, rather than TypedTarget.
        unsafe { native_framework::native_handler_post_sdk_owner::post_message_delayed(
            handler.into_owned_native_handle(), Some(task), 0) }.map(|_| ())
    }
}
struct SaveStateRunnable { service: Arc<AppWidgetServiceImpl>, user: i32, token: CallbackToken }
impl native_framework::native_message::RustMessageCallback for SaveStateRunnable {
    fn identity(&self) -> CallbackToken { self.token }
    fn class_name_utf16(&self) -> Option<Vec<u16>> {
        Some("com.android.server.appwidget.AppWidgetServiceImpl$SaveStateRunnable".to_utf16_vec())
    }
    unsafe fn run(&self) -> Result<()> {
        let _lock = self.service.lock.enter();
        self.service.ensure_group_loaded_locked(self.user, false)?;
        self.service.save_state_locked(self.user)
    }
}
