// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Narrow C references to the original Framework SensorManager and its continuous listeners.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_sensor_manager_reference;

use native_application_abi::{Reference, SharedReference, SourceLease};
use native_handler_runtime::{CallbackFailure, Handler, MessageQueue};
use std::{ffi::c_void, sync::Arc};

pub type ReceiveSensor = unsafe extern "C" fn(*mut c_void, *const SensorReference);
#[repr(C)]
pub struct SensorManagerTable {
    pub all: unsafe extern "C" fn(*const c_void, ReceiveSensor, *mut c_void),
    pub default_sensor: unsafe extern "C" fn(*const c_void, i32, ReceiveSensor, *mut c_void),
    pub listener: unsafe extern "C" fn(*const ChangedCallback) -> ListenerReference,
    // Handler transfers one reference, including on error; null selects the manager's Looper.
    pub register: unsafe extern "C" fn(*const c_void, *const ListenerReference,
        *const SensorReference, i32, *const c_void, i32, *mut bool,
    ) -> *mut c_void,
    pub unregister: unsafe extern "C" fn(*const c_void, *const ListenerReference) -> *mut c_void,
    pub trigger_listener: unsafe extern "C" fn(*const TriggerCallback) -> TriggerListenerReference,
    pub request_trigger: unsafe extern "C" fn(*const c_void, *const TriggerListenerReference,
        *const SensorReference, *mut bool,
    ) -> *mut c_void,
    pub cancel_trigger: unsafe extern "C" fn(*const c_void, *const TriggerListenerReference,
        *const SensorReference, *mut bool,
    ) -> *mut c_void,
}
fn result(error: *mut c_void) -> Result<(), CallbackFailure> {
    if error.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(error) }) }
}

/// Same original Activity outer's constructor-issued inward metadata.
#[repr(C)]
#[derive(Clone)]
pub struct ActivityOuterContextSource {
    pub allocation_identity: usize,
    pub object: SharedReference,
    pub root: unsafe extern "C" fn(*const c_void, bool, *mut bool, *mut Reference) -> *mut c_void,
    pub field_source: SharedReference,
}
impl ActivityOuterContextSource {
    pub fn rooted(&self) -> Result<Reference, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        let mut present = false;
        result(unsafe { (self.root)(self.object.as_ptr(), true, &mut present, output.as_mut_ptr()) })?;
        assert!(present, "required original SensorManager Context source");
        Ok(unsafe { output.assume_init() })
    }
}
// Explicit C tagged payload, not Rust enum layout across the original SDK
// boundary. Only this issuer's constructors set the tag; all readers use its
// same-version accessors. Neither arm holds a permanent outward source.
#[repr(C)]
union OuterContextPayload {
    activity: std::mem::ManuallyDrop<ActivityOuterContextSource>,
    application: std::mem::ManuallyDrop<native_application_abi::SourceBinding>,
}
/// Constructor-selected mContext source. A cache hit clones this SAME selected
/// Activity/Application binding, never the later caller's current Context.
#[repr(C)]
pub struct OuterContextSource { kind:u32, payload:OuterContextPayload }
impl OuterContextSource {
    pub fn activity(allocation_identity:usize,object:SharedReference,
        root:unsafe extern "C" fn(*const c_void,bool,*mut bool,*mut Reference)->*mut c_void,
        field_source:SharedReference)->Self {
        Self{kind:2,payload:OuterContextPayload{activity:std::mem::ManuallyDrop::new(
            ActivityOuterContextSource{allocation_identity,object,root,field_source})}}
    }
    pub fn application(source:native_application_abi::SourceBinding)->Self {
        assert_ne!(source.allocation_identity(),0,"only canonical Application issuer supplies this Sensor source");
        Self{kind:6,payload:OuterContextPayload{application:std::mem::ManuallyDrop::new(source)}}
    }
    pub fn as_activity(&self)->Option<&ActivityOuterContextSource>{
        if self.kind==2{Some(unsafe{&self.payload.activity})}else{None}
    }
    pub fn as_application(&self)->Option<&native_application_abi::SourceBinding>{
        if self.kind==6{Some(unsafe{&self.payload.application})}else{None}
    }
    pub fn rooted(&self)->Result<Reference,CallbackFailure>{
        if let Some(source)=self.as_activity(){return source.rooted();}
        self.as_application().expect("constructor-issued Sensor outer source tag")
            .rooted().ok_or_else(||CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,"original captured Sensor Application source was retired")))
    }
}
impl Clone for OuterContextSource {
    fn clone(&self)->Self {
        if let Some(source)=self.as_activity(){return Self::activity(source.allocation_identity,
            source.object.clone(),source.root,source.field_source.clone());}
        Self::application(self.as_application().expect("constructor-issued Sensor outer source tag").clone())
    }
}
impl Drop for OuterContextSource {
    fn drop(&mut self){unsafe{match self.kind{
        2=>std::mem::ManuallyDrop::drop(&mut self.payload.activity),
        6=>std::mem::ManuallyDrop::drop(&mut self.payload.application),
        _=>unreachable!("constructor-issued Sensor outer source tag"),
    }}}
}
/// A dependency-inverted, same-product Rust constructor. No Sensor owner is
/// linked into ContextImpl/View and no new C bridge or Android factory exists.
pub type SensorManagerFactory = dyn Fn(
    &Reference,
    MessageQueue,
    Reference,
    Option<OuterContextSource>,
) -> Result<SensorManagerReference, CallbackFailure>;

