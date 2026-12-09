// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/am/CoreSettingsObserver.java
// Copyright (C) 2006-2011 The Android Open Source Project

//! Original CoreSettingsObserver. The Bundle remains its single mutable state;
//! AMS only clones it at bind and forwards it to its actual LRU application threads.

#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::NativeActivityManagerServiceInner;
use crate::native_activity_manager_runtime::NativeActivityManagerSettingsClient;
use native_framework::{native_bundle_object::BundleReference,
    native_content_runtime::{allocate_content_observer_id, ContentObserverServiceEndpoint,
        NativeContentObserverTransport},
    native_context_impl::NativeApplicationContext,
    native_handler_runtime::{CallbackFailure, Handler, HandlerExecutor}};
use native_device_config_read::DeviceConfigInterface;
use native_device_config_system_server::SystemServerDeviceConfig;
use std::sync::{Arc, Weak};
mod schema;
use schema::{DefaultValue, Schema, SettingType};

pub(crate) struct CoreSettingsObserver {
    // The resident reverse edge is inward. Each registered Transport/lambda
    // independently retains the SAME complete AMS until its final callback/drop.
    owner: Weak<NativeActivityManagerServiceInner>,
    settings: NativeActivityManagerSettingsClient,
    config: SystemServerDeviceConfig,
    bundle: BundleReference,
    schema: &'static Schema,
}
impl CoreSettingsObserver {
    pub(crate) fn new(owner: &Arc<NativeActivityManagerServiceInner>,
        context: &NativeApplicationContext, settings: NativeActivityManagerSettingsClient,
        service: &Arc<dyn ContentObserverServiceEndpoint>, config: &SystemServerDeviceConfig,
        (ams_handler, application_main_handler): (&Handler, &Handler), target_sdk: i32)
        -> Result<Arc<Self>, CallbackFailure> {
        let schema = Schema::class_state()?;
        // Original field initializer precedes the context-dependent entry load.
        let bundle = BundleReference::new();
        schema.load_context_entries(context)?;
        let this = Arc::new(Self { owner: Arc::downgrade(owner), settings,
            config: config.clone(), bundle, schema });
        this.begin_observe(service, ams_handler, application_main_handler, target_sdk)?;
        // The constructor has no added AMS synchronized block. A callback's
        // onChange below acquires that original monitor on its original executor.
        this.send_core_settings(owner)?;
        Ok(this)
    }
    pub(crate) fn snapshot(&self) -> Result<BundleReference, CallbackFailure> {
        self.bundle.shallow_copy()
    }
    fn on_change(&self) -> Result<(), CallbackFailure> {
        let owner = self.owner.upgrade().ok_or_else(|| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other, "same registered CoreSettings AMS source required")))?;
        let state = owner.processes.shared_state();
        let _original_ams = state.lock_owner();
        self.send_core_settings(&owner)
    }
    fn begin_observe(self: &Arc<Self>, 
        service: &Arc<dyn ContentObserverServiceEndpoint>, ams_handler: &Handler,
        main: &Handler, target_sdk: i32) -> Result<(), CallbackFailure> {
        let callback = self.clone(); 
        let observer = NativeContentObserverTransport::new_fallible_handler(
            allocate_content_observer_id(), HandlerExecutor::new(ams_handler), Arc::new(move |_| {
                callback.on_change()
            })).map_err(|error| error.into_callback_failure())?;
        for (table, map) in self.schema.tables() {
            map.for_each(&mut|name,_|
                self.settings.register_core_setting_observer(service, observer.clone(), table, name, target_sdk))?;
        }
        // Same Core HashSet membership, used only for original namespace
        // de-duplication. No APP set or fixed fake registration result.
        let namespaces = native_core_oj::native_hash_set::string_set::StringSet::new();
        for entry in self.schema.entries().iter() {
            if !namespaces.contains(Some(entry.namespace.to_utf16_vec())) {
                let callback = self.clone(); 
                let registration = self.config.register_handler_namespace_listener(entry.namespace,
                    HandlerExecutor::new(main), Arc::new(move |_| {
                        callback.on_change()
                    })).map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
                // This is a reference, NOT an RAII subscription. DeviceConfig's
                // static table keeps the accepted lambda if the following add fails.
                drop(registration);
                namespaces.add(Some(entry.namespace.to_utf16_vec()))
                    .map_err(|_| native_framework::native_throwable_sdk::out_of_memory_failure())?;
            }
        }
        Ok(())
    }
    fn send_core_settings(&self, owner: &Arc<NativeActivityManagerServiceInner>)
        -> Result<(), CallbackFailure> {
        for (table, map) in self.schema.tables() {
            map.for_each(&mut|name,kind|{
                let value = self.settings.core_setting_string(table, name)?;
                let Some(value) = value else { self.bundle.remove(Some(name))?; return Ok(()); };
                match kind {
                    kind if kind==SettingType::String as i32 => self.bundle.put_string(Some(name), Some(&value.to_utf16_vec()))?,
                    kind if kind==SettingType::Integer as i32 => {
                        let units = value.to_utf16_vec();
                        let value = native_framework::native_integer::parse_int(Some(&units))?;
                        self.bundle.put_int(Some(name), value)?;
                    }
                    _=>unreachable!("original CoreSettings descriptor type"),
                }
                Ok(())
            })?;
        }
        for entry in self.schema.entries().iter() {
            let failure = native_framework::native_binder_death::failure::status_to_callback_failure;
            match entry.default {
                DefaultValue::Boolean(value) => self.bundle.put_int(Some(entry.key),
                    i32::from(self.config.get_boolean(entry.namespace, entry.flag, value).map_err(failure)?))?,
                DefaultValue::Integer(value) => self.bundle.put_int(Some(entry.key),
                    self.config.get_int(entry.namespace, entry.flag, value).map_err(failure)?)?,
                DefaultValue::Float(value) => self.bundle.put_float(Some(entry.key),
                    self.config.get_float(entry.namespace, entry.flag, value).map_err(failure)?)?,
            }
        }
        owner.on_core_settings_change(&self.bundle)
    }
}
