// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The Shade's original LightRevealScrim and the wake/sleep reveal effects.
use native_canvas_sdk::Canvas;
use native_graphics_color_filter_client::ColorFilter;
use native_graphics_matrix_sdk::Matrix;
use native_graphics_paint_client::{Paint, PorterDuffMode, PorterDuffXfermode};
use native_graphics_shader_client::{Shader, TileMode};
use native_handler_runtime::CallbackFailure;
use native_interpolator_client::Interpolator;
use native_system_resources_client::XmlParserSdkView;
use native_throwable_sdk::{class_cast_message, null_pointer_failure};
use native_view_client::{ConstructorContext, OwnedView, View, ViewCallback, ViewCallbacks, ViewClass, ViewOverrides, ViewResult};
use std::{cell::{Cell, RefCell}, rc::{Rc, Weak}, sync::OnceLock};

pub(crate) const NAME: &str = "com.android.systemui.statusbar.LightRevealScrim";
const BLACK: u32 = 0xff000000;
const VISIBLE: i32 = 0;
type Result<T> = std::result::Result<T, CallbackFailure>;
pub(crate) type OpaqueChanged = dyn Fn(bool) -> Result<()>;

/// Instances of the original effects have stable identity on MAIN.
pub(crate) enum Effect {
    Lift,
    Linear { vertical: bool, interpolator: Interpolator },
    Circle { center: [i32; 2], start_radius: i32, end_radius: i32 },
    PowerButton { y: f32 },
}

impl Effect {
    pub(crate) fn linear(vertical: bool) -> Result<Rc<Self>> {
        let interpolator = Interpolator::cubic(0.4, 0.0, 0.2, 1.0).map_err(CallbackFailure::new)?;
        Ok(Rc::new(Self::Linear { vertical, interpolator }))
    }

    fn apply(&self, amount: f32, scrim: &LightRevealScrim, view: &View) -> Result<()> {
        match self {
            Self::Lift => {
                let t = reverse_interpolator()?.get_interpolation(amount);
                let widen = past_threshold(t, 0.35);
                let [w, h] = size(view)?;
                scrim.set_end_alpha(1.0 - past_threshold(amount, 0.85))?;
                scrim.set_bounds([w * 0.25 - w * widen, h * 1.1 - h * t,
                    w * 0.75 + w * widen, h * 1.2 + h * t]);
            }
            Self::Linear { vertical, interpolator } => {
                let t = interpolator.get_interpolation(amount);
                scrim.interpolated.set(t);
                scrim.set_start_alpha(view, past_threshold(1.0 - t, 0.7))?;
                scrim.set_end_alpha(1.0 - past_threshold(t, 0.6))?;
                let extent = 0.3 + (1.0 - 0.3) * t;
                let [w, h] = scrim.measured.get();
                let (half_width, half_height) = ((w / 2) as f32, (h / 2) as f32);
                let bounds = if *vertical {
                    [half_width - half_width * extent, 0.0,
                        half_width + half_width * extent, h as f32]
                } else {
                    [0.0, half_height - half_height * extent,
                        w as f32, half_height + half_height * extent]
                };
                scrim.set_bounds(bounds);
            }
            Self::Circle { center, start_radius, end_radius } => {
                let radius = *start_radius as f32 + end_radius.wrapping_sub(*start_radius) as f32 * amount;
                let [x, y] = center.map(|position| position as f32);
                scrim.interpolated.set(amount);
                scrim.set_end_alpha(1.0 - past_threshold(amount, 0.5))?;
                scrim.set_bounds([x - radius, y - radius, x + radius, y + radius]);
            }
            Self::PowerButton { y } => {
                let t = reverse_interpolator()?.get_interpolation(amount);
                scrim.set_end_alpha(1.0 - past_threshold(t, 0.5))?;
                scrim.interpolated.set(t);
                let display = view.context()?.display()?.ok_or_else(null_pointer_failure)?;
                let [w, h] = size(view)?;
                let (x, y, half_width, half_height) = match display.rotation()? {
                    1 => (*y, -h * 0.05, w * t, h * 1.25 * t),
                    3 => (w - *y, h * 1.05, w * t, h * 1.25 * t),
                    _ => (w * 1.05, *y, w * 1.25 * t, h * t),
                };
                scrim.set_bounds([x - half_width, y - half_height, x + half_width, y + half_height]);
            }
        }
        Ok(())
    }
}

