// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original VectorDrawableAnimatorRT init, target registration and Handler finish.
//! RT retains the same AVD allocation; completion posts an independent Runnable
//! lease to the original Handler, never executes UI state on RenderThread.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use super::super::model::{DrawableKind, vector::{Node, VectorTree}};
use native_handler_runtime::CallbackFailure;
use crate::native_value_animator::animator_inflater::{Animator, PropertyValue, PropertyValues, ValueType};
use crate::native_handler_runtime_owner::{HandlerError, MessageOptions, CallbackToken, TypedEventDispatcher};

#[repr(C)]
struct FinishedReference {
    context: *const c_void,
    release: unsafe extern "C" fn(*const c_void),
    invoke: unsafe extern "C" fn(*const c_void, i32),
}
extern "C" {
    fn native_hwui_vector_animator_set_target(set: *mut c_void, tree: *mut c_void);
    fn native_hwui_vector_animator_group_holder(node: *mut c_void, property: i32, start: f32, end: f32) -> *mut c_void;
    fn native_hwui_vector_animator_path_holder(node: *mut c_void, property: i32, start: f32, end: f32) -> *mut c_void;
    fn native_hwui_vector_animator_path_data_holder(node: *mut c_void, start: *const c_void,
        end: *const c_void) -> *mut c_void;
    fn native_hwui_vector_animator_color_holder(node: *mut c_void, property: i32, start: i32, end: i32) -> *mut c_void;
    fn native_hwui_vector_animator_alpha_holder(tree: *mut c_void, start: f32, end: f32) -> *mut c_void;
    fn native_hwui_vector_animator_float_data(holder: *mut c_void, data: *const f32, length: i32);
    fn native_hwui_vector_animator_int_data(holder: *mut c_void, data: *const i32, length: i32);
    fn native_hwui_vector_animator_add(set: *mut c_void, holder: *mut c_void, interpolator: *mut c_void,
        delay: i64, duration: i64, repeat: i32, mode: i32);
    fn native_hwui_vector_animator_start(set: *mut c_void, callback: *const FinishedReference, id: i32);
    fn native_hwui_vector_animator_end(set: *mut c_void);
    fn native_hwui_vector_animator_release_unadded_holder(holder: *mut c_void);
}
// Before nAddAnimator there is no engine owner of this temporary native
// allocation. A failing Native projection/sampling must not orphan it.
struct UnaddedHolder(*mut c_void);
impl Drop for UnaddedHolder {
    fn drop(&mut self) { unsafe { native_hwui_vector_animator_release_unadded_holder(self.0); } }
}
fn unpaired(operation: &str) -> CallbackFailure {
    property_failure(super::super::DrawableError::Invalid(format!("original AVD {operation} is not paired")))
}
fn float(value: &PropertyValue) -> Result<f32, CallbackFailure> {
    match value { PropertyValue::Float(value) => Ok(*value), _ => Err(unpaired("PVH Float projection")) }
}
fn integer(value: &PropertyValue) -> Result<i32, CallbackFailure> {
    match value { PropertyValue::Int(value) => Ok(*value), _ => Err(unpaired("PVH Integer projection")) }
}
fn frame_count(duration: i64) -> Result<usize, CallbackFailure> {
    let interval = (crate::native_choreographer_client::Choreographer::get_instance()?
        .get_frame_interval_nanos() / 1_000_000) as i32;
    let count = ((duration as f64 / interval as f64).ceil() as i32).max(2);
    if count > 300 {
        crate::native_log_output::warning(0, "AnimatedVectorDrawable", &format!(
            "Duration for the animation is too long :{duration}, the animation will subsample the keyframe or path data."));
        Ok(300)
    } else { Ok(count as usize) }
}
unsafe fn holder_data(holder: *mut c_void, values: &PropertyValues, duration: i64)
    -> Result<(), CallbackFailure> {
    let Some(source) = &values.source else { return Ok(()) };
    let count = frame_count(duration)?;
    let last = (count - 1) as f32;
    if values.value_type == ValueType::Float {
        let data = (0..count).map(|index| source.value_at_fraction(index as f32 / last)
            .and_then(|value| float(&value))).collect::<Result<Vec<_>, _>>()?;
        native_hwui_vector_animator_float_data(holder, data.as_ptr(), count as i32);
    } else {
        let data = (0..count).map(|index| source.value_at_fraction(index as f32 / last)
            .and_then(|value| integer(&value))).collect::<Result<Vec<_>, _>>()?;
        native_hwui_vector_animator_int_data(holder, data.as_ptr(), count as i32);
    }
    Ok(())
}

