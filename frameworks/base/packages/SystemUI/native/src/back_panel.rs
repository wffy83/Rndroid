// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original BackPanel View and its spring-driven drawing properties.
use crate::concurrency::executor_impl::Runnable;
use native_canvas_sdk::Canvas;
use native_choreographer_client::{Choreographer, FrameCallback, FrameCallbackBinding};
use native_graphics_paint_client::Paint;
use native_graphics_path_sdk::{Direction, Path};
use native_handler_runtime::CallbackFailure;
use native_throwable_sdk::{class_cast_message, null_pointer_failure};
use native_view_client::{
    ConstructorContext, View, ViewCallbacks, ViewClass, ViewMember, ViewOverrides, ViewWeak,
};
use std::{
    cell::RefCell,
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError},
};

type Result<T = ()> = std::result::Result<T, CallbackFailure>;
const NAME: &str = "com.android.systemui.navigationbar.gestural.BackPanel";
static DRAWING_CLASS: ViewClass<DrawingResources> = ViewClass::new();
const GONE: i32 = 8;
const VISIBLE: i32 = 0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Property {
    ArrowLength,
    ArrowHeight,
    Width,
    Height,
    EdgeCorner,
    FarCorner,
    ScalePivot,
    Scale,
    Horizontal,
    Vertical,
    ArrowAlpha,
    BackgroundAlpha,
}

impl Property {
    const ALL: [Self; 12] = [
        Self::ArrowLength,
        Self::ArrowHeight,
        Self::Width,
        Self::Height,
        Self::EdgeCorner,
        Self::FarCorner,
        Self::ScalePivot,
        Self::Scale,
        Self::Horizontal,
        Self::Vertical,
        Self::ArrowAlpha,
        Self::BackgroundAlpha,
    ];

