// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AnimatorSet dependency graph, ConstantState clone and forward execution.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_value_animator::animator_inflater::Animator;
use crate::native_value_animator::value_animator::ValueAnimator;
use native_handler_runtime::CallbackFailure;
use native_interpolator_client::Interpolator;
use std::sync::{Arc, Mutex, Weak};
mod execution;
mod sdk;

fn unsupported(message: &str) -> CallbackFailure {
    native_throwable_sdk::unsupported_operation_message(Some(&message.to_utf16_vec()))
}

#[derive(Clone)]
enum NodeAnimation {
    Delay(Arc<ValueAnimator>),
    Child(Animator),
}
impl NodeAnimation {
    fn total_duration(&self) -> Result<i64, CallbackFailure> {
        match self { Self::Delay(value) => Ok(value.total_duration()),
            Self::Child(value) => value.total_duration() }
    }
    fn start_delay(&self) -> i64 {
        match self { Self::Delay(value) => value.start_delay(), Self::Child(value) => value.start_delay() }
    }
    fn set_duration(&self, duration: i64) -> Result<(), CallbackFailure> {
        match self { Self::Delay(value) => value.set_duration(duration), Self::Child(value) => value.set_duration(duration) }
    }
    fn same(&self, other: &Self) -> bool { match (self, other) {
        (Self::Delay(left), Self::Delay(right)) => Arc::ptr_eq(left, right),
        (Self::Child(left), Self::Child(right)) => left.same_object(right),
        _ => false,
    } }
    fn copy_unstarted(&self) -> Self { match self {
        Self::Delay(value) => Self::Delay(value.clone_unstarted()),
        Self::Child(value) => Self::Child(value.copy_unstarted()),
    } }
}

#[allow(dead_code)] // Original Node timing fields are consumed by the not-yet-migrated start.
#[derive(Clone)]
struct Node {
    animation: NodeAnimation,
    children: Option<Vec<usize>>,
    ended: bool,
    siblings: Option<Vec<usize>>,
    parents: Option<Vec<usize>>,
    latest_parent: Option<usize>,
    parents_added: bool,
    start_time: i64,
    end_time: i64,
    total_duration: i64,
}
impl Node {
    fn new(animation: NodeAnimation) -> Self {
        Self { animation, children: None, ended: false, siblings: None, parents: None,
            latest_parent: None, parents_added: false, start_time: 0, end_time: 0,
            total_duration: 0 }
    }
    fn copy_unstarted(&self) -> Self {
        let mut node = self.clone();
        node.animation = self.animation.copy_unstarted();
        node.ended = false;
        // Indices refer to this Set's own original Node list; the clone preserves its order.
        node
    }
}

#[allow(dead_code)]
pub(in crate::native_value_animator) struct AnimationEndListener { owner: Weak<Mutex<AnimatorSet>> }

#[derive(Clone)]
enum EndListener {
    Parent(Arc<AnimationEndListener>),
    State(Arc<crate::native_value_animator::state_list_animator::Listener>),
}

