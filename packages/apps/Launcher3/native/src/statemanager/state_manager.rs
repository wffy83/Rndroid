// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original StateManager construction/current-state fields. The actual
//! Quickstep factory owns its two Animator fields; there is no second state
//! cache, animation runtime or implicit normal-state transition.
use crate::{launcher::Launcher,launcher_state::LauncherState};
use native_handler_runtime::{CallbackFailure,Handler,Looper};
use std::{cell::{Cell,RefCell},rc::{Rc,Weak}};
#[path="state_listeners.rs"]
mod state_listeners;
#[path="state_handlers.rs"]mod state_handlers;
#[path="state_transition.rs"]mod state_transition;
pub(crate) use state_listeners::{StateListener,StateListenerBody};
pub(crate) use state_transition::WorkspacePlayback;

/// Same original QuickstepAtomicAnimationFactory -> RecentsAtomicAnimationFactory
/// -> AtomicAnimationFactory(2) construction. Active recents animations are not
/// supplied or silently reported complete by this initial-field implementation.
struct QuickstepAtomicAnimationFactory{
    _activity:Weak<Launcher>,
    _state_element_animators:RefCell<[Option<native_value_animator_client::ObjectAnimator>;2]>,
    _hint_to_normal_duration:Cell<i32>,
}
impl QuickstepAtomicAnimationFactory{
    fn new(activity:Weak<Launcher>)->Self{Self{_activity:activity,
        _state_element_animators:RefCell::new([None,None]),_hint_to_normal_duration:Cell::new(-1)}}
}
pub(crate) trait StateHandler{
    unsafe fn set_state(&self,state:LauncherState)->Result<(),CallbackFailure>;
}
/// StateManager's original AnimationState starts without current animation,
/// playback controller, target or user control. Only that inactive constructor
/// state is created here; no start/cancel operation is faked.
struct AnimationState{
    // The original currentAnimation is an AnimatorSet, not a second VA. Only
    // its genuine nullable initial field is reached by this constructor/getter.
    current_animation:RefCell<Option<Rc<state_transition::ActiveTransition>>>,
    playback_controller: RefCell<Option<Rc<state_transition::WorkspacePlayback>>>,
    _target_state:Cell<Option<LauncherState>>,
    _change_id:Cell<i32>,_duration:Cell<i64>,_user_controlled:Cell<bool>,_anim_flags:Cell<i32>,
    _interpolators:RefCell<[Option<native_interpolator_client::Interpolator>;20]>,
}
pub struct StateManager{
    same: Weak<StateManager>,
    config:AnimationState,
    _ui_handler:Handler,
    _activity:Weak<Launcher>,
    listeners:state_listeners::StateListeners,
    handlers:state_handlers::Handlers,
    _base_state:LauncherState,
    state:Cell<LauncherState>,
    last_stable_state:Cell<LauncherState>,
    current_stable_state:Cell<LauncherState>,
    rest_state:Cell<Option<LauncherState>>,
    _atomic_animation_factory:QuickstepAtomicAnimationFactory,
}
impl StateManager{
    /// Called at Launcher.onCreate's original assignment, after controllers and
    /// before setupViews. Its caller holds the complete same Activity source.
    pub fn new(activity:&Rc<Launcher>,base:LauncherState)->Result<Rc<Self>,CallbackFailure>{
        let config=AnimationState{current_animation:RefCell::new(None),playback_controller:RefCell::new(None),
            _target_state:Cell::new(None),_change_id:Cell::new(0),_duration:Cell::new(0),
            _user_controlled:Cell::new(false),_anim_flags:Cell::new(0),
            _interpolators:RefCell::new(std::array::from_fn(|_|None))};
        let listeners=state_listeners::StateListeners::new();
        let handlers=state_handlers::Handlers::new();
        let queue=Looper::main_queue();
        let ui_handler=Handler::new_on_queue(queue.as_ref())?;
        let same=Rc::downgrade(activity);
        let factory=QuickstepAtomicAnimationFactory::new(same.clone());
        Ok(Rc::new_cyclic(|owner| Self{same: owner.clone(), config,_ui_handler:ui_handler,_activity:same,
            listeners,handlers,_base_state:base,
            state:Cell::new(base),last_stable_state:Cell::new(base),current_stable_state:Cell::new(base),
            rest_state:Cell::new(None),_atomic_animation_factory:factory}))
    }
    pub fn state(&self)->LauncherState{self.state.get()}
    pub(crate) fn add_state_listener(&self,listener:&Rc<StateListener>)->Result<(),CallbackFailure>{
        self.listeners.add(listener)
    }
    pub(crate) fn remove_state_listener(&self,listener:&Rc<StateListener>)->Result<(),CallbackFailure>{
        self.listeners.remove(listener)
    }
    pub fn current_stable_state(&self)->LauncherState{self.current_stable_state.get()}
    pub fn last_stable_state(&self)->LauncherState{self.last_stable_state.get()}
    pub fn rest_state(&self)->LauncherState{self.rest_state.get().unwrap_or(self._base_state)}
    pub fn is_in_transition(&self) -> bool {
        self.config.current_animation.borrow().is_some() || self.config.playback_controller.borrow().is_some()
    }
}
