// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/transition/DefaultTransitionHandler.java
// Copyright (C) 2021 The Android Open Source Project

//! Original DefaultTransitionHandler constructor, initialization and current scale/enterprise callbacks.
use crate::sorted_map::TransitionMap;
use crate::{display_controller::DisplayController,handler_executor::{HandlerExecutor,Runnable},
    shell_init::ShellInit,transaction_pool::TransactionPool,
    root_task_display_area_organizer::RootTaskDisplayAreaOrganizer};
use native_application_abi::{Reference,SourceBinding};
use native_application_client::InwardApplicationContext;
use native_context_sdk::{Context,DevicePolicyManager,NativeBroadcastReceiver,NativeBroadcastReceiverObject,
    BroadcastDelivery,BroadcastPendingResult,ReceiverCallbackError,IntentFilter,ReceiverRegistrationSpec};
use native_drawable_client::Drawable;
use native_handler_runtime::{CallbackFailure,Handler};
use native_rect_client::Rect;
use native_surface_control_sdk::{SurfaceControl, Transaction};
use native_system_resources_client::styleables::*;
use native_transition_animation_sdk::{Animation, Transformation, TransitionAnimation};
use native_transition_player_sdk::{Change, Root, TransitionInfo};
use native_value_animator_client::{AnimationListener, ValueAnimator, ValueListener, ValueUpdateAction, ValueUpdateListener};
use native_surface_session_sdk::SurfaceSession;
use std::{sync::{Arc,Mutex,Weak}};
use once_cell::sync::OnceCell;
mod resources{include!(concat!(env!("OUT_DIR"),"/default_transition_resource_ids.rs"));}
const TAG:&str="ShellTransitions";
const ACTION:&str="android.app.action.DEVICE_POLICY_RESOURCE_UPDATED";
const MAX_ANIMATION_DURATION: i64 = 3000;
const DEFAULT_APP_TRANSITION_DURATION: i64 = 336;
const MAX_ROTATION_ANIMATION_DURATION: i64 = 10_000;
const SCREEN_FREEZE_LAYER_BASE: i32 = 2_010_000;
const SHOW_WALLPAPER: i32 = 1;
const TRANSLUCENT: i32 = 1 << 2;
const IS_DISPLAY: i32 = 1 << 5;
const NON_APP_WINDOW: i32 = (1 << 1) | (1 << 8) | (1 << 16);
const EMBEDDED_BEHIND_STARTING_WINDOW: i32 = (1 << 9) | (1 << 14);
const BACK_GESTURE_ANIMATED: i32 = 1 << 17;

struct RunningTransition {
    animators: Vec<RunningAnimator>,
    finish: crate::transitions::TransitionFinish,
    auxiliary: Vec<SurfaceControl>,
}

#[derive(Clone)]
struct RunningAnimator {
    animator: ValueAnimator,
    frame: Arc<SurfaceAnimation>,
}

struct SurfaceAnimation {
    // Live references for this animator's Shell token and end callback.
    owner: Weak<DefaultTransitionHandler>,
    token: binder::SpIBinder,
    index: usize,
    // Same Framework objects and original pooled transaction, owned through the last frame.
    animation: Animation,
    transformation: Transformation,
    transaction: Mutex<Option<Transaction>>,
    leash: SurfaceControl,
    position: [i32; 2],
    clip: [i32; 4],
    duration: i64,
}

impl SurfaceAnimation {
    fn apply(&self, time: i64, transaction: &Transaction) -> Result<(), CallbackFailure> {
        let sample = self.animation.sample(time, &self.transformation, self.position)?;
        let [dsdx, dtdx, x, dtdy, dsdy, y, _, _, _] = sample.matrix;
        let leash = Some(&self.leash);
        transaction.set_matrix(leash, dsdx, dtdx, dtdy, dsdy)?;
        transaction.set_position(leash, x, y)?;
        transaction.set_alpha(leash, sample.alpha)?;
        let [left, top, right, bottom] = sample.insets.map(|inset| inset.min(0));
        if [left, top, right, bottom] != [0; 4] && self.clip[2] > 0 && self.clip[3] > 0 {
            transaction.set_window_crop(leash, Some([
                self.clip[0].wrapping_add(left), self.clip[1].wrapping_add(top),
                self.clip[2].wrapping_sub(right), self.clip[3].wrapping_sub(bottom),
            ]))?;
        }
        let frame = native_choreographer_client::Choreographer::get_instance()?;
        transaction.set_frame_timeline_vsync(frame.get_vsync_id())?;
        transaction.apply()
    }

