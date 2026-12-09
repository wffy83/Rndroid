// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original TextServicesManagerService cold authority and per-user mLock.

use crate::textservices::{data::TextServicesData, lock, null, Result};
use native_framework::{
    native_activity_thread_runtime::{
        BroadcastDelivery, BroadcastPendingResult, NativeBroadcastReceiver,
        NativeBroadcastReceiverObject, ReceiverCallbackError,
    },
    native_context_impl::{NativeApplicationContext, NativeContextUserManager},
    native_intent::Intent,
    native_package_monitor::{
        PackageCallbacks, PackageEvents, PackageMonitorContext, PackageMonitorRegistration,
    },
    native_sparse_array::ResidentSparseArray,
    native_spell_checker_info::SpellCheckerInfo,
};
use native_monitor_client::Monitor;
use std::sync::{Arc, Mutex, Weak};
const MONITOR_CLASS: &str =
    "com.android.server.textservices.TextServicesManagerService$TextServicesMonitor";

pub(super) struct TextServicesManagerService {
    pub(super) context: NativeApplicationContext,
    monitor: Monitor,
    user_data: ResidentSparseArray,
    _user_manager: Option<NativeContextUserManager>,
    monitor_member: Mutex<Option<MonitorMember>>,
}
struct MonitorMember {
    _receiver: NativeBroadcastReceiverObject,
    _registration: Arc<PackageMonitorRegistration>,
}
impl TextServicesManagerService {
    pub(super) fn new(context: NativeApplicationContext) -> Result<Arc<Self>> {
        let user_data = ResidentSparseArray::new();
        let lock_monitor = Monitor::new();
        let user_manager = context
            .user_manager()
            .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)?;
        let owner = Arc::new(Self {
            context,
            monitor: lock_monitor,
            user_data,
            _user_manager: user_manager,
            monitor_member: Mutex::new(None),
        });
        let registration = Arc::new(PackageMonitorRegistration::new(
            native_framework::native_process_uid::my_uid() as u32,
        ));
        // Same permanent services.jar allocation and ordinary strong Rust fields.
        // Only the actual LoadedApk Record/Args publication strengthens this
        // implicit enclosing edge; the original member and callback stay inward.
        let monitor = unsafe {
            NativeBroadcastReceiverObject::new_with_resident_owner(
                MONITOR_CLASS,
                &owner,
                Box::new(TextServicesMonitor {
                    owner: Arc::downgrade(&owner),
                    events: PackageEvents::new(),
                }),
            )
        };
        *lock(&owner.monitor_member) = Some(MonitorMember {
            _receiver: monitor.clone(),
            _registration: registration.clone(),
        });
        // register(context,null,ALL,true): original null Handler chooses the
        // shared BackgroundThread here, not the constructor's MAIN queue.
        let handler =
            native_framework::native_background_thread::BackgroundThread::process_shared()
                .map_err(native_framework::native_handler_runtime::callback_failure_from_io)?
                .handler();
        let context = PackageMonitorContext {
            application_context: owner.context.clone(),
            package_name: owner.context.package_name(),
            feature_id: owner.context.attribution_tag().map(str::to_owned),
            user_id: owner.context.registration_user_id(),
        };
        registration.register_object_in_context(
            &context,
            MONITOR_CLASS,
            &monitor,
            &handler,
            Some(-1),
            true,
        )?;
        Ok(owner)
    }
    fn data(&self, user: i32) -> Option<Arc<TextServicesData>> {
        self.user_data
            .get(user)
            .map(|value| unsafe { TextServicesData::from_reference(value.as_reference()) })
    }
    pub(super) fn current_for_user(&self, user: i32) -> Result<Option<Arc<SpellCheckerInfo>>> {
        let _monitor = self.monitor.enter();
        self.data(user).map_or(Ok(None), |data| data.current())
    }
    pub(super) fn unlock(&self, user: i32) -> Result<()> {
        let _monitor = self.monitor.enter();
        let data = match self.data(user) {
            Some(data) => data,
            None => {
                let data = TextServicesData::new(user, &self.context)?;
                let reference = data.reference();
                unsafe {
                    self.user_data.put(user, &reference)?;
                }
                data
            }
        };
        data.initialize()?;
        if data.current()?.is_none() {
            let selected = self.find_available(None, &data)?;
            self.set_current(selected.as_deref(), &data)?;
        }
        Ok(())
    }
    pub(super) fn stop(&self, user: i32) -> Result<()> {
        let _monitor = self.monitor.enter();
        let Some(data)=self.data(user)else{return Ok(());};
        data.unbind_all()?;
        self.user_data.remove(user);
        Ok(())
    }
    fn set_current(&self, info: Option<&SpellCheckerInfo>, data: &TextServicesData) -> Result<()> {
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        data.set_current(info)
    }
    fn find_available(
        &self,
        preferred: Option<&str>,
        data: &TextServicesData,
    ) -> Result<Option<Arc<SpellCheckerInfo>>> {
        let list = data.available_system()?;
        let count = list.size()?;
        if count == 0 {
            crate::textservices::warn("no available spell checker services found")?;
            return Ok(None);
        }
        let get = |index| -> Result<Arc<SpellCheckerInfo>> {
            unsafe {
                let value = list.get_resident(index)?.ok_or_else(null)?;
                SpellCheckerInfo::from_reference(value.as_reference())
            }
        };
        if let Some(preferred) = preferred {
            for index in 0..count {
                let info = get(index)?;
                if info.package_name() == preferred {
                    return Ok(Some(info));
                }
            }
        }
        let resources = self
            .context
            .context_resources()
            .map_err(|error| error.into_callback_failure())?
            .ok_or_else(null)?;
        let configuration = resources.configuration()?;
        let system = configuration.locale();
        for locale in crate::textservices::locale_utils::suitable(system.as_ref())? {
            for index in 0..count {
                let info = get(index)?;
                for subtype_index in 0..info.subtype_count()? {
                    let subtype = info.subtype_at(subtype_index)?;
                    let subtype_locale=native_framework::native_input_method_subtype::subtype_locale_utils::construct_locale_from_string(subtype.locale());
                    if subtype_locale.as_ref() == Some(&locale) {
                        return Ok(Some(info));
                    }
                }
            }
        }
        if count > 1 {
            crate::textservices::warn("more than one spell checker service found, picking first")?;
        }
        get(0).map(Some)
    }
    fn packages_changed(&self, state: &PackageEvents) -> Result<()> {
        let user = state.changing_user();
        let _monitor = self.monitor.enter();
        let Some(data)=self.data(user)else{return Ok(());};
        let previous = data.current()?;
        data.initialize()?;
        if !data.enabled()? {
            return Ok(());
        }
        if let Some(previous) = previous {
            let package = previous.package_name();
            if matches!(state.disappearing(package), 2 | 3) {
                let selected = self.find_available(Some(package), &data)?;
                if selected
                    .as_ref()
                    .map_or(true, |selected| selected.id() != previous.id())
                {
                    self.set_current(selected.as_deref(), &data)?;
                }
            }
        } else {
            let selected = self.find_available(None, &data)?;
            self.set_current(selected.as_deref(), &data)?;
        }
        Ok(())
    }
}
struct TextServicesMonitor {
    owner: Weak<TextServicesManagerService>,
    events: PackageEvents,
}
impl NativeBroadcastReceiver for TextServicesMonitor {
    fn on_receive(
        &mut self,
        delivery: &BroadcastDelivery,
        pending: &mut BroadcastPendingResult,
    ) -> std::result::Result<(), ReceiverCallbackError> {
        let owner = self.owner.upgrade().ok_or_else(|| {
            native_framework::native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "original registered TextServicesManagerService owner was retired",
            ))
        })?;
        if let Some(code) = self.events.receive(&delivery.intent, &Callbacks(owner))? {
            let mut result = pending.result();
            result.code = code;
            pending.set_result(result)?;
        }
        Ok(())
    }
}
struct Callbacks(Arc<TextServicesManagerService>);
impl PackageCallbacks for Callbacks {
    fn update_finished(&self, _: &PackageEvents, _: &str, _: i32) -> Result<()> {
        Ok(())
    }
    fn update_started(&self, _: &PackageEvents, _: &str, _: i32) -> Result<()> {
        Ok(())
    }
    fn package_modified(&self, _: &PackageEvents, _: &str) -> Result<()> {
        Ok(())
    }
    fn force_stop(&self, _: &PackageEvents, _: &Intent, _: i32, _: bool) -> Result<bool> {
        Ok(false)
    }
    fn some_changed(&self, state: &PackageEvents) -> Result<()> {
        self.0.packages_changed(state)
    }
}