struct FinishRunnable;
impl TypedEventDispatcher<(Arc<Instance>, i32)> for FinishRunnable {
    fn dispatch(&self, event: (Arc<Instance>, i32)) {
        // Runtime dispatches try_dispatch, preserving the actual original failure.
        self.try_dispatch(event).expect("Runtime must use fallible Runnable dispatch");
    }
    fn try_dispatch(&self, (drawable, id): (Arc<Instance>, i32))
        -> Result<(), crate::native_handler_runtime_owner::CallbackFailure> {
        let borrowed = DrawableBorrow { handle: Arc::as_ptr(&drawable), lease: std::marker::PhantomData };
        borrowed.vector_animation_finished(id).map_err(|error| unsafe {
            crate::native_handler_runtime_owner::CallbackFailure::from_owned_runtime_handle(error.into_owned_handle()) })
    }
}
// ABI-INTEROP: AnimationListenerBridge
unsafe extern "C" fn release_finished(context: *const c_void) {
    drop(Arc::from_raw(context.cast::<Instance>()));
}
// ABI-INTEROP: onAnimationFinished
unsafe extern "C" fn post_finished(context: *const c_void, id: i32) {
    Arc::increment_strong_count(context.cast::<Instance>());
    let drawable = Arc::from_raw(context.cast::<Instance>());
    let handler = drawable.lock().unwrap().animated_vector_animator.as_ref().unwrap()
        .handler.as_ref().expect("original nStart created mHandler").clone();
    // Fresh original lambda Runnable identity; same Handler ID and callback
    // message classification. The payload roots the real AVD to recycle/drop.
    match handler.typed(Arc::new(FinishRunnable)).send((drawable, id), MessageOptions {
        callback_token: Some(CallbackToken::new()), ..MessageOptions::default()
    }) {
        Ok(()) | Err(HandlerError::QueueClosed) => (), // ignored original post boolean
        // This owner TypedHandler always enqueues a fresh typed target. It neither executes
        // FinishRunnable nor invokes a Message lifecycle at send time. Allocations retain
        // the current native infallible contract; no original listener failure is hidden here.
        Err(error) => unreachable!("AVD asynchronous typed send has no callback failure producer: {error}"),
    }
}

