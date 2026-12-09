// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original PropertySetter class's two statics. The no-animation setter has
//! no fields; NO_OP is the real, shared default AnimatorSet, not a null stub.
use native_handler_runtime::CallbackFailure;

use std::sync::{Arc,Mutex};
pub struct PropertySetterClassFields{value:Mutex<Option<Arc<PropertySetterStatics>>>}
pub struct NoAnimationPropertySetter;
pub struct PropertySetterStatics{
    pub no_animation:NoAnimationPropertySetter,
    _no_op:native_value_animator_client::AnimatorSet,
}
impl PropertySetterClassFields{
    pub fn new()->Self{Self{value:Mutex::new(None)}}
    pub fn initialize(&self)
        ->Result<Arc<PropertySetterStatics>,CallbackFailure>{
        if let Some(value)=self.value.lock().unwrap().clone(){return Ok(value);}
        let no_animation=NoAnimationPropertySetter;
        let no_op=native_value_animator_client::AnimatorSet::new()?;
        let value=Arc::new(PropertySetterStatics{no_animation,_no_op:no_op});
        let old=self.value.lock().unwrap().replace(value.clone());drop(old);Ok(value)
    }
}
