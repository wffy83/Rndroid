// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/animation/ValueAnimator.java
// Copyright (C) 2010 The Android Open Source Project

//! Forward AnimatorSet execution over its original Node/event graph. Children use
//! the same ValueAnimator state without independently registering frame callbacks.
use super::*;
use crate::native_animation_handler::{AnimationFrameCallback, AnimationHandler};
use native_application_abi::SourceLease;
use crate::native_value_animator::value_animator::{require_looper, AnimatorListener};

pub(super) struct SetFrameCallback { pub(super) owner: Weak<Mutex<AnimatorSet>> }

impl NodeAnimation {
    fn started(&self) -> bool { match self {
        Self::Delay(value) => value.is_started(), Self::Child(value) => value.is_started() } }
    fn start(&self, pulse: bool) -> Result<(), CallbackFailure> { match self {
        Self::Delay(value) => {
            let source = SourceLease::Rust(value.clone());
            if pulse { value.start(&source) } else { value.start_without_pulsing(&source) }
        }, Self::Child(value) => value.start_pulsing(pulse) } }
    fn pulse(&self, time: i64) -> Result<bool, CallbackFailure> { match self {
        Self::Delay(value) => value.pulse_animation_frame(time), Self::Child(value) => value.pulse(time) } }
    fn end(&self) -> Result<(), CallbackFailure> { match self {
        Self::Delay(value) => value.end(), Self::Child(value) => value.end() } }
    fn cancel(&self) -> Result<(), CallbackFailure> { match self {
        Self::Delay(value) => value.cancel(), Self::Child(value) => value.cancel() } }
    fn initialized(&self) -> bool { match self {
        Self::Delay(value) => value.is_initialized(), Self::Child(value) => value.is_initialized() } }
    fn pause(&self) -> Result<(), CallbackFailure> {
        use crate::native_animator::Animator as _;
        match self { Self::Delay(value) => value.pause(), Self::Child(value) => value.pause() }
    }
    fn resume(&self) -> Result<(), CallbackFailure> {
        use crate::native_animator::Animator as _;
        match self { Self::Delay(value) => value.resume(Some(&SourceLease::Rust(value.clone()))),
            Self::Child(value) => value.resume() }
    }
    fn skip_end(&self, reverse: bool) -> Result<(), CallbackFailure> { match self {
        Self::Delay(value) => value.skip_to_end_value(reverse), Self::Child(value) => value.skip_end(reverse) } }
}

impl AnimationEndListener {
    fn ended(&self, predicate: impl Fn(&Animator) -> bool) {
        if let Some(owner) = self.owner.upgrade() {
            let mut set = owner.lock().unwrap();
            for node in &mut set.nodes {
                if matches!(&node.animation, NodeAnimation::Child(child) if predicate(child)) {
                    node.ended = true;
                }
            }
        }
    }
}
impl AnimatorListener for AnimationEndListener {
    // Original internal AnimatorListenerAdapter inherits these empty methods.
    fn on_start(&self, _: &Arc<ValueAnimator>) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_cancel(&self, _: &Arc<ValueAnimator>) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_end(&self, animator: &Arc<ValueAnimator>) -> Result<(), CallbackFailure> {
        self.ended(|child| child.has_base(animator));
        Ok(())
    }
}