fn reverse_interpolator() -> Result<&'static Interpolator> {
    static REVERSE: OnceLock<Result<Interpolator>> = OnceLock::new();
    REVERSE.get_or_init(|| Interpolator::cubic(0.8, 0.0, 0.6, 1.0)
        .map_err(CallbackFailure::new)).as_ref().map_err(Clone::clone)
}

fn past_threshold(value: f32, threshold: f32) -> f32 {
    let remaining = value - threshold;
    (if remaining < 0.0 { 0.0 } else { remaining }) * (1.0 / (1.0 - threshold))
}

fn color_with_alpha(color: u32, alpha: f32) -> u32 {
    (color & 0x00ff_ffff) | (((alpha * 255.0) as i32 as u32) << 24)
}

fn size(view: &View) -> Result<[f32; 2]> {
    let [left, top, right, bottom] = view.bounds()?;
    Ok([right.wrapping_sub(left) as f32, bottom.wrapping_sub(top) as f32])
}

static CLASS: ViewClass<LightRevealScrim> = ViewClass::new();

pub(crate) struct LightRevealScrim {
    amount: Cell<f32>,
    interpolated: Cell<f32>,
    effect: RefCell<Rc<Effect>>,
    measured: Cell<[i32; 2]>,
    center: Cell<[f32; 2]>,
    extent: Cell<[f32; 2]>,
    start_alpha: Cell<f32>,
    end_alpha: Cell<f32>,
    end_color: Cell<u32>,
    opaque: Cell<bool>,
    opaque_changed: RefCell<Option<Weak<OpaqueChanged>>>,
    shader: Shader,
    matrix: Matrix,
    paint: RefCell<Paint>,
}

impl LightRevealScrim {
    fn set_bounds(&self, [left, top, right, bottom]: [f32; 4]) {
        let (width, height) = (right - left, bottom - top);
        self.extent.set([width, height]);
        self.center.set([left + width / 2.0, top + height / 2.0]);
    }

    fn set_end_alpha(&self, alpha: f32) -> Result<()> {
        if self.end_alpha.replace(alpha) != alpha {
            self.set_paint_color_filter()?;
        }
        Ok(())
    }

    fn set_start_alpha(&self, view: &View, alpha: f32) -> Result<()> {
        if self.start_alpha.replace(alpha) != alpha {
            view.invalidate()?;
        }
        Ok(())
    }

    fn set_paint_color_filter(&self) -> Result<()> {
        let color = color_with_alpha(self.end_color.get(), self.end_alpha.get());
        let filter = ColorFilter::new_porter_duff(color, PorterDuffMode::Multiply as i32)?;
        self.paint.borrow_mut().set_color_filter(Some(&filter))?;
        Ok(())
    }

    fn update_opaque(&self, view: &View) -> Result<()> {
        let opaque = self.amount.get() == 0.0 && view.alpha()? == 1.0
            && view.visibility()? == VISIBLE;
        if self.opaque.replace(opaque) != opaque {
            let listener = self.opaque_changed.borrow().as_ref().and_then(Weak::upgrade)
                .ok_or_else(|| native_throwable_sdk::illegal_state_message(Some(
                    &"isScrimOpaqueChangedListener is not initialized".encode_utf16().collect::<Vec<_>>())))?;
            listener(opaque)?;
        }
        Ok(())
    }

