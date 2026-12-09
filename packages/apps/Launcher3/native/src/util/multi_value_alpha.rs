// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original MultiValueAlpha -> same MultiPropertyFactory/View.ALPHA field.
use super::multi_property_factory::{MultiPropertyFactory,Property,Aggregator};
use native_handler_runtime::CallbackFailure;
use native_view_client::ViewWeak;
use std::cell::Cell;
pub struct MultiValueAlpha{factory:MultiPropertyFactory,update_visibility:Cell<bool>}
impl MultiValueAlpha{
    pub fn new(view:ViewWeak,count:usize)->Result<Self,CallbackFailure>{
        Ok(Self{factory:MultiPropertyFactory::new(view,Property::Alpha,count,Aggregator::Product,1.0)?,
            update_visibility:Cell::new(false)})
    }
    pub fn value(&self,index:i32)->Result<f32,CallbackFailure>{self.factory.value(index)}
    pub fn set_update_visibility(&self,value:bool){self.update_visibility.set(value);}
    pub fn set_value(&self,index:i32,value:f32)->Result<(),CallbackFailure>{
        // This factory is constructed only with a ViewWeak. Its owner validates
        // the calling thread and retains the same View for the property update.
        unsafe { self.factory.set_value(index,value) }?;
        if self.update_visibility.get(){crate::anim::alpha_update_listener::update_visibility(&self.factory.target().rooted()?)?;}
        Ok(())
    }
}