    fn limits(self) -> (f32, f32, f32) {
        match self {
            Self::ArrowAlpha | Self::BackgroundAlpha => (0.0, 1.0, 1.0 / 256.0),
            Self::Scale => (0.0, f32::MAX, 1.0 / 500.0),
            Self::Width | Self::Height => (0.0, f32::MAX, 1.0),
            Self::ArrowHeight => (-f32::MAX, f32::MAX, 0.1),
            _ => (-f32::MAX, f32::MAX, 1.0),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Spring(pub(super) f32, pub(super) f32);

impl Spring {
    // The AndroidX SpringForce equation used by BackPanel. Stock uses the
    // critically damped and underdamped paths for every panel property.
    fn advance(self, value: f32, velocity: f32, target: f32, elapsed: i64) -> (f32, f32) {
        let frequency = f64::from(self.0).sqrt();
        let damping = f64::from(self.1);
        let time = elapsed as f64 / 1000.0;
        let delta = f64::from(value) - f64::from(target);
        let velocity = f64::from(velocity);
        let (delta, velocity) = if damping == 1.0 {
            let coefficient = velocity + frequency * delta;
            let decay = (-frequency * time).exp();
            let position = (delta + coefficient * time) * decay;
            (position, -frequency * position + coefficient * decay)
        } else {
            let damped = frequency * (1.0 - damping * damping).sqrt();
            let sine_weight = (damping * frequency * delta + velocity) / damped;
            let (sin, cos) = (damped * time).sin_cos();
            let decay = (-damping * frequency * time).exp();
            let position = decay * (delta * cos + sine_weight * sin);
            let velocity = -frequency * damping * position
                + decay * (-damped * delta * sin + damped * sine_weight * cos);
            (position, velocity)
        };
        ((delta + f64::from(target)) as f32, velocity as f32)
    }
}

#[derive(Clone, Copy)]
pub(super) struct PaintStyle {
    pub arrow: u32,
    pub background: u32,
    pub stroke: f32,
    pub rtl: bool,
}

#[derive(Clone, Copy)]
struct Drawing {
    values: [f32; Property::ALL.len()],
    style: PaintStyle,
    left: bool,
}

impl Drawing {
    fn get(self, value: Property) -> f32 {
        self.values[value as usize]
    }
}

#[derive(Clone, Copy)]
struct AnimatedFloat {
    resting: f32,
    destination: f32,
    pending: Option<f32>,
    velocity: f32,
    force: Spring,
    running: bool,
    last_frame: Option<i64>,
}

impl AnimatedFloat {
    const NEW: Self = Self {
        resting: 0.0,
        destination: 0.0,
        pending: None,
        velocity: 0.0,
        force: Spring(1500.0, 0.5),
        running: false,
        last_frame: None,
    };

    fn animate(&mut self, value: f32, destination: f32) {
        if self.running {
            self.pending = Some(destination);
        } else if value != destination || self.velocity != 0.0 {
            self.destination = destination;
            self.running = true;
        }
    }

    fn cancel(&mut self) {
        if let Some(position) = self.pending.take() {
            self.destination = position;
        }
        self.running = false;
        self.last_frame = None;
        self.velocity = 0.0;
    }

    fn frame(&mut self, property: Property, value: f32, time: i64, scale: f32) -> f32 {
        let Some(previous) = self.last_frame.replace(time) else {
            return value;
        };
        if scale == 0.0 {
            self.cancel();
            return self.destination;
        }
        let elapsed = (time.saturating_sub(previous) as f32 / scale) as i64;
        let (min, max, change) = property.limits();
        let threshold = change * 0.75;
        let (value, velocity) = if let Some(position) = self.pending.take() {
            let (value, velocity) =
                self.force
                    .advance(value, self.velocity, self.destination, elapsed / 2);
            self.destination = position;
            self.force.advance(value, velocity, position, elapsed / 2)
        } else {
            self.force
                .advance(value, self.velocity, self.destination, elapsed)
        };
        let value = value.clamp(min, max);
        self.velocity = velocity;
        if velocity.abs() < threshold * (1000.0 / 16.0)
            && (value - self.destination).abs() < threshold
        {
            self.cancel();
            self.destination
        } else {
            value
        }
    }
}

struct Animation {
    properties: [AnimatedFloat; Property::ALL.len()],
    frame: Option<FrameCallbackBinding>,
    end_listener: Option<(Property, Arc<Runnable>)>,
}

struct Target {
    drawing: Mutex<Drawing>,
    view: OnceLock<ViewWeak<DrawingResources>>,
    animation: Mutex<Animation>,
    choreographer: Choreographer,
}

impl Target {
    fn update(&self, edit: impl FnOnce(&mut Drawing) -> bool) -> Result {
        let changed = edit(&mut lock(&self.drawing));
        if changed {
            self.view.get().ok_or_else(null_pointer_failure)?
                .upgrade_on_owner()?.view().invalidate()?;
        }
        Ok(())
    }

    fn schedule(self: &Arc<Self>) -> Result {
        {
            let fields = lock(&self.animation);
            if fields.frame.is_some() || !fields.properties.iter().any(|property| property.running)
            {
                return Ok(());
            }
        }
        let view = self.view.get().ok_or_else(null_pointer_failure)?.upgrade_on_owner()?;
        // The accepted View is held by the resident Framework envelope.
        // Choreographer still calls the panel on the View's original owner.
        let source = view.view().callback_source();
        let target = self.clone();
        let callback = FrameCallback::new(move |time| target.frame(time, &source));
        lock(&self.animation).frame = Some(callback.downgrade());
        if let Err(failure) = self.choreographer.post_frame_callback(&callback) {
            lock(&self.animation).frame.take();
            return Err(failure);
        }
        Ok(())
    }

    fn frame(&self, nanoseconds: i64, source: &native_view_client::ViewCallbackSource) -> Result {
        let duration_scale = native_value_animator_client::duration_scale();
        let (changed, next_frame, listener) = {
            let mut animation = lock(&self.animation);
            let mut drawing = lock(&self.drawing);
            let mut changed = false;
            let mut more = false;
            let mut ended = None;
            for property in Property::ALL {
                let index = property as usize;
                let animated = &mut animation.properties[index];
                if !animated.running {
                    continue;
                }
                let value = animated.frame(
                    property,
                    drawing.values[index],
                    nanoseconds / 1_000_000,
                    duration_scale,
                );
                changed |= value != drawing.values[index];
                drawing.values[index] = value;
                if animated.running {
                    more = true;
                } else if animation
                    .end_listener
                    .as_ref()
                    .is_some_and(|(waiting, _)| *waiting == property)
                {
                    ended = animation.end_listener.take().map(|(_, callback)| callback);
                }
            }
            let next_frame = if more {
                animation
                    .frame
                    .as_ref()
                    .and_then(FrameCallbackBinding::upgrade)
            } else {
                animation.frame = None;
                None
            };
            (changed, next_frame, ended)
        };
        if changed {
            source.with_view(|view| view.invalidate())?;
        }
        if let Some(frame) = next_frame {
            if let Err(failure) = self.choreographer.post_frame_callback(&frame) {
                lock(&self.animation).frame.take();
                return Err(failure);
            }
        }
        if let Some(listener) = listener {
            listener.run()?;
        }
        Ok(())
    }
}

pub(super) struct BackPanel {
    pub(super) view: ViewMember<DrawingResources>,
    target: Arc<Target>,
}

impl BackPanel {
    pub(super) unsafe fn new(context: &ConstructorContext, style: PaintStyle) -> Result<Self> {
        let target = Arc::new(Target {
            view: OnceLock::new(),
            drawing: Mutex::new(Drawing {
                values: [0.0; Property::ALL.len()],
                style,
                left: true,
            }),
            animation: Mutex::new(Animation {
                properties: [AnimatedFloat::NEW; Property::ALL.len()],
                frame: None,
                end_listener: None,
            }),
            choreographer: Choreographer::get_instance()?,
        });
        let mut stroke = Paint::new(3)?;
        stroke.set_stroke_style();
        stroke.set_round_stroke_join();
        let fields = DrawingResources {
            target: target.clone(),
            stroke: RefCell::new(stroke),
            fill: RefCell::new(Paint::new(3)?),
            arrow: Path::new()?,
            background: Path::new()?,
        };
        let declaration = DRAWING_CLASS.declare::<DrawingCallbacks>(fields, NAME).with_overlapping_rendering(false);
        let view = View::new_subclass(context, None, &NAME.encode_utf16().collect::<Vec<_>>(), declaration)?;
        let view = DRAWING_CLASS.own(view)?.ok_or_else(|| class_cast_message(None))?;
        view.view().set_visibility(GONE)?;
        let _ = target.view.set(view.downgrade()?);
        Ok(Self { view: view.member(), target })
    }

    pub(super) fn set_visible(&self, visible: bool) -> Result {
        self.view.acquire_on_owner()?.view().set_visibility(if visible { VISIBLE } else { GONE })
    }

    pub(super) fn set_style(&self, style: PaintStyle) -> Result {
        self.target.update(|drawing| {
            drawing.style = style;
            true
        })
    }

    pub(super) fn set_left(&self, left: bool) -> Result {
        self.target.update(|drawing| {
            let changed = drawing.left != left;
            drawing.left = left;
            changed
        })
    }

    pub(super) fn rest(&self, property: Property, target: f32, animated: bool) -> Result {
        {
            let mut fields = lock(&self.target.animation);
            let animated_value = &mut fields.properties[property as usize];
            animated_value.resting = target;
            if !animated {
                animated_value.cancel();
                animated_value.destination = target;
            }
        }
        if animated {
            self.animate(property, target)
        } else {
            self.target.update(|drawing| {
                let value = &mut drawing.values[property as usize];
                let changed = *value != target;
                *value = target;
                changed
            })
        }
    }

    fn animate(&self, property: Property, destination: f32) -> Result {
        let value = lock(&self.target.drawing).get(property);
        lock(&self.target.animation).properties[property as usize].animate(value, destination);
        self.target.schedule()
    }

    pub(super) fn stretch(&self, property: Property, target: f32, fraction: f32) -> Result {
        let start = lock(&self.target.animation).properties[property as usize].resting;
        self.animate(property, start + (target - start) * fraction)
    }

    pub(super) fn force(&self, property: Property, force: Spring) {
        let mut animation = lock(&self.target.animation);
        let property = &mut animation.properties[property as usize];
        if property.force != force {
            property.cancel();
            property.force = force;
        }
    }

    pub(super) fn pop(&self, property: Property, velocity: f32) -> Result {
        let resting = {
            let mut animation = lock(&self.target.animation);
            let property = &mut animation.properties[property as usize];
            property.cancel();
            property.velocity = velocity;
            property.resting
        };
        self.animate(property, resting)
    }

    pub(super) fn cancel_animations(&self) -> Result {
        let frame = {
            let mut fields = lock(&self.target.animation);
            for property in &mut fields.properties {
                property.cancel();
            }
            fields.end_listener = None;
            fields.frame.take().and_then(|frame| frame.upgrade())
        };
        frame.map_or(Ok(()), |frame| {
            self.target.choreographer.remove_frame_callback(&frame)
        })
    }

    pub(super) fn on_end(&self, property: Property, callback: Arc<Runnable>) {
        let mut animation = lock(&self.target.animation);
        if animation.properties[property as usize].running {
            animation.end_listener = Some((property, callback));
        }
    }
}

pub(super) struct DrawingResources {
    target: Arc<Target>,
    stroke: RefCell<Paint>,
    fill: RefCell<Paint>,
    arrow: Path,
    background: Path,
}

impl DrawingResources {
    unsafe fn draw(&self, view: &View, canvas: &Canvas) -> Result {
        use Property::*;
        let drawing = *lock(&self.target.drawing);
        let [left, top, right, bottom] = view.bounds()?;
        let save = canvas.save()?;
        let drawn = (|| {
            if !drawing.left {
                canvas.scale_pivot(-1.0, 1.0, (right - left) as f32 * 0.5, 0.0)?;
            }
            canvas.translate(
                drawing.get(Horizontal),
                (bottom - top) as f32 * 0.5 + drawing.get(Vertical),
            )?;
            canvas.scale_pivot(
                drawing.get(Scale),
                drawing.get(Scale),
                drawing.get(ScalePivot),
                0.0,
            )?;
            let width = drawing.get(Width);
            let half_height = drawing.get(Height) * 0.5;
            let edge = drawing.get(EdgeCorner);
            let far = drawing.get(FarCorner);
            self.background.reset()?;
            self.background.add_round_rect_radii(
                [0.0, -half_height, width, half_height],
                Some(&[edge, edge, far, far, far, far, edge, edge]),
                Some(Direction::Clockwise),
            )?;
            let background_alpha = drawing.get(BackgroundAlpha);
            {
                let mut paint = self.fill.borrow_mut();
                paint.set_color(drawing.style.background);
                paint.set_alpha((background_alpha * 255.0) as i32)?;
                canvas.draw_path(Some(&self.background), Some(&paint))?;
            }

            let dx = drawing.get(ArrowLength);
            let dy = drawing.get(ArrowHeight);
            canvas.translate((width - dx) * 0.5, 0.0)?;
            if (!drawing.style.rtl) == drawing.left {
                self.arrow.reset()?;
                self.arrow.move_to(dx, -dy)?;
                self.arrow.line_to(0.0, 0.0)?;
                self.arrow.line_to(dx, dy)?;
            } else {
                self.arrow.reset()?;
                self.arrow.move_to(0.0, -dy)?;
                self.arrow.line_to(dx, 0.0)?;
                self.arrow.line_to(0.0, dy)?;
            }
            let mut paint = self.stroke.borrow_mut();
            paint.set_color(drawing.style.arrow);
            paint.set_stroke_width(drawing.style.stroke);
            paint.set_alpha((drawing.get(ArrowAlpha).min(background_alpha) * 255.0) as i32)?;
            canvas.draw_path(Some(&self.arrow), Some(&paint))
        })();
        let restored = canvas.restore_to_count(save);
        drawn.and(restored)
    }
}

struct DrawingCallbacks;

impl ViewOverrides<DrawingResources> for DrawingCallbacks {
    const CALLBACKS: ViewCallbacks<DrawingResources> = ViewCallbacks {
        on_draw: Some(|entry, canvas| unsafe { entry.fields().draw(entry.view(), canvas) }),
        ..ViewCallbacks::INHERITED
    };
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}
