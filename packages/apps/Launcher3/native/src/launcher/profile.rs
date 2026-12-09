// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Launcher/StatefulActivity configuration and pre-Root listener calls.
//! Registration uses the original Activity facet, before setupViews: neither a
//! RootView nor a synthesized ready state stands in for the listener's `this`.
use super::{Launcher,activity_listener::ActivityListener};
use crate::{celllayout::cell_pos_mapper::CellPosMapper,
    config::feature_flags::FeatureFlags,device_profile::DeviceProfile,
    invariant_device_profile::{InvariantDeviceProfile,OnIdpChangeListener},
    util::display_controller::{DisplayInfoChangeListener,Info,CHANGE_ROTATION}};
use native_configuration_client::Configuration;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

impl Launcher {
    pub(crate) fn dispatch_base_device_profile_changed(&self)->Result<(),CallbackFailure>{
        let profile=self.device_profile()?;self.device_profile_change_listeners.dispatch(&profile)
    }
    pub(crate) fn reapply_ui(&self,cancel:bool)->Result<(),CallbackFailure>{unsafe{
        {
            let root = self.root_view()?.acquire_on_owner()?;
            root.fields().dispatch_insets(root.view())?;
        }
        self.state_manager()?.reapply_state(cancel)
    }}
    fn multi_window_device_profile(&self,_profile:&Arc<DeviceProfile>)->Result<Arc<DeviceProfile>,CallbackFailure>{
        Err(crate::boundary("selected multi-window DeviceProfile builder/window bounds is outside cold Home"))
    }
    fn original_activity_listener(&self)->Result<Arc<ActivityListener>,CallbackFailure>{
        if let Some(listener)=self.activity_listener.borrow().clone(){return Ok(listener);}
        let listener=ActivityListener::new(&self.same_instance()?)?;
        let previous=self.activity_listener.replace(Some(listener.clone()));drop(previous);
        Ok(listener)
    }

    /// BaseDraggingActivity.onCreate's original registration. The separate IDP
    /// add below stays in Launcher.onCreate after initDeviceProfile succeeds.
    pub(crate) fn add_display_change_listener(&self)->Result<(),CallbackFailure>{
        let listener:Arc<dyn DisplayInfoChangeListener>=self.original_activity_listener()?;
        self.class_statics.display_controller(self.application_context())?
            .add_change_listener(Some(listener))
    }
    pub(crate) fn add_idp_change_listener(&self,idp:&InvariantDeviceProfile)
        ->Result<(),CallbackFailure>{
        let listener:Arc<dyn OnIdpChangeListener>=self.original_activity_listener()?;
        idp.add_on_change_listener(Some(listener))
    }

    /// These are separate original onDestroy call sites, not an RAII finally:
    /// the caller preserves super/wallpaper first and clearPendingBinds before
    /// the later IDP removal. A preceding exception does not run a later site.
    pub(crate) fn remove_display_change_listener(&self)->Result<(),CallbackFailure>{
        let listener=self.activity_listener.borrow().clone().map(|listener|
            listener as Arc<dyn DisplayInfoChangeListener>);
        self.class_statics.display_controller(self.application_context())?
            .remove_change_listener(&listener)
    }
    pub(crate) fn remove_idp_change_listener(&self)->Result<(),CallbackFailure>{
        let idp=self.class_statics.invariant_device_profile(self.application_context())?;
        let listener=self.activity_listener.borrow().clone().map(|listener|
            listener as Arc<dyn OnIdpChangeListener>);
        idp.remove_on_change_listener(&listener)
    }

    /// Launcher.initDeviceProfile, including its original early same-object
    /// return and partial publication before the multi-window/configuration work.
    pub(crate) fn init_device_profile(&self,idp:&Arc<InvariantDeviceProfile>)
        ->Result<bool,CallbackFailure>{
        let profile=idp.get_device_profile_from_resources(&||self.resources())?;
        {
            let mut field=self.binding_fields.device_profile.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if field.as_ref().map_or(false,|old|Arc::ptr_eq(old,&profile)){return Ok(false);}
            let retired=field.replace(profile);drop(field);drop(retired);
        }
        if self.base.is_in_multi_window_mode()?{
            let profile=self.multi_window_device_profile(&self.device_profile()?)?;
            let retired=self.binding_fields.device_profile.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).replace(profile);
            drop(retired);
        }
        let profile=self.device_profile()?;
        if profile.is_vertical_bar_layout(){profile.update_is_seascape()?;}
        let mapper=if FeatureFlags::foldable_single_page(self.application_context())?
            &&profile.is_two_panels{
            CellPosMapper::two_panel(profile.invariant_profile()?.fields().num_columns)
        }else{self.class_statics.cell_pos_mapper_fields.default_mapper()};
        let retired=self.cell_pos_mapper.replace(mapper.clone());drop(retired);
        let callbacks=self.model_callbacks.borrow().clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let writer=self.model()?.get_writer(profile.is_vertical_bar_layout(),true,mapper,Some(callbacks))?;
        let retired=self.model_writer.replace(Some(writer));drop(retired);
        Ok(true)
    }
    pub(crate) fn on_idp_changed(&self,_model_properties_changed:bool)
        ->Result<(),CallbackFailure>{self.on_handle_configuration_changed()}

    pub(crate) fn on_display_info_changed(&self,_context:&native_context_sdk::Context,
        _info:Arc<Info>,flags:i32)->Result<(),CallbackFailure>{
        if flags&CHANGE_ROTATION!=0&&self.device_profile()?.update_is_seascape()?{
            self.reapply_ui(false)?;
        }
        Ok(())
    }
    pub(crate) fn handle_configuration_changed(&self,new_configuration:&Configuration)
        ->Result<(),CallbackFailure>{
        let old=self.old_configuration.borrow().clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let difference=new_configuration.diff(&old)?;
        let rotation=self.class_statics.window_manager_proxy(self.application_context())?
            .rotation_from_resources(&||self.resources())?;
        // ActivityInfo CONFIG_ORIENTATION | CONFIG_SCREEN_SIZE, not a copied
        // Configuration or an APP-side inferred display state.
        if difference&((1<<7)|(1<<10))!=0||rotation!=self.old_rotation.get(){
            self.on_handle_configuration_changed()?;
        }
        old.set_to(new_configuration)?;
        self.old_rotation.set(rotation);
        Ok(())
    }
    fn on_handle_configuration_changed(&self)->Result<(),CallbackFailure>{
        if !self.init_device_profile(&self.device_profile()?.invariant_profile()?)?{return Ok(());}
        self.dispatch_device_profile_changed()?;
        self.reapply_ui(false)?;
        self.drag_layer()?.acquire_on_owner()?.fields().recreate_controllers()?;
        // Original cache-initializing call precedes rebind, and its failures
        // are not swallowed or converted into an empty successful bind.
        let state=native_bundle_object_client::Bundle::new();
        self.save_instance_state(&state)?;
        self.model()?.rebind_callbacks()
    }
}
