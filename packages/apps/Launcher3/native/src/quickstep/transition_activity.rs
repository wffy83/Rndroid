// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Same factory-issued Activity source and MAIN-only original member projection.
//! This is the same finite projection used by LauncherCallbacks, not a registry,
//! copied Activity or an Rc marked Send. Binder callbacks never call with_main.
use crate::launcher::Launcher;
use native_activity_client::ActivitySource;
use native_handler_runtime::{CallbackFailure,Looper};
use std::rc::Rc;
#[derive(Clone)]
pub struct TransitionActivity{source:ActivitySource,original:usize}
impl TransitionActivity{
    pub fn new(launcher:&Rc<Launcher>)->Result<Self,CallbackFailure>{
        Ok(Self{source:launcher.activity_source()?,original:Rc::as_ptr(launcher)as usize})
    }
    pub fn source(&self)->&ActivitySource{&self.source}
    /// Only original MAIN operations enter here. The constructor source pins
    /// THIS exact factory allocation before any APP payload or Rc is accessed.
    pub unsafe fn with_main<T>(&self,body:impl FnOnce(&Launcher)->Result<T,CallbackFailure>)
        ->Result<T,CallbackFailure>{
        let _root=self.source.rooted()?;
        let result=if Looper::is_current_main_thread(){body(unsafe { &*(self.original as *const Launcher) })}
            else{Err(crate::boundary("original Transition Activity accessed outside MAIN"))};
        result
    }
}