#[allow(clippy::result_large_err)]
impl DrawableBorrow<'_> {
    fn vector_set_pointer(&self) -> *mut c_void {
        self.instance().lock().unwrap().animated_vector_animator.as_ref().unwrap().pointer.as_ptr()
    }
    pub(super) fn invalidate_vector(&self) -> Result<(), CallbackFailure> {
        let callback = self.instance().lock().unwrap().background_callback();
        if let Some(callback) = callback { unsafe { callback.invalidate(self.handle.cast())?; } }
        Ok(())
    }
    pub(super) fn vector_init(&self, set: &Animator) -> Result<(), CallbackFailure> {
        if self.instance().lock().unwrap().animated_vector_animator.as_ref().unwrap().initialized {
            return Err(native_throwable_sdk::unsupported_operation_message(Some(
                &"VectorDrawableAnimator cannot be re-initialized".to_utf16_vec())));
        }
        if self.instance().lock().unwrap().animated_vector_animator.as_ref().unwrap().ui {
            return self.vector_init_ui(set);
        }
        self.vector_parse(set, 0)?;
        let state = self.instance().lock().unwrap().animated_vector_state();
        let vector = state.lock().unwrap().as_ref().unwrap().vector.clone();
        let tree = match vector.lock().unwrap().constant.kind.clone() {
            DrawableKind::NativeVector(tree) => tree, _ => unreachable!(),
        };
        let pointer = tree.lock().unwrap().as_ref().unwrap().animator_native_pointer().map_err(property_failure)?;
        unsafe { native_hwui_vector_animator_set_target(self.vector_set_pointer(), pointer); }
        self.instance().lock().unwrap().animated_vector_animator.as_mut().unwrap().initialized = true;
        let total = set.total_duration()?;
        let mut drawable = self.instance().lock().unwrap();
        let native = drawable.animated_vector_animator.as_mut().unwrap();
        native.total_duration = total;
        native.infinite = total == -1;
        native.reversible = true;
        if native.contains_sequential || native.start_delays.iter().any(|delay| *delay > 0) {
            native.reversible = false;
        }
        Ok(())
    }
    fn vector_init_ui(&self, prototype: &Animator) -> Result<(), CallbackFailure> {
        let set = prototype.clone_unstarted();
        // mSet is committed before getTotalDuration in the original UI constructor.
        self.instance().lock().unwrap().animated_vector_animator.as_mut().unwrap().ui_set = Some(set.clone());
        let duration = set.total_duration()?;
        let mut drawable = self.instance().lock().unwrap();
        let animator = drawable.animated_vector_animator.as_mut().unwrap();
        animator.total_duration = duration;
        animator.infinite = duration == -1;
        animator.initialized = true;
        Ok(())
    }
    pub(super) fn vector_fallback_to_ui(&self) -> Result<(), CallbackFailure> {
        let fallback = {
            let drawable = self.instance().lock().unwrap();
            let animator = drawable.animated_vector_animator.as_ref().unwrap();
            !animator.ui && !animator.started && !animator.pending_actions.is_empty()
        };
        if !fallback { return Ok(()); }
        self.instance().lock().unwrap().animated_vector_animator.as_mut().unwrap().ui = true;
        let prototype = self.instance().lock().unwrap().animated_vector_xml_set.clone();
        if let Some(prototype) = prototype { self.vector_init_ui(&prototype)?; }
        // Same ordered transfer and normal-only clear. A failure retains the
        // already-applied prefix, not a fabricated successful transfer.
        let mut index = 0;
        loop {
            let action = self.instance().lock().unwrap().animated_vector_animator.as_ref().unwrap()
                .pending_actions.get(index).copied();
            let Some(action) = action else { break; };
            self.vector_request(action)?;
            index += 1;
        }
        self.instance().lock().unwrap().animated_vector_animator.as_mut().unwrap().pending_actions.clear();
        Ok(())
    }
    pub(super) fn vector_ui_set(&self) -> Option<Animator> {
        self.instance().lock().unwrap().animated_vector_animator.as_ref().unwrap().ui_set.clone()
    }
    pub(super) fn vector_visibility(&self, visible: bool) -> Result<(), CallbackFailure> {
        let (infinite, set) = {
            let drawable = self.instance().lock().unwrap();
            let animator = drawable.animated_vector_animator.as_ref().unwrap();
            (animator.infinite, animator.ui_set.clone())
        };
        if let Some(set) = set {
            if infinite && set.is_started() {
                if visible { set.resume()?; } else { set.pause()?; }
            }
        } else {
            self.instance().lock().unwrap().platform_animated_vector_visibility()?;
        }
        Ok(())
    }
    fn vector_parse(&self, set: &Animator, mut time: i64) -> Result<(), CallbackFailure> {
        let children = set.child_animations().expect("original AnimatorSet");
        let together = set.should_play_together()?;
        for child in children {
            if child.child_animations().is_some() { self.vector_parse(&child, time)?; }
            else { self.vector_create_child(&child, time)?; }
            if !together {
                time = time.wrapping_add(child.total_duration()?);
                self.instance().lock().unwrap().animated_vector_animator.as_mut().unwrap().contains_sequential = true;
            }
        }
        Ok(())
    }
    fn vector_create_child(&self, animator: &Animator, time: i64) -> Result<(), CallbackFailure> {
        let Some(target) = animator.object_target() else { return Ok(()) };
        let count = animator.property_count();
        if let Some(node) = target.downcast_ref::<Mutex<Node>>() {
            let kind = node.lock().unwrap().kind();
            let pointer = node.lock().unwrap().animator_native_pointer();
            for index in 0..count {
                let values = animator.property_values(index)?;
                let name = values.name.as_deref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let property = match kind {
                    0 => ["rotation", "pivotX", "pivotY", "scaleX", "scaleY", "translateX", "translateY"]
                        .iter().position(|key| *key == name).map_or(-1, |index| index as i32),
                    1 => ["strokeWidth", "strokeColor", "strokeAlpha", "fillColor", "fillAlpha", "trimPathStart", "trimPathEnd", "trimPathOffset"]
                        .iter().position(|key| *key == name).map_or(-1, |index| index as i32),
                    2 => -1, _ => unreachable!(),
                };
                if kind == 0 {
                    if values.value_type != ValueType::Float || property < 0 { continue; }
                } else if name == "pathData" && values.value_type == ValueType::Path {
                    let (PropertyValue::Path(start), PropertyValue::Path(end)) = (&values.start, &values.end)
                        else { unreachable!("PathData holder endpoints") };
                    let holder = {
                        let start = start.lock().unwrap();
                        let end = end.lock().unwrap();
                        // HWUI copies both endpoints before this synchronous call returns.
                        unsafe { native_hwui_vector_animator_path_data_holder(pointer,
                            start.native_ptr(), end.native_ptr()) }
                    };
                    self.vector_add_child(holder, &values, animator, time)?;
                    continue;
                } else if kind == 2 {
                    if !self.vector_ignore_invalid() {
                        return Err(native_throwable_sdk::illegal_argument_message(Some(
                            &"ClipPath only supports PathData property".to_utf16_vec())));
                    }
                    continue;
                } else if values.value_type == ValueType::Path {
                    if self.vector_ignore_invalid() { continue; }
                    return Err(native_throwable_sdk::unsupported_operation_message(Some(
                        &format!("Property: {name} does not support PathData").to_utf16_vec())));
                } else if values.value_type == ValueType::Float && property < 0 {
                    if self.vector_ignore_invalid() { continue; }
                    return Err(native_throwable_sdk::illegal_argument_message(Some(
                        &format!("Property: {name} is not supported for FullPath").to_utf16_vec())));
                }
                let holder = unsafe { match values.value_type {
                    ValueType::Float if kind == 0 => native_hwui_vector_animator_group_holder(pointer, property, float(&values.start)?, float(&values.end)?),
                    ValueType::Float => native_hwui_vector_animator_path_holder(pointer, property, float(&values.start)?, float(&values.end)?),
                    ValueType::Int => native_hwui_vector_animator_color_holder(pointer, property, integer(&values.start)?, integer(&values.end)?),
                    _ => return Err(unpaired("native holder value type")),
                } };
                self.vector_add_child(holder, &values, animator, time)?;
            }
        } else if let Some(tree) = target.downcast_ref::<Mutex<Option<VectorTree>>>() {
            let pointer = tree.lock().unwrap().as_ref().unwrap().animator_native_pointer().map_err(property_failure)?;
            let property = animator.object_parameters().property_name.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if property != "alpha" {
                if self.vector_ignore_invalid() { return Ok(()); }
                return Err(native_throwable_sdk::unsupported_operation_message(Some(
                    &"Only alpha is supported for root group".to_utf16_vec())));
            }
            let mut selected = None;
            for index in 0..count {
                let values = animator.property_values(index)?;
                let name = values.name.as_deref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if name == "alpha" { selected = Some(values); break; }
            }
            let Some(values) = selected else {
                if self.vector_ignore_invalid() { return Ok(()); }
                return Err(native_throwable_sdk::unsupported_operation_message(Some(
                    &"No alpha values are specified".to_utf16_vec())));
            };
            let holder = unsafe { native_hwui_vector_animator_alpha_holder(pointer, float(&values.start)?, float(&values.end)?) };
            self.vector_add_child(holder, &values, animator, time)?;
        }
        Ok(())
    }
    fn vector_ignore_invalid(&self) -> bool {
        let state = self.instance().lock().unwrap().animated_vector_state();
        let ignore = state.lock().unwrap().as_ref().unwrap().should_ignore_invalid_anim;
        ignore
    }
    fn vector_add_child(&self, holder: *mut c_void, values: &PropertyValues, animator: &Animator, extra: i64)
        -> Result<(), CallbackFailure> {
        let holder = UnaddedHolder(holder);
        let parameters = animator.object_parameters();
        unsafe { holder_data(holder.0, values, parameters.duration)?; }
        let interpolator = parameters.interpolator.create_native().map_err(CallbackFailure::new)?;
        // Java compound long *= float performs float promotion and narrowing.
        let delay = ((extra.wrapping_add(parameters.start_delay) as f32)
            * crate::native_value_animator::native_value_animator_duration_scale()) as i64;
        let duration = ((parameters.duration as f32)
            * crate::native_value_animator::native_value_animator_duration_scale()) as i64;
        self.instance().lock().unwrap().animated_vector_animator.as_mut().unwrap().start_delays.push(delay);
        unsafe { native_hwui_vector_animator_add(self.vector_set_pointer(), holder.0, interpolator,
            delay, duration, parameters.repeat_count, parameters.repeat_mode); }
        // PropertyAnimator now owns the exact holder, not a copy.
        std::mem::forget(holder);
        Ok(())
    }
    fn vector_use_target(&self, target: Option<crate::native_render_node::RenderNode>) -> Result<bool, CallbackFailure> {
        if let Some(target) = target {
            if target.is_attached()? {
                unsafe { target.register_vector_drawable_animator(self.vector_set_pointer())?; }
                return Ok(true);
            }
        }
        Ok(false)
    }
    pub(super) fn vector_record_target(&self, target: Option<crate::native_render_node::RenderNode>)
        -> Result<(), CallbackFailure> {
        let active = {
            let mut drawable = self.instance().lock().unwrap();
            let animator = drawable.animated_vector_animator.as_mut().unwrap();
            animator.last_seen_target = Some(target.as_ref().map_or_else(
                crate::native_render_node::RenderNodeWeak::null, crate::native_render_node::RenderNode::downgrade));
            animator.initialized || !animator.pending_actions.is_empty()
        };
        if active && self.vector_use_target(target)? {
            let mut index = 0;
            while index < self.instance().lock().unwrap().animated_vector_animator.as_ref().unwrap().pending_actions.len() {
                let action = self.instance().lock().unwrap().animated_vector_animator.as_ref().unwrap().pending_actions[index];
                self.vector_action(action)?;
                index += 1;
            }
            self.instance().lock().unwrap().animated_vector_animator.as_mut().unwrap().pending_actions.clear();
        }
        Ok(())
    }
    pub(super) fn vector_request(&self, action: i32) -> Result<(), CallbackFailure> {
        if let Some(set) = self.vector_ui_set() {
            return match action {
                1 => { if !set.is_started() { set.start()?; self.invalidate_vector()?; } Ok(()) },
                4 => set.end(),
                _ => Err(unpaired("unreached UI reset/reverse producer")),
            };
        }
        let (initialized, target) = {
            let drawable = self.instance().lock().unwrap();
            let animator = drawable.animated_vector_animator.as_ref().unwrap();
            (animator.initialized, animator.last_seen_target.as_ref().and_then(|target| target.upgrade()))
        };
        if !initialized { return Ok(()); }
        if self.vector_use_target(target)? { self.vector_action(action) }
        else {
            self.invalidate_vector()?;
            self.instance().lock().unwrap().animated_vector_animator.as_mut().unwrap().pending_actions.push(action);
            Ok(())
        }
    }
    fn vector_action(&self, action: i32) -> Result<(), CallbackFailure> {
        if action == 4 {
            unsafe { native_hwui_vector_animator_end(self.vector_set_pointer()); }
            return self.invalidate_vector();
        }
        if action != 1 { return Err(unpaired("unreached reset/reverse pending producer")); }
        self.instance().lock().unwrap().animated_vector_animator.as_mut().unwrap().started = true;
        let absent = self.instance().lock().unwrap().animated_vector_animator.as_ref().unwrap().handler.is_none();
        if absent {
            let owned = unsafe { crate::native_handler_runtime_owner::new_current_rust_message_handler(false, None) }
                .map_err(|error| unsafe { CallbackFailure::from_owned_handle(error) })?;
            let handler = unsafe { crate::native_handler_runtime_owner::handler_from_owned_native_handle(owned) };
            self.instance().lock().unwrap().animated_vector_animator.as_mut().unwrap().handler = Some(handler);
        }
        let id = {
            let mut drawable = self.instance().lock().unwrap();
            let animator = drawable.animated_vector_animator.as_mut().unwrap();
            animator.last_listener_id = animator.last_listener_id.wrapping_add(1);
            animator.last_listener_id
        };
        unsafe {
            Arc::increment_strong_count(self.handle);
            let callback = FinishedReference { context: self.handle.cast(), release: release_finished,
                invoke: post_finished };
            native_hwui_vector_animator_start(self.vector_set_pointer(), &callback, id);
        }
        self.invalidate_vector()?;
        // Original mListener is null: current ProgressBar installs no AVD
        // AnimationCallback. Its future registration has no fabricated listener.
        Ok(())
    }
    fn vector_animation_finished(&self, id: i32) -> Result<(), CallbackFailure> {
        {
            let mut drawable = self.instance().lock().unwrap();
            let animator = drawable.animated_vector_animator.as_mut().unwrap();
            if animator.last_listener_id != id { return Ok(()); }
            animator.started = false;
        }
        self.invalidate_vector()
    }
}
