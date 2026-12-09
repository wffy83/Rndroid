// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original FloatingIconView class fields at resetIconLoadResult's cold active
//! use. This does not supply the separate, unselected icon fetch/animation path.
use native_application_abi::SharedReference;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc,Mutex,atomic::AtomicI64};
pub struct FloatingIconClassFields{value:Mutex<Option<Arc<Statics>>>}
struct Statics{icon_load_result:Mutex<Option<SharedReference>>,_fetch_icon_id:AtomicI64,
    _recycled_fetch_icon_id:AtomicI64,_temp_rect_f:native_geometry_client::RectF}
impl FloatingIconClassFields{
    pub fn new()->Self{Self{value:Mutex::new(None)}}
    fn initialized(&self)->Result<Arc<Statics>,CallbackFailure>{
        if let Some(value)=self.value.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone(){return Ok(value);}
        // Java's preceding static fields are null/0; the real RectF constructor
        // is the only fallible object construction in this selected <clinit>.
        let value=Arc::new(Statics{icon_load_result:Mutex::new(None),_fetch_icon_id:AtomicI64::new(0),
            _recycled_fetch_icon_id:AtomicI64::new(0),_temp_rect_f:native_geometry_client::RectF::new()?});
        let mut field=self.value.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(existing)=field.as_ref(){return Ok(existing.clone());}*field=Some(value.clone());Ok(value)
    }
    pub fn reset_icon_load_result(&self)->Result<(),CallbackFailure>{
        let value=self.initialized()?;
        let old=value.icon_load_result.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(old);Ok(())
    }
}
