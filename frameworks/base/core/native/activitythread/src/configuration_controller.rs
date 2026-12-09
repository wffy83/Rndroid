// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The reached local ConfigurationChangeItem transaction on ActivityThread's existing H.

#[cfg(native_framework_libcore)]
use crate::native_trace_client;
use super::{application_publication, fatal, lock_unpoisoned, ActivityThreadDispatcher};
#[cfg(native_framework_libcore)]
use crate::native_display_metrics_value;
use crate::native_configuration::{Configuration,ConfigurationFieldAccess,ConfigurationValueFields,copy_value_from_fields_original,
    diff_field_sources_original,set_to_fields_original,update_from_field_sources_original};
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;
use crate::native_default_compatibility_info_client::CompatibilityInfo;

const CONFIG_LOCALE: u32 = 4;
extern "C" {
    fn native_hwui_send_device_density_for_debugging(density_dpi: i32);
    fn native_hwui_free_text_layout_caches();
    fn native_bitmap_set_default_density(density_dpi: i32);
}

#[derive(Default)]
pub(super) struct State {
    pending: Option<Arc<dyn ConfigurationFieldAccess+Send+Sync>>,
    current: Option<Configuration>,
    compat: Option<Configuration>,
    // ActivityThread.mLastReportedDeviceId initializes to Context.DEVICE_ID_DEFAULT.
    last_device_id: i32,
}

impl State {
    pub(super) fn compat_configuration(&self) -> Option<Configuration> { self.compat.clone() }

    pub(super) fn configuration(&self) -> Option<Configuration> { self.current.clone() }

    pub(super) fn last_reported_device_id(&self) -> i32 { self.last_device_id }
}

// Original ConfigurationChangeItem fields, retained by this one selected
// no-token/no-lifecycle transaction on H. This is not a second queue protocol.
pub(super) struct ConfigurationChangeItem { fields:std::sync::Mutex<ConfigurationChangeFields> }
struct ConfigurationChangeFields { configuration:Option<Arc<dyn ConfigurationFieldAccess+Send+Sync>>,device_id:i32 }
impl ConfigurationChangeItem {
    pub(super) fn obtain(configuration:Arc<dyn ConfigurationFieldAccess+Send+Sync>,device_id:i32)->Self{
        Self{fields:std::sync::Mutex::new(ConfigurationChangeFields{configuration:Some(configuration),device_id})}
    }
    pub(super) fn pre_execute(&self,client:&ActivityThreadDispatcher)->Result<(),CallbackFailure>{
        let configuration={lock_unpoisoned(&self.fields).configuration.clone()}
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        apply_override_to_configuration(&configuration)?;
        client.pre_execute_configuration_change(configuration)
    }
    pub(super) fn execute(&self,client:&ActivityThreadDispatcher)->Result<(),CallbackFailure>{
        let configuration={lock_unpoisoned(&self.fields).configuration.clone()}
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let device_id=lock_unpoisoned(&self.fields).device_id;
        client.handle_configuration_transaction(configuration,device_id)
    }
    pub(super) fn recycle(&self){
        // Original ConfigurationChangeItem.recycle: null configuration first,
        // then restore default device id. Final root release is outside storage.
        let retired={lock_unpoisoned(&self.fields).configuration.take()};drop(retired);
        lock_unpoisoned(&self.fields).device_id=0;
    }
}

#[derive(Clone,Copy)]
enum ControllerConfigurationMember { Current, Compat }
struct ControllerConfigurationFields<'a> { owner:&'a ActivityThreadDispatcher, member:ControllerConfigurationMember }
impl ConfigurationFieldAccess for ControllerConfigurationFields<'_> {
    fn with_configuration_fields(&self,visit:&mut dyn FnMut(&mut Configuration))->Result<(),CallbackFailure>{
        let found={
            let mut state=lock_unpoisoned(&self.owner.configuration_controller);
            let value=match self.member {ControllerConfigurationMember::Current=>state.current.as_mut(),ControllerConfigurationMember::Compat=>state.compat.as_mut()};
            if let Some(value)=value {visit(value);true}else{false}
        };
        if found {Ok(())}else{Err(native_throwable_sdk::null_pointer_failure())}
    }
}
fn read_fields<T>(source:&dyn ConfigurationFieldAccess,mut read:impl FnMut(&mut Configuration)->T)->Result<T,CallbackFailure>{
    let mut result=None;source.with_configuration_fields(&mut|fields|result=Some(read(fields)))?;
    result.ok_or_else(||CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,"Configuration source omitted its synchronous field visit")))
}

