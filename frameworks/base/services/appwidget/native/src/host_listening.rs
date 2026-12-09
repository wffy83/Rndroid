// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AppWidgetServiceImpl Host/listening operations on the same mLock graph.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::appwidget_service::{service_impl::{AppWidgetServiceImpl, Result, utf8}, service_state::{Host, HostId}};
use native_framework::{native_appwidget_manager_client::{host_binder::IAppWidgetHost,
    pending_host_update::{PendingHostUpdate, PendingUpdates}},
    native_binder_failure_sdk as failures,
    native_binder_process::{calling_uid, BinderCallingIdentity},
    native_handler_runtime::CallbackFailure, native_throwable_sdk as throwable};
use std::{collections::BTreeMap, sync::{Arc, atomic::{AtomicI64, Ordering}}};

// Original AppWidgetServiceImpl class-static AtomicLong; shared across its Host objects.
pub(in crate::appwidget_service) static UPDATE_COUNTER: AtomicI64 = AtomicI64::new(0);
pub(in crate::appwidget_service) fn next_update() -> i64 { UPDATE_COUNTER.fetch_add(1, Ordering::SeqCst).wrapping_add(1) }
fn unpaired(message: &str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message))
}
impl AppWidgetServiceImpl {
    pub(in crate::appwidget_service) fn enforce_host_package(&self, package: Option<&[u16]>) -> Result<()> {
        let appops = self.started.lock().appops.clone().ok_or_else(throwable::null_pointer_failure)?;
        let package = package.map(utf8).transpose()?;
        appops.check_package_string(calling_uid() as i32, package.as_deref())
            .map_err(|original| failures::status_to_callback_failure(original.into_status()))
    }
    fn is_instant_host_package(&self, package: Option<&[u16]>, user: i32) -> Result<bool> {
        let _identity = BinderCallingIdentity::clear();
        let package = package.ok_or_else(|| unpaired("Package isInstantApp nullable String is not paired"))?;
        match self.package_manager()?.is_instant_package(&utf8(package)?, user) {
            Ok(value) => Ok(value),
            Err(original) if native_framework::native_binder_death::is_remote_aidl_exception_status(&original) => Ok(false),
            Err(original) => Err(failures::status_to_callback_failure(original)),
        }
    }
    fn lookup_host_locked(&self, id: &HostId) -> Option<Arc<Host>> {
        self.state.lock().hosts.iter().find(|host| host.fields.lock().id == *id).cloned()
    }
    fn lookup_or_add_host_locked(&self, id: HostId) -> Arc<Host> {
        if let Some(host) = self.lookup_host_locked(&id) { return host; }
        let host = Host::new(id, false, -1);
        self.state.lock().hosts.push(host.clone());
        host
    }
    pub(in crate::appwidget_service) fn prune_host_locked(&self, host: &Arc<Host>) {
        let prune = { let fields = host.fields.lock(); fields.widgets.is_empty() && fields.callbacks.is_none() };
        if prune { self.state.lock().hosts.retain(|entry| !Arc::ptr_eq(entry, host)); }
    }
    pub(in crate::appwidget_service) fn start_listening(&self, callbacks: Option<binder::Strong<dyn IAppWidgetHost>>,
        package: Option<&[u16]>, host_id: i32, ids: Option<&[i32]>) -> Result<PendingUpdates> {
        let user = calling_uid() as i32 / 100_000;
        self.enforce_host_package(package)?;
        let _lock = self.lock.enter();
        if self.is_instant_host_package(package, user)? {
            self.log(5, &format!("Instant package {} cannot host app widgets", utf8(package.unwrap())?))?;
            return Ok(Some(Vec::new()));
        }
        self.ensure_group_loaded_locked(user, true)?;
        let host = self.lookup_or_add_host_locked(HostId { uid: calling_uid() as i32,
            id: host_id, package: package.map(<[u16]>::to_vec) });
        let retired = std::mem::replace(&mut host.fields.lock().callbacks, callbacks);
        drop(retired); // no storage borrow spans the old Binder's final release
        let update_sequence = next_update();
        // Original appWidgetIds.length occurs after host/callback assignment and increment.
        let ids = ids.ok_or_else(|| throwable::null_pointer_message(Some(
            &"Attempt to get length of null array".to_utf16_vec())))?;
        let mut updates = Vec::with_capacity(ids.len());
        let mut pending = BTreeMap::new();
        for id in ids {
            pending.clear();
            self.pending_for_id_locked(&host, *id, &mut pending)?;
            updates.extend(pending.values().cloned());
        }
        host.fields.lock().last_widget_update_sequence_no = update_sequence;
        Ok(Some(updates))
    }
    fn pending_for_id_locked(&self, host: &Arc<Host>, id: i32,
        updates: &mut BTreeMap<i64, Arc<PendingHostUpdate>>) -> Result<()> {
        let sequence = host.fields.lock().last_widget_update_sequence_no;
        let count = host.fields.lock().widgets.len();
        for index in 0..count {
            let widget = host.fields.lock().widgets[index].clone();
            let widget = self.widget_loan(widget)?;
            if widget.fields.lock().id != id { continue; }
            let keys = widget.fields.lock().update_sequence_numbers.keys().rev().copied().collect::<Vec<_>>();
            for key in keys {
                let request = widget.fields.lock().update_sequence_numbers[&key];
                if request <= sequence { continue; }
                let update = match key {
                    1 => {
                        let provider = widget.provider()?.ok_or_else(throwable::null_pointer_failure)?;
                        PendingHostUpdate::provider_changed(id, self.provider_info_locked(&provider)?)
                    },
                    0 => {
                        let present = { let fields = widget.fields.lock();
                            fields.masked_views.is_some() || fields.views.is_some() };
                        if present { return Err(unpaired("AppWidget effective nonnull RemoteViews is not paired")); }
                        PendingHostUpdate::views(id, None)
                    },
                    view => PendingHostUpdate::view_data_changed(id, view),
                };
                updates.insert(request, update);
            }
            return Ok(());
        }
        updates.insert(sequence, PendingHostUpdate::removed(id));
        Ok(())
    }
    pub(in crate::appwidget_service) fn stop_listening(&self, package: Option<&[u16]>, host_id: i32) -> Result<()> {
        let user = calling_uid() as i32 / 100_000;
        self.enforce_host_package(package)?;
        let _lock = self.lock.enter();
        self.ensure_group_loaded_locked(user, false)?;
        let host = self.lookup_host_locked(&HostId { uid: calling_uid() as i32,
            id: host_id, package: package.map(<[u16]>::to_vec) });
        if let Some(host) = host {
            let retired = host.fields.lock().callbacks.take();
            drop(retired);
            self.prune_host_locked(&host);
            self.host_visibility_locked(&host)?;
        }
        Ok(())
    }
    pub(in crate::appwidget_service) fn set_app_widget_hidden(&self, package: Option<&[u16]>, host_id: i32) -> Result<()> {
        let user = calling_uid() as i32 / 100_000;
        self.enforce_host_package(package)?;
        let _lock = self.lock.enter();
        self.ensure_group_loaded_locked(user, false)?;
        let host = self.lookup_host_locked(&HostId { uid: calling_uid() as i32,
            id: host_id, package: package.map(<[u16]>::to_vec) });
        if let Some(host) = host { self.host_visibility_locked(&host)?; }
        // Unlike stopListening, shared Quickstep's hide must neither clear its
        // callbacks nor prune the Host shared by the other live holders.
        Ok(())
    }
    pub(in crate::appwidget_service) fn app_widget_ids_for_host(&self, package: Option<&[u16]>, host_id: i32)
        -> Result<Option<Vec<i32>>> {
        let user = calling_uid() as i32 / 100_000;
        self.enforce_host_package(package)?;
        let _lock = self.lock.enter();
        self.ensure_group_loaded_locked(user, true)?;
        let host = self.lookup_host_locked(&HostId { uid: calling_uid() as i32,
            id: host_id, package: package.map(<[u16]>::to_vec) });
        let mut ids = Vec::new();
        if let Some(host) = host {
            let count = host.fields.lock().widgets.len();
            for index in 0..count {
                let widget = host.fields.lock().widgets[index].clone();
                let widget = self.widget_loan(widget)?;
                ids.push(widget.fields.lock().id);
            }
        }
        // The original authority returns a real non-null int[], including no
        // matching Host. Keep wire nullability for other service implementations.
        Ok(Some(ids))
    }
    fn host_visibility_locked(&self, host: &Arc<Host>) -> Result<()> {
            let mut uids = BTreeMap::new();
            let count = host.fields.lock().widgets.len();
            for index in (0..count).rev() {
                let widget = host.fields.lock().widgets[index].clone();
                let widget = self.widget_loan(widget)?;
                let provider = widget.provider()?;
                if let Some(provider) = provider {
                    let id = provider.fields.lock().id.clone();
                    uids.insert(id.uid as u32, utf8(id.component.package_utf16())?);
                } else {
                    let message = format!("Widget with no provider {}", self.widget_text(&widget)?);
                    native_framework::native_log_output::debug_nullable(
                        native_framework::native_log_output::SYSTEM,
                        Some(&"AppWidgetServiceHost".to_utf16_vec()),
                        Some(&message.to_utf16_vec()))?;
                }
            }
            let appops = self.started.lock().appops_internal.clone().ok_or_else(throwable::null_pointer_failure)?;
            appops.update_app_widget_visibility(&uids, false).map_err(|original| match original {
                native_framework::native_appops_manager_internal_client::CallError::Android(original) =>
                    failures::status_to_callback_failure(original),
                original => CallbackFailure::new(original),
            })?;
        Ok(())
    }
}