    fn update(&self, animator: &ValueAnimator) -> Result<(), CallbackFailure> {
        let current = self.transaction.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(transaction) = &*current {
            self.apply(animator.current_play_time()?.min(self.duration), transaction)?;
        }
        Ok(())
    }

    fn finish(&self) -> Result<(), CallbackFailure> {
        let (transaction, result) = {
            let mut current = self.transaction.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(transaction) = current.take() else { return Ok(()); };
            let result = self.apply(self.duration, &transaction);
            (transaction, result)
        };
        let Some(owner) = self.owner.upgrade() else { return result.and(transaction.close()); };
        let released = if result.is_ok() { owner.pool.release(transaction) } else { transaction.close() };
        let same = self.owner.clone();
        let token = self.token.clone();
        let index = self.index;
        let completed = owner.main_executor.execute(Runnable::new(move || {
            same.upgrade().ok_or_else(retired)?.animation_ended(&token, index)
        }));
        result.and(released).and(completed)
    }

    fn discard(&self) -> Result<(), CallbackFailure> {
        let transaction = self.transaction.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        match transaction {
            Some(transaction) => transaction.close(),
            None => Ok(()),
        }
    }
}

#[derive(Clone, Copy)]
enum WallpaperTransit {
    None,
    Open,
    Close,
    IntraOpen,
    IntraClose,
}

fn wallpaper_transit(kind: i32, changes: &[Change]) -> WallpaperTransit {
    use crate::transition_surfaces::{closing, opening};
    let mut opens = false;
    let mut closes = false;
    for change in changes.iter().filter(|change| change.flags & SHOW_WALLPAPER != 0) {
        opens |= opening(change.mode);
        closes |= closing(change.mode);
    }
    match (opens, closes) {
        (true, true) if opening(kind) => WallpaperTransit::IntraOpen,
        (true, true) => WallpaperTransit::IntraClose,
        (true, false) => WallpaperTransit::Open,
        (false, true) => WallpaperTransit::Close,
        _ => WallpaperTransit::None,
    }
}

fn only_translucent(changes: &[Change]) -> bool {
    let mut visibility = changes.iter().filter(|change| change.mode != crate::transition_surfaces::CHANGE);
    visibility.next().is_some_and(|first| first.flags & TRANSLUCENT != 0
        && visibility.all(|change| change.flags & TRANSLUCENT != 0))
}

fn animation_attribute(kind: i32, change: &Change, wallpaper: WallpaperTransit) -> Option<(i32, bool)> {
    use crate::transition_surfaces::{CLOSE, OPEN, TO_BACK, TO_FRONT, opening};
    let enter = opening(change.mode);
    let task = change.task.is_some();
    let translucent = change.flags & TRANSLUCENT != 0 && (kind == OPEN || (kind == CLOSE && !enter));
    let (attrs, translucent) = match wallpaper {
        WallpaperTransit::IntraOpen => ((WINDOWANIMATION_WALLPAPERINTRAOPENENTERANIMATION,
            WINDOWANIMATION_WALLPAPERINTRAOPENEXITANIMATION), false),
        WallpaperTransit::IntraClose => ((WINDOWANIMATION_WALLPAPERINTRACLOSEENTERANIMATION,
            WINDOWANIMATION_WALLPAPERINTRACLOSEEXITANIMATION), false),
        WallpaperTransit::Open => ((WINDOWANIMATION_WALLPAPEROPENENTERANIMATION,
            WINDOWANIMATION_WALLPAPEROPENEXITANIMATION), false),
        WallpaperTransit::Close => ((WINDOWANIMATION_WALLPAPERCLOSEENTERANIMATION,
            WINDOWANIMATION_WALLPAPERCLOSEEXITANIMATION), false),
        WallpaperTransit::None => {
            if translucent && !task { return None; }
            let attrs = match kind {
                OPEN if task && !translucent => (WINDOWANIMATION_TASKOPENENTERANIMATION, WINDOWANIMATION_TASKOPENEXITANIMATION),
                OPEN if task && !enter => (0, WINDOWANIMATION_ACTIVITYCLOSEEXITANIMATION),
                OPEN => (WINDOWANIMATION_ACTIVITYOPENENTERANIMATION, WINDOWANIMATION_ACTIVITYOPENEXITANIMATION),
                CLOSE if task && !translucent => (WINDOWANIMATION_TASKCLOSEENTERANIMATION, WINDOWANIMATION_TASKCLOSEEXITANIMATION),
                CLOSE => (WINDOWANIMATION_ACTIVITYCLOSEENTERANIMATION, WINDOWANIMATION_ACTIVITYCLOSEEXITANIMATION),
                TO_FRONT => (WINDOWANIMATION_TASKTOFRONTENTERANIMATION, WINDOWANIMATION_TASKTOFRONTEXITANIMATION),
                TO_BACK => (WINDOWANIMATION_TASKTOBACKENTERANIMATION, WINDOWANIMATION_TASKTOBACKEXITANIMATION),
                _ => return None,
            };
            (attrs, translucent)
        }
    };
    let attribute = if enter { attrs.0 } else { attrs.1 };
    (attribute != 0).then_some((attribute as i32, translucent))
}