/// ConfigurationChangeItem.preExecute's original compatibility mutation on the same object.
pub(super) fn apply_override_to_configuration(source:&Arc<dyn ConfigurationFieldAccess+Send+Sync>)->Result<(),CallbackFailure>{
    let result=if let Some(scale)=crate::native_default_compatibility_info_client::configuration_override_scale_if_needed(){
        // The reused body only changes these actual primitive/Rect fields; no owner calls occur during this visit.
        source.with_configuration_fields(&mut|fields|crate::native_default_compatibility_info_client::scale_configuration(scale,fields))
    }else{Ok(())};
    result
}

fn is_other_seq_newer(current: i32, incoming: i32) -> bool {
    if current == 0 || incoming == 0 { return true; }
    let diff = incoming.wrapping_sub(current);
    // Java Math.abs(Integer.MIN_VALUE) stays negative; widening it changes seq selection.
    if diff.wrapping_abs() > 0x1000_0000 { diff < 0 } else { diff > 0 }
}

impl ActivityThreadDispatcher {
    pub(super) fn update_configuration_before_relaunch(&self, created: Configuration)
        -> Result<i32, CallbackFailure> {
        let (pending, current) = crate::native_resources_manager::with_object_monitor(|| {
            let mut state = lock_unpoisoned(&self.configuration_controller);
            Ok::<_, CallbackFailure>((state.pending.take(), state.current.clone()))
        })?;
        let prefer_created = current.as_ref().is_none_or(|current|
            is_other_seq_newer(created.seq, current.seq) && current.diff(&created) != 0);
        let should_apply_created = if prefer_created {
            match pending.as_ref() {
                None => true,
                Some(pending) => is_other_seq_newer(created.seq, read_fields(pending.as_ref(), |config| config.seq)?),
            }
        } else { false };
        let changed = if should_apply_created {
            Some(Arc::new(crate::native_configuration::ConfigurationReference::from_value(created))
                as Arc<dyn ConfigurationFieldAccess + Send + Sync>)
        } else { pending };
        if let Some(configuration) = changed {
            self.update_default_density(read_fields(configuration.as_ref(), |config| config.density_dpi)?);
            self.handle_configuration_changed_nullable(Some(configuration))?;
        }
        Ok(lock_unpoisoned(&self.configuration_controller).last_reported_device_id())
    }

    // The bind-time current copy precedes Profiler; compat is created at applyCompatConfiguration.
    pub(super) fn set_bind_configuration(&self,configuration:&mut Configuration,
        compatibility:CompatibilityInfo)->Result<(),CallbackFailure>{
        // Original new Configuration(data.config); no controller storage loan
        // spans the source fix-up, Locale clone, or WindowConfiguration operation.
        let value=copy_value_from_fields_original(&ConfigurationValueFields::new(configuration))?;
        let retired={lock_unpoisoned(&self.configuration_controller).current.replace(value)};
        drop(retired);
        lock_unpoisoned(&self.state).compatibility_info=Some(compatibility);
        Ok(())
    }

    /// Original bind application applies its actual compatibility before package loading.
    pub(super) fn apply_bind_configuration_to_resources(&self, config: &Configuration,
        compatibility: &CompatibilityInfo) -> Result<(), native_handler_runtime::CallbackFailure> {
        crate::native_resources_manager::with_object_monitor(|| {
            crate::native_resources_manager::apply_configuration_to_resources_with_compatibility(
                config, Some(compatibility),
                crate::native_system_resources::update_configuration_if_initialized_with_compatibility,
                || { super::context::application_package_manager_configuration_changed(); Ok(()) })?;
            lock_unpoisoned(&self.state).current_default_display_dpi = config.density_dpi;
            self.apply_compat_configuration_original()?;
            Ok(())
        })
    }