impl AnimatorSet {
    pub(in crate::native_value_animator) fn is_started(owner: &Arc<Mutex<Self>>) -> bool { owner.lock().unwrap().started }
    pub(in crate::native_value_animator) fn is_running(owner: &Arc<Mutex<Self>>) -> bool {
        let set = owner.lock().unwrap();
        if set.start_delay == 0 { set.started } else { set.last_frame_time > 0 }
    }
    pub(in crate::native_value_animator) fn initialized(&mut self) -> bool {
        if !self.children_initialized { self.children_initialized = self.nodes.iter().all(|node| node.animation.initialized()); }
        self.children_initialized
    }
    pub(in crate::native_value_animator) fn add_end_listener(&mut self, listener: Arc<AnimationEndListener>) {
        self.end_listeners.push(EndListener::Parent(listener));
    }
    pub(in crate::native_value_animator) fn remove_end_listener(&mut self, listener: &Arc<AnimationEndListener>) {
        self.end_listeners.retain(|entry| !matches!(entry,EndListener::Parent(entry) if Arc::ptr_eq(entry,listener)));
    }
    pub(in crate::native_value_animator) fn add_state_list_listener(&mut self,listener:Arc<crate::native_value_animator::state_list_animator::Listener>){
        self.end_listeners.push(EndListener::State(listener));
    }
    pub(in crate::native_value_animator) fn remove_state_list_listener(&mut self,listener:&Arc<crate::native_value_animator::state_list_animator::Listener>){
        self.end_listeners.retain(|entry|!matches!(entry,EndListener::State(entry) if Arc::ptr_eq(entry,listener)));
    }
    fn callback(owner: &Arc<Mutex<Self>>) -> Arc<dyn AnimationFrameCallback> {
        owner.lock().unwrap().frame.clone()
    }
    fn register(owner: &Arc<Mutex<Self>>,source:Option<&SourceLease>) -> Result<(), CallbackFailure> {
        if owner.lock().unwrap().self_pulse {
            AnimationHandler::get_instance()?.add_animation_frame_callback(Self::callback(owner), 0,
                source.or(Some(&SourceLease::Rust(owner.clone()))))?;
        }
        Ok(())
    }
    fn unregister(owner: &Arc<Mutex<Self>>) -> Result<(), CallbackFailure> {
        if owner.lock().unwrap().self_pulse {
            AnimationHandler::get_instance()?.remove_callback(&Self::callback(owner));
        }
        Ok(())
    }
    pub(in crate::native_value_animator) fn start(owner:&Arc<Mutex<Self>>,pulse:bool)->Result<(),CallbackFailure>{
        Self::start_with_source(owner,pulse,None)
    }
    pub(in crate::native_value_animator) fn start_rooted(owner:&Arc<Mutex<Self>>,pulse:bool,source:&SourceLease)->Result<(),CallbackFailure>{
        Self::start_with_source(owner,pulse,Some(source))
    }
    fn start_with_source(owner: &Arc<Mutex<Self>>, self_pulse: bool,source:Option<&SourceLease>) -> Result<(), CallbackFailure> {
        require_looper()?;
        let (children, listener, reset, delay) = {
            let mut set = owner.lock().unwrap();
            if set.started && set.self_pulse == self_pulse { return Ok(()); }
            set.started = true;
            set.self_pulse = self_pulse;
            set.paused = false;
            set.pause_time = -1;
            set.first_frame = -1;
            set.last_frame_time = -1;
            set.last_event_id = -1;
            set.playing.clear();
            for node in &mut set.nodes { node.ended = false; }
            set.update_durations()?;
            set.create_dependency_graph()?;
            (set.children(), set.end_listener.clone(), set.should_reset_values_at_start, set.start_delay)
        };
        if delay == 0 && children.iter().all(Animator::is_empty_set) {
            Self::notify_external_start(owner)?;
            return Self::end(owner);
        }
        for child in children { child.add_end_listener(listener.clone()); }
        Self::register(owner,source)?;
        if reset {
            // initChildren initializes each child at its end, then the reverse
            // event traversal resets the actual targets to their starting values.
            Self::skip_end(owner, true)?;
        }
        if owner.lock().unwrap().start_delay == 0 { Self::events(owner, 0)?; }
        Self::notify_external_start(owner)?;
        Ok(())
    }
    pub(in crate::native_value_animator) fn skip_end(owner: &Arc<Mutex<Self>>, reverse: bool) -> Result<(), CallbackFailure> {
        let init = {
            let mut set = owner.lock().unwrap();
            set.update_durations()?;
            set.create_dependency_graph()?;
            if set.initialized() { false } else { set.children_initialized = true; true }
        };
        if init { Self::skip_end(owner, false)?; }
        let animations = {
            let set = owner.lock().unwrap();
            let mut indices = set.events.iter().filter_map(|(node, kind)|
                (*kind == if reverse { 1 } else { 2 }).then_some(*node)).collect::<Vec<_>>();
            if reverse { indices.reverse(); }
            indices.into_iter().map(|index| set.nodes[index].animation.clone()).collect::<Vec<_>>()
        };
        for animation in animations { animation.skip_end(reverse)?; }
        Ok(())
    }
    fn pulse_node(owner: &Arc<Mutex<Self>>, index: usize, time: i64) -> Result<(), CallbackFailure> {
        let animation = { let set = owner.lock().unwrap();
            if set.nodes[index].ended { return Ok(()); }
            set.nodes[index].animation.clone() };
        let scale = crate::native_value_animator::duration_scale();
        let scale = if scale == 0.0 { 1.0 } else { scale };
        let ended = animation.pulse((time as f32 * scale) as i64)?;
        if ended { owner.lock().unwrap().nodes[index].ended = true; }
        Ok(())
    }
    fn events(owner: &Arc<Mutex<Self>>, time: i64) -> Result<(), CallbackFailure> {
        Self::events_until(owner, time, false)
    }
    fn events_until(owner: &Arc<Mutex<Self>>, time: i64, all: bool) -> Result<(), CallbackFailure> {
        let (first, latest) = {
            let set = owner.lock().unwrap();
            let mut latest = set.last_event_id;
            for index in (set.last_event_id + 1) as usize..set.events.len() {
                let at = set.event_time(set.events[index]);
                if at != -1 && at <= time { latest = index as i32; }
            }
            (set.last_event_id + 1, if all { set.events.len() as i32 - 1 } else { latest })
        };
        for event in first..=latest {
            let (index, kind, animation, start) = {
                let set = owner.lock().unwrap();
                let (index, kind) = set.events[event as usize];
                (index, kind, set.nodes[index].animation.clone(), set.nodes[index].start_time)
            };
            if kind == 0 {
                owner.lock().unwrap().playing.push(index);
                if animation.started() { animation.cancel()?; }
                owner.lock().unwrap().nodes[index].ended = false;
                animation.start(false)?;
                Self::pulse_node(owner, index, 0)?;
            } else if kind == 2 { Self::pulse_node(owner, index, time.wrapping_sub(start))?; }
        }
        let mut set = owner.lock().unwrap();
        set.last_event_id = latest;
        let ended = set.nodes.iter().map(|node| node.ended).collect::<Vec<_>>();
        set.playing.retain(|index| !ended[*index]);
        Ok(())
    }
    pub(in crate::native_value_animator) fn pulse(owner: &Arc<Mutex<Self>>, frame: i64) -> Result<bool, CallbackFailure> {
        let scale = crate::native_value_animator::duration_scale();
        if scale == 0.0 {
            if owner.lock().unwrap().end_can_be_called { Self::end(owner)?; }
            else {
                let total = owner.lock().unwrap().total_duration;
                Self::events_until(owner, if total == -1 { i32::MAX as i64 } else { total }, true)?;
                Self::finish(owner)?;
            }
            return Ok(true);
        }
        let paused = {
            let mut set = owner.lock().unwrap();
            if set.first_frame < 0 { set.first_frame = frame; }
            if set.paused { set.pause_time = frame; true }
            else {
                if set.pause_time > 0 {
                    set.first_frame = set.first_frame.wrapping_add(frame.wrapping_sub(set.pause_time));
                    set.pause_time = -1;
                }
                false
            }
        };
        if paused { Self::unregister(owner)?; return Ok(false); }
        let time = {
            let mut set = owner.lock().unwrap();
            if (frame.wrapping_sub(set.first_frame) as f32) < set.start_delay as f32 * scale { return Ok(false); }
            set.last_frame_time = frame;
            (frame.wrapping_sub(set.first_frame) as f32 / scale) as i64
        };
        Self::events(owner, time)?;
        let playing = owner.lock().unwrap().playing.clone();
        for index in playing {
            let start = owner.lock().unwrap().nodes[index].start_time;
            Self::pulse_node(owner, index, time.wrapping_sub(start))?;
        }
        let finished = {
            let mut set = owner.lock().unwrap();
            let ended = set.nodes.iter().map(|node| node.ended).collect::<Vec<_>>();
            set.playing.retain(|index| !ended[*index]);
            set.playing.is_empty() && set.last_event_id == set.events.len() as i32 - 1
        };
        if finished { Self::finish(owner)?; }
        Ok(finished)
    }
    fn finish(owner: &Arc<Mutex<Self>>) -> Result<(), CallbackFailure> {
        let _source=if owner.lock().unwrap().self_pulse{
            AnimationHandler::get_instance()?.callback_source(&Self::callback(owner))
        }else{None};
        let (children, listener, listeners) = {
        let mut set = owner.lock().unwrap();
        set.started = false;
        set.last_frame_time = -1;
        set.first_frame = -1;
        set.last_event_id = -1;
        set.paused = false;
        set.pause_time = -1;
        set.seek_play_time = -1;
        set.seek_in_reverse = false;
        set.playing.clear();
        (set.children(), set.end_listener.clone(), set.end_listeners.clone())
        };
        Self::unregister(owner)?;
        Self::notify_external_end(owner)?;
        for listener in listeners { match listener {
        EndListener::Parent(listener)=>listener.ended(|child| child.has_set(owner)),
        EndListener::State(listener)=>listener.on_set_end(owner)?,
        }}
        for child in children { child.remove_end_listener(&listener); }
        {let mut set=owner.lock().unwrap();set.self_pulse = true;set.reversing=false;}
        Ok(())
    }
    pub(in crate::native_value_animator) fn end(owner: &Arc<Mutex<Self>>) -> Result<(), CallbackFailure> {
        require_looper()?;
        let started = {
            let mut set = owner.lock().unwrap();
            if set.should_ignore_end_without_start && !set.started { return Ok(()); }
            let started = set.started;
            set.started = false;
            started
        };
        if !started { return Self::finish(owner); }
        let (first, count) = { let set = owner.lock().unwrap(); (set.last_event_id + 1, set.events.len()) };
        for event in first as usize..count {
            let (index, kind, animation, ended) = { let set = owner.lock().unwrap();
                let (index, kind) = set.events[event];
                (index, kind, set.nodes[index].animation.clone(), set.nodes[index].ended) };
            if ended { continue; }
            if kind == 0 { animation.start(true)?; owner.lock().unwrap().nodes[index].ended = false; }
            else if kind == 2 && animation.started() { animation.end()?; }
        }
        Self::finish(owner)
    }
    pub(in crate::native_value_animator) fn cancel(owner: &Arc<Mutex<Self>>) -> Result<(), CallbackFailure> {
        require_looper()?;
        let playing = { let set = owner.lock().unwrap();
            if !set.started { return Ok(()); }
            set.playing.iter().map(|index| set.nodes[*index].animation.clone()).collect::<Vec<_>>() };
        Self::notify_external(owner,1)?;
        for animation in playing { animation.cancel()?; }
        Self::finish(owner)
    }
    pub(in crate::native_value_animator) fn pause(owner: &Arc<Mutex<Self>>) -> Result<(), CallbackFailure> {
        require_looper()?;
        let playing = {
            let mut set = owner.lock().unwrap();
            if !set.started || set.paused { return Ok(()); }
            set.paused = true; set.pause_time = -1;
            set.playing.iter().map(|index| set.nodes[*index].animation.clone()).collect::<Vec<_>>()
        };
        for animation in playing { animation.pause()?; }
        Ok(())
    }
    pub(in crate::native_value_animator) fn resume(owner:&Arc<Mutex<Self>>)->Result<(),CallbackFailure>{
        Self::resume_rooted(owner,None)
    }
    pub(in crate::native_value_animator) fn resume_rooted(owner: &Arc<Mutex<Self>>,source:Option<&SourceLease>) -> Result<(), CallbackFailure> {
        require_looper()?;
        let register = { let mut set = owner.lock().unwrap();
            if !set.paused { return Ok(()); }
            set.paused = false; set.pause_time >= 0 };
        if register { Self::register(owner,source)?; }
        let playing = { let set = owner.lock().unwrap();
            set.playing.iter().map(|index| set.nodes[*index].animation.clone()).collect::<Vec<_>>() };
        for animation in playing { animation.resume()?; }
        Ok(())
    }
}