struct ScreenRotation {
    start_size: [i32; 2],
    end_size: [i32; 2],
    delta: i32,
    custom: bool,
}

impl ScreenRotation {
    fn for_change(change: &Change) -> Self {
        Self {
            start_size: dimensions(change.start),
            end_size: dimensions(change.end),
            delta: if change.start_rotation >= 0 && change.end_rotation >= 0 {
                (change.start_rotation - change.end_rotation).rem_euclid(4)
            } else { 0 },
            custom: matches!(change.rotation_animation, 1 | 2),
        }
    }

    fn transform_screenshot(&self, transaction: &Transaction, capture: &SurfaceControl)
        -> Result<(), CallbackFailure> {
        let [width, height] = self.start_size.map(|value| value as f32);
        let [end_width, end_height] = self.end_size.map(|value| value as f32);
        let (position, matrix) = match self.delta {
            1 => ([height, 0.0], [0.0, 1.0, -1.0, 0.0]),
            2 => ([width, height], [-1.0, 0.0, 0.0, -1.0]),
            3 => ([0.0, width], [0.0, -1.0, 1.0, 0.0]),
            _ if width > 0.0 && height > 0.0
                && (end_width > width) == (end_height > height)
                && self.end_size != self.start_size => {
                let scale = (end_width / width).max(end_height / height);
                ([0.0; 2], [scale, 0.0, 0.0, scale])
            }
            _ => ([0.0; 2], [1.0, 0.0, 0.0, 1.0]),
        };
        transaction.set_position(Some(capture), position[0], position[1])?;
        transaction.set_matrix(Some(capture), matrix[0], matrix[1], matrix[2], matrix[3])
    }