    /// Original density compatibility guard is derived from the actual ApplicationInfo flags.
    pub(super) fn initialize_bound_application_density(&self, flags: u32, density_dpi: i32) {
        if flags & 0x2000 == 0 {
            lock_unpoisoned(&self.state).density_compat_mode = true;
            unsafe { native_bitmap_set_default_density(160); }
        }
        self.update_default_density(density_dpi);
    }

    fn update_default_density(&self, density_dpi: i32) {
        // Compare the shared mutable DisplayMetrics.DENSITY_DEVICE, not the bind-time DPI.
        if !lock_unpoisoned(&self.state).density_compat_mode && density_dpi != 0
            && density_dpi != native_display_metrics_value::DisplayMetrics::default().density_dpi {
            native_display_metrics_value::set_device_density(density_dpi);
            unsafe { native_bitmap_set_default_density(density_dpi); }
        }
    }

    /// ConfigurationChangeItem.preExecute invokes updatePendingConfiguration synchronously
    /// before ApplicationThread.scheduleTransaction posts EXECUTE_TRANSACTION to H.
    pub(super) fn pre_execute_configuration_change(&self,config:Arc<dyn ConfigurationFieldAccess+Send+Sync>)
        ->Result<(),CallbackFailure>{
        let result=crate::native_resources_manager::with_object_monitor(||->Result<(),CallbackFailure>{
            let pending={lock_unpoisoned(&self.configuration_controller).pending.clone()};
            let newer=match pending.as_ref(){
                Some(pending)=>is_other_seq_newer(read_fields(pending.as_ref(),|fields|fields.seq)?,read_fields(config.as_ref(),|fields|fields.seq)?),
                None=>true,
            };
            if newer {
                let retired={lock_unpoisoned(&self.configuration_controller).pending.replace(config.clone())};
                drop(retired);
            }
            Ok(())
        });
        result
    }

