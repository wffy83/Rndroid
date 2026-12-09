// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Launcher PendingAnimation and AnimatedPropertySetter over the Framework AnimatorSet.
use native_handler_runtime::CallbackFailure;
use native_interpolator_client::Interpolator;
use native_utf16::EncodeUtf16 as _;
use native_value_animator_client::{
    AnimatorSet, AnimatorSetListener, FloatProperty, IntProperty, ObjectAnimator, ValueAnimator,
    AnimationListener, ValueListener, ValueUpdateListener,
};
use std::{cell::Cell, rc::Rc};

type Result<T> = std::result::Result<T, CallbackFailure>;

pub struct PendingAnimation {
    animation: AnimatorSet,
    progress: Option<ValueAnimator>,
    has_children: bool,
    playback_children: Option<Vec<ValueAnimator>>,
    unstarted: PreStartListeners,
    duration: i64,
}

#[derive(Default)]
pub(crate) struct PreStartListeners {
    set: Vec<Rc<AnimationEvents>>,
    children: Vec<Rc<AnimationEvents>>,
}

impl PreStartListeners {
    pub(crate) fn dispatch(&self, event: u32) -> Result<()> {
        for listener in self.set.iter().chain(&self.children) {
            listener.dispatch(event)?;
        }
        Ok(())
    }

    pub(crate) fn cancel(&self) -> Result<()> {
        // Original listener command recursion delivers all cancel callbacks
        // before any end callback, including when the START message is pending.
        for event in [1, 2] {
            self.dispatch(event)?;
        }
        Ok(())
    }
}

pub(crate) struct PropertyTarget<T> {
    identity: usize,
    is_live: Box<dyn Fn() -> Result<bool>>,
    get: Box<dyn Fn() -> Result<T>>,
    set: Box<dyn Fn(T) -> Result<()>>,
}

pub(crate) type FloatTarget = PropertyTarget<f32>;
pub(crate) type ColorTarget = PropertyTarget<i32>;

impl<T: 'static> PropertyTarget<T> {
    pub(crate) fn new(
        identity: usize,
        is_live: impl Fn() -> Result<bool> + 'static,
        get: impl Fn() -> Result<T> + 'static,
        set: impl Fn(T) -> Result<()> + 'static,
    ) -> Rc<Self> {
        Rc::new(Self {
            identity,
            is_live: Box::new(is_live),
            get: Box::new(get),
            set: Box::new(set),
        })
    }

    /// Keep only the original View backedge. The Set's in-flight Activity
    /// source provides the real hierarchy and code on its MAIN Looper.
    pub(crate) fn of_view(
        view: &native_view_client::ViewResult,
        source: native_activity_client::ActivitySource,
        get: impl Fn(&native_view_client::View) -> Result<T> + 'static,
        set: impl Fn(&native_view_client::View, T) -> Result<()> + 'static,
    ) -> Result<Rc<Self>> {
        let weak = view.weak_binding()?;
        let setter = weak.clone();
        Ok(Self::new(
            weak.identity(),
            move || source.try_rooted().map(|root| root.is_some()),
            move || get(weak.rooted()?.view()),
            move |value| set(setter.rooted()?.view(), value),
        ))
    }

    fn acquire(self: &Rc<Self>) -> Result<Option<Rc<Self>>> {
        Ok((self.is_live)()?.then(|| self.clone()))
    }
}

pub(crate) struct AnimationEvents {
    cancelled: Cell<bool>,
    start: Box<dyn Fn() -> Result<()>>,
    end: Box<dyn Fn(bool) -> Result<()>>,
}

impl AnimationEvents {
    pub(crate) fn new(
        start: impl Fn() -> Result<()> + 'static,
        end: impl Fn(bool) -> Result<()> + 'static,
    ) -> Rc<Self> {
        Rc::new(Self {
            cancelled: Cell::new(false),
            start: Box::new(start),
            end: Box::new(end),
        })
    }

    pub(crate) fn dispatch(&self, event: u32) -> Result<()> {
        match event {
            0 => (self.start)(),
            1 => {
                self.cancelled.set(true);
                Ok(())
            }
            2 => (self.end)(!self.cancelled.get()),
            _ => unreachable!("unsupported AnimatorSet listener event"),
        }
    }
}

impl PendingAnimation {
    pub fn new(duration: i64) -> Result<Self> {
        let statics = crate::image::class_fields()?;
        statics.property_setter_fields.initialize()?;
        Ok(Self {
            animation: AnimatorSet::new()?,
            progress: None,
            has_children: false,
            playback_children: None,
            unstarted: PreStartListeners::default(),
            duration,
        })
    }

    pub fn duration(&self) -> i64 {
        self.duration
    }

    pub(crate) fn add(&mut self, child: &ValueAnimator) -> Result<()> {
        child.set_duration(self.duration)?;
        self.animation.play_value(child)?;
        self.has_children = true;
        if let Some(children) = &mut self.playback_children {
            children.push(child.clone());
        }
        Ok(())
    }

