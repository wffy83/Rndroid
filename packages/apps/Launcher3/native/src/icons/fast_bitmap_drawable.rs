// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original FastBitmapDrawable virtuals on the same Framework Drawable base.
//! Public results own that base; declaring fields contain only its inward weak
//! binding. The allocating Looper's payload/code lease covers virtual dispatch
//! and the final APP field release, rather than retaining a wrapper self-edge.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::bitmap_info::BitmapInfo;
use native_bitmap_client::Bitmap;
use native_canvas_sdk::Canvas;
use native_drawable_client::{
    ConstantStateDeclaration, Drawable, DrawableCallbacks, DrawableClass, DrawableOverrides, DrawableWeak,
    StateArray,
};
use native_graphics_color_filter_client::ColorFilter;
use native_graphics_paint_client::Paint;
use native_graphics_path_sdk::Path;
use native_handler_runtime::CallbackFailure;
use native_interpolator_client::Interpolator;
use native_value_animator_client::{FloatProperty, ObjectAnimator, AnimationListener,
    ValueAnimator, ValueListener, ValueUpdateAction, ValueUpdateListener};
use std::{marker::PhantomData, rc::Rc, sync::{Arc, Mutex, MutexGuard, OnceLock, Weak}};

pub const WHITE_SCRIM_ALPHA: i32 = 138;
pub const CLICK_FEEDBACK_DURATION: i32 = 200;