    fn controller_configuration_fields(&self,member:ControllerConfigurationMember)->ControllerConfigurationFields<'_>{
        ControllerConfigurationFields{owner:self,member}
    }
    fn apply_compat_configuration_original(&self)->Result<ControllerConfigurationMember,CallbackFailure>{
        let current=self.controller_configuration_fields(ControllerConfigurationMember::Current);
        let density=read_fields(&current,|fields|fields.density_dpi)?;
        if lock_unpoisoned(&self.configuration_controller).compat.is_none(){
            // This is the original explicit new Configuration(), not a copied parent source.
            let value=Configuration::default();
            lock_unpoisoned(&self.configuration_controller).compat=Some(value);
        }
        let compat=self.controller_configuration_fields(ControllerConfigurationMember::Compat);
        set_to_fields_original(&compat,&current)?;
        let adjusted=crate::native_resources_manager::apply_compat_configuration_from_fields(density,&compat)?;
        Ok(if adjusted{ControllerConfigurationMember::Compat}else{ControllerConfigurationMember::Current})
    }

    /// ActivityThread.applyConfigurationToResources, used synchronously by ATMS and again by
    /// ConfigurationController when the queued client transaction reaches this same H.
    pub(super) fn apply_configuration_to_resources(&self, config: &Configuration)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        crate::native_resources_manager::with_object_monitor(|| {
            crate::native_resources_manager::apply_configuration_to_resources_with_compatibility(
                config, None,
                crate::native_system_resources::update_configuration_if_initialized_with_compatibility,
                || { super::context::application_package_manager_configuration_changed(); Ok(()) },
            )
        })?;
        Ok(())
    }

    pub(super) fn apply_configuration_to_resources_from_fields(&self,config:&dyn ConfigurationFieldAccess)->Result<(),CallbackFailure>{
        crate::native_resources_manager::with_object_monitor(||{
            crate::native_resources_manager::apply_configuration_to_resources_from_fields(config,None,
                crate::native_system_resources::update_configuration_if_initialized_with_compatibility,
                ||{super::context::application_package_manager_configuration_changed();Ok(())})
        })?;
        Ok(())
    }

    /// ClientTransaction.executeCallbacks invokes this on ActivityThread's existing main H.
    pub(super) fn handle_configuration_transaction(&self,config:Arc<dyn ConfigurationFieldAccess+Send+Sync>,device_id:i32)
        ->Result<(),CallbackFailure>{
        native_trace_client::trace_begin(native_trace_client::TAG_ACTIVITY_MANAGER,Some("configChanged"));
        self.handle_configuration_changed_nullable(Some(config))?;
        native_trace_client::trace_end(native_trace_client::TAG_ACTIVITY_MANAGER);
        let changed={
            let mut state=lock_unpoisoned(&self.configuration_controller);
            if device_id == -1 || device_id == state.last_device_id{false}
            else{state.last_device_id=device_id;true}
        };
        if !changed{return Ok(());}
        fatal("ActivityThread.updateDeviceIdForNonUIContexts","non-default WPC device association is unpaired");
    }

    /// Launch's original handleConfigurationChanged(null, null). Null does not
    /// bypass theme evaluation or the original pending-config selection/clear.
    pub(super) fn handle_configuration_changed_for_launch(&self)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.handle_configuration_changed_nullable(None)
    }

    pub(super) fn configuration_after_launch(&self)
        -> Result<Configuration, native_handler_runtime::CallbackFailure> {
        lock_unpoisoned(&self.configuration_controller).configuration()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(super) fn update_device_id_for_non_ui_contexts_for_launch(&self, device_id: i32)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        // Original invalid/equal guards are before every Context or service read. The
        // Supervisor's default-display producer sends DEVICE_ID_DEFAULT, not a guessed
        // fallback on a failed VDM query. A changed ID commits before the later traversal.
        let changed = {
            let mut state = lock_unpoisoned(&self.configuration_controller);
            if device_id == -1 || device_id == state.last_device_id { false }
            else { state.last_device_id = device_id; true }
        };
        if !changed { return Ok(()); }
        Err(native_handler_runtime::CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "ActivityThread changed device ID: actual Application/Service Context updateDeviceId traversal is not paired")))
    }

    fn handle_configuration_changed_nullable(&self, mut config: Option<Arc<dyn ConfigurationFieldAccess+Send+Sync>>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        fn boundary(message: impl Into<String>) -> native_handler_runtime::CallbackFailure {
            native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported, message.into()))
        }
        // ConfigurationController reads both themes before entering ResourcesManager's object
        // monitor. Host has initialized the system and default System UI Context themes.
        let system_theme = self.system_context()?.get_theme_classified()?;
        let ui_context = {
            let monitor = self.system_contexts.lock();
            let context = monitor.borrow().get(&0).cloned();
            context
        };
        let ui_theme = ui_context.map(|context| context.get_theme_classified()).transpose()?;

        let outcome = crate::native_resources_manager::with_object_monitor(
            || -> Result<Option<(ControllerConfigurationMember, u32, bool)>, native_handler_runtime::CallbackFailure> {
            let pending={lock_unpoisoned(&self.configuration_controller).pending.clone()};
            if let Some(pending)=pending {
                let newer=match config.as_ref(){
                    Some(config)=>is_other_seq_newer(read_fields(pending.as_ref(),|fields|fields.seq)?,read_fields(config.as_ref(),|fields|fields.seq)?),
                    None=>false,
                };
                if !newer {
                    config=Some(pending);
                    self.update_default_density(read_fields(config.as_ref().expect("assigned pending").as_ref(),|fields|fields.density_dpi)?);
                }
                // Clear after density, not before source getters/callbacks can fail.
                let retired={lock_unpoisoned(&self.configuration_controller).pending.take()};drop(retired);
            }
            let Some(config)=config.as_ref() else{return Ok(None);};
            let current_exists={lock_unpoisoned(&self.configuration_controller).current.is_some()};
            let equivalent=current_exists && diff_field_sources_original(
                &self.controller_configuration_fields(ControllerConfigurationMember::Current),config.as_ref(),false,true)? == 0;

            // Application.getResources evaluates this already-published system application's
            // retained Resources before ResourcesManager.applyConfigurationToResources.
            let (application, _context) = application_publication::initial()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let application = application.activity_application();
            let _app_resources = application.application_resources()?;
            crate::native_resources_manager::apply_configuration_to_resources_from_fields(
                config.as_ref(), None,
                crate::native_system_resources::update_configuration_if_initialized_with_compatibility,
                || { super::context::application_package_manager_configuration_changed(); Ok(()) },
            )?;

            // Invoke the original virtual getter after RM applies. Retain its
            // actual nullable returned Application while invoking that object's
            // Resources getter, not `app` or the first getter's Resources result.
            let application_context = unsafe { application.application_context()? }
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let app_resources = application_context.application_resources()?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let app_config = unsafe { crate::native_system_resources::reference_configuration(
                app_resources.borrowed_handle()) }.map_err(|mut error| {
                if let Some(original) = error.original.take() {
                    native_binder_failure_sdk::status_to_callback_failure(
                        binder::Status::from(binder::StatusCode::UNKNOWN_ERROR)
                            .with_local_exception(original))
                } else { native_handler_runtime::CallbackFailure::new(error) }
            })?;
            let preferred = app_config.locales.first_locale()
                .ok_or_else(|| boundary("Application resources have no first Locale"))?;
            let manager_config = crate::native_resources_manager::configuration();
            manager_config.locales.set_default_for_preferred(&preferred)?;

            if lock_unpoisoned(&self.configuration_controller).current.is_none(){
                let value=Configuration::default();
                lock_unpoisoned(&self.configuration_controller).current=Some(value);
            }
            let current=self.controller_configuration_fields(ControllerConfigurationMember::Current);
            if !is_other_seq_newer(read_fields(&current,|fields|fields.seq)?,read_fields(config.as_ref(),|fields|fields.seq)?){return Ok(None);}
            let diff=update_from_field_sources_original(&current,config.as_ref(),true)?;
            let callback_configuration=self.apply_compat_configuration_original()?;
            let callback_fields=self.controller_configuration_fields(callback_configuration);
            unsafe{native_hwui_send_device_density_for_debugging(read_fields(&callback_fields,|fields|fields.density_dpi)?)};
            if system_theme.changing_configurations() & diff != 0 {
                system_theme.rebase()?;
            }
            if let Some(theme) = ui_theme {
                if theme.changing_configurations() & diff != 0 { theme.rebase()?; }
            }
            Ok(Some((callback_configuration, diff, equivalent)))
            },
        );
        let outcome=outcome?;

        let Some((config_member, diff, equivalent)) = outcome else { return Ok(()); };
        let config_fields=self.controller_configuration_fields(config_member);
        // collectComponentCallbacks(false) holds ResourcesManager while taking the Application
        // and Service references, then releases it before taking local Providers under their
        // separate owner lock. Each reference remains strong through the callback loop.
        let (applications, services) = crate::native_resources_manager::with_object_monitor(|| {
            // WindowProviderService receives its original token configuration,
            // not the process-wide ConfigurationController notification. The
            // resident constructor capability classifies the actual object;
            // its manifest/class-name string is not an instanceof substitute.
            (application_publication::all(), self.service_callbacks().into_iter()
                .filter(|service| service.abstract_input_method.is_none()).collect::<Vec<_>>())
        });
        let providers = self.local_provider_callbacks();
        if diff & CONFIG_LOCALE != 0 { unsafe { native_hwui_free_text_layout_caches() } }
        if !equivalent {
            for application in applications {
                let config=read_fields(&config_fields,|fields|fields.clone())?;
                application.on_configuration_changed(&config).map_err(boundary)?;
            }
            for service in services {
                let config=read_fields(&config_fields,|fields|fields.clone())?;
                // Retain the per-callback snapshot already selected by this loop.
                let configuration = crate::native_configuration::ConfigurationReference::from_value(config)
                    .sdk_reference();
                lock_unpoisoned(&service.instance).on_configuration_changed(&configuration)
                    .map_err(boundary)?;
            }
            for provider in providers {
                let config=read_fields(&config_fields,|fields|fields.clone())?;
                lock_unpoisoned(&provider).on_configuration_changed(&config).map_err(boundary)?;
            }
        }
        Ok(())
    }
}
