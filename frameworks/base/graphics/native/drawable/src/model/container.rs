// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DrawableContainer's shared child state and StateListDrawable selection.
use super::*;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
use std::sync::atomic::AtomicBool;

/// Original DrawableContainer instance fields, independent of shared ConstantState.
#[cfg(any(feature = "owner_abi", native_framework_libcore))]
pub(crate) struct ContainerLocal {
    pub current:Option<Arc<Mutex<DrawableInstance>>>,
    pub last:Option<Arc<Mutex<DrawableInstance>>>,
    pub last_index:Option<usize>,
    pub transition: Option<Box<super::animated_selector::ActiveVectorTransition>>,
    pub alpha:i32,pub has_alpha:bool,
    pub enter_end:i64,pub exit_end:i64,
    pub runnable:Option<Arc<super::super::ContainerAnimationRunnable>>,
    pub owner:Weak<Mutex<DrawableInstance>>,
}
#[cfg(any(feature = "owner_abi", native_framework_libcore))]
impl ContainerLocal {
    pub fn new()->Self{Self{current:None,last:None,last_index:None,transition:None,alpha:255,has_alpha:false,
        enter_end:0,exit_end:0,runnable:None,owner:Weak::new()}}
}

#[derive(Debug, Default)]
pub(crate) struct ContainerCache {
    opacity_checked: AtomicBool,
    opacity: AtomicI32,
    stateful_checked: AtomicBool,
    stateful: AtomicBool,
}
impl ContainerCache {
    fn copied(&self) -> Self {
        Self {
            opacity_checked: AtomicBool::new(self.opacity_checked.load(Ordering::Relaxed)),
            opacity: AtomicI32::new(self.opacity.load(Ordering::Relaxed)),
            stateful_checked: AtomicBool::new(self.stateful_checked.load(Ordering::Relaxed)),
            stateful: AtomicBool::new(self.stateful.load(Ordering::Relaxed)),
        }
    }
    pub(crate) fn checked_opacity(&self) -> Option<i32> {
        if self.opacity_checked.load(Ordering::Relaxed) {
            Some(self.opacity.load(Ordering::Relaxed))
        } else { None }
    }
    pub(crate) fn set_checked_opacity(&self, opacity: i32) {
        self.opacity.store(opacity, Ordering::Relaxed);
        self.opacity_checked.store(true, Ordering::Relaxed);
    }
    fn invalidate(&self) {
        self.opacity_checked.store(false, Ordering::Relaxed);
        self.stateful_checked.store(false, Ordering::Relaxed);
    }
}

#[derive(Debug, Default)]
pub(crate) struct ContainerCallbackState {
    current: Mutex<Weak<DrawableCallbackReference>>,
    target: Mutex<Arc<ContainerCache>>,
}

impl ContainerCallbackState {
    fn invalidate_cache(&self) {
        self.target.lock().unwrap().invalidate();
    }
}

struct ChildCallback {
    #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
    child:Weak<DrawableCallbackReference>,
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    child:Weak<Mutex<DrawableInstance>>,
    state:Arc<ContainerCallbackState>,base:Arc<DrawableCallbackReference>,
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    local:Weak<Mutex<ContainerLocal>>,
}
impl ChildCallback {
    fn is_current(&self)->bool{
        #[cfg(any(feature = "owner_abi", native_framework_libcore))]
        {let Some(local)=self.local.upgrade() else { return false; };
            // Original who == mCurrDrawable compares the same object, without
            // reading its fields. A synchronous setter may still own the child
            // instance guard while invoking this callback. The weak allocation
            // identity is issued by both actual child constructors below.
            let is_current = local.lock().unwrap().current.as_ref()
                .is_some_and(|current| std::ptr::eq(self.child.as_ptr(), Arc::as_ptr(current)));
            is_current}
        #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
        self.state.current.lock().unwrap().ptr_eq(&self.child)
    }
}
impl DrawableCallback for ChildCallback {
    fn invalidate(&self){self.state.invalidate_cache();if self.is_current(){self.base.invalidate();}}
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    unsafe fn invalidate_on_owner(&self, _who: *const std::ffi::c_void)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.state.invalidate_cache();
        if !self.is_current() {
            return Ok(());
        }
        let Some(callback) = self.base.retained() else { return Ok(()); };
        let owner = self.container_owner()?;
        unsafe { callback.invalidate(Arc::as_ptr(&owner).cast()) }
    }
    fn schedule(&self,when:u64){if self.is_current(){self.base.schedule(when);}}
    fn unschedule(&self){if self.is_current(){self.base.unschedule();}}
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    unsafe fn schedule_runnable(&self,_who:*const std::ffi::c_void,task:Arc<super::super::ContainerAnimationRunnable>,when:Option<i64>)
        ->Result<(),native_handler_runtime::CallbackFailure>{
        if !self.is_current(){return Ok(());}
        let Some(callback)=self.base.retained()else{return Ok(())};
        let owner=self.container_owner()?;
        let result=match when{Some(when)=>callback.schedule(Arc::as_ptr(&owner).cast(),task,when),None=>callback.unschedule(Arc::as_ptr(&owner).cast(),task)};
        result
    }
}

