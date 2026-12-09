// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Delayed TransitionManager capture and execution for visibility changes of explicit targets.
use super::{Kind, Transition, TransitionManager};
use crate::{
    native_rect::Rect,
    native_value_animator::{AnimatorListener, AnimatorUpdateListener, ValueAnimator},
    native_view::{View, ViewBinding, ViewReference, ViewWeakBinding},
    native_view_tree_observer::{OnPreDrawListener, ViewTreeObserverLease},
};
use native_application_abi::fields::CallbackSource;
use native_handler_runtime::CallbackFailure;
use native_interpolator_client::Interpolator;
use std::sync::{Arc, Mutex, PoisonError, Weak};

type Result<T> = std::result::Result<T, CallbackFailure>;
const VISIBLE: i32 = 0;

type EndAction = Box<dyn FnOnce() -> Result<()> + Send + Sync>;

#[derive(Clone, Copy)]
struct Values {
    visibility: i32,
    width: i32,
    height: i32,
    translation: [f32; 3],
    z: f32,
    alpha: f32,
    clip: Option<Rect>,
}

impl Values {
    unsafe fn capture(view: &View) -> Result<Self> {
        Ok(Self {
            visibility: view.visibility(),
            width: view.width(),
            height: view.height(),
            translation: unsafe { view.transition_translation()? },
            z: unsafe { view.z()? },
            alpha: view.transition_alpha(),
            clip: view.transition_clip_bounds(),
        })
    }

    fn content(self) -> Rect {
        Rect {
            left: 0,
            top: 0,
            right: self.width,
            bottom: self.height,
        }
    }

    fn clip_or_content(self) -> Rect {
        self.clip.unwrap_or_else(|| self.content())
    }
}

struct Target {
    view: ViewWeakBinding,
    start: Values,
}

struct FinishTarget {
    view: ViewWeakBinding,
    end: Values,
    reveal: bool,
    fade: bool,
}

struct Playback {
    registration: Option<(ViewTreeObserverLease, Arc<dyn OnPreDrawListener>)>,
    animators: Vec<Arc<ValueAnimator>>,
    remaining: usize,
    terminal: Vec<FinishTarget>,
    on_end: Option<EndAction>,
    finished: bool,
}

pub(crate) struct VisibilityTransition {
    scene_root: ViewWeakBinding,
    transition: Arc<Transition>,
    targets: Vec<Target>,
    epicenter: Option<Rect>,
    playback: Mutex<Playback>,
}

fn weak(view: &ViewReference) -> Result<ViewWeakBinding> {
    Ok(ViewBinding::from_allocation(&view.allocation()?).weak_binding())
}