#[allow(dead_code)] // These are original fields, not readiness for AnimatorSet execution.
pub(in crate::native_value_animator) struct AnimatorSet {
    // Original Animator.mListeners/mCachedList, only populated by its real
    // public listener API. XML-created Set instances keep these null.
    external:Option<sdk::External>,
    playing: Vec<usize>,
    node_map: Vec<(NodeAnimation, usize)>,
    events: Vec<(usize, i32)>,
    nodes: Vec<Node>,
    dependency_dirty: bool,
    started: bool,
    start_delay: i64,
    delay: Arc<ValueAnimator>,
    root: usize,
    duration: i64,
    interpolator: Option<Interpolator>,
    total_duration: i64,
    should_ignore_end_without_start: bool,
    should_reset_values_at_start: bool,
    end_can_be_called: bool,
    last_frame_time: i64,
    first_frame: i64,
    last_event_id: i32,
    reversing: bool,
    self_pulse: bool,
    seek_play_time: i64,
    seek_in_reverse: bool,
    children_initialized: bool,
    paused: bool,
    pause_time: i64,
    child_start_and_stop_times: Option<Vec<i64>>,
    end_listener: Arc<AnimationEndListener>,
    end_listeners: Vec<EndListener>,
    frame: Arc<execution::SetFrameCallback>,
    start_listeners_called: bool,
    pub(in crate::native_value_animator) changing_configurations: u32,
}
impl AnimatorSet {
    pub(in crate::native_value_animator) fn start_delay(&self) -> i64 { self.start_delay }
    pub(in crate::native_value_animator) fn set_duration(&mut self, duration: i64) { self.duration = duration; }
    fn update_durations(&self) -> Result<(), CallbackFailure> {
        if self.duration >= 0 {
            for node in &self.nodes { node.animation.set_duration(self.duration)?; }
        }
        self.delay.set_duration(self.start_delay)
    }
    fn find_siblings(&self, index: usize, siblings: &mut Vec<usize>) {
        if !siblings.contains(&index) {
            siblings.push(index);
            if let Some(children) = &self.nodes[index].siblings {
                for sibling in children { self.find_siblings(*sibling, siblings); }
            }
        }
    }
    fn update_play_time(&mut self, parent: usize, visited: &mut Vec<usize>) -> Result<(), CallbackFailure> {
        let Some(children) = self.nodes[parent].children.clone() else {
            if parent == self.root {
                for (index, node) in self.nodes.iter_mut().enumerate() {
                    if index != self.root { node.start_time = -1; node.end_time = -1; }
                }
            }
            return Ok(());
        };
        visited.push(parent);
        for child in children {
            self.nodes[child].total_duration = self.nodes[child].animation.total_duration()?;
            if let Some(index) = visited.iter().position(|index| *index == child) {
                for node in visited[index..].iter().copied().chain(std::iter::once(child)) {
                    self.nodes[node].latest_parent = None;
                    self.nodes[node].start_time = -1;
                    self.nodes[node].end_time = -1;
                }
                // XML arrange/clone in this actual batch has no cyclic graph producer.
                // Do not manufacture the original AnimatorSet.toString warning.
                return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                    "AnimatorSet cyclic live toString warning is not paired")));
            }
            if self.nodes[child].start_time != -1 {
                if self.nodes[parent].end_time == -1 {
                    self.nodes[child].latest_parent = Some(parent);
                    self.nodes[child].start_time = -1;
                    self.nodes[child].end_time = -1;
                } else {
                    if self.nodes[parent].end_time >= self.nodes[child].start_time {
                        self.nodes[child].latest_parent = Some(parent);
                        self.nodes[child].start_time = self.nodes[parent].end_time;
                    }
                    self.nodes[child].end_time = if self.nodes[child].total_duration == -1 { -1 }
                        else { self.nodes[child].start_time.wrapping_add(self.nodes[child].total_duration) };
                }
            }
            self.update_play_time(child, visited)?;
        }
        visited.retain(|index| *index != parent);
        Ok(())
    }
    fn event_time(&self, event: (usize, i32)) -> i64 {
        let node = &self.nodes[event.0];
        match event.1 { 0 => node.start_time, 1 => if node.start_time == -1 { -1 }
            else { node.start_time.wrapping_add(node.animation.start_delay()) }, _ => node.end_time }
    }
    fn sort_events(&mut self) -> Result<(), CallbackFailure> {
        let mut events = Vec::with_capacity(self.nodes.len() * 3);
        for index in 1..self.nodes.len() { events.extend([(index, 0), (index, 1), (index, 2)]); }
        events.sort_by(|a, b| {
            let first = self.event_time(*a); let second = self.event_time(*b);
            let order = if first == second { if a.1 + b.1 == 1 { a.1 - b.1 } else { b.1 - a.1 } }
                else if second == -1 { -1 } else if first == -1 { 1 }
                else { first.wrapping_sub(second) as i32 };
            order.cmp(&0)
        });
        // Commit the original mEvents list before the subsequent fixups/errors.
        self.events = events;
        let size = self.events.len();
        let mut index = 0;
        while index < size {
            let (node, kind) = self.events[index];
            if kind != 2 { index += 1; continue; }
            let swap_start = if self.nodes[node].start_time == self.nodes[node].end_time { true }
                else if self.nodes[node].end_time == self.nodes[node].start_time
                    .wrapping_add(self.nodes[node].animation.start_delay()) { false }
                else { index += 1; continue; };
            let mut start = size;
            let mut delay = size;
            for next in index + 1..size {
                if start < size && delay < size { break; }
                if self.events[next].0 == node {
                    match self.events[next].1 { 0 => start = next, 1 => delay = next, _ => {} }
                }
            }
            if swap_start && start == size { return Err(unsupported("Something went wrong, no start isfound after stop for an animation that has the same start and endtime.")); }
            if delay == size { return Err(unsupported("Something went wrong, no startdelay end is found after stop for an animation")); }
            if swap_start { let event = self.events.remove(start); self.events.insert(index, event); index += 1; }
            let event = self.events.remove(delay); self.events.insert(index, event); index += 2;
        }
        if self.events.first().map_or(false, |event| event.1 != 0) {
            return Err(unsupported("Sorting went bad, the start event should always be at index 0"));
        }
        self.events.insert(0, (self.root, 0)); self.events.insert(1, (self.root, 1)); self.events.insert(2, (self.root, 2));
        if self.events.last().map_or(false, |event| event.1 == 0 || event.1 == 1) {
            return Err(unsupported("Something went wrong, the last event is not an end event"));
        }
        Ok(())
    }
    fn create_dependency_graph(&mut self) -> Result<(), CallbackFailure> {
        if !self.dependency_dirty {
            let mut changed = false;
            for node in &self.nodes {
                if node.total_duration != node.animation.total_duration()? { changed = true; break; }
            }
            if !changed { return Ok(()); }
        }
        self.dependency_dirty = false;
        for node in &mut self.nodes { node.parents_added = false; }
        let size = self.nodes.len();
        for index in 0..size {
            if self.nodes[index].parents_added { continue; }
            self.nodes[index].parents_added = true;
            let Some(mut siblings) = self.nodes[index].siblings.clone() else { continue };
            self.find_siblings(index, &mut siblings);
            siblings.retain(|sibling| *sibling != index);
            self.nodes[index].siblings = Some(siblings.clone());
            for sibling in &siblings {
                if let Some(parents) = self.nodes[*sibling].parents.clone() {
                    for parent in parents { self.add_parent(index, parent); }
                }
            }
            for sibling in siblings {
                if let Some(parents) = self.nodes[index].parents.clone() {
                    for parent in parents { self.add_parent(sibling, parent); }
                }
                self.nodes[sibling].parents_added = true;
            }
        }
        for index in 0..size {
            if index != self.root && self.nodes[index].parents.is_none() { self.add_parent(index, self.root); }
        }
        self.nodes[self.root].start_time = 0;
        self.nodes[self.root].end_time = self.delay.duration();
        self.update_play_time(self.root, &mut Vec::with_capacity(size))?;
        self.sort_events()?;
        self.total_duration = self.event_time(*self.events.last().unwrap());
        Ok(())
    }
    pub(in crate::native_value_animator) fn should_play_together(&mut self) -> Result<bool, CallbackFailure> {
        self.update_durations()?;
        self.create_dependency_graph()?;
        Ok(self.nodes[self.root].children.as_ref().map_or(true, |children| children.len() == self.nodes.len() - 1))
    }
    pub(in crate::native_value_animator) fn get_total_duration(&mut self) -> Result<i64, CallbackFailure> {
        self.update_durations()?;
        self.create_dependency_graph()?;
        Ok(self.total_duration)
    }
    pub(in crate::native_value_animator) fn new() -> Result<Arc<Mutex<Self>>, CallbackFailure> {
        // Field initializers precede currentApplication/getApplicationInfo in the constructor.
        let delay = ValueAnimator::of_float_pair(0.0, 1.0);
        delay.set_duration(0)?;
        let root_animation = NodeAnimation::Delay(delay.clone());
        // Original constructor inserts the delay/root into its two same fields
        // BEFORE currentApplication and each ApplicationInfo read.
        let node_map=vec![(root_animation.clone(),0)];
        let nodes=vec![Node::new(root_animation)];
        let current = crate::native_activity_thread_package_manager::current_application_lease();
        let (ignore_end, pre_o) = if let Some(application) = current {
            if application.application_info_target_sdk()?.is_none() {
                (true, true)
            } else {
                // Java reads getApplicationInfo again at each of these two original points.
                let ignore_end = application.application_info_target_sdk()?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)? < 24;
                let pre_o = application.application_info_target_sdk()?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)? < 26;
                (ignore_end, pre_o)
            }
        } else { (true, true) };
        Ok(Arc::new_cyclic(|same| Mutex::new(Self {
            external:None,
            playing: Vec::new(), node_map,
            events: Vec::new(), nodes,
            dependency_dirty: false, started: false, start_delay: 0, delay, root: 0,
            duration: -1, interpolator: None, total_duration: 0,
            should_ignore_end_without_start: ignore_end,
            should_reset_values_at_start: !pre_o, end_can_be_called: !pre_o,
            last_frame_time: -1, first_frame: -1, last_event_id: -1, reversing: false,
            self_pulse: true, seek_play_time: -1, seek_in_reverse: false,
            children_initialized: false, paused: false, pause_time: -1,
            child_start_and_stop_times: None,
            end_listener: Arc::new(AnimationEndListener { owner: same.clone() }),
            end_listeners: Vec::new(),
            frame: Arc::new(execution::SetFrameCallback { owner: same.clone() }),
            start_listeners_called: false, changing_configurations: 0,
        })))
    }

    fn node_for(&mut self, animator: &Animator) -> usize {
        let animation = NodeAnimation::Child(animator.clone());
        if let Some((_, index)) = self.node_map.iter().find(|(key, _)| key.same(&animation)) {
            return *index;
        }
        let index = self.nodes.len();
        self.nodes.push(Node::new(animation.clone()));
        self.node_map.push((animation, index));
        index
    }
    fn play(&mut self, animator: &Animator) -> usize {
        self.dependency_dirty = true;
        self.node_for(animator)
    }
    fn add_sibling(&mut self, left: usize, right: usize) {
        let siblings = self.nodes[left].siblings.get_or_insert_with(Vec::new);
        if !siblings.contains(&right) {
            siblings.push(right);
            self.add_sibling(right, left);
        }
    }
    fn add_child(&mut self, parent: usize, child: usize) {
        let children = self.nodes[parent].children.get_or_insert_with(Vec::new);
        if !children.contains(&child) {
            children.push(child);
            self.add_parent(child, parent);
        }
    }
    fn add_parent(&mut self, child: usize, parent: usize) {
        let parents = self.nodes[child].parents.get_or_insert_with(Vec::new);
        if !parents.contains(&parent) {
            parents.push(parent);
            self.add_child(parent, child);
        }
    }
    pub(in crate::native_value_animator) fn arrange(&mut self, children: &[Animator], ordering: i32) {
        if ordering == 0 {
            // AnimatorInflater calls the varargs overload only when a child list exists.
            let first = children.first().expect("Inflater's non-null child list is non-empty");
            let first = self.play(first);
            for child in &children[1..] {
                let next = self.node_for(child);
                self.add_sibling(first, next);
            }
        } else if children.len() == 1 {
            self.play(&children[0]);
        } else {
            for pair in children.windows(2) {
                let previous = self.play(&pair[0]);
                let next = self.node_for(&pair[1]);
                self.add_child(previous, next);
            }
        }
    }
    pub(in crate::native_value_animator) fn play_with(&mut self, first: &Animator, next: &Animator) {
        let first = self.node_for(first);
        let next = self.node_for(next);
        self.add_sibling(first, next);
    }
    pub(in crate::native_value_animator) fn children(&self) -> Vec<Animator> {
        self.nodes.iter().enumerate().filter_map(|(index, node)| {
            if index == self.root { return None; }
            match &node.animation {
                NodeAnimation::Child(animator) => Some(animator.clone()),
                NodeAnimation::Delay(_) => unreachable!("only the root is a delay animator"),
            }
        }).collect()
    }
    pub(in crate::native_value_animator) fn configurations(&self) -> u32 {
        self.children().iter().fold(self.changing_configurations,
            |flags, animator| flags | animator.changing_configurations())
    }
    pub(in crate::native_value_animator) fn copy_unstarted(&self) -> Arc<Mutex<Self>> {
        let nodes: Vec<Node> = self.nodes.iter().map(Node::copy_unstarted).collect();
        for node in &nodes { if let NodeAnimation::Child(child)=&node.animation {
            child.remove_end_listener(&self.end_listener);
        }}
        let delay = match &nodes[self.root].animation {
            NodeAnimation::Delay(delay) => delay.clone(), _ => unreachable!(),
        };
        // Animator.clone preserves ordinary listener identities. Each cloned
        // child has already removed this Set's old internal adapter above.
        let node_map = nodes.iter().enumerate().map(|(index, node)|
            (node.animation.clone(), index)).collect();
        Arc::new_cyclic(|same| Mutex::new(Self {
            // This internal ConstantState path only receives unstarted XML
            // instances; no public Set API reference is an Inflater Animator.
            external:None,
            playing: Vec::new(), node_map, events: Vec::new(), nodes,
            dependency_dirty: true, started: false, start_delay: self.start_delay,
            delay, root: self.root, duration: self.duration, interpolator: self.interpolator.clone(),
            total_duration: self.total_duration,
            should_ignore_end_without_start: self.should_ignore_end_without_start,
            should_reset_values_at_start: self.should_reset_values_at_start,
            end_can_be_called: self.end_can_be_called,
            last_frame_time: -1, first_frame: -1, last_event_id: -1, reversing: false,
            self_pulse: true, seek_play_time: -1, seek_in_reverse: false,
            children_initialized: self.children_initialized, paused: false, pause_time: -1,
            child_start_and_stop_times: self.child_start_and_stop_times.clone(),
            end_listener: Arc::new(AnimationEndListener { owner: same.clone() }),
            end_listeners: self.end_listeners.clone(),
            frame: Arc::new(execution::SetFrameCallback { owner: same.clone() }),
            start_listeners_called: false, changing_configurations: self.changing_configurations,
        }))
    }
}