impl AnimationFrameCallback for SetFrameCallback {
    fn animator(&self) -> Option<&dyn crate::native_animator::Animator> { Some(self) }
    fn do_animation_frame(&self, frame: i64) -> Result<bool, CallbackFailure> {
        AnimatorSet::pulse(&self.owner.upgrade().expect("active Set registration root"), frame)
    }
    // Original AnimatorSet.commitAnimationFrame is empty (no ValueAnimator adjustment).
    fn commit_animation_frame(&self, _: i64) -> Result<(), CallbackFailure> { Ok(()) }
}
impl crate::native_animator::Animator for SetFrameCallback {
    fn cancel(&self) -> Result<(), CallbackFailure> { AnimatorSet::cancel(&self.owner.upgrade().unwrap()) }
    fn total_duration(&self) -> Result<i64, CallbackFailure> {
        self.owner.upgrade().unwrap().lock().unwrap().get_total_duration()
    }
    fn is_paused(&self) -> bool { self.owner.upgrade().unwrap().lock().unwrap().paused }
    fn pause(&self) -> Result<(), CallbackFailure> { AnimatorSet::pause(&self.owner.upgrade().unwrap()) }
    fn resume(&self, _: Option<&SourceLease>) -> Result<(), CallbackFailure> {
        AnimatorSet::resume(&self.owner.upgrade().unwrap())
    }
}