    unsafe fn draw(&self, view: &View, canvas: Option<&Canvas>) -> Result<()> {
        let Some(canvas) = canvas else { return Ok(()); };
        let [width, height] = self.extent.get();
        let amount = self.amount.get();
        let end_color = self.end_color.get();
        if width <= 0.0 || height <= 0.0 || amount == 0.0 {
            if amount < 1.0 {
                canvas.draw_color(end_color)?;
            }
            return Ok(());
        }
        let alpha = self.start_alpha.get();
        if alpha > 0.0 {
            canvas.draw_color(color_with_alpha(end_color, alpha))?;
        }
        let [center_x, center_y] = self.center.get();
        self.matrix.set_scale(width, height)?;
        self.matrix.post_translate(center_x, center_y)?;
        self.shader.set_local_matrix(Some(&self.matrix))?;
        let [w, h] = size(view)?;
        canvas.draw_rect([0.0, 0.0, w, h], Some(&self.paint.borrow()))
    }
}

pub(crate) fn admit(view: ViewResult) -> Result<OwnedView<LightRevealScrim>> {
    CLASS.own(view)?.ok_or_else(|| class_cast_message(None))
}

pub(crate) fn construct(context: &ConstructorContext, attrs: &XmlParserSdkView)
    -> Result<ViewResult> {
    new_view(context, Some(attrs))
}

fn new_view(context: &ConstructorContext, attrs: Option<&XmlParserSdkView>)
    -> Result<ViewResult> {
    let shader = Shader::radial_colors([0.0, 0.0], 1.0, &[0x00000000, 0xffffffff],
        Some(&[0.0, 1.0]), TileMode::Clamp)?;
    let mut paint = Paint::new(0)?;
    paint.set_shader(Some(&shader))?;
    let mode = PorterDuffXfermode::new(Some(PorterDuffMode::SrcOver))?;
    paint.set_xfermode(Some(mode.as_xfermode()))?;
    let fields = LightRevealScrim {
        amount: Cell::new(1.0), interpolated: Cell::new(1.0),
        effect: RefCell::new(Rc::new(Effect::Lift)), measured: Cell::new([0; 2]),
        center: Cell::new([0.0; 2]), extent: Cell::new([0.0; 2]),
        start_alpha: Cell::new(0.0), end_alpha: Cell::new(0.0), end_color: Cell::new(BLACK),
        opaque: Cell::new(false), opaque_changed: RefCell::new(None),
        shader, matrix: Matrix::new()?, paint: RefCell::new(paint),
    };
    let declaration = CLASS.declare::<RevealCallbacks>(fields, NAME);
    let result = admit(View::new_subclass(
        context, attrs, &NAME.encode_utf16().collect::<Vec<_>>(), declaration)?)?;
    let fields = result.fields();
    fields.effect.borrow().apply(fields.amount.get(), fields, result.view())?;
    fields.set_paint_color_filter()?;
    result.view().invalidate()?;
    Ok(result.into_result())
}

pub(crate) fn set_effect(view: &OwnedView<LightRevealScrim>, effect: Rc<Effect>) -> Result<()> {
    let fields = view.fields();
    let same = {
        let previous = fields.effect.borrow();
        Rc::ptr_eq(&previous, &effect)
            || matches!((previous.as_ref(), effect.as_ref()), (Effect::Lift, Effect::Lift))
    };
    if same {
        return Ok(());
    }
    drop(fields.effect.replace(effect.clone()));
    effect.apply(fields.amount.get(), fields, view.view())?;
    view.view().invalidate()
}

pub(crate) fn set_amount(view: &OwnedView<LightRevealScrim>, amount: f32) -> Result<()> {
    let fields = view.fields();
    if fields.amount.replace(amount) == amount {
        return Ok(());
    }
    let effect = fields.effect.borrow().clone();
    effect.apply(amount, fields, view.view())?;
    fields.update_opaque(view.view())?;
    native_trace_client::trace_counter(1 << 12,
        Some("light_reveal_amount"), i64::from((amount * 100.0) as i32));
    view.view().invalidate()
}

