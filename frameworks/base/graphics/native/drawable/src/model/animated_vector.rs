// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AnimatedVectorDrawable state and separately owned native RT controller.
use super::*;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
use native_framework_resources::ResourceAssets;
use std::ffi::c_void;
use std::ptr::NonNull;

#[cfg(native_framework_libcore)]
use crate::native_graphics_compatibility::native_graphics_compatibility_target_sdk;
extern "C" {
    #[cfg(not(native_framework_libcore))]
    fn native_graphics_compatibility_target_sdk() -> i32;
    fn native_hwui_vector_animator_create() -> *mut c_void;
    fn native_hwui_vector_animator_release(animator: *mut c_void);
}

pub(crate) struct AnimatorSet {
    pub(crate) pointer: NonNull<c_void>,
    // Original VectorDrawableAnimatorRT fields. HWUI alone owns the engine.
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) started: bool,
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) infinite: bool,
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) initialized: bool,
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) ui: bool,
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) ui_set: Option<crate::native_value_animator::animator_inflater::Animator>,
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) last_seen_target: Option<crate::native_render_node::RenderNodeWeak>,
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) pending_actions: Vec<i32>,
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) contains_sequential: bool,
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) start_delays: Vec<i64>,
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) total_duration: i64,
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) reversible: bool,
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) last_listener_id: i32,
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) handler: Option<crate::native_handler_runtime_owner::Handler>,
}
impl std::fmt::Debug for AnimatorSet {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_struct("VectorDrawableAnimatorRT").field("pointer", &self.pointer).finish()
    }
}
// SAFETY: AVD owns one VirtualLightRefBase reference. UI staging/init/start/end
// remain serialized on the original View caller; RT only invokes the completion
// bridge, which reads Handler under the same Drawable field storage and posts
// the retained same AVD to its original UI queue. No animation engine is copied.
unsafe impl Send for AnimatorSet {}
impl AnimatorSet {
    pub(crate) fn new() -> Result<Self, DrawableError> {
        // SAFETY: original HWUI transfers one strong reference to its new animator set.
        NonNull::new(unsafe { native_hwui_vector_animator_create() })
            .map(|pointer| Self { pointer,
                #[cfg(any(feature = "owner_abi", native_framework_libcore))]
                started: false,
                #[cfg(any(feature = "owner_abi", native_framework_libcore))]
                infinite: false,
                #[cfg(any(feature = "owner_abi", native_framework_libcore))]
                initialized: false,
                #[cfg(any(feature = "owner_abi", native_framework_libcore))]
                ui: false,
                #[cfg(any(feature = "owner_abi", native_framework_libcore))]
                ui_set: None,
                #[cfg(any(feature = "owner_abi", native_framework_libcore))]
                last_seen_target: None,
                #[cfg(any(feature = "owner_abi", native_framework_libcore))]
                pending_actions: Vec::new(),
                #[cfg(any(feature = "owner_abi", native_framework_libcore))]
                contains_sequential: false,
                #[cfg(any(feature = "owner_abi", native_framework_libcore))]
                start_delays: Vec::new(),
                #[cfg(any(feature = "owner_abi", native_framework_libcore))]
                total_duration: 0,
                #[cfg(any(feature = "owner_abi", native_framework_libcore))]
                reversible: false,
                #[cfg(any(feature = "owner_abi", native_framework_libcore))]
                last_listener_id: 0,
                #[cfg(any(feature = "owner_abi", native_framework_libcore))]
                handler: None,
            })
            .ok_or_else(|| DrawableError::Bridge("HWUI animator allocation failed".to_owned()))
    }

    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(super) fn visibility_changed(&self) {
        if self.infinite && self.started {
            // Both original VectorDrawableAnimatorRT.pause/resume bodies are empty TODOs.
            // This does not claim to implement the distinct UI animator or RT start/init.
        }
    }
}
impl Drop for AnimatorSet {
    fn drop(&mut self) {
        // SAFETY: unique handle releases exactly the reference transferred at construction.
        unsafe { native_hwui_vector_animator_release(self.pointer.as_ptr()) };
    }
}