impl TransitionManager {
    /// Captures explicit target views now and waits for the same root's first pre-draw.
    /// # Safety
    /// All original Views, their looper, and callbacks remain live on the same owner.
    pub(crate) unsafe fn begin_visibility_transition(
        root: &ViewReference,
        transition: Arc<Transition>,
        views: &[ViewReference],
        epicenter: Option<Rect>,
        end: Option<EndAction>,
    ) -> Result<Option<Arc<VisibilityTransition>>> {
        if !root.view().is_laid_out() || !root.view().is_attached_to_window() {
            return Ok(None);
        }
        let targets = views
            .iter()
            .map(|view| {
                Ok(Target {
                    view: weak(view)?,
                    start: unsafe { Values::capture(view.view())? },
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let run = Arc::new(VisibilityTransition {
            scene_root: weak(root)?,
            transition,
            targets,
            epicenter,
            playback: Mutex::new(Playback {
                registration: None,
                animators: Vec::new(),
                remaining: 0,
                terminal: Vec::new(),
                on_end: end,
                finished: false,
            }),
        });
        let observer = unsafe { root.view().get_view_tree_observer_super(root)? };
        let listener: Arc<dyn OnPreDrawListener> = Arc::new(Pending(Arc::downgrade(&run)));
        observer.add_on_pre_draw_listener(Some(listener.clone()))?;
        run.playback
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .registration = Some((observer, listener));
        Ok(Some(run))
    }
}

impl VisibilityTransition {
    fn unregister(&self) -> Result<bool> {
        let registration = self
            .playback
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .registration
            .take();
        let Some((observer, listener)) = registration else {
            return Ok(false);
        };
        if observer.is_alive() {
            observer.remove_on_pre_draw_listener(Some(&listener))?;
        }
        Ok(true)
    }

    pub(crate) fn is_finished(&self) -> bool {
        self.playback.lock().unwrap_or_else(PoisonError::into_inner).finished
    }

    unsafe fn start(self: &Arc<Self>) -> Result<()> {
        // A removed listener may still be present in the observer's dispatch snapshot.
        if !self.unregister()? || self.is_finished() {
            return Ok(());
        }
        let Some(root) = self.scene_root.binding() else {
            return unsafe { self.end() };
        };
        let root = root.rooted()?;
        let mut terminal = Vec::new();
        let mut animators = Vec::new();
        for target in &self.targets {
            let Some(view) = target.view.binding() else {
                continue;
            };
            let view = view.rooted()?;
            let end = unsafe { Values::capture(view.view())? };
            let appearing = target.start.visibility != VISIBLE && end.visibility == VISIBLE;
            let disappearing = target.start.visibility == VISIBLE && end.visibility != VISIBLE;
            if !appearing && !disappearing {
                continue;
            }
            let capture = Captured {
                start: target.start,
                end,
                appearing,
                epicenter: self.epicenter,
            };
            let mut motion = Vec::new();
            self.transition.create_tracks(&capture, 0, &mut motion)?;
            if motion.is_empty() {
                continue;
            }
            let reveal = motion
                .iter()
                .any(|motion| matches!(motion.property, Property::Reveal(_)));
            let fade = motion
                .iter()
                .any(|motion| matches!(motion.property, Property::Fade(_, _)));
            terminal.push(FinishTarget {
                view: target.view.clone(),
                end,
                reveal,
                fade,
            });
            for motion in motion {
                let animator = ValueAnimator::of_float_pair(0.0, 1.0);
                animator.set_duration(motion.duration)?;
                animator.set_start_delay(motion.delay);
                if let Some(interpolator) = motion.interpolator.clone() {
                    animator.set_interpolator(Some(interpolator));
                }
                let track = Arc::new(Track {
                    view: target.view.clone(),
                    property: motion.property,
                });
                animator.add_update_listener(track.clone());
                animator.add_listener(Arc::new(Finished(Arc::downgrade(self))));
                animators.push((animator, track));
            }
        }
        if self.is_finished() {
            return Ok(());
        }
        for target in &terminal {
            if let Some(view) = target.view.binding() {
                view.inherited_view().set_transition_visibility(VISIBLE);
            }
        }
        {
            let mut state = self.playback.lock().unwrap_or_else(PoisonError::into_inner);
            state.terminal = terminal;
            state.remaining = animators.len();
            state.animators = animators
                .iter()
                .map(|(animator, _)| animator.clone())
                .collect();
        }
        if animators.is_empty() {
            return unsafe { self.end() };
        }
        for (animator, track) in animators {
            if self.is_finished() {
                break;
            }
            unsafe { track.apply(0.0)? };
            if self.is_finished() {
                break;
            }
            animator.start(&root.source_lease())?;
        }
        Ok(())
    }

    /// Finishes a pending or running transition and releases its cleanup exactly once.
    /// # Safety
    /// Call on the scene root's original owner.
    pub(crate) unsafe fn end(&self) -> Result<()> {
        let (active, final_values, action) = {
            let mut state = self.playback.lock().unwrap_or_else(PoisonError::into_inner);
            if state.finished {
                return Ok(());
            }
            state.finished = true;
            (
                std::mem::take(&mut state.animators),
                std::mem::take(&mut state.terminal),
                state.on_end.take(),
            )
        };
        let mut result = self.unregister().map(|_| ());
        for animator in active {
            result = result.and(animator.end());
        }
        for target in final_values {
            let restore = (|| {
                let Some(view) = target.view.binding() else {
                    return Ok(());
                };
                let source = view.rooted()?;
                let view = source.view();
                view.set_transition_visibility(target.end.visibility);
                if target.fade {
                    unsafe { view.set_transition_alpha(1.0)? };
                }
                if target.reveal {
                    unsafe { view.set_clip_bounds(target.end.clip)? };
                }
                Ok(())
            })();
            result = result.and(restore);
        }
        if let Some(action) = action {
            result = result.and(action());
        }
        result
    }
}

struct Pending(Weak<VisibilityTransition>);
impl OnPreDrawListener for Pending {
    fn class_name(&self) -> &[u16] {
        crate::native_view::declaration_name!("android.transition.TransitionManager$MultiListener")
    }

    fn capture_callback(&self) -> Result<Option<CallbackSource>> {
        Ok(None)
    }

    unsafe fn on_pre_draw(&self) -> Result<bool> {
        if let Some(run) = self.0.upgrade() {
            if let Err(failure) = unsafe { run.start() } {
                let _ = unsafe { run.end() };
                return Err(failure);
            }
        }
        Ok(true)
    }
}

struct Finished(Weak<VisibilityTransition>);
impl AnimatorListener for Finished {
    fn on_start(&self, _animator: &Arc<ValueAnimator>) -> Result<()> {
        Ok(())
    }
    fn on_cancel(&self, _animator: &Arc<ValueAnimator>) -> Result<()> {
        Ok(())
    }
    fn on_end(&self, animator: &Arc<ValueAnimator>) -> Result<()> {
        if let Some(run) = self.0.upgrade() {
            let last = {
                let mut state = run.playback.lock().unwrap_or_else(PoisonError::into_inner);
                if state.finished {
                    return Ok(());
                }
                if let Some(index) = state
                    .animators
                    .iter()
                    .position(|active| Arc::ptr_eq(active, animator))
                {
                    state.animators.swap_remove(index);
                    state.remaining -= 1;
                }
                state.remaining == 0
            };
            if last {
                unsafe { run.end()? };
            }
        }
        Ok(())
    }
}

struct Captured {
    start: Values,
    end: Values,
    appearing: bool,
    epicenter: Option<Rect>,
}

struct Motion {
    property: Property,
    duration: i64,
    delay: i64,
    interpolator: Option<Interpolator>,
}

enum Property {
    Fade(f32, f32),
    Reveal(Box<Reveal>),
}

impl Transition {
    fn create_tracks(
        &self,
        capture: &Captured,
        offset: i64,
        tracks: &mut Vec<Motion>,
    ) -> Result<i64> {
        let fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
        let delay = offset.saturating_add(fields.start_delay.max(0));
        if matches!(self.kind, Kind::Set) {
            let children = fields.children.clone();
            let together = fields.play_together;
            drop(fields);
            let mut end = delay;
            for child in children {
                let offset = if together { delay } else { end };
                end = end.max(child.create_tracks(capture, offset, tracks)?);
            }
            return Ok(end);
        }
        let mask = if capture.appearing { 1 } else { 2 };
        if fields.visibility_mode & mask == 0 {
            return Ok(offset);
        }
        let duration = if fields.duration < 0 {
            300
        } else {
            fields.duration
        };
        let explicit = fields.interpolator.clone();
        let property = match self.kind {
            Kind::Fade => {
                let (start, end) = if capture.appearing {
                    (
                        if capture.start.alpha == 1.0 {
                            0.0
                        } else {
                            capture.start.alpha
                        },
                        1.0,
                    )
                } else {
                    (capture.start.alpha, 0.0)
                };
                if start == end {
                    return Ok(offset);
                }
                Property::Fade(start, end)
            }
            Kind::EpicenterReveal => Property::Reveal(Box::new(Reveal::new(
                capture,
                if let Some(interpolator) = &explicit {
                    Some(std::array::from_fn(|_| interpolator.clone()))
                } else {
                    fields.reveal_interpolators.clone()
                },
            ))),
            // These classes capture geometry; a visibility-only change is not a geometry animator.
            Kind::ChangeBounds
            | Kind::ChangeTransform
            | Kind::ChangeClipBounds
            | Kind::ChangeImageTransform => return Ok(offset),
            Kind::Set => unreachable!(),
        };
        let interpolator = if matches!(property, Property::Reveal(_)) {
            Some(crate::native_interpolator_owner::linear())
        } else {
            explicit
        };
        tracks.push(Motion {
            property,
            duration,
            delay,
            interpolator,
        });
        Ok(delay.saturating_add(duration))
    }
}

struct Track {
    view: ViewWeakBinding,
    property: Property,
}
impl Track {
    unsafe fn apply(&self, fraction: f32) -> Result<()> {
        let Some(view) = self.view.binding() else {
            return Ok(());
        };
        let source = view.rooted()?;
        let view = source.view();
        match &self.property {
            Property::Fade(start, end) => unsafe {
                view.set_transition_alpha(start + (end - start) * fraction)
            },
            Property::Reveal(reveal) => unsafe { reveal.apply(view, fraction) },
        }
    }
}

impl AnimatorUpdateListener for Track {
    fn on_update(&self, animator: &Arc<ValueAnimator>) -> Result<()> {
        unsafe { self.apply(animator.animated_fraction()) }
    }
}

struct Reveal {
    from: Rect,
    to: Rect,
    from_transform: [f32; 3],
    to_transform: [f32; 3],
    interpolators: Option<[Interpolator; 3]>,
}

impl Reveal {
    fn new(capture: &Captured, interpolators: Option<[Interpolator; 3]>) -> Self {
        let target = capture.end;
        let content = target.content();
        let center = |r: Rect| {
            [
                r.left.wrapping_add(r.right) >> 1,
                r.top.wrapping_add(r.bottom) >> 1,
            ]
        };
        let epicenter = |r: Rect| {
            capture.epicenter.unwrap_or_else(|| {
                let [x, y] = center(r);
                Rect {
                    left: x,
                    top: y,
                    right: x,
                    bottom: y,
                }
            })
        };
        let [x, y] = center(content);
        let [focus_x, focus_y] = center(epicenter(content));
        let clip = if capture.appearing {
            target.clip_or_content()
        } else {
            capture.start.clip_or_content()
        };
        let initial = target.translation;
        let relative = [
            focus_x.wrapping_sub(x) as f32,
            focus_y.wrapping_sub(y) as f32,
            if capture.appearing {
                -target.z
            } else {
                -capture.start.z
            },
        ];
        let (from, to, from_transform, to_transform) = if capture.appearing {
            (epicenter(clip), clip, relative, initial)
        } else {
            (clip, epicenter(clip), initial, relative)
        };
        Self {
            from,
            to,
            from_transform,
            to_transform,
            interpolators,
        }
    }

    unsafe fn apply(&self, view: &Arc<View>, fraction: f32) -> Result<()> {
        let progress = self.interpolators.as_ref().map_or([fraction; 3], |values| {
            std::array::from_fn(|axis| values[axis].get_interpolation(fraction))
        });
        let [x, y, z] = std::array::from_fn(|axis| {
            let start = self.from_transform[axis];
            let distance = (self.to_transform[axis] - start) * progress[axis];
            start
                + if axis == 2 {
                    distance
                } else {
                    distance as i32 as f32
                }
        });
        let edge = |from: i32, to: i32, axis: usize, translation: f32| {
            from.wrapping_add((to.wrapping_sub(from) as f32 * progress[axis]) as i32)
                .wrapping_sub(translation as i32)
        };
        let clip = Rect {
            left: edge(self.from.left, self.to.left, 0, x),
            right: edge(self.from.right, self.to.right, 0, x),
            top: edge(self.from.top, self.to.top, 1, y),
            bottom: edge(self.from.bottom, self.to.bottom, 1, y),
        };
        unsafe {
            view.set_clip_bounds(Some(clip))?;
            view.set_translation_x(x)?;
            view.set_translation_y(y)?;
            view.set_translation_z(z)
        }
    }
}
