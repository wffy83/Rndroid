// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Observable original Launcher class-static property capture. Merely creating
//! the LoadedApk image envelope does not read SystemProperties prematurely.
use native_handler_runtime::CallbackFailure;
use std::sync::Mutex;
pub(crate) struct LauncherStaticProperties{
    monitor:native_monitor_client::Monitor,state:Mutex<Initialization>,
}
enum Initialization{Empty,Constructing,Complete(Result<(bool,bool),CallbackFailure>)}
impl LauncherStaticProperties{
    pub fn new()->Self{Self{monitor:native_monitor_client::Monitor::new(),state:Mutex::new(Initialization::Empty)}}
    pub fn get(&self)->Result<(bool,bool),CallbackFailure>{
        let _initialization=self.monitor.enter();
        {let mut state=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match &*state{
                Initialization::Complete(value)=>return value.clone(),
                Initialization::Constructing=>return Err(crate::boundary(
                    "Launcher static desktop flags read before original initializer completed")),
                Initialization::Empty=>*state=Initialization::Constructing,
            }
        }
        let result=(||{
            let one=crate::utilities::Utilities::get_system_property("persist.wm.debug.desktop_mode","0")?=="1";
            let two=crate::utilities::Utilities::get_system_property("persist.wm.debug.desktop_mode_2","0")?=="1";
            Ok((one,two))
        })();
        let old=std::mem::replace(&mut*self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner),
            Initialization::Complete(result.clone()));drop(old);result
    }
}