#[repr(C)]
#[derive(Clone)]
pub struct SensorManagerReference { reference: SharedReference, table: &'static SensorManagerTable,
    outer_context_source: Option<OuterContextSource>,
    // Last: original manager and its foreign release RETURN precede this root.
    outward_source: Option<SharedReference>,
}
impl SensorManagerReference {
    /// # Safety
    /// The table/reference must retain the same original manager in its owning image.
    pub unsafe fn from_owned_reference(reference: Reference, table: &'static SensorManagerTable,
    ) -> Self {
        Self { reference: SharedReference::from_owned(reference), table,
            outer_context_source: None,
            outward_source: None,
        }
    }
    /// Constructor metadata is bound once, before this actual manager is
    /// cached/published. A hit clones that source, not the current wrapper's.
    pub fn with_outer_context_source(mut self, source: Option<OuterContextSource>) -> Self {
        assert!(self.outer_context_source.is_none() && self.outward_source.is_none());
        self.outer_context_source = source;
        self
    }
    pub fn outer_context_source(&self) -> Option<&OuterContextSource> {
        self.outer_context_source.as_ref()
    }
    /// Actual outward getSystemService return, independent of the inward
    /// cache/member. Same allocation/source; retirement stays an original CF.
    pub fn rooted(&self) -> Result<Self, CallbackFailure> {
        let source = self
            .outer_context_source
            .as_ref()
            .map(OuterContextSource::rooted)
            .transpose()?
            .map(|source| unsafe { SharedReference::from_owned(source) });
        Ok(Self {
            reference: self.reference.clone(),
            table: self.table,
            outer_context_source: self.outer_context_source.clone(),
            outward_source: source,
        })
    }
    /// # Safety
    /// The actual inward cache, or the receiving field's prepared dynamic
    /// Activity/Application backedge owns this source before the outward lease retires.
    pub unsafe fn into_inward(mut self) -> Self {
        let old = self.outward_source.take();
        drop(old);
        self
    }
    pub fn all_sensors(&self) -> Vec<SensorReference> {
        unsafe extern "C" fn receive(context: *mut c_void, sensor: *const SensorReference) {
            (*context.cast::<Vec<SensorReference>>()).push((*sensor).clone());
        }
        let mut values = Vec::new();
        unsafe { (self.table.all)(self.reference.as_ptr(), receive, (&mut values as *mut Vec<SensorReference>).cast(),
            ) };
        values
    }
    pub fn default_sensor(&self, kind: i32) -> Option<SensorReference> {
        unsafe extern "C" fn receive(context: *mut c_void, sensor: *const SensorReference) {
            *context.cast::<Option<SensorReference>>() = sensor.as_ref().cloned();
        }
        let mut value = None;
        unsafe { (self.table.default_sensor)(self.reference.as_ptr(), kind, receive,
            (&mut value as *mut Option<SensorReference>).cast(),
            ) };
        value
    }
    /// This reached listener uses only onSensorChanged; original accuracy/flush callbacks are no-ops.
    pub fn listener(&self, callback: Arc<dyn SensorChanged>) -> ListenerReference {
        let callback = ChangedCallback::new(callback);
        unsafe { (self.table.listener)(&callback) }
    }
    pub fn register(&self, listener: &ListenerReference, sensor: Option<&SensorReference>,
        sampling_period: i32, handler: Option<&Handler>, latency: i32,
    ) -> Result<bool, CallbackFailure> {
        let mut accepted = false;
        let error = unsafe { (self.table.register)(self.reference.as_ptr(), listener,
            sensor.map_or(std::ptr::null(), |sensor| sensor), sampling_period,
            handler.map_or(std::ptr::null(), |handler| {
                    handler.clone().into_owned_native_handle()
                }),
            latency, &mut accepted,
            ) };
        result(error)?;
        Ok(accepted)
    }
    pub fn unregister(&self, listener: &ListenerReference) -> Result<(), CallbackFailure> {
        result(unsafe { (self.table.unregister)(self.reference.as_ptr(), listener) })
    }
    /// Keep the same trigger listener identity across request, cancel and sensor dispatch.
    pub fn trigger_listener(&self, callback: Arc<dyn SensorTriggered>) -> TriggerListenerReference {
        let callback = TriggerCallback::new(callback);
        unsafe { (self.table.trigger_listener)(&callback) }
    }
    pub fn request_trigger(&self, listener: &TriggerListenerReference,
        sensor: Option<&SensorReference>,
    ) -> Result<bool, CallbackFailure> {
        let mut accepted = false;
        result(unsafe { (self.table.request_trigger)(self.reference.as_ptr(), listener,
            sensor.map_or(std::ptr::null(), |sensor| sensor), &mut accepted,
            ) })?;
        Ok(accepted)
    }
    pub fn cancel_trigger(&self, listener: &TriggerListenerReference,
        sensor: Option<&SensorReference>,
    ) -> Result<bool, CallbackFailure> {
        let mut removed = false;
        result(unsafe { (self.table.cancel_trigger)(self.reference.as_ptr(), listener,
            sensor.map_or(std::ptr::null(), |sensor| sensor), &mut removed,
            ) })?;
        Ok(removed)
    }
}