pub(crate) fn set_alpha(view: &OwnedView<LightRevealScrim>, alpha: f32) -> Result<()> {
    view.view().set_alpha(alpha)?;
    view.fields().update_opaque(view.view())
}

pub(crate) fn set_opaque_listener(view: &OwnedView<LightRevealScrim>, listener: Option<&Rc<OpaqueChanged>>) {
    drop(view.fields().opaque_changed.replace(listener.map(Rc::downgrade)));
}

pub(crate) fn is_opaque(view: &OwnedView<LightRevealScrim>) -> bool {
    view.fields().opaque.get()
}

pub(crate) fn is_almost_occluded(view: &OwnedView<LightRevealScrim>) -> bool {
    view.fields().interpolated.get() < 0.1
}

/// CentralSurfaces retains the same power-button effect through an entire wake
/// or sleep sequence. StatusBarStateController and WakefulnessLifecycle supply
/// the original doze amount and event reason.
pub(crate) struct LegacyReveal {
    lift: Rc<Effect>,
    power_button: Rc<Effect>,
}

impl LegacyReveal {
    pub(crate) fn new(context: &native_context_sdk::Context) -> Result<Self> {
        let resources = context.context_resources()
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
            .ok_or_else(null_pointer_failure)?;
        let y = resources.dimension(crate::resources::PHYSICAL_POWER_BUTTON_CENTER_SCREEN_LOCATION_Y)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
        Ok(Self { lift: Rc::new(Effect::Lift), power_button: Rc::new(Effect::PowerButton { y: y as f32 }) })
    }

    /// Original updateRevealEffect in the runtime-selected legacy branch.
    pub(crate) fn update_for_wakefulness(&self, view: &OwnedView<LightRevealScrim>,
        lifecycle: &crate::wakefulness_lifecycle::WakefulnessLifecycle,
        waking: bool, doze_amount: f32) -> Result<()> {
        const WAKE_REASON_POWER_BUTTON: i32 = 1;
        const SLEEP_REASON_POWER_BUTTON: i32 = 4;
        if waking && uses_circle_reveal(view) {
            return Ok(());
        }
        let power = if waking {
            lifecycle.last_wake_reason() == WAKE_REASON_POWER_BUTTON
        } else {
            lifecycle.last_sleep_reason() == SLEEP_REASON_POWER_BUTTON
        };
        let effect = if power { &self.power_button } else { &self.lift };
        set_effect(view, effect.clone())?;
        set_amount(view, 1.0 - doze_amount)
    }

    /// Original StatusBarStateController.onDozeAmountChanged consumer.
    pub(crate) fn on_doze_amount_changed(view: &OwnedView<LightRevealScrim>, linear: f32) -> Result<()> {
        if !uses_circle_reveal(view) {
            set_amount(view, 1.0 - linear)?;
        }
        Ok(())
    }
}

fn uses_circle_reveal(view: &OwnedView<LightRevealScrim>) -> bool {
    matches!(*view.fields().effect.borrow().as_ref(), Effect::Circle { .. })
}

struct RevealCallbacks;

impl ViewOverrides<LightRevealScrim> for RevealCallbacks {
    const CALLBACKS: ViewCallbacks<LightRevealScrim> = ViewCallbacks {
        on_measure: Some(on_measure),
        on_draw: Some(|entry, canvas| unsafe { entry.fields().draw(entry.view(), Some(canvas)) }),
        set_visibility: Some(set_visibility),
        ..ViewCallbacks::INHERITED
    };
}

fn on_measure(entry: ViewCallback<'_, LightRevealScrim>, width: i32, height: i32) -> Result<()> {
    let view = entry.view();
    view.on_measure_super(width, height)?;
    entry.fields().measured.set(view.measured_size()?);
    Ok(())
}

fn set_visibility(entry: ViewCallback<'_, LightRevealScrim>, visibility: i32) -> Result<()> {
    entry.view().set_visibility_super(visibility)?;
    entry.fields().update_opaque(entry.view())
}