#[derive(Debug)]
// Consumed only by applyTheme/prepareLocalAnimators, deliberately deferred during preload.
#[allow(dead_code)]
pub(crate) struct PendingAnimator {
    pub(crate) resource_id: u32,
    pub(crate) path_error_scale: f32,
    pub(crate) target: Option<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct State {
    pub(crate) changing_configurations: u32,
    pub(crate) vector: Arc<Mutex<DrawableInstance>>,
    // Read by later AnimatorInflater property validation, not by unthemed pending registration.
    #[allow(dead_code)]
    pub(crate) should_ignore_invalid_anim: bool,
    pub(crate) pending: Option<Vec<Arc<PendingAnimator>>>,
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) animators: Option<Vec<Option<crate::native_value_animator::animator_inflater::Animator>>>,
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) target_names: Option<Vec<(Option<crate::native_value_animator::animator_inflater::Animator>, Option<String>)>>,
}
impl State {
    fn build(
        copy: Option<&Self>,
        owner: &DrawableInstance,
        density: Option<i32>,
        uptime: u64,
    ) -> Result<Self, DrawableError> {
        // SAFETY: one shared process owner; read precedes all child construction.
        #[cfg(native_framework_libcore)]
        let should_ignore_invalid_anim = native_graphics_compatibility_target_sdk() < 24;
        #[cfg(not(native_framework_libcore))]
        let should_ignore_invalid_anim = unsafe { native_graphics_compatibility_target_sdk() } < 24;
        let vector = if let Some(copy) = copy {
            let constant = copy
                .vector
                .lock()
                .unwrap()
                .constant_state()?
                .expect("VectorDrawable always has ConstantState");
            let mut child =
                DrawableInstance::construct(constant, owner.resource_authority()?.clone(), uptime, density)?;
            child.mutate()?;
            child.set_callback(Some(owner.callback.clone()));
            let layout = copy.vector.lock().unwrap().layout_rtl;
            child.set_layout_rtl(layout);
            let bounds = copy.vector.lock().unwrap().bounds;
            // No old-child lock may survive into a new-child invalidation callback.
            child.set_bounds(bounds)?;
            child.set_vector_allow_caching(false)?;
            child
        } else {
            DrawableInstance::construct(
                Arc::new(super::super::inflate::simple_constant(
                    DrawableKind::NativeVector(Arc::new(Mutex::new(None))),
                    -1,
                    -1,
                )),
                owner.resource_authority()?.clone(),
                uptime,
                None,
            )?
        };
        Ok(Self {
            changing_configurations: copy.map_or(0, |copy| copy.changing_configurations),
            vector: Arc::new(Mutex::new(vector)),
            should_ignore_invalid_anim,
            pending: copy.and_then(|copy| copy.pending.clone()),
            #[cfg(any(feature = "owner_abi", native_framework_libcore))]
            animators: copy.and_then(|copy| copy.animators.clone()),
            #[cfg(any(feature = "owner_abi", native_framework_libcore))]
            target_names: copy.and_then(|copy| copy.target_names.clone()),
        })
    }
}

impl DrawableInstance {
    pub(crate) fn animated_vector_child(&self) -> Option<Arc<Mutex<DrawableInstance>>> {
        let DrawableKind::NativeAnimatedVector(state) = &self.constant.kind else { return None; };
        Some(state.lock().unwrap().as_ref().unwrap().vector.clone())
    }
    pub(crate) fn animated_vector_initialize(
        &mut self,
        density: Option<i32>,
        uptime: u64,
    ) -> Result<(), DrawableError> {
        let DrawableKind::NativeAnimatedVector(state) = &self.constant.kind else { return Ok(()); };
        let copy = state.lock().unwrap().clone();
        let state = State::build(copy.as_ref(), self, density, uptime)?;
        let mut constant = (*self.constant).clone();
        constant.kind = DrawableKind::NativeAnimatedVector(Arc::new(Mutex::new(Some(state))));
        self.constant = Arc::new(constant);
        self.animated_vector_animator = Some(AnimatorSet::new()?);
        self.animated_vector_resources = if density.is_some() {
            Some(self.resource_authority()?.resources.clone())
        } else { None };
        Ok(())
    }
    pub(crate) fn animated_vector_state(&self) -> Arc<Mutex<Option<State>>> {
        let DrawableKind::NativeAnimatedVector(state) = &self.constant.kind else { unreachable!() };
        state.clone()
    }
    pub(crate) fn animated_vector_replace_child(
        &mut self,
        mut child: DrawableInstance,
    ) -> Result<f32, DrawableError> {
        // res.getDrawable(...).mutate precedes the source's VectorDrawable cast.
        child.mutate()?;
        child.set_vector_allow_caching(false)?;
        child.set_callback(Some(self.callback.clone()));
        let scale = child.vector_pixel_size()?;
        let shared = self.animated_vector_state();
        let old = shared.lock().unwrap().as_ref().unwrap().vector.clone();
        old.lock().unwrap().set_callback(None);
        shared.lock().unwrap().as_mut().unwrap().vector = Arc::new(Mutex::new(child));
        Ok(scale)
    }
    pub(crate) fn animated_vector_finish_xml(&mut self) {
        let state = self.animated_vector_state();
        self.animated_vector_resources =
            if state.lock().unwrap().as_ref().unwrap().pending.is_some() {
                // This is only called by the inflated NativeAnimatedVector receiver, whose
                // construction retained Some(original Resources). Direct Color never enters it.
                Some(self.authority.as_ref().expect("inflated AnimatedVector retains Resources").resources.clone())
            } else {
                None
            };
    }
    pub(crate) fn animated_vector_mutate(&mut self) -> Result<(), DrawableError> {
        if self.mutated {
            return Ok(());
        }
        let copy = self
            .animated_vector_state()
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .clone();
        let density = self
            .animated_vector_resources
            .as_ref()
            .map(|res: &ResourceAssets| res.density_dpi());
        let state = State::build(Some(&copy), self, density, self.animation.started_at)?;
        let mut constant = (*self.constant).clone();
        constant.kind = DrawableKind::NativeAnimatedVector(Arc::new(Mutex::new(Some(state))));
        self.constant = Arc::new(constant);
        self.mutated = true;
        Ok(())
    }
}