/// Immutable Sensor fields/identity, with string equality evaluated by the original owner.
#[repr(C)]
#[derive(Clone)]
pub struct SensorReference {
    pub reference: SharedReference,
    /// Immutable Sensor type and wake-up flag from the original SystemSensorManager list.
    pub sensor_type: i32,
    pub wake_up: bool,
    pub maximum_range: f32,
    pub name_equals: unsafe extern "C" fn(*const c_void, *const u8, usize) -> bool,
    pub type_equals: unsafe extern "C" fn(*const c_void, *const u8, usize) -> bool,
}
impl SensorReference {
    pub fn is_wake_up_sensor(&self) -> bool { self.wake_up }
    pub fn matches_name(&self, name: &str) -> bool {
        unsafe { (self.name_equals)(self.reference.as_ptr(), name.as_ptr(), name.len()) }
    }
    pub fn matches_type(&self, name: &str) -> bool {
        unsafe { (self.type_equals)(self.reference.as_ptr(), name.as_ptr(), name.len()) }
    }
}
/// The same owner-allocated SensorEventListener identity across register/unregister/reentry.
#[repr(C)]
#[derive(Clone)]
pub struct ListenerReference { pub reference: SharedReference,
}
pub trait SensorChanged: Send + Sync + 'static {
    fn owner_name(&self) -> &'static str;
    fn changed(&self, values: &[f32], timestamp: i64) -> Result<(), CallbackFailure>;
    /// A registered listener, unlike its resident inward identity, retains its enclosing owner.
    fn source_root(&self) -> Result<Option<SourceLease>, CallbackFailure> { Ok(None) }
}
struct Changed(Arc<dyn SensorChanged>);
#[repr(C)]
#[derive(Clone)]
pub struct ChangedCallback {
    reference: SharedReference,
    name: unsafe extern "C" fn(*const c_void, *mut usize) -> *const u8,
    changed: unsafe extern "C" fn(*const c_void, *const f32, usize, i64) -> *mut c_void,
    // Same callback Arc, invoked directly in Rust for the original enclosing root.
    // Existing C reference/listener carrier remains opaque; no new C forwarding slot.
    source_callback: Arc<dyn SensorChanged>,
}
impl ChangedCallback {
    fn new(callback: Arc<dyn SensorChanged>) -> Self {
        unsafe extern "C" fn retain(context: *const c_void) { Arc::increment_strong_count(context.cast::<Changed>()); }
        unsafe extern "C" fn release(context: *const c_void) { Arc::decrement_strong_count(context.cast::<Changed>()); }
        unsafe extern "C" fn name(context: *const c_void, len: *mut usize) -> *const u8 {
            let name = (*context.cast::<Changed>()).0.owner_name();
            *len = name.len(); name.as_ptr()
        }
        unsafe extern "C" fn changed(context: *const c_void, values: *const f32, len: usize, timestamp: i64,
        ) -> *mut c_void {
            let values = if len == 0 { &[] } else { std::slice::from_raw_parts(values, len) };
            match (*context.cast::<Changed>()).0.changed(values, timestamp) {
                Ok(()) => std::ptr::null_mut(), Err(error) => error.into_owned_handle(),
            }
        }
        Self { source_callback: callback.clone(),
            reference: unsafe { SharedReference::from_owned(Reference::from_raw_parts(
                Arc::into_raw(Arc::new(Changed(callback))).cast(), retain, release,
            )) },
            name, changed,
        }
    }
    pub fn owner_name(&self) -> &str {
        unsafe {
            let mut len = 0;
            let value = (self.name)(self.reference.as_ptr(), &mut len);
            std::str::from_utf8_unchecked(std::slice::from_raw_parts(value, len))
        }
    }
    pub fn changed(&self, values: &[f32], timestamp: i64) -> Result<(), CallbackFailure> {
        result(unsafe { (self.changed)(self.reference.as_ptr(), values.as_ptr(), values.len(), timestamp,
            ) })
    }
    pub fn source_root(&self) -> Result<Option<SourceLease>, CallbackFailure> {
        self.source_callback.source_root()
    }
}

