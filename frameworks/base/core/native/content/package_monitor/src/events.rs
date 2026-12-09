// Copyright (C) 2010 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! PackageMonitor.onReceive's state and original subclass callbacks.
//! Registration and Handler selection remain in lib.rs.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use crate::native_intent::Intent;
use std::sync::{Arc,Mutex};

type Array=Arc<Vec<Option<String>>>;
#[derive(Clone)]
enum Names { Temporary(Arc<Mutex<Option<String>>>),Received(Array) }
impl Names {
    fn contains(&self,package:&str)->bool {
        match self {
            Self::Temporary(value)=>value.lock().unwrap().as_deref()==Some(package),
            Self::Received(values)=>values.iter().rev().any(|value|value.as_deref()==Some(package)),
        }
    }
}
/// Same original base state, confined to its receiver's serialized invocation.
pub struct PackageEvents {
    user:i32,change:i32,some:bool,temp:Arc<Mutex<Option<String>>>,
    appearing:Option<Names>,disappearing:Option<Names>,modified:Option<Names>,
    components:Option<Array>,
}
impl Default for PackageEvents { fn default()->Self { Self::new() } }
impl PackageEvents {
    /// Original base field initializers; no receiver or thread is created here.
    pub fn new()->Self { Self { user:-10000,change:0,some:false,temp:Arc::new(Mutex::new(None)),
        appearing:None,disappearing:None,modified:None,components:None } }
    /// Original getChangingUserId, including USER_NULL after successful completion.
    pub fn changing_user(&self)->i32 { self.user }
    /// Original isReplacing reads the same committed mChangeType.
    pub fn replacing(&self)->bool { self.change==1 }
    /// Original isPackageDisappearing.
    pub fn disappearing(&self,package:&str)->i32 {
        if self.disappearing.as_ref().map_or(false,|names|names.contains(package)) { self.change } else { 0 }
    }
    /// Original isPackageModified; the temp array is deliberately shared, not copied.
    pub fn modified(&self,package:&str)->bool {
        self.modified.as_ref().map_or(false,|names|names.contains(package))
    }
    fn temporary(&self,package:&str)->Names {
        *self.temp.lock().unwrap()=Some(package.to_owned());Names::Temporary(self.temp.clone())
    }
    /// Runs on the already selected PackageMonitor Handler. Only QUERY_RESTART
    /// returning true supplies RESULT_OK; false and all other broadcasts leave
    /// the caller's original pending result untouched. No finally resets user.
    pub fn receive(&mut self,intent:&Intent,callbacks:&dyn PackageCallbacks)
        ->Result<Option<i32>,CallbackFailure> {
        self.user=intent.extra_user_handle.unwrap_or(-10000);
        if self.user==-10000 {
            crate::native_log_output::warning_nullable(crate::native_log_output::SYSTEM,
                Some(&"PackageMonitor".to_utf16_vec()),
                Some(&format!("Intent broadcast does not contain user handle: {intent}").to_utf16_vec()))?;
            return Ok(None);
        }
        // onBeginPackageChanges is the inherited no-op for this actual subclass.
        self.disappearing=None;self.appearing=None;self.some=false;self.components=None;
        // mModifiedPackages is intentionally NOT cleared by original onReceive.
        let package=intent.matching_data().scheme_specific_part;
        let uid=intent.extra_uid.unwrap_or(0);
        let mut result=None;
        match intent.action.as_deref() {
            Some("android.intent.action.PACKAGE_ADDED")=> {
                self.some=true;
                if let Some(package)=package {
                    self.appearing=Some(self.temporary(&package));
                    if intent.extra_replacing.unwrap_or(false) {
                        self.modified=Some(Names::Temporary(self.temp.clone()));self.change=1;
                        callbacks.update_finished(self,&package,uid)?;
                        callbacks.package_modified(self,&package)?;
                    } else { self.change=3;callbacks.added(self,&package,uid)?; }
                    callbacks.appeared(self,&package)?;
                    // mUpdatingPackages.add is commented out in this baseline.
                }
            },
            Some("android.intent.action.PACKAGE_REMOVED")=> {
                if let Some(package)=package {
                    self.disappearing=Some(self.temporary(&package));
                    if intent.extra_replacing.unwrap_or(false) {
                        self.change=1;callbacks.update_started(self,&package,uid)?;
                    } else {
                        self.change=3;self.some=true;
                        callbacks.removed(self,&package,uid)?;
                    }
                    callbacks.disappeared(self,&package)?;
                }
            },
            Some("android.intent.action.PACKAGE_CHANGED")=> {
                self.components=intent.extra_changed_component_name_list.clone().flatten();
                if let Some(package)=package {
                    self.modified=Some(self.temporary(&package));self.change=3;
                    // Original inherited onPackageChanged's positive package match.
                    if self.components.as_ref().map_or(false,|values|values.iter()
                        .any(|value|value.as_deref()==Some(&package))) { self.some=true; }
                    callbacks.package_modified(self,&package)?;
                }
            },
            Some("android.intent.action.PACKAGE_DATA_CLEARED")=> {
                if let Some(package)=package {
                    callbacks.data_cleared(self,&package,uid)?;
                }
            },
            Some("android.intent.action.UID_REMOVED")=> callbacks.uid_removed(self,uid)?,
            Some("android.intent.action.QUERY_PACKAGE_RESTART")=> {
                self.disappearing=intent.extra_packages.clone().flatten().map(Names::Received);self.change=2;
                if callbacks.force_stop(self,intent,uid,false)? { result=Some(-1); }
            },
            Some("android.intent.action.PACKAGE_RESTARTED")=> {
                self.disappearing=Some(Names::Received(Arc::new(vec![package])));self.change=2;
                let _=callbacks.force_stop(self,intent,uid,true)?;
            },
            Some("android.intent.action.EXTERNAL_APPLICATIONS_AVAILABLE")
                |Some("android.intent.action.EXTERNAL_APPLICATIONS_UNAVAILABLE")=> {
                let values=intent.extra_changed_package_list.clone().flatten().map(Names::Received);
                if intent.action.as_deref()==Some("android.intent.action.EXTERNAL_APPLICATIONS_AVAILABLE") {
                    self.appearing=values;
                } else { self.disappearing=values; }
                self.change=if intent.extra_replacing.unwrap_or(false) { 1 } else { 2 };self.some=true;
                if let Some(values)=intent.extra_changed_package_list.clone().flatten() {
                    if intent.action.as_deref()==Some("android.intent.action.EXTERNAL_APPLICATIONS_AVAILABLE") {
                        callbacks.available(self,&values)?;
                        for package in values.iter().flatten() {
                            callbacks.appeared(self, package)?;
                        }
                    } else {
                        callbacks.unavailable(self,&values)?;
                        for package in values.iter().flatten() {
                            callbacks.disappeared(self, package)?;
                        }
                    }
                }
            },
            Some("android.intent.action.PACKAGES_SUSPENDED")=> {
                self.some=true;
                callbacks.suspended(self,intent.extra_changed_package_list.as_ref()
                    .and_then(|values|values.as_ref()).map(|values|values.as_slice()))?;
            },
            Some("android.intent.action.PACKAGES_UNSUSPENDED")=> {
                self.some=true;
                callbacks.unsuspended(self,intent.extra_changed_package_list.as_ref()
                    .and_then(|values|values.as_ref()).map(|values|values.as_slice()))?;
            },
            _=>{},
        }
        if self.some { callbacks.some_changed(self)?; }
        callbacks.finish_changes(self)?;
        // An exception from any actual override leaves original mChangeUserId committed.
        self.user = -10000;Ok(result)
    }
}
/// The selected subclass's actual overrides, invoked in original base order.
pub trait PackageCallbacks {
    /// Original onPackageAdded base hook; only consumers which override it act here.
    fn added(&self,_state:&PackageEvents,_package:&str,_uid:i32)->Result<(),CallbackFailure> { Ok(()) }
    /// Original onPackageRemoved, after the change type is set to permanent.
    fn removed(&self,_state:&PackageEvents,_package:&str,_uid:i32)->Result<(),CallbackFailure> { Ok(()) }
    /// Original onPackageAppeared, after the more specific add/update callback.
    fn appeared(&self, _state: &PackageEvents, _package: &str) -> Result<(), CallbackFailure> { Ok(()) }
    /// Original onPackageDisappeared, after the more specific remove/update callback.
    fn disappeared(&self, _state: &PackageEvents, _package: &str) -> Result<(), CallbackFailure> { Ok(()) }
    /// Original onPackageDataCleared for a broadcast carrying a package.
    fn data_cleared(&self,_state:&PackageEvents,_package:&str,_uid:i32)->Result<(),CallbackFailure> { Ok(()) }
    /// Original onUidRemoved.
    fn uid_removed(&self,_state:&PackageEvents,_uid:i32)->Result<(),CallbackFailure> { Ok(()) }
    /// Original onPackagesAvailable base hook, with the same nullable elements/order.
    fn available(&self,_state:&PackageEvents,_packages:&[Option<String>])->Result<(),CallbackFailure> { Ok(()) }
    /// Original onPackagesUnavailable base hook.
    fn unavailable(&self,_state:&PackageEvents,_packages:&[Option<String>])->Result<(),CallbackFailure> { Ok(()) }
    /// Original onPackagesSuspended base hook, including a null array.
    fn suspended(&self,_state:&PackageEvents,_packages:Option<&[Option<String>]>)
        ->Result<(),CallbackFailure> { Ok(()) }
    /// Original onPackagesUnsuspended base hook, including a null array.
    fn unsuspended(&self,_state:&PackageEvents,_packages:Option<&[Option<String>]>)
        ->Result<(),CallbackFailure> { Ok(()) }
    /// Original onPackageUpdateFinished.
    fn update_finished(&self,_state:&PackageEvents,_package:&str,_uid:i32)->Result<(),CallbackFailure> { Ok(()) }
    /// Original onPackageUpdateStarted.
    fn update_started(&self,_state:&PackageEvents,_package:&str,_uid:i32)->Result<(),CallbackFailure> { Ok(()) }
    /// Original onPackageModified.
    fn package_modified(&self,_state:&PackageEvents,_package:&str)->Result<(),CallbackFailure> { Ok(()) }
    /// Original onHandleForceStop, not an executor or manager policy.
    fn force_stop(&self,_state:&PackageEvents,_intent:&Intent,_uid:i32,_doit:bool)->Result<bool,CallbackFailure> { Ok(false) }
    /// Original onSomePackagesChanged.
    fn some_changed(&self,_state:&PackageEvents)->Result<(),CallbackFailure> { Ok(()) }
    /// Original onFinishPackageChanges, while the changing user and package arrays are still live.
    fn finish_changes(&self, _state: &PackageEvents) -> Result<(), CallbackFailure> { Ok(()) }
}
