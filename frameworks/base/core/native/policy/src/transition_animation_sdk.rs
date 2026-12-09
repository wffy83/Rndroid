// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure SDK lease of the original Framework TransitionAnimation constructor.
use native_application_abi::{SharedReference, Context,Reference,ResourceStringView as Text};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,mem::MaybeUninit};
/// Same allocating TransitionAnimation; no interpolator or Context state lives in the APP.
#[derive(Clone)]
pub struct TransitionAnimation(SharedReference);
impl TransitionAnimation{
    /// Original constructor using this actual Context and debug/tag arguments.
    pub fn new(context:&Context,debug:bool,tag:&str)->Result<Self,CallbackFailure>{
        extern "C"{fn native_transition_animation_sdk_new(context:*const c_void,debug:bool,tag:Text,output:*mut Reference)->*mut c_void;}
        let mut output=MaybeUninit::uninit();
        let failure=unsafe{native_transition_animation_sdk_new(context.object.as_ptr(),debug,Text::required(tag),output.as_mut_ptr())};
        if failure.is_null(){Ok(Self(unsafe { SharedReference::from_owned(output.assume_init()) }))}
        else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
    }
    /// Same original object lease, retained rather than rebuilt.
    pub fn as_reference(&self)->&Reference{self.0.as_reference()}

    /// Loads the style selected by Shell using the original shared AttributeCache.
    pub fn load_default_animation(&self, attr: i32, translucent: bool)
        -> Result<Option<Animation>, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let mut present = false;
        complete(unsafe { native_transition_animation_sdk_load_default(
            self.0.as_reference(), attr, translucent, output.as_mut_ptr(), &mut present) })?;
        Ok(present.then(|| Animation(unsafe { SharedReference::from_owned(output.assume_init()) })))
    }
}

/// The same shared Animation inflated by Framework.
pub struct Animation(SharedReference);

impl Animation {
    /// Constructs the original AlphaAnimation in the shared Framework.
    pub fn new_alpha(from: f32, to: f32) -> Self {
        let mut output = MaybeUninit::uninit();
        unsafe {
            native_view_animation_sdk_new_alpha(from, to, output.as_mut_ptr());
            Self(SharedReference::from_owned(output.assume_init()))
        }
    }

    /// Sets the duration on this same Animation using the Framework range check.
    pub fn set_duration(&self, duration: i64) -> Result<(), CallbackFailure> {
        complete(unsafe { native_view_animation_sdk_set_duration(self.0.as_reference(), duration) })
    }

    /// Original AnimationUtils.loadAnimation on the supplied Context.
    pub fn load_resource(context: &Context, resource: u32) -> Result<Option<Self>, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let mut present = false;
        complete(unsafe { native_view_animation_sdk_load_resource(context.object.as_ptr(), resource,
            output.as_mut_ptr(), &mut present) })?;
        Ok(present.then(|| Self(unsafe { SharedReference::from_owned(output.assume_init()) })))
    }

    /// Resolves relative XML geometry using the original Animation class.
    pub fn initialize(&self, size: [i32; 2], parent: [i32; 2]) -> Result<(), CallbackFailure> {
        complete(unsafe { native_view_animation_sdk_initialize(
            self.0.as_reference(), size[0], size[1], parent[0], parent[1]) })
    }

    /// Original duration restriction before applying Shell's animation setting.
    pub fn restrict_duration(&self, limit: i64) -> Result<(), CallbackFailure> {
        complete(unsafe { native_view_animation_sdk_restrict(self.0.as_reference(), limit) })
    }

    /// Scales this animation using its real Framework repeat and offset rules.
    pub fn scale_duration(&self, scale: f32) -> Result<(), CallbackFailure> {
        complete(unsafe { native_view_animation_sdk_scale(self.0.as_reference(), scale) })
    }

    /// Reads the actual animation duration including child offsets and repetitions.
    pub fn duration_hint(&self) -> Result<i64, CallbackFailure> {
        let mut output = 0;
        complete(unsafe { native_view_animation_sdk_duration_hint(self.0.as_reference(), &mut output) })?;
        Ok(output)
    }

    /// Fills the supplied Transformation and reads its resulting alpha and geometry.
    pub fn sample(&self, time: i64, transform: &Transformation, position: [i32; 2])
        -> Result<Sample, CallbackFailure> {
        let mut sample = Sample { matrix: [0.0; 9], alpha: 0.0, insets: [0; 4] };
        complete(unsafe { native_view_animation_sdk_sample(self.0.as_reference(), transform.0.as_reference(),
            time, position[0] as f32, position[1] as f32, &mut sample.matrix, &mut sample.alpha,
            &mut sample.insets) })?;
        Ok(sample)
    }
}

/// A mutable Transformation reused for every frame of the same Shell animator.
pub struct Transformation(SharedReference);

impl Default for Transformation {
    fn default() -> Self {
        let mut output = MaybeUninit::uninit();
        unsafe {
            native_view_animation_sdk_new_transformation(output.as_mut_ptr());
            Self(SharedReference::from_owned(output.assume_init()))
        }
    }
}

/// Values read from the Framework Transformation after sampling a frame.
pub struct Sample {
    /// Matrix.getValues order, including translation.
    pub matrix: [f32; 9],
    /// Original transformation alpha.
    pub alpha: f32,
    /// Extension insets from the same transformation.
    pub insets: [i32; 4],
}

fn complete(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}

extern "C" {
    fn native_view_animation_sdk_new_alpha(from: f32, to: f32, out: *mut Reference);
    fn native_view_animation_sdk_set_duration(value: *const Reference, duration: i64) -> *mut c_void;
    fn native_view_animation_sdk_load_resource(context: *const c_void, resource: u32,
        out: *mut Reference, present: *mut bool) -> *mut c_void;
    fn native_transition_animation_sdk_load_default(value: *const Reference, attr: i32,
        translucent: bool, out: *mut Reference, present: *mut bool) -> *mut c_void;
    fn native_view_animation_sdk_initialize(value: *const Reference, width: i32, height: i32,
        parent_width: i32, parent_height: i32) -> *mut c_void;
    fn native_view_animation_sdk_restrict(value: *const Reference, limit: i64) -> *mut c_void;
    fn native_view_animation_sdk_scale(value: *const Reference, scale: f32) -> *mut c_void;
    fn native_view_animation_sdk_duration_hint(value: *const Reference, out: *mut i64) -> *mut c_void;
    fn native_view_animation_sdk_new_transformation(out: *mut Reference);
    fn native_view_animation_sdk_sample(value: *const Reference, transformation: *const Reference,
        time: i64, x: f32, y: f32, matrix: *mut [f32; 9], alpha: *mut f32,
        insets: *mut [i32; 4]) -> *mut c_void;
}
