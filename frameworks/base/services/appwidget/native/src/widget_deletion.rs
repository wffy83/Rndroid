// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AppWidgetServiceImpl widget removal and queued host callbacks.
//! The original mLock covers the graph and persistence submission; short Rust
//! storage guards never cross a Binder, broadcast, log or final source release.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::appwidget_service::{host_listening::next_update,
    service_impl::{AppWidgetServiceImpl, Result},
    service_state::{Host, Provider, ProviderInfo, Widget, WidgetLoan}};
use native_framework::{native_appwidget_manager_client::host_binder::IAppWidgetHost,
    native_binder_failure_sdk as failures, native_binder_process::{calling_uid, BinderCallingIdentity},
    native_handler_runtime::{CallbackFailure, Handler}, native_intent::{ComponentName, Intent},
    native_some_args::SomeArgs, native_throwable_sdk as throwable};
use std::sync::Arc;

type HostCallback = binder::Strong<dyn IAppWidgetHost>;

fn unpaired(message: &str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message))
}
impl AppWidgetServiceImpl {
    pub(in crate::appwidget_service) fn delete_app_widget_id(self: &Arc<Self>, package: Option<&[u16]>, id: i32) -> Result<()> {
        let user = calling_uid() as i32 / 100_000;
        self.enforce_host_package(package)?;
        let _lock = self.lock.enter();
        self.ensure_group_loaded_locked(user, true)?;
        let uid = calling_uid() as i32;
        let count = self.state.lock().widgets.len();
        for index in 0..count {
            let widget = self.widget_at(index)?;
            let matches = widget.fields.lock().id == id;
            if matches && self.can_access_widget_locked(&widget, uid, package)? {
                self.delete_widget_locked(&widget)?;
                return self.save_group_async(user);
            }
        }
        Ok(())
    }
    fn can_access_widget_locked(&self, widget: &Widget, uid: i32, package: Option<&[u16]>) -> Result<bool> {
        let host = widget.host()?;
        let host = host.ok_or_else(throwable::null_pointer_failure)?;
        let host_id = host.fields.lock().id.clone();
        if host_id.uid == uid {
            // Original host.id.packageName.equals is evaluated only after uid matches.
            let name = host_id.package.as_deref().ok_or_else(throwable::null_pointer_failure)?;
            if Some(name) == package { return Ok(true); }
        }
        let provider = widget.provider()?;
        if let Some(provider) = &provider {
            let id = provider.fields.lock().id.clone();
            if id.uid == uid && Some(id.component.package_utf16()) == package { return Ok(true); }
        }
        if host_id.uid == uid {
            if let Some(provider) = &provider {
                if Some(provider.fields.lock().id.component.package_utf16()) == package { return Ok(true); }
            }
        }
        let user = uid / 100_000;
        if host.user_id() == user || provider.as_ref().map_or(false, |provider| provider.user_id() == user) {
            return self.context.check_calling_permission("android.permission.BIND_APPWIDGET")
                .map(|permission| permission == 0).map_err(failures::status_to_callback_failure);
        }
        Ok(false)
    }
    fn decrement_service_ref_count_locked(&self, id: i32) -> Result<()> {
        // This is the original constructor's real map. The selected graph has
        // no bindRemoteViewsService producer. Preserve the remove prefix if that
        // separate, presently unpaired execution path is ever supplied.
        let destroy = {
            let mut services = self.remote_views_services_widgets.lock();
            services.values_mut().any(|ids| ids.remove(&id) && ids.is_empty())
        };
        if destroy {
            return Err(unpaired("AppWidget destroyRemoteViewsService execution is not paired"));
        }
        Ok(())
    }
    fn delete_widget_locked(self: &Arc<Self>, widget: &WidgetLoan<'_>) -> Result<()> {
        let id = widget.fields.lock().id;
        self.decrement_service_ref_count_locked(id)?;
        let host = widget.host()?;
        let host = host.ok_or_else(throwable::null_pointer_failure)?;
        remove_membership(&host, widget.object());
        self.prune_host_locked(&host);
        self.remove_widget_locked(widget)?;
        let provider = widget.provider()?;
        if let Some(provider) = provider {
            {
                let retired = {
                    let mut fields = provider.fields.lock();
                    fields.widgets.iter().position(|entry| Arc::ptr_eq(&entry.widget, widget.object()))
                        .map(|index| fields.widgets.remove(index))
                };
                drop(retired);
            }
            if !provider.fields.lock().zombie {
                let id = widget.fields.lock().id;
                self.send_deletion_intent(&provider, "android.appwidget.action.APPWIDGET_DELETED", Some(id))?;
                if provider.fields.lock().widgets.is_empty() {
                    // register_periodic rejects the positive PendingIntent path
                    // before publication. Thus the original broadcast field is
                    // null in every successfully constructed current Provider;
                    // no cancellation is skipped for a published alarm.
                    self.send_deletion_intent(&provider, "android.appwidget.action.APPWIDGET_DISABLED", None)?;
                }
            }
        }
        Ok(())
    }
    fn remove_widget_locked(self: &Arc<Self>, widget: &WidgetLoan<'_>) -> Result<()> {
        let retired = {
            let mut state = self.state.lock();
            state.widgets.iter().position(|entry| Arc::ptr_eq(entry, widget.object()))
                .map(|index| state.widgets.remove(index))
        };
        drop(retired);
        self.on_widget_removed_locked(widget)?;
        self.schedule_removed_locked(widget)
    }
    pub(in crate::appwidget_service) fn delete_provider_locked(self: &Arc<Self>, provider: &Arc<Provider>) -> Result<()> {
        loop {
            let entry = provider.fields.lock().widgets.pop();
            let Some(entry) = entry else { break; };
            let widget = self.widget_loan(entry.widget)?;
            let host = widget.host()?.ok_or_else(throwable::null_pointer_failure)?;
            if !provider.fields.lock().zombie && !host.fields.lock().zombie {
                let retired = widget.fields.lock().views.take();
                drop(retired);
                self.schedule_empty_views_locked(&widget, &host)?;
            }
            remove_membership(&host, widget.object());
            self.remove_widget_locked(&widget)?;
            widget.fields.lock().provider = None;
            self.prune_host_locked(&host);
            widget.fields.lock().host = None;
        }
        self.state.lock().providers.retain(|entry| !Arc::ptr_eq(entry, provider));
        // register_periodic has no successful producer of a pending broadcast.
        Ok(())
    }
    fn on_widget_removed_locked(&self, widget: &Widget) -> Result<()> {
        let provider = widget.provider()?;
        let Some(provider) = provider else { return Ok(()); };
        let (user, package) = {
            let fields = provider.fields.lock();
            (fields.id.uid / 100_000, fields.id.component.package_utf16().to_vec())
        };
        let mut packages = self.widget_packages.lock();
        let Some(entries) = packages.get_mut(&user) else { return Ok(()); };
        let count = self.state.lock().widgets.len();
        for index in 0..count {
            // mLock excludes graph writers; all accesses here are pure field reads.
            let other = self.state.lock().widgets[index].clone();
            let provider = other.provider()?;
            if let Some(provider) = provider {
                let fields = provider.fields.lock();
                if fields.id.uid / 100_000 == user && fields.id.component.package_utf16() == package { return Ok(()); }
            }
        }
        if let Some(index) = entries.iter().position(|(_, other)| *other == package) {
            entries.remove(index);
        }
        Ok(())
    }
    fn send_deletion_intent(&self, provider: &Provider, action: &str, id: Option<i32>) -> Result<()> {
        let component = provider.fields.lock().id.component.clone();
        let intent = Intent { action: Some(action.to_owned()),
            component: Some(ComponentName::new(crate::appwidget_service::service_impl::utf8(component.package_utf16())?,
                crate::appwidget_service::service_impl::utf8(component.class_utf16())?)),
            extra_app_widget_id: id, ..Default::default() };
        let user = provider.user_id();
        let _identity = BinderCallingIdentity::clear();
        self.context.send_broadcast_as_user_options(intent, user, None, None)
    }
    fn finish_update_trace(&self, widget: &WidgetLoan<'_>, event: &str) -> Result<()> {
        if widget.fields.lock().tracking_update {
            widget.fields.lock().tracking_update = false;
            let message = format!("{event} {}", self.widget_text(widget)?);
            native_framework::native_log_output::info_nullable(native_framework::native_log_output::MAIN,
                Some(&"AppWidgetServiceImpl".to_utf16_vec()),
                Some(&message.to_utf16_vec()))?;
            let provider = widget.provider()?;
            let provider = provider.ok_or_else(throwable::null_pointer_failure)?;
            let name = format!("appwidget update-intent {}", self.provider_id_text(&provider)?);
            let id = widget.fields.lock().id;
            native_framework::native_trace_client::async_trace_end(1 << 6, Some(&name), id);
        }
        Ok(())
    }
    fn schedule_removed_locked(self: &Arc<Self>, widget: &WidgetLoan<'_>) -> Result<()> {
        let request = next_update();
        self.finish_update_trace(widget, "Widget removed")?;
        widget.fields.lock().update_sequence_numbers.clear();
        let Some((_, host, callbacks)) = self.active_widget_host(widget)? else { return Ok(()); };
        let args = SomeArgs::obtain();
        args.with_fields(|fields| {
            fields.objects[0] = Some(host);
            fields.objects[1] = Some(Arc::new(callbacks));
            fields.objects[2] = Some(Arc::new(request));
            fields.integers[0] = widget.fields.lock().id;
        });
        self.send_host_message(5, args)
    }
    pub(in crate::appwidget_service) fn schedule_provider_changed_locked(self: &Arc<Self>, widget: &WidgetLoan<'_>) -> Result<()> {
        let request = next_update();
        let id = {
            let mut fields = widget.fields.lock();
            fields.update_sequence_numbers.clear();
            fields.update_sequence_numbers.insert(1, request);
            fields.id
        };
        let Some((provider, host, callbacks)) = self.active_widget_host(widget)? else { return Ok(()); };
        let args = SomeArgs::obtain();
        let info = self.provider_info_locked(&provider)?;
        args.with_fields(|fields| {
            fields.objects[0] = Some(host);
            fields.objects[1] = Some(Arc::new(callbacks));
            fields.objects[2] = info.map(|info| Arc::new(info) as _);
            fields.objects[3] = Some(Arc::new(request));
            fields.integers[0] = id;
        });
        self.send_host_message(2, args)
    }
    pub(in crate::appwidget_service) fn schedule_group_providers_changed_locked(self: &Arc<Self>, user: i32) -> Result<()> {
        let profiles = self.enabled_group_profiles(user)?;
        let count = self.state.lock().hosts.len();
        for index in (0..count).rev() {
            let host = self.state.lock().hosts[index].clone();
            if !profiles.contains(&host.user_id()) {
                continue;
            }
            let Some(callbacks) = listening_callback(&host) else { continue; };
            let args = SomeArgs::obtain();
            args.with_fields(|fields| {
                fields.objects[0] = Some(host);
                fields.objects[1] = Some(Arc::new(callbacks));
            });
            self.send_host_message(3, args)?;
        }
        Ok(())
    }
    fn schedule_empty_views_locked(self: &Arc<Self>, widget: &WidgetLoan<'_>, host: &Arc<Host>) -> Result<()> {
        let request = next_update();
        self.finish_update_trace(widget, "Widget update received")?;
        let (id, masked) = {
            let mut fields = widget.fields.lock();
            fields.update_sequence_numbers.insert(0, request);
            (fields.id, fields.masked_views.is_some())
        };
        let Some(callbacks) = listening_callback(host) else { return Ok(()); };
        if masked {
            return Err(unpaired("AppWidget effective nonnull RemoteViews is not paired"));
        }
        let args = SomeArgs::obtain();
        args.with_fields(|fields| {
            fields.objects[0] = Some(host.clone());
            fields.objects[1] = Some(Arc::new(callbacks));
            fields.objects[3] = Some(Arc::new(request));
            fields.integers[0] = id;
        });
        self.send_host_message(1, args)
    }
    fn active_widget_host(&self, widget: &WidgetLoan<'_>)
        -> Result<Option<(Arc<Provider>, Arc<Host>, HostCallback)>> {
        let Some(provider) = widget.provider()? else { return Ok(None); };
        if provider.fields.lock().zombie {
            return Ok(None);
        }
        let host = widget.host()?.ok_or_else(throwable::null_pointer_failure)?;
        Ok(listening_callback(&host).map(|callbacks| (provider, host, callbacks)))
    }
    fn send_host_message(self: &Arc<Self>, what: i32, args: Arc<SomeArgs>) -> Result<()> {
        let handler = self.started.lock().callback_handler.clone();
        let handler = handler.ok_or_else(throwable::null_pointer_failure)?;
        // The same original inner Handler acquires its complete service root
        // only for this escaping Message, never through its inward weak field.
        let handler = unsafe { native_framework::native_handler_runtime_owner::handler_with_source_lease(
            handler.into_owned_native_handle(), native_framework::native_application_abi::SourceLease::Rust(self.clone())) };
        let handler = unsafe { Handler::from_owned_native_handle(handler) };
        let message = native_framework::native_message::ObtainedMessage::obtain();
        message.set_owned_target(Some(handler));
        message.set_what(what);
        message.set_rust_object(Some(args.message_object()));
        message.send_to_target()
    }
    pub(in crate::appwidget_service) unsafe fn dispatch_host_message(&self, what: i32, message: *const std::ffi::c_void) -> Result<()> {
        let object = native_framework::native_message::rust_object(message).ok_or_else(throwable::null_pointer_failure)?;
        let args = SomeArgs::from_message_object(object.as_ref()).ok_or_else(|| unpaired("AppWidget callback obj is not original SomeArgs"))?;
        let (host, callbacks, info, request, id) = args.with_fields(|fields|
            (fields.objects[0].as_ref().and_then(|v| v.clone().downcast::<Host>().ok()),
             fields.objects[1].as_ref().and_then(|v| v.clone().downcast::<HostCallback>().ok()),
             fields.objects[2].as_ref().and_then(|v| v.clone().downcast::<ProviderInfo>().ok()),
             fields.objects[if what == 5 { 2 } else { 3 }].as_ref()
                 .and_then(|v| v.clone().downcast::<i64>().ok()).map(|value| *value),
             fields.integers[0]));
        let host = host.ok_or_else(throwable::null_pointer_failure)?;
        let callbacks = callbacks.ok_or_else(throwable::null_pointer_failure)?;
        if what != 3 && request.is_none() {
            return Err(throwable::null_pointer_failure());
        }
        // Original CallbackHandler clears/pools SomeArgs before the Binder call.
        args.recycle()?;
        let result = match what {
            1 => callbacks.update_app_widget(id, None),
            2 => callbacks.provider_changed(id, info.map(|value| (*value).clone())),
            3 => callbacks.providers_changed(),
            5 => callbacks.app_widget_removed(id),
            _ => unreachable!("only scheduled host messages reach this handler"),
        };
        match result {
            Ok(()) => {
                if let Some(request) = request {
                    host.fields.lock().last_widget_update_sequence_no = request;
                }
            },
            Err(original) if native_framework::native_binder_death::is_remote_callback_failure(&original) => {
                let _lock = self.lock.enter();
                let id = host.fields.lock().id.clone();
                let mut message = format!("Widget host dead: HostId{{user:{}, app:{}, hostId:{}, pkg:",
                    id.uid / 100_000, id.uid % 100_000, id.id).to_utf16_vec();
                message.extend(id.package.unwrap_or_else(|| "null".to_utf16_vec()));
                message.push('}' as u16);
                self.log_exception_units(6, &message, &original)?;
                let retired = host.fields.lock().callbacks.take();
                drop(retired);
            },
            Err(original) => return Err(original),
        }
        Ok(())
    }
}
fn listening_callback(host: &Host) -> Option<HostCallback> {
    let fields = host.fields.lock();
    if fields.zombie { return None; }
    fields.callbacks.clone()
}

fn remove_membership(host: &Host, widget: &Arc<Widget>) {
    let retired = {
        let mut fields = host.fields.lock();
        fields.widgets.iter().position(|entry| Arc::ptr_eq(entry, widget))
            .map(|index| fields.widgets.remove(index))
    };
    drop(retired);
}