/// Original TriggerEventListener identity, independent of continuous SensorEventListener.
#[repr(C)]
#[derive(Clone)]
pub struct TriggerListenerReference { pub reference: SharedReference,
}
pub trait SensorTriggered: Send + Sync + 'static {
    fn owner_name(&self) -> &'static str;
    fn triggered(&self, sensor: SensorReference, values: &[f32], timestamp: i64,
    )
        -> Result<(), CallbackFailure>;
}
struct Triggered(Arc<dyn SensorTriggered>);
#[repr(C)]
#[derive(Clone)]
pub struct TriggerCallback {
    reference: SharedReference,
    name: unsafe extern "C" fn(*const c_void, *mut usize) -> *const u8,
    triggered: unsafe extern "C" fn(*const c_void, *const SensorReference,
        *const f32, usize, i64,
    ) -> *mut c_void,
}
impl TriggerCallback {
    fn new(callback: Arc<dyn SensorTriggered>) -> Self {
        unsafe extern "C" fn retain(context: *const c_void) {
            Arc::increment_strong_count(context.cast::<Triggered>());
        }
        unsafe extern "C" fn release(context: *const c_void) {
            Arc::decrement_strong_count(context.cast::<Triggered>());
        }
        unsafe extern "C" fn name(context: *const c_void, len: *mut usize) -> *const u8 {
            let name = (*context.cast::<Triggered>()).0.owner_name();
            *len = name.len();
            name.as_ptr()
        }
        unsafe extern "C" fn triggered(context: *const c_void, sensor: *const SensorReference,
            values: *const f32, len: usize, timestamp: i64,
        ) -> *mut c_void {
            let values = if len == 0 { &[] } else { std::slice::from_raw_parts(values, len) };
            match (*context.cast::<Triggered>()).0.triggered((*sensor).clone(), values, timestamp) {
                Ok(()) => std::ptr::null_mut(), Err(error) => error.into_owned_handle(),
            }
        }
        Self { reference: unsafe { SharedReference::from_owned(Reference::from_raw_parts(
            Arc::into_raw(Arc::new(Triggered(callback))).cast(), retain, release,
        )) }, name, triggered,
        }
    }
    pub fn owner_name(&self) -> &str {
        unsafe {
            let mut len = 0;
            let value = (self.name)(self.reference.as_ptr(), &mut len);
            std::str::from_utf8_unchecked(std::slice::from_raw_parts(value, len))
        }
    }
    pub fn triggered(&self, sensor: &SensorReference, values: &[f32], timestamp: i64,
    )
        -> Result<(), CallbackFailure> {
        result(unsafe { (self.triggered)(self.reference.as_ptr(), sensor, values.as_ptr(),
            values.len(), timestamp,
            ) })
    }
}