    fn animation_resources(&self) -> (u32, u32) {
        if self.custom {
            return (resources::ROTATION_ANIMATION_ENTER, resources::SCREEN_ROTATE_ALPHA);
        }
        match self.delta {
            1 => (resources::SCREEN_ROTATE_PLUS_90_ENTER, resources::SCREEN_ROTATE_PLUS_90_EXIT),
            2 => (resources::SCREEN_ROTATE_180_ENTER, resources::SCREEN_ROTATE_180_EXIT),
            3 => (resources::SCREEN_ROTATE_MINUS_90_ENTER, resources::SCREEN_ROTATE_MINUS_90_EXIT),
            _ => (resources::ROTATION_ANIMATION_ENTER, resources::SCREEN_ROTATE_0_EXIT),
        }
    }
}
struct CounterRotatorHelper{
    // Original initially empty owner map; only real positive rotator creation may populate it.
    _rotators:TransitionMap<CounterRotator>,
    _last_rotation:i32,_last_bounds:Rect,
}
struct CounterRotator{_surface:Option<native_surface_control_sdk::SurfaceControl>}
struct Fields{
    scale:f32,enterprise:Option<Drawable>,
    animations: TransitionMap<RunningTransition>,
}
/// Actual Shell handler fields remain in SystemUI; shared Framework objects remain in Framework.
pub struct DefaultTransitionHandler{
    same: Weak<Self>,
    context:InwardApplicationContext,main_handler:Handler,main_executor:Arc<HandlerExecutor>,
    anim_executor:Arc<HandlerExecutor>,_display:Arc<DisplayController>,pool:Arc<TransactionPool>,
    _root_tda:OnceCell<Arc<RootTaskDisplayAreaOrganizer>>,_animation:OnceCell<TransitionAnimation>,_session:SurfaceSession,
    policy:OnceCell<Option<DevicePolicyManager>>,_current_user:OnceCell<i32>,receiver:NativeBroadcastReceiverObject,
    _rotator:Mutex<CounterRotatorHelper>,_insets:Mutex<Rect>,
    fields:Mutex<Fields>,source:SourceBinding,
}
struct EnterpriseReceiver(Weak<DefaultTransitionHandler>);
impl NativeBroadcastReceiver for EnterpriseReceiver{
    fn outward_reference(&self)->Result<Option<Reference>,CallbackFailure>{
        let owner=self.0.upgrade().ok_or_else(retired)?;
        Ok(Some(unsafe { Reference::from_raw_parts(Arc::into_raw(owner).cast(),retain_enterprise,release_enterprise) }))
    }
    fn on_receive(&self,_receiver:&NativeBroadcastReceiverObject,delivery:&BroadcastDelivery,
        _pending:&mut BroadcastPendingResult,_outer:&Reference)->Result<(),ReceiverCallbackError>{
        if delivery.intent.extra_resource_type.unwrap_or(-1)!=1{return Ok(());}
        let owner=self.0.upgrade().ok_or_else(||ReceiverCallbackError::Original(retired()))?;
        owner.update_enterprise().map_err(ReceiverCallbackError::Original)
    }
}
impl DefaultTransitionHandler{
    /// Original eight constructor inputs plus independent instance source metadata.
    // Keep original constructor argument/source boundaries and lifetimes.
    #[allow(clippy::too_many_arguments)]
    pub fn new(context:InwardApplicationContext,shell_init:Arc<ShellInit>,display:Arc<DisplayController>,
        pool:Arc<TransactionPool>,main_executor:Arc<HandlerExecutor>,main_handler:Handler,
        anim_executor:Arc<HandlerExecutor>,root_tda:Arc<RootTaskDisplayAreaOrganizer>,
        source:SourceBinding)->Result<Arc<Self>,CallbackFailure>{
        let _root=source.rooted().ok_or_else(retired)?;
        // Original DefaultTransitionHandler instance field initializer precedes its body.
        let session=SurfaceSession::new()?;
        let rotation_bounds = Rect::new()?;
        let insets = Rect::new()?;
        let owner=Arc::new_cyclic(|same|Self{
            receiver:NativeBroadcastReceiverObject::new_with_source(
                "com.android.wm.shell.transition.DefaultTransitionHandler$1",
                Box::new(EnterpriseReceiver(same.clone())),Some(source.reference())),
            same: same.clone(), context:context.clone(),main_handler,main_executor,anim_executor,_display:display,pool,
            _root_tda:OnceCell::new(),_animation:OnceCell::new(),_session:session,policy:OnceCell::new(),_current_user:OnceCell::new(),
            _rotator:Mutex::new(CounterRotatorHelper{
                _rotators:TransitionMap::default(),_last_rotation:0,_last_bounds:rotation_bounds}),
            _insets:Mutex::new(insets),
            fields:Mutex::new(Fields{scale:1.0,enterprise:None,animations:TransitionMap::default()}),source});
        // These final fields are assigned only at their original constructor points.
        // In particular an addInitCallback logging failure retains the escaped partial
        // this without assigning the subsequent mRootTDAOrganizer field.
        let animation=TransitionAnimation::new(rooted_context(&context)?.as_abi(),false,TAG)?;
        assert!(owner._animation.set(animation).is_ok(),"original final animation assigned once");
        extern "C"{fn getuid()->u32;}
        let current_user=(unsafe{getuid()}as i32)/100_000;
        assert!(owner._current_user.set(current_user).is_ok(),"original final user assigned once");
        let policy=rooted_context(&owner.context)?.device_policy_manager()
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        assert!(owner.policy.set(policy).is_ok(),"original final DPM assigned once");
        let callback=owner.clone();
        shell_init.add_init_callback(Runnable::new(move||callback.on_init()),"DefaultTransitionHandler")?;
        assert!(owner._root_tda.set(root_tda).is_ok(),"original final root TDA assigned once");
        Ok(owner)
    }
    fn on_init(&self)->Result<(),CallbackFailure>{
        self.update_enterprise()?;
        let context=rooted_context(&self.context)?;
        let mut filter=IntentFilter::default();filter.add_action(ACTION);
        context.register_receiver(&self.receiver,ReceiverRegistrationSpec{
            filter,required_permission:None,flags:0},Some(&self.main_handler))
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        native_attribute_cache_sdk::init(context.as_abi())
    }
    fn update_enterprise(&self)->Result<(),CallbackFailure>{
        let policy=self.policy.get().and_then(Option::as_ref).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let context=rooted_context(&self.context)?;
        let drawable=policy.resource_drawable("WORK_PROFILE_ICON","OUTLINE","PROFILE_SWITCH_ANIMATION",
            &self.source,||context.drawable(resources::IC_CORP_BADGE))?;
        let retired=std::mem::replace(&mut self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).enterprise,drawable);
        drop(retired);Ok(())
    }
    /// Original handler setting commits the exact float, without normalization here.
    pub fn set_animation_scale(&self,scale:f32){self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).scale=scale;}

    fn scale_for_transition(&self, token: &binder::SpIBinder) -> Result<f32, CallbackFailure> {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if fields.animations.contains_key(token) {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"Got a duplicate startAnimation call".encode_utf16().collect::<Vec<_>>())));
        }
        Ok(fields.scale)
    }

    pub(crate) fn start_configuration_animation(&self, token: &binder::SpIBinder,
        info: &TransitionInfo, start: &Transaction, finish: crate::transitions::TransitionFinish)
        -> Result<bool, CallbackFailure> {
        use crate::transition_surfaces::{CHANGE, change};

        let fields = info.fields()?;
        let changes = (0..fields.change_count).map(|index| change(info, index))
            .collect::<Result<Vec<_>, _>>()?;
        if changes.iter().any(|target| target.start_display != target.end_display) { return Ok(false); }
        let scale = self.scale_for_transition(token)?;
        let roots = (0..fields.root_count).map(|index|
            info.root(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure))
            .collect::<Result<Vec<_>, _>>()?;
        let mut animators = Vec::new();
        let mut temporary = Vec::new();
        let prepared = (|| {
            let display = changes.iter().position(|target| target.mode == CHANGE && target.flags & IS_DISPLAY != 0);
            for (index, target) in changes.iter().enumerate().rev() {
                if target.mode != CHANGE || target.flags & NON_APP_WINDOW != 0 { continue; }
                if let Some(display) = display {
                    if index != display { continue; }
                }
                if target.task.as_ref().is_some_and(|task| task.windowing_mode() == 2) { continue; }
                let root = roots.iter().find(|root| root.display_id == target.end_display)
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let independent = info.is_independent(index)?;
                let position = if target.parent.is_some() {
                    target.end_offset
                } else {
                    [target.end[0].wrapping_sub(root.offset[0]), target.end[1].wrapping_sub(root.offset[1])]
                };
                // setup_hierarchy positions independent containers at their start bounds.
                start.set_position(Some(&target.leash), position[0] as f32, position[1] as f32)?;
                let size = dimensions(target.end);
                if target.task.is_some() {
                    start.set_window_crop_size(Some(&target.leash), size[0], size[1])?;
                }
                if !independent { continue; }
                if target.flags & IS_DISPLAY != 0
                    || (target.parent.is_none() && target.start_rotation != target.end_rotation) {
                    self.prepare_rotation_animators(token, start, target, root, index * 2, scale,
                        &mut animators, &mut temporary)?;
                    continue;
                }
                let animation = Animation::new_alpha(1.0, 1.0);
                animation.set_duration(DEFAULT_APP_TRANSITION_DURATION)?;
                animators.push(self.build_surface_animator(token, index * 2, animation, target.leash.clone(),
                    position, size, size, scale, MAX_ANIMATION_DURATION)?);
            }
            Ok(())
        })();
        if let Err(failure) = prepared {
            for animation in &animators { let _ = animation.frame.discard(); }
            let _ = self.retire_animation_surfaces(&temporary);
            return Err(failure);
        }
        self.run_surface_animators(token, start, finish, animators, temporary)
    }

    fn prepare_rotation_animators(&self, token: &binder::SpIBinder, start: &Transaction,
        target: &Change, root: &Root, index: usize, scale: f32,
        animators: &mut Vec<RunningAnimator>, temporary: &mut Vec<SurfaceControl>)
        -> Result<(), CallbackFailure> {
        let rotation = ScreenRotation::for_change(target);
        let (enter_resource, exit_resource) = rotation.animation_resources();
        let effect = SurfaceControl::new_effect_layer(&self._session, &root.leash,
            "Animation leash of screenshot rotation", "ShellRotationAnimation")?;
        temporary.push(effect.clone());
        let (snapshot, luma) = if let Some(snapshot) = target.snapshot.clone() {
            temporary.push(snapshot.clone());
            start.reparent(&snapshot, Some(&effect))?;
            (snapshot, target.snapshot_luma)
        } else {
            let Some((snapshot, luma)) = SurfaceControl::capture_rotation_layer(
                &self._session, &target.leash, &effect, start, rotation.start_size)?
            else {
                let _ = native_log_output::warning(native_log_output::SYSTEM, TAG,
                    "Unable to take screenshot of rotating window");
                return Ok(());
            };
            temporary.push(snapshot.clone());
            (snapshot, luma)
        };
        let context = rooted_context(&self.context)?;
        let enter = Animation::load_resource(context.as_abi(), enter_resource)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let exit = Animation::load_resource(context.as_abi(), exit_resource)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        start.set_layer(Some(&effect), SCREEN_FREEZE_LAYER_BASE)?;
        start.show(Some(&effect))?;
        start.set_window_crop_size(Some(&target.leash), rotation.end_size[0], rotation.end_size[1])?;
        if !rotation.custom {
            let backdrop = SurfaceControl::new_color_layer(&self._session, Some(&root.leash),
                "BackColorSurface", "ShellRotationAnimation")?;
            temporary.push(backdrop.clone());
            start.set_layer(Some(&backdrop), -1)?;
            start.set_color(Some(&backdrop), [luma; 3])?;
            start.show(Some(&backdrop))?;
        }
        rotation.transform_screenshot(start, &snapshot)?;
        let position = [
            target.end[0].wrapping_sub(root.offset[0]),
            target.end[1].wrapping_sub(root.offset[1]),
        ];
        animators.push(self.build_surface_animator(token, index, enter, target.leash.clone(), position,
            rotation.end_size, rotation.start_size, scale, MAX_ROTATION_ANIMATION_DURATION)?);
        animators.push(self.build_surface_animator(token, index + 1, exit, effect, position,
            rotation.end_size, rotation.start_size, scale, MAX_ROTATION_ANIMATION_DURATION)?);
        Ok(())
    }

    pub(crate) fn start_task_animation(&self, token: &binder::SpIBinder, info: &TransitionInfo,
        kind: i32, start: &Transaction, finish: crate::transitions::TransitionFinish)
        -> Result<bool, CallbackFailure> {
        use crate::transition_surfaces::{CLOSE, OPEN, TO_BACK, TO_FRONT, opening, closing, change};
        if !matches!(kind, OPEN | CLOSE | TO_BACK | TO_FRONT) { return Ok(false); }
        let fields = info.fields()?;
        let changes = (0..fields.change_count).map(|index| change(info, index))
            .collect::<Result<Vec<_>, _>>()?;
        if changes.iter().any(|change| change.flags & IS_DISPLAY != 0
            || change.start_display != change.end_display) {
            return Ok(false);
        }
        let scale = self.scale_for_transition(token)?;
        let wallpaper = wallpaper_transit(kind, &changes);
        let only_translucent = only_translucent(&changes);
        let change_count = fields.change_count as i32;
        let mut animators = Vec::new();
        for (index, change) in changes.into_iter().enumerate().rev() {
            if change.flags & (NON_APP_WINDOW | BACK_GESTURE_ANIMATED) != 0
                || change.flags & EMBEDDED_BEHIND_STARTING_WINDOW == EMBEDDED_BEHIND_STARTING_WINDOW
                || change.flags & crate::transition_surfaces::TRANSFER_STARTING != 0 && opening(kind)
                || !info.is_independent(index)? {
                continue;
            }
            if !opening(change.mode) && !closing(change.mode) { continue; }
            let Some((attr, translucent)) = animation_attribute(kind, &change, wallpaper) else { continue; };
            let settings = self._animation.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let Some(animation) = settings.load_default_animation(attr, translucent)? else { continue; };
            if opening(kind) && change.task.is_some() {
                let split = change_count + 1;
                if closing(change.mode) && (matches!(wallpaper, WallpaperTransit::Open) || only_translucent) {
                    start.set_layer(Some(&change.leash), split + change_count - index as i32)?;
                } else if opening(change.mode) && matches!(wallpaper, WallpaperTransit::Open) {
                    start.set_layer(Some(&change.leash), split - index as i32)?;
                }
            }
            let size = dimensions(if closing(change.mode) { change.start } else { change.end });
            let parent = dimensions(change.end);
            animators.push(self.build_surface_animator(token, index, animation, change.leash,
                change.end_offset, size, parent, scale, MAX_ANIMATION_DURATION)?);
        }
        self.run_surface_animators(token, start, finish, animators, Vec::new())
    }

    fn build_surface_animator(&self, token: &binder::SpIBinder, index: usize, animation: Animation,
        leash: SurfaceControl, position: [i32; 2], size: [i32; 2], parent: [i32; 2], scale: f32,
        duration_limit: i64)
        -> Result<RunningAnimator, CallbackFailure> {
        animation.initialize(size, parent)?;
        animation.restrict_duration(duration_limit)?;
        animation.scale_duration(scale)?;
        let duration = animation.duration_hint()?;
        let animator = ValueAnimator::of_float_pair(0.0, 1.0)?;
        animator.override_duration_scale(1.0)?;
        animator.set_duration(duration)?;
        let transaction = self.pool.acquire()?;
        let state = Arc::new(SurfaceAnimation {
            owner: self.same.clone(), token: token.clone(), index,
            animation, transformation: Transformation::default(),
            transaction: Mutex::new(Some(transaction)), leash, position,
            clip: [0, 0, parent[0], parent[1]], duration,
        });
        animator.add_update_listener(ValueUpdateListener::shared(state.clone()))?;
        animator.add_listener(ValueListener::shared(state.clone()))?;
        Ok(RunningAnimator { animator, frame: state })
    }

    fn run_surface_animators(&self, token: &binder::SpIBinder, start: &Transaction,
        finish: crate::transitions::TransitionFinish, animators: Vec<RunningAnimator>,
        auxiliary: Vec<SurfaceControl>) -> Result<bool, CallbackFailure> {
        if let Err(failure) = start.apply() {
            for animation in &animators { let _ = animation.frame.discard(); }
            let _ = self.retire_animation_surfaces(&auxiliary);
            return Err(failure);
        }
        if animators.is_empty() {
            self.retire_animation_surfaces(&auxiliary).and(finish(None, None))?;
            return Ok(true);
        }
        let source = self.source.clone();
        let scheduled = animators.clone();
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .animations.insert(token.clone(), RunningTransition { animators, finish, auxiliary });
        let admission = self.anim_executor.execute(Runnable::new(move || {
            let mut started = 0;
            let result = (|| {
                let root = source.rooted().ok_or_else(retired)?;
                for animation in &scheduled {
                    started += 1;
                    animation.animator.start(&root, &source)?;
                }
                Ok(())
            })();
            if result.is_err() {
                // A start failure can leave this animator registered with the Looper.
                for animation in &scheduled[..started] { let _ = animation.animator.cancel(); }
                for animation in &scheduled { let _ = animation.frame.finish(); }
            }
            result
        }));
        if let Err(failure) = admission {
            let retired = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .animations.remove(token);
            if let Some(retired) = retired {
                self.retire_animation_surfaces(&retired.auxiliary)?;
                for animation in &retired.animators { animation.frame.discard()?; }
            }
            return Err(failure);
        }
        Ok(true)
    }

    fn retire_animation_surfaces(&self, surfaces: &[SurfaceControl]) -> Result<(), CallbackFailure> {
        if surfaces.is_empty() { return Ok(()); }
        let transaction = self.pool.acquire()?;
        let result = (|| {
            for surface in surfaces {
                if surface.is_valid()? { transaction.remove(Some(surface))?; }
            }
            transaction.apply()
        })();
        if result.is_err() {
            result.and(transaction.close())
        } else {
            self.pool.release(transaction)
        }
    }

    fn animation_ended(&self, token: &binder::SpIBinder, index: usize) -> Result<(), CallbackFailure> {
        let (retired, finished) = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(running) = fields.animations.get_mut(token) else { return Ok(()); };
            let Some(position) = running.animators.iter().position(|item| item.frame.index == index)
                else { return Ok(()); };
            let retired = running.animators.swap_remove(position);
            let finished = if running.animators.is_empty() { fields.animations.remove(token) } else { None };
            (retired, finished)
        };
        drop(retired);
        if let Some(finished) = finished {
            let cleanup = self.retire_animation_surfaces(&finished.auxiliary);
            cleanup.and((finished.finish)(None, None))?;
        }
        Ok(())
    }

    pub(crate) fn end_task_animation(&self, token: &binder::SpIBinder) -> Result<(), CallbackFailure> {
        let animators = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .animations.get(token).map(|running| running.animators.clone());
        let Some(animators) = animators else { return Ok(()); };
        self.anim_executor.execute(Runnable::new(move || {
            let mut result = Ok(());
            for animation in &animators {
                result = result.and(animation.animator.end());
            }
            result
        }))
    }

    pub(crate) fn abort_task_animation(&self, token: &binder::SpIBinder) -> Result<(), CallbackFailure> {
        let running = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .animations.remove(token);
        let Some(running) = running else { return Ok(()); };
        let mut result = Ok(());
        // Retire frame submission before the Shell queue releases the transition leashes.
        for animation in &running.animators {
            result = result.and(animation.frame.discard());
        }
        let cleanup = self.retire_animation_surfaces(&running.auxiliary);
        let animators = running.animators;
        result.and(cleanup).and(self.anim_executor.execute(Runnable::new(move || {
            let mut result = Ok(());
            for animation in &animators {
                result = result.and(animation.animator.cancel());
            }
            result
        })))
    }
}