pub struct FastBitmapDrawable {
    drawable: Drawable,
    fields: Arc<Fields>,
    _main: PhantomData<Rc<()>>,
}
enum Content { Bitmap, Placeholder(Path) }
struct Fields {
    same: Weak<Fields>,
    bitmap: Option<Bitmap>,
    icon_color: i32,
    paint: Mutex<Option<Paint>>,
    color_filter: Mutex<Option<ColorFilter>>,
    pressed: Mutex<bool>,
    disabled: Mutex<bool>,
    disabled_alpha: Mutex<f32>,
    scale: Mutex<f32>,
    scale_animation: Mutex<Option<ValueAnimator>>,
    alpha: Mutex<i32>,
    badge: Mutex<Option<Drawable>>,
    content: Mutex<Content>,
    base: Mutex<Option<DrawableWeak>>,
}
impl FastBitmapDrawable {
    /// Original FastBitmapDrawable(BitmapInfo), on its original MAIN caller.
    /// # Safety
    /// Actual UI graphics serialization and independent declaring-image source.
    pub fn new(info: &BitmapInfo) -> Result<Arc<Self>, CallbackFailure> {
        Self::new_bitmap(info.icon.clone(), info.color)
    }
    fn new_bitmap(bitmap: Option<Bitmap>, color: i32)
        -> Result<Arc<Self>, CallbackFailure> {
        Self::new_bitmap_class(bitmap, color, &BITMAP_CLASS)
    }
    pub(crate) fn new_placeholder_base(info: &BitmapInfo)
        -> Result<Arc<Self>, CallbackFailure> {
        Self::new_bitmap_class(info.icon.clone(), info.color, &PLACEHOLDER_CLASS)
    }
    fn new_bitmap_class(bitmap: Option<Bitmap>, color: i32, class: &'static DrawableClass<Fields>)
        -> Result<Arc<Self>, CallbackFailure> {
        let fields = Arc::new_cyclic(|same| Fields { same: same.clone(), bitmap, icon_color: color,
            paint: Mutex::new(None), color_filter: Mutex::new(None), pressed: Mutex::new(false),
            disabled: Mutex::new(false), disabled_alpha: Mutex::new(1.), scale: Mutex::new(1.),
            scale_animation: Mutex::new(None),
            alpha: Mutex::new(255), badge: Mutex::new(None), content: Mutex::new(Content::Bitmap),
            base: Mutex::new(None) });
        let drawable = Drawable::new_subclass(class.local::<Overrides>(fields.clone()))?;
        *lock(&fields.base) = Some(drawable.weak_binding()?);
        // The original Drawable superclass is constructed before Paint's field
        // initializer. The object is not published while that initializer runs.
        *lock(&fields.paint) = Some(Paint::new(3)?);
        fields.set_filter_bitmap(true);
        Ok(Arc::new(Self { drawable, fields, _main: PhantomData }))
    }
    pub fn drawable(&self) -> &Drawable { &self.drawable }
    /// Original PlaceHolderIconDrawable.animateIconUpdate on this same actual
    /// placeholder, using the shared ValueAnimator rather than an APP clock.
    pub fn animate_icon_update(&self,new_icon:&Drawable,root:&native_view_client::View,
        source:&native_application_abi::SourceBinding)->Result<(),CallbackFailure>{
        let color=self.fields.with_paint(|paint|Ok(paint.color()))?;
        let animator=ValueAnimator::of_int_pair((color>>24)as i32,0)?;
        animator.set_duration(375)?;
        let update=Rc::new(PlaceholderUpdate{icon:new_icon.clone(),color});
        animator.add_update_listener(ValueUpdateListener::local(update))?;
        let end=Rc::new(PlaceholderEnd{_placeholder:self.drawable.clone(),icon:new_icon.clone()});
        animator.add_listener(ValueListener::local(end))?;
        animator.start(root.as_reference(),source)
    }
    pub fn alpha(&self) -> i32 { *lock(&self.fields.alpha) }
    pub fn is_themed(&self) -> bool { false }
    /// The actual declaring PlaceHolderIconDrawable ancestry, not theme state.
    pub fn is_placeholder(&self) -> bool { matches!(&*lock(&self.fields.content), Content::Placeholder(_)) }
    pub fn set_disabled_alpha(&self, value: f32) { *lock(&self.fields.disabled_alpha) = value; }
    /// Original mutable subclass drawInternal fields, initialized only by the
    /// actual placeholder constructor after the Fast constructor returns.
    pub(crate) fn initialize_placeholder_path(&self, path: Path) {
        *lock(&self.fields.content) = Content::Placeholder(path);
    }
    pub(crate) fn initialize_placeholder_color(&self, color: i32) {
        self.fields.with_paint(|paint| { paint.set_color(color as u32); Ok(()) }).expect("original initialized Paint");
    }
    pub fn icon_color(&self) -> i32 { composite_colors(0x8aff_ffff_u32 as i32, self.fields.icon_color) }
    pub fn set_is_disabled(&self, disabled: bool) -> Result<(), CallbackFailure> {
        if *lock(&self.fields.disabled) != disabled {
            *lock(&self.fields.disabled) = disabled;
            self.fields.update_filter()?;
        }
        Ok(())
    }
    pub fn set_badge(&self, badge: Option<&Drawable>) -> Result<(), CallbackFailure> {
        self.fields.set_badge(badge)
    }
}
// The original update lambda captures only newIcon and placeholderColor.
// The distinct anonymous end listener also retains its implicit placeholder.
// These are actual Looper-local Rc allocations, not Send-wrapped APP state.
struct PlaceholderUpdate{icon:Drawable,color:u32}
struct PlaceholderEnd{_placeholder:Drawable,icon:Drawable}
impl ValueUpdateAction for PlaceholderUpdate {
    fn update(&self, animator: &ValueAnimator) -> Result<(), CallbackFailure> {
        let alpha = animator.animated_int_value()?;
        // The original same-APK AndroidX ColorUtils.setAlphaComponent body.
        if !(0..=255).contains(&alpha){return Err(native_throwable_sdk::illegal_argument_message(Some(
            &"alpha must be between 0 and 255.".to_utf16_vec())));}
        let color=(self.color&0x00ff_ffff)|((alpha as u32)<<24);
        let filter=ColorFilter::new_porter_duff(color,9)?;
        self.icon.set_color_filter(Some(&filter))
    }
}

impl AnimationListener<ValueAnimator> for PlaceholderEnd {
    fn end(&self, _: &ValueAnimator) -> Result<(), CallbackFailure> {
        self.icon.set_color_filter(None)
    }
}
impl Fields {
    fn base(&self) -> Result<Drawable, CallbackFailure> {
        let weak = lock(&self.base).as_ref().expect("constructor-paired Drawable").clone();
        weak.rooted()
    }
    fn with_paint<T>(&self, action: impl FnOnce(&mut Paint) -> Result<T, CallbackFailure>)
        -> Result<T, CallbackFailure> {
        action(lock(&self.paint).as_mut().expect("original Paint initializer succeeded"))
    }
    fn set_filter_bitmap(&self, enabled: bool) {
        let mut paint = lock(&self.paint);
        let paint = paint.as_mut().expect("original initialized Paint");
        paint.set_filter_bitmap(enabled);
        paint.set_anti_alias(enabled);
    }
    fn update_filter(&self) -> Result<(), CallbackFailure> {
        let filter = if *lock(&self.disabled) {
            // The actual ColorMatrix/ColorMatrixColorFilter producer is not
            // replaced by a Blend filter or a successful null. The ordinary
            // enabled/null-filter first-bind arm uses the real Paint below.
            return Err(unpaired("FastBitmapDrawable disabled ColorMatrix filter"));
        } else { lock(&self.color_filter).clone() };
        self.with_paint(|paint| paint.set_color_filter(filter.as_ref()).map(|_| ()))?;
        let badge = { lock(&self.badge).clone() };
        if let Some(badge) = badge {
            let filter = self.with_paint(|paint| Ok(paint.color_filter()))?;
            badge.set_color_filter(filter.as_ref())?;
        }
        let drawable = self.base()?;
        drawable.invalidate_self()
    }
    fn set_badge(&self, badge: Option<&Drawable>) -> Result<(), CallbackFailure> {
        if lock(&self.badge).is_some() || badge.is_some() {
            // A non-null badge must set/clear its real Drawable.Callback before
            // changing the original field. Do not silently omit that relation.
            return Err(unpaired("FastBitmapDrawable badge Drawable.Callback"));
        }
        let retired = std::mem::replace(&mut *lock(&self.badge), badge.cloned());
        drop(retired);
        let drawable = self.base()?;
        let bounds = drawable.bounds()?;
        self.update_badge_bounds(bounds)?;
        self.update_filter()
    }
    fn update_badge_bounds(&self, bounds: [i32; 4]) -> Result<(), CallbackFailure> {
        let badge = { lock(&self.badge).clone() };
        if let Some(badge) = badge {
            let size = (bounds[2].wrapping_sub(bounds[0]) as f32 * 0.444_f32) as i32;
            badge.set_bounds([bounds[2].wrapping_sub(size), bounds[3].wrapping_sub(size), bounds[2], bounds[3]])?;
        }
        Ok(())
    }
    unsafe fn draw_internal(&self, canvas: &Canvas, bounds: [i32; 4]) -> Result<(), CallbackFailure> {
        let placeholder = match &*lock(&self.content) {
            Content::Bitmap => None, Content::Placeholder(path) => Some(path.clone()),
        };
        match placeholder {
            None => self.with_paint(|paint| canvas.draw_bitmap_rect(self.bitmap.as_ref(), None,
                Some(bounds.map(|value| value as f32)), Some(paint))),
            Some(path) => {
                let saved = canvas.save()?;
                canvas.translate(bounds[0] as f32, bounds[1] as f32)?;
                canvas.scale(bounds[2].wrapping_sub(bounds[0]) as f32 / 100.,
                    bounds[3].wrapping_sub(bounds[1]) as f32 / 100.)?;
                self.with_paint(|paint| canvas.draw_path(Some(&path), Some(paint)))?;
                canvas.restore_to_count(saved)
            },
        }
    }
}
static BITMAP_CLASS: DrawableClass<Fields> =
    DrawableClass::new("com.android.launcher3.icons.FastBitmapDrawable");
static PLACEHOLDER_CLASS: DrawableClass<Fields> =
    DrawableClass::new("com.android.launcher3.icons.PlaceHolderIconDrawable");

struct Overrides;
impl DrawableOverrides<Fields> for Overrides {
    const CALLBACKS: DrawableCallbacks<Fields> = DrawableCallbacks {
        draw: Some(draw),
        on_bounds_change: Some(|fields, _, l, t, r, b| fields.update_badge_bounds([l, t, r, b])),
        set_alpha: Some(set_alpha),
        get_alpha: Some(|fields, _| Ok(*lock(&fields.alpha))),
        set_color_filter: Some(set_color_filter),
        get_color_filter: Some(|fields, _| fields.with_paint(|paint| Ok(paint.color_filter()))),
        set_filter_bitmap: Some(|fields, _, enabled| { fields.set_filter_bitmap(enabled); Ok(()) }),
        get_opacity: Some(|_, _| Ok(-3)),
        is_stateful: Some(|_, _| Ok(true)),
        on_state_change: Some(on_state_change),
        intrinsic_width: Some(|fields, _| fields.bitmap.as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.width()),
        intrinsic_height: Some(|fields, _| fields.bitmap.as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.height()),
        minimum_width: Some(|_, base| base.bounds().map(|b| b[2].wrapping_sub(b[0]))),
        minimum_height: Some(|_, base| base.bounds().map(|b| b[3].wrapping_sub(b[1]))),
        get_constant_state: Some(get_constant_state),
        ..DrawableCallbacks::INHERITED
    };
}

fn draw(fields: &Fields, base: &Drawable, canvas: &Canvas) -> Result<(), CallbackFailure> {
    if *lock(&fields.scale) != 1. {
        let saved = canvas.save()?;
        let bounds = base.bounds()?;
        let scale_x = *lock(&fields.scale);
        let scale_y = *lock(&fields.scale);
        canvas.scale_pivot(scale_x, scale_y,
            bounds[0].wrapping_add(bounds[2]) as f32 * 0.5,
            bounds[1].wrapping_add(bounds[3]) as f32 * 0.5)?;
        unsafe { fields.draw_internal(canvas, bounds) }?;
        let badge = { lock(&fields.badge).clone() };
        if let Some(badge) = badge { badge.draw(canvas)?; }
        canvas.restore_to_count(saved)
    } else {
        unsafe { fields.draw_internal(canvas, base.bounds()?) }?;
        let badge = { lock(&fields.badge).clone() };
        if let Some(badge) = badge { badge.draw(canvas)?; }
        Ok(())
    }
}

fn set_alpha(fields: &Fields, _: &Drawable, alpha: i32) -> Result<(), CallbackFailure> {
    if *lock(&fields.alpha) != alpha {
        *lock(&fields.alpha) = alpha;
        fields.with_paint(|paint| paint.set_alpha(alpha))?;
        let drawable = fields.base()?;
        drawable.invalidate_self()?;
    }
    Ok(())
}

fn set_color_filter(fields: &Fields, _: &Drawable, filter: Option<&ColorFilter>)
    -> Result<(), CallbackFailure> {
    let retired = std::mem::replace(&mut *lock(&fields.color_filter), filter.cloned());
    drop(retired);
    fields.update_filter()
}

fn on_state_change(fields: &Fields, base: &Drawable, state: Option<&StateArray>)
    -> Result<bool, CallbackFailure> {
    let state = state.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let mut pressed = false;
    for index in 0..state.len()? {
        if state.get(index as i32)? == crate::r::ANDROID_STATE_PRESSED as i32 { pressed = true; break; }
    }
    let changed = *lock(&fields.pressed) != pressed;
    if changed {
        *lock(&fields.pressed) = pressed;
        fields.animate_pressed_state(base, pressed)?;
    }
    Ok(changed)
}

impl Fields {
    fn animate_pressed_state(&self, drawable: &Drawable, pressed: bool)
        -> Result<(), CallbackFailure> {
        let previous = lock(&self.scale_animation).take();
        if let Some(previous) = previous { previous.cancel()?; }
        if !pressed && !drawable.is_visible()? {
            *lock(&self.scale) = 1.0;
            return drawable.invalidate_self();
        }

        let name = "scale".to_utf16_vec();
        let weak = self.same.clone();
        let property = FloatProperty::from_arc_target(Some(&name), std::ptr::from_ref(self) as usize,
            move || Ok(weak.upgrade()),
            |fields| Ok(*lock(&fields.scale)),
            |fields, value| {
                *lock(&fields.scale) = value;
                let base = lock(&fields.base).clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                base.rooted()?.invalidate_self()
            });
        let animator = ObjectAnimator::of_float(property, &[if pressed { 1.1 } else { 1.0 }])?;
        let value = animator.as_value_animator();
        *lock(&self.scale_animation) = Some(value.clone());
        animator.set_duration(i64::from(CLICK_FEEDBACK_DURATION))?;
        static ACCELERATE: OnceLock<Interpolator> = OnceLock::new();
        static DECELERATE: OnceLock<Interpolator> = OnceLock::new();
        let curve = if pressed {
            ACCELERATE.get_or_init(|| Interpolator::accelerate(1.0))
        } else {
            DECELERATE.get_or_init(|| Interpolator::decelerate(1.0))
        };
        value.set_interpolator(Some(curve))?;
        let source = crate::image::class_fields()?.application_source_binding()?;
        let root = source.rooted().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        animator.start(&root, &source)
    }
}

fn get_constant_state(fields: &Fields, _: &Drawable)
    -> Result<Option<ConstantStateDeclaration>, CallbackFailure> {
    let disabled = *lock(&fields.disabled);
    let badge = { lock(&fields.badge).clone() };
    let badge = badge.map(|badge| badge.constant_state()).transpose()?.flatten();
    let bitmap = fields.bitmap.clone();
    let color = fields.icon_color;
    Ok(Some(ConstantStateDeclaration::local(move |_| {
        let drawable = FastBitmapDrawable::new_bitmap(bitmap.clone(), color)?;
        drawable.set_is_disabled(disabled)?;
        if let Some(badge) = &badge {
            let badge = badge.new_drawable(None)?;
            drawable.set_badge(Some(&badge))?;
        }
        Ok(drawable.drawable().clone())
    })))
}

/// Original AndroidX ColorUtils integer-alpha composition, not a pixel engine.
pub(crate) fn composite_colors(foreground: i32, background: i32) -> i32 {
    let fa = ((foreground as u32) >> 24) as i32;
    let ba = ((background as u32) >> 24) as i32;
    let alpha = 255 - ((255 - ba) * (255 - fa) / 255);
    let component = |shift: i32| {
        if alpha == 0 { 0 } else {
            let fc = (foreground >> shift) & 255;
            let bc = (background >> shift) & 255;
            ((fc * 255 * fa) + (bc * ba * (255 - fa))) / (alpha * 255)
        }
    };
    (alpha << 24) | (component(16) << 16) | (component(8) << 8) | component(0)
}
fn unpaired(operation: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, operation))
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