#[cfg(any(feature = "owner_abi", native_framework_libcore))]
impl ChildCallback {
    fn container_owner(&self) -> Result<Arc<Mutex<DrawableInstance>>, native_handler_runtime::CallbackFailure> {
        self.local.upgrade().and_then(|local| local.lock().unwrap().owner.upgrade())
            .ok_or_else(|| super::super::owner_abi::property_failure(DrawableError::Invalid(
                "Container callback lost same original owner".to_owned(),
            )))
    }
}
// This is exactly the original temporary callback: block invalidate, forward
// schedule/unschedule to the saved callback, then restore in the existing finally.
struct BlockInvalidateCallback {
    legacy:Option<Arc<dyn DrawableCallback>>,
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    original:Option<RetainedCallback>,
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    who:usize,
}
impl BlockInvalidateCallback{
    #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
    fn legacy(legacy:Option<Arc<dyn DrawableCallback>>)->Self{Self{legacy,
        #[cfg(any(feature = "owner_abi", native_framework_libcore))]original:None,#[cfg(any(feature = "owner_abi", native_framework_libcore))]who:0}}
}
impl DrawableCallback for BlockInvalidateCallback{
    fn invalidate(&self){}
    fn schedule(&self,when:u64){if let Some(callback)=&self.legacy{callback.schedule(when);}}
    fn unschedule(&self){if let Some(callback)=&self.legacy{callback.unschedule();}}
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    unsafe fn schedule_runnable(&self,who:*const std::ffi::c_void,task:Arc<super::super::ContainerAnimationRunnable>,when:Option<i64>)
        ->Result<(),native_handler_runtime::CallbackFailure>{
        if let Some(callback)=self.original.clone(){return match when{
            Some(when)=>callback.schedule(self.who as *const _,task,when),None=>callback.unschedule(self.who as *const _,task)};}
        match &self.legacy{Some(callback)=>callback.schedule_runnable(who,task,when),None=>Ok(())}
    }
}

#[cfg(any(feature = "owner_abi", native_framework_libcore))]
#[derive(Clone,Default)]
pub(crate) struct ContainerStyle{
    pub has_filter:bool,pub filter:Option<native_application_abi::SharedReference>,
    pub has_tint:bool,pub tint:Option<ColorStateList>,
    pub has_mode:bool,pub mode:Option<i32>,
}
#[cfg(any(feature = "owner_abi", native_framework_libcore))]
impl std::fmt::Debug for ContainerStyle{
    fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result{f.debug_struct("ContainerStyle").finish_non_exhaustive()}
}

#[derive(Clone, Debug)]
pub(crate) enum ContainerChild {
    Live(Arc<Mutex<DrawableInstance>>),
    Future(Arc<DrawableConstantState>),
}

#[derive(Clone, Debug)]
pub(crate) struct StateListState {
    pub animated: Option<super::animated_selector::AnimatedState>,
    pub state_sets: Arc<Mutex<Vec<Option<Arc<[i32]>>>>>,
    pub theme_attrs: Option<Arc<[u32]>>,
}

impl StateListState {
    pub(crate) fn index_of_state_set(&self, count: usize, state: Option<&[u32]>, match_wildcard: bool) -> Option<usize> {
        let sets = self.state_sets.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let first_match = |state| sets.iter().take(count).position(|spec| spec.as_ref()
            .map_or(true, |spec| state_spec_matches(spec, state)));
        first_match(state).or_else(|| if match_wildcard { first_match(Some(&[])) } else { None })
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ContainerOwnerState {
    pub selection: ContainerSelection,
    pub base: ContainerState,
}

#[derive(Clone, Debug)]
pub(crate) enum ContainerSelection {
    StateList(StateListState),
    AnimationScaleList(super::animation_scale_list::State),
}

impl std::ops::Deref for ContainerOwnerState {
    type Target = ContainerState;
    fn deref(&self) -> &ContainerState {
        &self.base
    }
}
impl std::ops::DerefMut for ContainerOwnerState {
    fn deref_mut(&mut self) -> &mut ContainerState {
        &mut self.base
    }
}

impl ContainerOwnerState {
    pub(crate) fn new() -> Self {
        Self {
            selection: ContainerSelection::StateList(StateListState {
                animated: None,
                state_sets: Arc::new(Mutex::new(vec![None; 10])),
                theme_attrs: None,
            }),
            base: ContainerState::new(),
        }
    }

    pub(crate) fn state_list(&self) -> &StateListState {
        match &self.selection {
            ContainerSelection::StateList(state) => state,
            ContainerSelection::AnimationScaleList(_) => unreachable!("not a StateList owner"),
        }
    }
    pub(crate) fn state_list_mut(&mut self) -> &mut StateListState {
        match &mut self.selection {
            ContainerSelection::StateList(state) => state,
            ContainerSelection::AnimationScaleList(_) => unreachable!("not a StateList owner"),
        }
    }
    pub(crate) fn has_theme_attrs(&self) -> bool {
        if let ContainerSelection::AnimationScaleList(state) = &self.selection {
            return state.theme_attrs.is_some();
        }
        let state = self.state_list();
        state.theme_attrs.is_some()
            || state
                .animated
                .as_ref()
                .map_or(false, |s| s.theme_attrs.is_some())
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ContainerState {
    pub children: Vec<ContainerChild>,
    // Original mDrawableFutures remains intact until createAllFutures completes.
    // Future slots are compact while idle; this retains their original factories when
    // an earlier materialized child has already been published before a later failure.
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub futures: Option<Vec<(usize, Arc<DrawableConstantState>)>>,
    pub changing_configurations: u32,
    pub children_configurations: u32,
    pub density: i32,
    pub source_resources: Option<native_framework_resources::ResourceAssets>,
    pub initialized: bool,
    pub layout_rtl: bool,
    pub checked_constant_state: bool,
    pub can_constant_state: bool,
    pub checked_padding: bool,
    pub padding: Option<Insets>,
    pub cache: Arc<ContainerCache>,
    pub variable_padding: bool,
    pub constant_size: bool,
    pub dither: bool,
    pub auto_mirrored: bool,
    pub enter_fade: i32,
    pub exit_fade: i32,
    pub callback_state: Arc<ContainerCallbackState>,
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub style:ContainerStyle,
}

impl ContainerState {
    pub(crate) fn copied(
        &self,
        resources: Option<i32>,
        authority: &DrawableResourceAuthority,
    ) -> Result<Self, DrawableError> {
        let mut state = self.clone();
        state.cache = Arc::new(self.cache.copied());
        state.density = resources.map_or(self.density, |d| if d == 0 { 160 } else { d });
        if resources.is_some() {
            state.source_resources = Some(authority.resources.clone());
        }
        if state.density != self.density {
            state.checked_padding = false;
            state.padding = None;
        } else if state.checked_padding {
            // Rect's nullable copy constructor produces an empty rectangle for null.
            state.padding = Some(state.padding.unwrap_or_default());
        }
        state.checked_constant_state = self.initialized;
        state.can_constant_state = self.initialized;
        state.initialized = true;
        // Original constructor copies metadata before obtaining child ConstantStates.
        // The caller supplies a snapshot: never retain its state lock across child calls.
        for child in &mut state.children {
            if let ContainerChild::Live(live) = child {
                #[cfg(any(feature = "owner_abi", native_framework_libcore))]
                let constant=unsafe{super::super::borrow_instance(Arc::as_ptr(live).cast())}.original_constant_state()
                    .map_err(DrawableError::Original)?.map(|state|state.0);
                #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
                let constant = live.lock().unwrap().constant_state()?;
                if let Some(constant) = constant {
                    *child = ContainerChild::Future(constant);
                }
            }
        }
        #[cfg(any(feature = "owner_abi", native_framework_libcore))]
        { state.futures = None; }
        Ok(state)
    }

    pub(crate) fn new() -> Self {
        Self {
            children: Vec::new(),
            #[cfg(any(feature = "owner_abi", native_framework_libcore))]
            futures: None,
            changing_configurations: 0,
            children_configurations: 0,
            density: 160,
            source_resources: None,
            initialized: false,
            layout_rtl: false,
            checked_constant_state: false,
            can_constant_state: false,
            checked_padding: false,
            padding: None,
            cache: Arc::new(ContainerCache::default()),
            variable_padding: false,
            constant_size: false,
            dither: true,
            auto_mirrored: false,
            enter_fade: 0,
            exit_fade: 0,
            #[cfg(any(feature = "owner_abi", native_framework_libcore))]
            style:ContainerStyle::default(),
            callback_state: Arc::new(ContainerCallbackState {
                current: Mutex::new(Weak::new()),
                ..ContainerCallbackState::default()
            }),
        }
    }
}

impl DrawableInstance {
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) unsafe fn platform_current_child_is(&self, who: *const std::ffi::c_void) -> bool {
        let state = self.selector_state();
        let callback_state = state.lock().unwrap().callback_state.clone();
        callback_state.invalidate_cache();
        let current=self.container_local.as_ref().and_then(|local|local.lock().unwrap().current.clone());
        current.map_or(false,|current|Arc::as_ptr(&current).cast::<std::ffi::c_void>()==who)

    }

    pub(crate) fn container_is_stateful(&self) -> Result<bool, DrawableError> {
        let shared = self.selector_state();
        let (cache, count) = {
            let state = shared.lock().unwrap();
            if matches!(state.selection, ContainerSelection::StateList(_)) {
                return Ok(true);
            }
            (state.cache.clone(), state.children.len())
        };
        if cache.stateful_checked.load(Ordering::Relaxed) {
            return Ok(cache.stateful.load(Ordering::Relaxed));
        }
        // Original createAllFutures finishes before the first isStateful query.
        let mut children = Vec::with_capacity(count);
        for index in 0..count {
            children.push(self.selector_child(index, self.animation.started_at)?);
        }
        let mut stateful = false;
        for child in children {
            if child.lock().unwrap().is_stateful()? {
                stateful = true;
                break;
            }
        }
        cache.stateful.store(stateful, Ordering::Relaxed);
        cache.stateful_checked.store(true, Ordering::Relaxed);
        Ok(stateful)
    }

    pub(crate) fn selector_can_apply_theme(&self) -> Result<bool, DrawableError> {
        let state = self.selector_state().lock().unwrap().clone();
        if state.has_theme_attrs() {
            return Ok(true);
        }
        for child in state.base.children {
            let applies = match child {
                ContainerChild::Live(child) => child.lock().unwrap().can_apply_theme()?,
                ContainerChild::Future(state) => state.can_apply_theme()?,
            };
            if applies {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(crate) fn selector_constant_state(
        &self,
    ) -> Result<Option<Arc<DrawableConstantState>>, DrawableError> {
        let shared = self.selector_state();
        let (checked, can, count) = {
            let state = shared.lock().unwrap();
            (
                state.checked_constant_state,
                state.can_constant_state,
                state.children.len(),
            )
        };
        let can = if checked {
            can
        } else {
            // createAllFutures completes before checked is published and child queries begin.
            let mut children = Vec::with_capacity(count);
            for index in 0..count {
                children.push(self.selector_child(index, self.animation.started_at)?);
            }
            shared.lock().unwrap().checked_constant_state = true;
            let mut can = true;
            for child in children {
                if child.lock().unwrap().constant_state()?.is_none() {
                    can = false;
                    break;
                }
            }
            shared.lock().unwrap().can_constant_state = can;
            can
        };
        if !can {
            return Ok(None);
        }
        let configurations = self.changing_configurations()?;
        shared.lock().unwrap().changing_configurations = configurations;
        Ok(Some(self.constant.clone()))
    }

    pub(crate) fn selector_padding(&self, padding: &mut Insets) -> Result<bool, DrawableError> {
        let shared = self.selector_state();
        let snapshot = shared.lock().unwrap().clone();
        let constant = if snapshot.variable_padding {
            None
        } else if snapshot.checked_padding {
            snapshot.padding
        } else {
            let mut children = Vec::with_capacity(snapshot.children.len());
            for index in 0..snapshot.children.len() {
                children.push(self.selector_child(index, self.animation.started_at)?);
            }
            let mut result: Option<Insets> = None;
            let mut scratch = Insets::default();
            for child in children {
                if child.lock().unwrap().get_padding(&mut scratch)? {
                    let total = result.get_or_insert_with(Insets::default);
                    total.left = total.left.max(scratch.left);
                    total.top = total.top.max(scratch.top);
                    total.right = total.right.max(scratch.right);
                    total.bottom = total.bottom.max(scratch.bottom);
                }
            }
            let mut state = shared.lock().unwrap();
            state.checked_padding = true;
            state.padding = result;
            result
        };
        let result = if let Some(value) = constant {
            *padding = value;
            (value.left | value.top | value.right | value.bottom) != 0
        } else if let Some(index) = self.selected {
            self.selector_child(index, self.animation.started_at)?
                .lock()
                .unwrap()
                .get_padding(padding)?
        } else {
            *padding = Insets::default();
            false
        };
        if snapshot.auto_mirrored && self.layout_rtl {
            std::mem::swap(&mut padding.left, &mut padding.right);
        }
        Ok(result)
    }

    pub(crate) fn selector_clear_mutated(&mut self) {
        let children = self.selector_state().lock().unwrap().children.clone();
        for child in children {
            if let ContainerChild::Live(child) = child {
                child.lock().unwrap().clear_mutated();
            }
        }
    }

    pub(crate) fn selector_initialize(
        &mut self,
        resources: Option<i32>,
        uptime: u64,
        mutate: bool,
    ) -> Result<(), DrawableError> {
        // This owner does not override cloneConstantState: mutate operates on the SAME state.
        if mutate
            && matches!(
                self.selector_state().lock().unwrap().selection,
                ContainerSelection::AnimationScaleList(_)
            )
        {
            let shared = self.selector_state();
            let children = shared.lock().unwrap().children.clone();
            for child in children {
                if let ContainerChild::Live(child) = child {
                    child.lock().unwrap().mutate()?;
                }
            }
            if let Some(index) = self.selected {
                let child=self.selector_child(index,uptime)?;
                #[cfg(any(feature = "owner_abi", native_framework_libcore))]
                {let retired=std::mem::replace(&mut self.container_local.as_ref().unwrap().lock().unwrap().current,Some(child.clone()));drop(retired);}
                self.selector_initialize_child(&child,uptime)?;
            }
            #[cfg(any(feature = "owner_abi", native_framework_libcore))]
            {let local=self.container_local.as_ref().unwrap();local.lock().unwrap().last_index=None;
                let retired=local.lock().unwrap().last.take();drop(retired);}
            if let ContainerSelection::AnimationScaleList(state) =
                &mut shared.lock().unwrap().selection
            {
                state.mutate();
            }
            return Ok(());
        }
        let original = self.selector_state().lock().unwrap().clone();
        let mut state = original.clone();
        state.base = original.base.copied(resources, self.resource_authority()?)?;
        if !mutate {
            state.callback_state = Arc::new(ContainerCallbackState {
                current: Mutex::new(Weak::new()),
                ..ContainerCallbackState::default()
            });
        }
        let shared = Arc::new(Mutex::new(state));
        let callback = shared.lock().unwrap().callback_state.clone();
        if mutate {
            let children = shared.lock().unwrap().children.clone();
            for child in children {
                if let ContainerChild::Live(child) = child {
                    child.lock().unwrap().mutate()?;
                }
            }
        }
        // Existing callbacks retain the same owner during mutate and target its new state.
        *callback.target.lock().unwrap() = shared.lock().unwrap().cache.clone();
        let mut constant = (*self.constant).clone();
        constant.kind = DrawableKind::LiveContainer(shared.clone());
        self.constant = Arc::new(constant);
        if mutate {
            if let Some(index) = self.selected {
                let child = self.selector_child(index, uptime)?;
                #[cfg(any(feature = "owner_abi", native_framework_libcore))]
                {let retired=std::mem::replace(&mut self.container_local.as_ref().unwrap().lock().unwrap().current,Some(child.clone()));drop(retired);}
                *callback.current.lock().unwrap() = Arc::downgrade(&child.lock().unwrap().callback);
                self.selector_initialize_child(&child, uptime)?;
            }
            #[cfg(any(feature = "owner_abi", native_framework_libcore))]
            {let local=self.container_local.as_ref().unwrap();local.lock().unwrap().last_index=None;
                let retired=local.lock().unwrap().last.take();drop(retired);}
            // StateListState.mutate follows DrawableContainer.mutate/setConstantState.
            let mut owner = shared.lock().unwrap();
            let state = owner.state_list_mut();
            if let Some(animated) = &mut state.animated {
                // Both StateListDrawable and AnimatedStateListDrawable invoke this override.
                animated.mutate();
                animated.mutate();
            } else {
                let rows = state
                    .state_sets
                    .lock()
                    .unwrap()
                    .iter()
                    .map(|row| row.as_ref().map(|row| Arc::from(row.to_vec())))
                    .collect();
                state.state_sets = Arc::new(Mutex::new(rows));
                state.theme_attrs = state
                    .theme_attrs
                    .as_ref()
                    .map(|row| Arc::from(row.to_vec()));
            }
        } else {
            self.selector_on_state_change(uptime)?;
            if matches!(&shared.lock().unwrap().selection,
                ContainerSelection::StateList(state) if state.animated.is_some())
            {
                self.jump_to_current_state()?;
            }
        }
        drop(original);
        self.container_child_callbacks
            .lock()
            .unwrap()
            .retain(|(child, _)| child.strong_count() != 0);
        Ok(())
    }

    pub(crate) fn selector_child(
        &self,
        index: usize,
        uptime: u64,
    ) -> Result<Arc<Mutex<DrawableInstance>>, DrawableError> {
        let shared = self.selector_state();
        let (child, source, rtl, callback_state) = {
            let state = shared.lock().unwrap();
            (
                state.children[index].clone(),
                state.source_resources.clone(),
                state.layout_rtl,
                state.callback_state.clone(),
            )
        };
        if let ContainerChild::Live(child) = child {
            return Ok(child);
        }
        let ContainerChild::Future(constant) = child else { unreachable!() };
        let mut authority = (**self.resource_authority()?).clone();
        let density = source.as_ref().map(|r| r.density_dpi());
        if let Some(source) = source {
            authority.resources = source;
        }
        let mut child =
            DrawableInstance::construct(constant, Arc::new(authority), uptime, density)?;
        child.set_layout_rtl(rtl);
        child.mutate()?;
        let child = super::share_instance(child);
        let callback: Arc<dyn DrawableCallback> = Arc::new(ChildCallback {
            #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
            child: Arc::downgrade(&child.lock().unwrap().callback),
            #[cfg(any(feature = "owner_abi", native_framework_libcore))]
            child: Arc::downgrade(&child),
            state: callback_state,
            base: self.callback.clone(),
            #[cfg(any(feature = "owner_abi", native_framework_libcore))]
            local:Arc::downgrade(self.container_local.as_ref().expect("actual Container local")),
        });
        child.lock().unwrap().set_callback(Some(callback.clone()));
        {
            let mut callbacks = self.container_child_callbacks.lock().unwrap();
            callbacks.retain(|(child, _)| child.strong_count() != 0);
            callbacks.push((Arc::downgrade(&child.lock().unwrap().callback), callback));
        }
        let (previous, future) = {
            let mut state = shared.lock().unwrap();
            let previous = std::mem::replace(&mut state.children[index],
                ContainerChild::Live(child.clone()));
            #[cfg(any(feature = "owner_abi", native_framework_libcore))]
            let future = state.futures.as_mut().and_then(|futures|
                futures.iter().position(|(key, _)| *key == index)
                    .map(|position| futures.remove(position)));
            #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
            let future: Option<(usize, Arc<DrawableConstantState>)> = None;
            (previous, future)
        };
        drop(previous);
        drop(future);
        Ok(child)
    }

    fn selector_initialize_child(
        &self,
        child: &Arc<Mutex<DrawableInstance>>,
        uptime: u64,
    ) -> Result<(), DrawableError> {
        #[cfg(any(feature = "owner_abi", native_framework_libcore))]
        {
            let _=uptime;
            let _block=ContainerCallbackBlock::new(child)?;
            let local=self.container_local.as_ref().unwrap().clone();
            let enter=self.selector_state().lock().unwrap().enter_fade;
            if enter<=0&&local.lock().unwrap().has_alpha{
                let alpha=local.lock().unwrap().alpha;unsafe{super::super::borrow_instance(Arc::as_ptr(child).cast())}.set_alpha(alpha).map_err(DrawableError::Original)?;
            }
            let style=self.selector_state().lock().unwrap().style.clone();
            let d=unsafe{super::super::borrow_instance(Arc::as_ptr(child).cast())};
            if style.has_filter{d.set_filter_virtual(style.filter.as_ref()).map_err(DrawableError::Original)?;}
            else{
                if style.has_tint{d.set_tint_list(style.tint).map_err(DrawableError::Original)?;}
                let style=self.selector_state().lock().unwrap().style.clone();
                if style.has_mode{d.set_tint_blend_mode(style.mode).map_err(DrawableError::Original)?;}
            }
            d.set_visible(self.visible,true).map_err(DrawableError::Original)?;
            let dither=self.selector_state().lock().unwrap().dither;d.set_dither(dither).map_err(DrawableError::Original)?;
            d.set_state(self.state.clone()).map_err(DrawableError::Original)?;
            d.set_level(self.level).map_err(DrawableError::Original)?;
            d.set_bounds(self.bounds).map_err(DrawableError::Original)?;
            d.set_layout_direction(self.layout_rtl).map_err(DrawableError::Original)?;
            let mirrored=self.selector_state().lock().unwrap().auto_mirrored;
            d.container_initialize_auto_mirrored(mirrored).map_err(DrawableError::Original)?;
            if let Some(bounds)=self.hotspot_bounds{d.container_initialize_hotspot_bounds(bounds).map_err(DrawableError::Original)?;}
            Ok(())
        }
        #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
        {
        let (dither, mirrored) = {
            let shared = self.selector_state();
            let state = shared.lock().unwrap();
            (state.dither, state.auto_mirrored)
        };
        let mut child = child.lock().unwrap();
        let previous = child.callback.get();
        let blocked: Arc<dyn DrawableCallback> =
            Arc::new(BlockInvalidateCallback::legacy(previous.clone()));
        child.set_callback(Some(blocked.clone()));
        let result = (|| {
            child.set_visible(self.visible, true, uptime)?;
            child.set_dither(dither)?;
            child.set_state_reference(self.state.clone())?;
            child.set_level(self.level)?;
            child.set_bounds(self.bounds)?;
            child.set_layout_rtl(self.layout_rtl);
            child.set_auto_mirrored(mirrored)?;
            Ok::<(), DrawableError>(())
        })();
        child.set_callback(previous);
        result
            }
    }
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn selector_set_cache_target(callback:&Arc<ContainerCallbackState>,state:&Arc<Mutex<ContainerOwnerState>>){
        let cache=state.lock().unwrap().cache.clone();let retired=std::mem::replace(&mut *callback.target.lock().unwrap(),cache);drop(retired);
    }
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn selector_set_current_callback(
        callback: &Arc<ContainerCallbackState>, child: Option<&Arc<Mutex<DrawableInstance>>>,
    ) {
        let current = child.map_or_else(Weak::new, |child|
            Arc::downgrade(&child.lock().unwrap().callback));
        *callback.current.lock().unwrap() = current;
    }

    pub(crate) fn selector_state(&self) -> Arc<Mutex<ContainerOwnerState>> {
        match &self.constant.kind {
            DrawableKind::LiveContainer(state) => state.clone(),
            _ => unreachable!(),
        }
    }

    pub(crate) fn selector_add_child(
        &mut self,
        mut child: DrawableInstance,
        states: Option<Vec<i32>>,
        uptime: u64,
    ) -> Result<usize, DrawableError> {
        let shared = self.selector_state();
        let (index, callback_state) = {
            let state = shared.lock().unwrap();
            (state.children.len(), state.callback_state.clone())
        };
        child.mutate()?;
        child.set_visible(false, true, uptime)?;
        let child = super::share_instance(child);
        let callback: Arc<dyn DrawableCallback> = Arc::new(ChildCallback {
            #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
            child: Arc::downgrade(&child.lock().unwrap().callback),
            #[cfg(any(feature = "owner_abi", native_framework_libcore))]
            child: Arc::downgrade(&child),
            state: callback_state,
            base: self.callback.clone(),
            #[cfg(any(feature = "owner_abi", native_framework_libcore))]
            local:Arc::downgrade(self.container_local.as_ref().expect("actual Container local")),
        });
        child.lock().unwrap().set_callback(Some(callback.clone()));
        // Drawable's callback is weak; its original container owner retains this identity.
        {
            let mut callbacks = self.container_child_callbacks.lock().unwrap();
            callbacks.retain(|(child, _)| child.strong_count() != 0);
            callbacks.push((Arc::downgrade(&child.lock().unwrap().callback), callback));
        }
        {
            let mut state = shared.lock().unwrap();
            state.children.push(ContainerChild::Live(child.clone()));
        }
        let configurations = child.lock().unwrap().changing_configurations()?;
        {
            let mut state = shared.lock().unwrap();
            state.children_configurations |= configurations;
            state.cache.invalidate();
            state.checked_constant_state = false;
            state.checked_padding = false;
            state.padding = None;
            if let ContainerSelection::AnimationScaleList(scale) = &mut state.selection {
                // addChild completes before the original instanceof Animatable test.
                if child.lock().unwrap().implements_animatable() {
                    scale.animatable_index = Some(index);
                } else {
                    scale.static_index = Some(index);
                }
                return Ok(index);
            }
            let state = state.state_list_mut();
            let rows = state.state_sets.clone();
            let mut rows = rows.lock().unwrap();
            if index == rows.len() {
                let mut copy = rows.clone();
                copy.resize(index + 10, None);
                copy[index] = states.map(Arc::from);
                state.state_sets = Arc::new(Mutex::new(copy));
            } else {
                rows[index] = states.map(Arc::from);
            }
        }
        Ok(index)
    }

    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    fn selector_fade_duration(&self,enter:bool)->i32{
        let state=self.selector_state();let state=state.lock().unwrap();if enter{state.enter_fade}else{state.exit_fade}
    }
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    fn selector_select_platform(&mut self,index:Option<usize>,_uptime:u64)->Result<(),DrawableError>{
        let now=native_handler_runtime::uptime_millis()as i64;
        let local=self.container_local.as_ref().unwrap().clone();
        if self.selector_fade_duration(false)>0{
            let last=local.lock().unwrap().last.clone();
            if let Some(last)=last{unsafe{super::super::borrow_instance(Arc::as_ptr(&last).cast())}.set_visible(false,false).map_err(DrawableError::Original)?;}
            let current=local.lock().unwrap().current.clone();
            if let Some(current)=current{
                let retired=std::mem::replace(&mut local.lock().unwrap().last,Some(current));drop(retired);
                local.lock().unwrap().last_index=self.selected;
                let end=now.wrapping_add(i64::from(self.selector_fade_duration(false)));local.lock().unwrap().exit_end=end;
            }else{
                let retired=local.lock().unwrap().last.take();drop(retired);local.lock().unwrap().last_index=None;local.lock().unwrap().exit_end=0;
            }
        }else{
            let current=local.lock().unwrap().current.clone();
            if let Some(current)=current{unsafe{super::super::borrow_instance(Arc::as_ptr(&current).cast())}.set_visible(false,false).map_err(DrawableError::Original)?;}
        }
        let count=self.selector_state().lock().unwrap().children.len();
        if let Some(index)=index.filter(|index|*index<count){
            let current=self.selector_child(index,now as u64)?;
            let retired=std::mem::replace(&mut local.lock().unwrap().current,Some(current.clone()));drop(retired);
            self.selected=Some(index);
            let enter=self.selector_fade_duration(true);if enter>0{let end=now.wrapping_add(i64::from(self.selector_fade_duration(true)));local.lock().unwrap().enter_end=end;}
            let callback=self.selector_state().lock().unwrap().callback_state.clone();Self::selector_set_current_callback(&callback,Some(&current));
            self.selector_initialize_child(&current,now as u64)?;
        }else{
            let retired=local.lock().unwrap().current.take();drop(retired);self.selected=None;
            let callback=self.selector_state().lock().unwrap().callback_state.clone();Self::selector_set_current_callback(&callback,None);
        }
        let active={let local=local.lock().unwrap();local.enter_end!=0||local.exit_end!=0};
        if active{
            let task=local.lock().unwrap().runnable.clone();
            if let Some(task)=task{if let Some(callback)=self.background_callback(){
                let owner=local.lock().unwrap().owner.upgrade().ok_or_else(||DrawableError::Invalid("unpublished Container callback has no original owner".to_owned()))?;
                unsafe{callback.unschedule(Arc::as_ptr(&owner).cast(),task)}.map_err(DrawableError::Original)?;}}
            else{let task=super::super::ContainerAnimationRunnable::new(Weak::new());local.lock().unwrap().runnable=Some(task);}
            let (animating,now)=super::super::owner_abi::container_fade::animate(&local,&mut|enter|self.selector_fade_duration(enter)).map_err(DrawableError::Original)?;
            if animating{if let Some(callback)=self.background_callback(){
                // A published owner must use its actual allocation, never a stack address.
                let owner=local.lock().unwrap().owner.upgrade().ok_or_else(||DrawableError::Invalid("unpublished Container callback has no original owner".to_owned()))?;
                let task=local.lock().unwrap().runnable.clone().unwrap();unsafe{callback.schedule(Arc::as_ptr(&owner).cast(),task,now.wrapping_add(1000/60))}.map_err(DrawableError::Original)?;
            }}
        }
        self.invalidate_if(true);Ok(())
    }

    pub(crate) fn selector_on_state_change(&mut self, uptime: u64) -> Result<bool, DrawableError> {
        let shared = self.selector_state();
        let (count, sets, _enter, _exit, _callbacks, animated) = {
            let state = shared.lock().unwrap();
            let (sets, animated) = match &state.selection {
                ContainerSelection::StateList(state) => (
                    state.state_sets.lock().unwrap().clone(),
                    state.animated.clone(),
                ),
                ContainerSelection::AnimationScaleList(_) => (Vec::new(), None),
            };
            (
                state.children.len(),
                sets,
                state.enter_fade,
                state.exit_fade,
                state.callback_state.clone(),
                animated,
            )
        };
        #[cfg(any(feature = "owner_abi", native_framework_libcore))]
        let last=self.container_local.as_ref().unwrap().lock().unwrap().last.clone();
        #[cfg(any(feature = "owner_abi", native_framework_libcore))]
        let forwarded=if animated.is_none(){last}else{None};
        #[cfg(any(feature = "owner_abi", native_framework_libcore))]
        let child_changed=if let Some(child)=forwarded{
            unsafe{super::super::borrow_instance(Arc::as_ptr(&child).cast())}.set_state(self.state.clone()).map_err(DrawableError::Original)?
        }else if let Some(index)=self.selected.filter(|_|animated.is_none()){
            let child=self.selector_child(index,uptime)?;
            unsafe{super::super::borrow_instance(Arc::as_ptr(&child).cast())}.set_state(self.state.clone()).map_err(DrawableError::Original)?
        }else{false};
        #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
        let child_changed = if let Some(index) = self.selected.filter(|_| animated.is_none()) {
            self.selector_child(index, uptime)?
                .lock()
                .unwrap()
                .set_state_reference(self.state.clone())?
        } else {
            false
        };
        let scale = match &shared.lock().unwrap().selection {
            ContainerSelection::AnimationScaleList(scale) => Some(scale.clone()),
            ContainerSelection::StateList(_) => None,
        };
        let index = if let Some(scale) = scale {
            // Read AFTER forwarding state to the current child, just like the original owner.
            scale.current_index()
        } else {
            sets.iter()
                .take(count)
                .position(|s| {
                    s.as_ref()
                        .map_or(true, |s| state_spec_matches(s, self.state_values().as_deref()))
                })
                .or_else(|| {
                    sets.iter()
                        .take(count)
                        .position(|s| s.as_ref().map_or(true, |s| state_spec_matches(s, Some(&[]))))
                })
        };
        #[cfg(any(feature = "owner_abi", native_framework_libcore))]
        if index==self.selected{
            if animated.is_some(){let current=self.container_local.as_ref().unwrap().lock().unwrap().current.clone();
                return match current{Some(child)=>unsafe{super::super::borrow_instance(Arc::as_ptr(&child).cast())}
                    .set_state(self.state.clone()).map_err(DrawableError::Original),None=>Ok(false)};}
            return Ok(child_changed);
        }
        #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
        if index == self.selected {
            if animated.is_some() {
                return match self.selected {
                    Some(index) => self
                        .selector_child(index, uptime)?
                        .lock()
                        .unwrap()
                        .set_state_reference(self.state.clone()),
                    None => Ok(false),
                };
            }
            return Ok(child_changed);
        }
        // Constructor-time selection has no active transition. Published selectors
        // use DrawableBorrow's Android transition lifecycle.
        #[cfg(any(feature = "owner_abi", native_framework_libcore))]
        {
            self.selector_select_platform(index,uptime)?;
            if animated.is_some(){let current=self.container_local.as_ref().unwrap().lock().unwrap().current.clone();
                if let Some(child)=current{unsafe{super::super::borrow_instance(Arc::as_ptr(&child).cast())}
                    .set_state(self.state.clone()).map_err(DrawableError::Original)?;}}
            Ok(true)
        }
        #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
        if _enter > 0 || _exit > 0 {
            return Err(DrawableError::Invalid("DrawableContainer fade execution is not attached".to_owned()));
        }
        #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
        {
        if let Some(previous) = self.selected {
            self.selector_child(previous, uptime)?
                .lock()
                .unwrap()
                .set_visible(false, false, uptime)?;
        }
        self.selected = index;
        if let Some(index) = index {
            let child = self.selector_child(index, uptime)?;
            *_callbacks.current.lock().unwrap() = Arc::downgrade(&child.lock().unwrap().callback);
            self.selector_initialize_child(&child, uptime)?;
        } else {
            *_callbacks.current.lock().unwrap() = Weak::new();
        }
        self.invalidate_if(true);
        if animated.is_some() {
            if let Some(index) = self.selected {
                self.selector_child(index, uptime)?
                    .lock()
                    .unwrap()
                    .set_state_reference(self.state.clone())?;
            }
        }
        Ok(true)
        }

    }
}

// Original initializeDrawableForDisplay's BlockInvalidateCallback/finally pair.
// The caller retains the actual child; this scope retains its previous callback and
// restores exactly that callback even when a reached setter returns a failure.
#[cfg(any(feature = "owner_abi", native_framework_libcore))]
pub(crate) struct ContainerCallbackBlock {
    callback: Arc<DrawableCallbackReference>,
    original: Option<CallbackTarget>,
    _blocked: Arc<dyn DrawableCallback>,
    _retained: Option<RetainedCallback>,
    _view: Option<native_application_abi::Reference>,
}

#[cfg(any(feature = "owner_abi", native_framework_libcore))]
impl ContainerCallbackBlock {
    pub(crate) fn new(child: &Arc<Mutex<DrawableInstance>>) -> Result<Self, DrawableError> {
        let callback = child.lock().unwrap().callback.clone();
        let retained = callback.retained();
        let view = match &retained {
            Some(RetainedCallback::Background(view)) =>
                Some(view.retain_view_root().map_err(DrawableError::Original)?),
            _ => None,
        };
        let blocked: Arc<dyn DrawableCallback> =
            Arc::new(BlockInvalidateCallback{legacy:callback.get(),original:retained.clone(),who:Arc::as_ptr(child)as usize});
        let original = callback.0.lock().unwrap().replace(
            CallbackTarget::Legacy(Arc::downgrade(&blocked)));
        Ok(Self { callback, original, _blocked: blocked, _retained: retained, _view: view })
    }
}

#[cfg(any(feature = "owner_abi", native_framework_libcore))]
impl Drop for ContainerCallbackBlock {
    fn drop(&mut self) {
        let old = std::mem::replace(&mut *self.callback.0.lock().unwrap(), self.original.take());
        // Retire the temporary callback only after the actual callback field borrow ends.
        drop(old);
    }
}