    fn float_animation(
        target: Rc<FloatTarget>,
        name: &str,
        value: f32,
        interpolator: &Interpolator,
    ) -> Result<Option<ValueAnimator>> {
        if (target.get)()? == value {
            return Ok(None);
        }
        let name = name.to_utf16_vec();
        let property = FloatProperty::from_rc_target(Some(&name), target.identity,
            move || target.acquire(), |target| (target.get)(), |target, value| (target.set)(value));
        // The missing first keyframe is read by the ObjectAnimator at start.
        let child = ObjectAnimator::of_float(property, &[value])?.as_value_animator();
        child.set_interpolator(Some(interpolator))?;
        Ok(Some(child))
    }

    pub(crate) fn set_float(&mut self, target: Rc<FloatTarget>, name: &str,
        value: f32, interpolator: &Interpolator) -> Result<()> {
        if let Some(child) = Self::float_animation(target, name, value, interpolator)? {
            self.add(&child)?;
        }
        Ok(())
    }

    pub(crate) unsafe fn set_view_alpha(&mut self, view: &native_view_client::ViewResult,
        source: native_activity_client::ActivitySource, value: f32, interpolator: &Interpolator)
        -> Result<()> {
        let current = view.view().alpha()?;
        if current.to_bits() == value.to_bits() || (current.is_nan() && value.is_nan()) {
            return super::alpha_update_listener::update_visibility(view);
        }
        let target = FloatTarget::of_view(view, source, |view| view.alpha(),
            |view, value| view.set_alpha(value))?;
        let Some(child) = Self::float_animation(target, "alpha", value, interpolator)? else {
            return super::alpha_update_listener::update_visibility(view);
        };
        let weak = view.weak_binding()?;
        let end = weak.clone();
        let listener = AnimationEvents::new(
            move || weak.rooted()?.view().set_visibility(0),
            move |_| super::alpha_update_listener::update_visibility(&end.rooted()?),
        );
        add_value_events(&child, listener.clone())?;
        self.unstarted.children.push(listener);
        self.add(&child)
    }

    pub(crate) fn set_color(
        &mut self,
        target: Rc<ColorTarget>,
        name: &str,
        value: i32,
        interpolator: &Interpolator,
    ) -> Result<()> {
        if (target.get)()? == value {
            return Ok(());
        }
        let name = name.to_utf16_vec();
        let property = IntProperty::from_rc_target(Some(&name), target.identity,
            move || target.acquire(), |target| (target.get)(), |target, value| (target.set)(value));
        let child = ObjectAnimator::of_argb(property, &[value])?.as_value_animator();
        child.set_interpolator(Some(interpolator))?;
        self.add(&child)
    }

    pub(crate) fn add_frame_callback(&mut self, callback: impl Fn() -> Result<()> + 'static) -> Result<()> {
        if self.progress.is_none() {
            self.progress = Some(ValueAnimator::of_float_pair(0.0, 1.0)?);
        }
        let progress = self.progress.as_ref().expect("same progress Animator just initialized");
        add_value_update(progress, move |_| callback())
    }

    pub(crate) fn add_listener(&mut self, events: &Rc<AnimationEvents>) -> Result<()> {
        let listener = AnimatorSetListener::local(events.clone());
        self.animation.add_listener(&listener)?;
        self.unstarted.set.push(events.clone());
        Ok(())
    }

    pub(crate) fn build(mut self) -> Result<(AnimatorSet, PreStartListeners)> {
        self.finish_children()?;
        Ok((self.animation, self.unstarted))
    }

    pub(crate) fn collect_playback_children(&mut self) {
        debug_assert!(!self.has_children);
        self.playback_children = Some(Vec::new());
    }

    pub(crate) fn build_for_playback(mut self)
        -> Result<(AnimatorSet, PreStartListeners, Vec<ValueAnimator>)> {
        self.finish_children()?;
        let children = self.playback_children.take().expect("playback selected before building");
        Ok((self.animation, self.unstarted, children))
    }

    fn finish_children(&mut self) -> Result<()> {
        if !self.has_children {
            self.add(&ValueAnimator::of_float_pair(0.0, 1.0)?)?;
        }
        if let Some(progress) = self.progress.take() {
            // Add progress last, after the frame has updated actual properties.
            self.add(&progress)?;
        }
        Ok(())
    }
}

pub(crate) fn add_value_events(animator: &ValueAnimator, events: Rc<AnimationEvents>) -> Result<()> {
    animator.add_listener(ValueListener::local(events))
}

pub(crate) fn add_value_update(animator: &ValueAnimator,
    callback: impl Fn(&ValueAnimator) -> Result<()> + 'static) -> Result<()> {
    animator.add_update_listener(ValueUpdateListener::local(Rc::new(callback)))
}

impl AnimationListener<ValueAnimator> for AnimationEvents {
    fn start(&self, _: &ValueAnimator) -> Result<()> { self.dispatch(0) }
    fn cancel(&self, _: &ValueAnimator) -> Result<()> { self.dispatch(1) }
    fn end(&self, _: &ValueAnimator) -> Result<()> { self.dispatch(2) }
}

impl AnimationListener<AnimatorSet> for AnimationEvents {
    fn start(&self, _: &AnimatorSet) -> Result<()> { self.dispatch(0) }
    fn cancel(&self, _: &AnimatorSet) -> Result<()> { self.dispatch(1) }
    fn end(&self, _: &AnimatorSet) -> Result<()> { self.dispatch(2) }
}
