// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/animation/StateListAnimator.java
// Copyright (C) 2014 The Android Open Source Project

//! Original View StateListAnimator attachment and finite native scale properties.
//! The animator keeps only this same View's weak facet; synchronous property
//! work obtains its actual full object/source and uses the existing View body.
use super::{View,ViewObject,construction,construction_properties::Transform};
use native_handler_runtime::CallbackFailure;
use crate::native_value_animator::{animator_inflater::{AnimatorProperty,PropertyValue,ValueType},
    state_list_animator::{StateListAnimator,StateListAnimatorTarget}};
use std::{any::Any,sync::Arc};

impl View{
    #[cfg(native_framework_libcore)]
    pub(crate) fn alpha_animator(self: &Arc<Self>, endpoints: [f32; 2],
        listener: Arc<dyn crate::native_value_animator::AnimatorListener>)
        -> crate::native_value_animator::animator_inflater::Animator {
        crate::native_value_animator::animator_inflater::Animator::float_target(
            self.clone(), "alpha", &ViewFloatProperty::Alpha, endpoints, listener)
    }

    pub(super) unsafe fn load_state_list_animator(&self,id:u32)
        ->Result<Option<Arc<StateListAnimator>>,CallbackFailure>{
        let context=self.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let resources=context.view_resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // This actual ResourcesImpl cache is read before the original Theme
        // getter, and is not reacquired from a later/moved implementation.
        let access=crate::native_system_resources::state_list_animator_resources(resources.borrowed_handle())?;
        let theme=match context.view_theme(){
            Ok(theme)=>theme,
            Err(error)=>return Err(error),
        };
        let result=access.load_state_list_animator(
            theme.as_ref().map_or(std::ptr::null(),native_system_resources_client::Theme::borrowed_handle),id);
        result
    }

    pub(super) unsafe fn set_state_list_animator(self:&Arc<Self>,incoming:Option<Arc<StateListAnimator>>)
        ->Result<(),CallbackFailure>{
        let prior=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .state_list_animator.clone();
        let same=match(&prior,&incoming){
            (None,None)=>true,(Some(prior),Some(incoming))=>Arc::ptr_eq(prior,incoming),_=>false,
        };
        if same{return Ok(());}
        if let Some(prior)=prior.as_ref(){
            prior.set_target(None)?;
        }
        // Original callbacks may have changed this field. Publish at the
        // original assignment point rather than compare/retry the prior value.
        let retired={let mut fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::replace(&mut fields.state_list_animator,incoming.clone())};
        drop(retired);
        if let Some(animator)=incoming.as_ref(){
            let target:Arc<dyn StateListAnimatorTarget>=self.clone();
            animator.set_target(Some(target))?;
            if self.is_attached_to_window(){
                let state=self.drawable_state()?;
                animator.set_state(state.as_ref())?;
            }
        }
        Ok::<_,CallbackFailure>(())
    }
}
impl StateListAnimatorTarget for View{
    fn animator_target(self:Arc<Self>)->Arc<dyn Any+Send+Sync>{self}
    fn animator_property(&self, name: Option<&str>) -> Result<&'static dyn AnimatorProperty, CallbackFailure> {
        let property = match name {
            Some("scaleX") => &ViewFloatProperty::ScaleX,
            Some("scaleY") => &ViewFloatProperty::ScaleY,
            Some("elevation") => &ViewFloatProperty::Elevation,
            Some("translationX") => &ViewFloatProperty::TranslationX,
            Some("translationY") => &ViewFloatProperty::TranslationY,
            Some("translationZ") => &ViewFloatProperty::TranslationZ,
            Some("rotation") => &ViewFloatProperty::Rotation,
            Some("rotationX") => &ViewFloatProperty::RotationX,
            Some("rotationY") => &ViewFloatProperty::RotationY,
            Some("alpha") => &ViewFloatProperty::Alpha,
            _ => return Err(construction::unpaired("selected View animator property name")),
        };
        Ok(property)
    }
}
#[derive(Debug)]
enum ViewFloatProperty{
    ScaleX,ScaleY,Elevation,TranslationX,TranslationY,TranslationZ,Rotation,RotationX,RotationY,Alpha,
}
impl AnimatorProperty for ViewFloatProperty{
    fn value_type(&self)->ValueType{ValueType::Float}
    fn get_value(&self,target:&(dyn Any+Send+Sync))->Result<PropertyValue,CallbackFailure>{
        let view=target.downcast_ref::<View>().ok_or_else(||
            construction::unpaired("View animator actual target"))?;
        let _source=view.inherited_view().reference()?;
        let value=unsafe{match self{
            Self::Elevation=>view.elevation()?,
            Self::Alpha=>view.alpha(),
            _=>{
                let node=view.constructor_render_node()?;
                match self{
                    Self::ScaleX=>node.get_scale_x(),
                    Self::ScaleY=>node.get_scale_y(),
                    Self::TranslationX=>node.get_translation_x(),
                    Self::TranslationY=>node.get_translation_y(),
                    Self::TranslationZ=>node.get_translation_z(),
                    Self::Rotation=>node.get_rotation(),
                    Self::RotationX=>node.get_rotation_x(),
                    Self::RotationY=>node.get_rotation_y(),
                    Self::Elevation|Self::Alpha=>unreachable!(),
                }
            }
        }};
        Ok::<_,CallbackFailure>(PropertyValue::Float(value))
    }
    fn set_value(&self,target:&(dyn Any+Send+Sync),value:PropertyValue)->Result<(),CallbackFailure>{
        let view=target.downcast_ref::<View>().ok_or_else(||
            construction::unpaired("View animator actual target"))?;
        let inherited=view.inherited_view();
        let _source=inherited.reference()?;
        let PropertyValue::Float(value)=value else{return Err(construction::unpaired("View animator float value"));};
        unsafe{match self{
            Self::Elevation=>view.set_elevation(value),
            Self::Alpha=>inherited.set_alpha(value),
            Self::ScaleX=>view.set_constructor_transform(Transform::ScaleX,value),
            Self::ScaleY=>view.set_constructor_transform(Transform::ScaleY,value),
            Self::TranslationX=>view.set_constructor_transform(Transform::TranslationX,value),
            Self::TranslationY=>view.set_constructor_transform(Transform::TranslationY,value),
            Self::TranslationZ=>view.set_constructor_transform(Transform::TranslationZ,value),
            Self::Rotation=>view.set_constructor_transform(Transform::Rotation,value),
            Self::RotationX=>view.set_constructor_transform(Transform::RotationX,value),
            Self::RotationY=>view.set_constructor_transform(Transform::RotationY,value),
        }}
    }
}