fn dimensions(bounds: [i32; 4]) -> [i32; 2] {
    [bounds[2].wrapping_sub(bounds[0]), bounds[3].wrapping_sub(bounds[1])]
}

impl AnimationListener<ValueAnimator> for SurfaceAnimation {
    fn cancel(&self, _: &ValueAnimator) -> Result<(), CallbackFailure> { self.finish() }
    fn end(&self, _: &ValueAnimator) -> Result<(), CallbackFailure> { self.finish() }
}
impl ValueUpdateAction for SurfaceAnimation {
    fn update(&self, animator: &ValueAnimator) -> Result<(), CallbackFailure> {
        SurfaceAnimation::update(self, animator)
    }
}
fn rooted_context(context:&InwardApplicationContext)->Result<Context,CallbackFailure>{
    let rooted=context.rooted()?;Ok(Context::from_borrowed(rooted.as_abi()))
}
fn retired()->CallbackFailure{CallbackFailure::new(std::io::Error::new(
    std::io::ErrorKind::NotConnected,"DefaultTransitionHandler actual source retired"))}
// API: C:android.content.BroadcastReceiver#<init>()
unsafe extern "C" fn retain_enterprise(object:*const std::ffi::c_void){
    Arc::increment_strong_count(object.cast::<DefaultTransitionHandler>());
}
// API: C:android.content.BroadcastReceiver#<init>()
unsafe extern "C" fn release_enterprise(object:*const std::ffi::c_void){
    drop(Arc::from_raw(object.cast::<DefaultTransitionHandler>()));
}
