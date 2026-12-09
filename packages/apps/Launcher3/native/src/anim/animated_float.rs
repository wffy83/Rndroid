// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AnimatedFloat's original scalar/callback and inactive Animator fields.
//! No animator is started by either original constructor or a direct value write.
use native_handler_runtime::CallbackFailure;
use std::{cell::{Cell,RefCell},rc::Rc,sync::{Arc,Mutex}};
pub struct AnimatedFloat{
    callback:Rc<dyn Fn()->Result<(),CallbackFailure>>,
    animator:RefCell<Option<native_value_animator_client::ObjectAnimator>>,
    end_value:Cell<Option<f32>>,
    value:Cell<f32>,
}
impl AnimatedFloat{
    pub fn new(callback:Rc<dyn Fn()->Result<(),CallbackFailure>>)->Self{
        Self{callback,animator:RefCell::new(None),end_value:Cell::new(None),value:Cell::new(0.0)}
    }
    pub fn value(&self)->f32{self.value.get()}
    /// Same public field store, intentionally not updateValue/callback dispatch.
    pub fn set_value_direct(&self,value:f32){self.value.set(value);}
    pub fn update_value(&self,value:f32)->Result<(),CallbackFailure>{
        if !same_float(value,self.value.get()){self.value.set(value);(self.callback)()?;}Ok(())
    }
    pub fn is_animating(&self)->bool{self.animator.borrow().is_some()}
}
/// Same AnimatedFloat fields for an actual resident declaring payload (the
/// original worker-created BorderAnimator). MAIN consumers keep the form above.
/// Callback captures must themselves satisfy Send+Sync; no Rc is transported.
pub struct ResidentAnimatedFloat{
    callback:Arc<dyn Fn()->Result<(),CallbackFailure>+Send+Sync>,
    animator:Mutex<Option<native_value_animator_client::ObjectAnimator>>,
    end_value:Mutex<Option<f32>>,
    value:Mutex<f32>,
}
impl ResidentAnimatedFloat{
    pub fn new(callback:Arc<dyn Fn()->Result<(),CallbackFailure>+Send+Sync>)->Self{
        Self{callback,animator:Mutex::new(None),end_value:Mutex::new(None),value:Mutex::new(0.0)}
    }
    pub fn value(&self)->f32{*self.value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)}
    pub fn set_value_direct(&self,value:f32){
        *self.value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)=value;
    }
    pub fn update_value(&self,value:f32)->Result<(),CallbackFailure>{
        let changed={let mut field=self.value.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if same_float(value,*field){false}else{*field=value;true}};
        // Store precedes the original callback, including a callback failure.
        // No field lock spans a callback or its possible reentrant value write.
        if changed{(self.callback)()?;}Ok(())
    }
    pub fn is_animating(&self)->bool{
        self.animator.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some()
    }
}
fn same_float(left:f32,right:f32)->bool{
    // Float.compare canonicalizes every NaN, but distinguishes the two zeros.
    left.to_bits()==right.to_bits()||(left.is_nan()&&right.is_nan())
}
