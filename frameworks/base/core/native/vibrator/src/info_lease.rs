// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Immutable VibratorInfo references across the original local Binder C boundary. The
//! producer clones/releases its own Arc and performs clone-with-id in its own image.
use super::{Builder, FrequencyProfile, VibratorInfo};
use std::{ffi::c_void, sync::Arc};

#[repr(C)]
struct View {
    id: i32, capabilities: i64,
    effects_present: bool, effects: *const i32, effects_len: usize,
    braking_present: bool, braking: *const i32, braking_len: usize,
    primitives: *const i32, durations: *const i32, primitives_len: usize,
    delay_max: i32, composition_max: i32, pwle_duration_max: i32, pwle_size_max: i32,
    q: f32, resonant: f32, minimum: f32, resolution: f32,
    amplitudes: *const f32, amplitudes_len: usize,
}
type Receive = unsafe extern "C" fn(*mut c_void, *const View);

/// One retained original immutable info, not a reconstructed controller or client cache.
#[repr(C)]
pub struct InfoLease {
    object: *const c_void,
    acquire: unsafe extern "C" fn(*const c_void),
    release: unsafe extern "C" fn(*const c_void),
    capabilities: unsafe extern "C" fn(*const c_void) -> i64,
    copy_with_id: unsafe extern "C" fn(*const c_void, i32) -> InfoLease,
    read: unsafe extern "C" fn(*const c_void, Receive, *mut c_void),
    primitive_supported: unsafe extern "C" fn(*const c_void, i32) -> bool,
    primitive_duration: unsafe extern "C" fn(*const c_void, i32) -> i32,
}
unsafe impl Send for InfoLease {}
unsafe impl Sync for InfoLease {}
impl Clone for InfoLease {
    fn clone(&self) -> Self {
        unsafe { (self.acquire)(self.object); }
        Self { object: self.object, acquire: self.acquire, release: self.release,
            capabilities: self.capabilities, copy_with_id: self.copy_with_id, read: self.read,
            primitive_supported:self.primitive_supported,primitive_duration:self.primitive_duration }
    }
}
impl Drop for InfoLease {
    fn drop(&mut self) { unsafe { (self.release)(self.object); } }
}
impl InfoLease {
    /// Original immutable VibratorInfo primitive capability/map query. Every
    /// lease invokes its originating owner's projection, including when the
    /// immutable object was issued by the local SystemServer Binder producer.
    pub fn is_primitive_supported(&self,id:i32)->bool{
        unsafe{(self.primitive_supported)(self.object,id)}
    }
    /// Original SparseIntArray.get default zero, on that SAME immutable info.
    pub fn primitive_duration(&self,id:i32)->i32{
        unsafe{(self.primitive_duration)(self.object,id)}
    }
    pub fn new(value: Arc<VibratorInfo>) -> Self {
        unsafe extern "C" fn acquire(value: *const c_void) {
            Arc::increment_strong_count(value.cast::<VibratorInfo>());
        }
        unsafe extern "C" fn release(value: *const c_void) {
            drop(Arc::from_raw(value.cast::<VibratorInfo>()));
        }
        unsafe extern "C" fn capabilities(value: *const c_void) -> i64 {
            (*value.cast::<VibratorInfo>()).capabilities()
        }
        // API: M:android.os.Vibrator#areAllPrimitivesSupported(int...)
        unsafe extern "C" fn primitive_supported(value:*const c_void,id:i32)->bool{
            let value=&*value.cast::<VibratorInfo>();
            value.has_capability(1<<5)&&value.supported_primitives().contains_key(&id)
        }
        // API: M:android.os.Vibrator#getPrimitiveDurations(int...)
        unsafe extern "C" fn primitive_duration(value:*const c_void,id:i32)->i32{
            (*value.cast::<VibratorInfo>()).supported_primitives().get(&id).copied().unwrap_or(0)
        }
        unsafe extern "C" fn copy_with_id(value: *const c_void, id: i32) -> InfoLease {
            let mut copy = (*value.cast::<VibratorInfo>()).clone();
            copy.id = id;
            InfoLease::new(Arc::new(copy))
        }
        unsafe extern "C" fn read(value: *const c_void, receive: Receive, context: *mut c_void) {
            let value = &*value.cast::<VibratorInfo>();
            let effects: Vec<i32> = value.supported_effects().into_iter().flatten().copied().collect();
            let braking: Vec<i32> = value.supported_braking().into_iter().flatten().copied().collect();
            let (primitives, durations): (Vec<i32>, Vec<i32>) = value.supported_primitives()
                .iter().map(|(&id, &duration)| (id, duration)).unzip();
            let profile = value.frequency_profile();
            receive(context, &View {
                id: value.id(), capabilities: value.capabilities(),
                effects_present: value.supported_effects().is_some(), effects: effects.as_ptr(),
                effects_len: effects.len(), braking_present: value.supported_braking().is_some(),
                braking: braking.as_ptr(), braking_len: braking.len(),
                primitives: primitives.as_ptr(), durations: durations.as_ptr(), primitives_len: primitives.len(),
                delay_max: value.primitive_delay_max(), composition_max: value.composition_size_max(),
                pwle_duration_max: value.pwle_primitive_duration_max(), pwle_size_max: value.pwle_size_max(),
                q: value.q_factor(), resonant: profile.resonant_hz(), minimum: profile.minimum_hz(),
                resolution: profile.resolution_hz(), amplitudes: profile.max_amplitudes().as_ptr(),
                amplitudes_len: profile.max_amplitudes().len(),
            });
        }
        Self { object: Arc::into_raw(value).cast(), acquire, release, capabilities, copy_with_id, read,
            primitive_supported,primitive_duration }
    }
    pub fn has_capability(&self, mask: i64) -> bool {
        (unsafe { (self.capabilities)(self.object) } & mask) == mask
    }
    /// Original SystemVibrator single-device copy constructor: a new outer object retains
    /// the same immutable FrequencyProfile in its originating image.
    pub fn with_id(&self, id: i32) -> Self { unsafe { (self.copy_with_id)(self.object, id) } }
    /// A temporary value snapshot for MultiVibratorInfo's intersection calculation, not an
    /// additional cached info object. The source's reference identity remains in this lease.
    pub fn snapshot(&self) -> VibratorInfo {
        unsafe extern "C" fn receive(context: *mut c_void, view: *const View) {
            let v = &*view;
            let mut builder = Builder::new(v.id);
            builder.set_capabilities(v.capabilities);
            builder.set_supported_effects(v.effects_present.then(|| std::slice::from_raw_parts(v.effects, v.effects_len)));
            builder.set_supported_braking(v.braking_present.then(|| std::slice::from_raw_parts(v.braking, v.braking_len)));
            for (&id, &duration) in std::slice::from_raw_parts(v.primitives, v.primitives_len).iter()
                .zip(std::slice::from_raw_parts(v.durations, v.primitives_len)) {
                builder.set_supported_primitive(id, duration);
            }
            builder.set_primitive_delay_max(v.delay_max);
            builder.set_composition_size_max(v.composition_max);
            builder.set_pwle_primitive_duration_max(v.pwle_duration_max);
            builder.set_pwle_size_max(v.pwle_size_max);
            builder.set_q_factor(v.q);
            builder.set_frequency_profile(Arc::new(FrequencyProfile::new(v.resonant, v.minimum,
                v.resolution, Some(std::slice::from_raw_parts(v.amplitudes, v.amplitudes_len)))));
            *context.cast::<Option<VibratorInfo>>() = Some(builder.build());
        }
        let mut output = None;
        unsafe { (self.read)(self.object, receive, (&mut output as *mut Option<VibratorInfo>).cast()); }
        output.expect("synchronous VibratorInfo snapshot")
    }
}
