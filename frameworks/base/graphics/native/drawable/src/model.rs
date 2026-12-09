// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
#[cfg(any(feature = "owner_abi", native_framework_libcore))]
pub(crate) mod scrollbar;
use super::{DrawableError, DrawableResourceAuthority};
#[cfg(any(feature = "owner_abi", native_framework_libcore))]
pub(crate) mod adaptive;
pub(crate) mod animated_selector;
pub(crate) mod animated_vector;
pub(crate) mod animation_scale_list;
pub(crate) mod color_state_list;
pub(crate) mod container;
#[cfg(any(feature = "owner_abi", native_framework_libcore))]
pub(crate) mod decoded_image;
pub(crate) mod layer;
pub(crate) mod ripple;
pub(crate) mod shape_drawable;
#[cfg(any(feature = "owner_abi", native_framework_libcore))]
pub(crate) mod transition;
pub(crate) mod vector;
pub(crate) use native_color_state_list_client::ColorStateList;
use std::fmt;
use std::sync::{
    atomic::{AtomicI32, Ordering},
    Arc, Mutex, Weak,
};

pub use crate::native_rect::Rect;

#[cfg(any(feature = "owner_abi", native_framework_libcore))]
fn color_has_focus(color: &ColorStateList) -> bool {
    // Same-platform Rust call into the original ColorStateList owner; no new
    // Rust-to-Rust C ABI or duplicated state-spec/cache authority.
    unsafe { crate::native_color_state_list::has_focus_state_specified_borrowed(color.as_native_handle()) }
}

/// Four pixel insets in Android left/top/right/bottom order.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Insets {
    /// Left inset.
    pub left: i32,
    /// Top inset.
    pub top: i32,
    /// Right inset.
    pub right: i32,
    /// Bottom inset.
    pub bottom: i32,
}

/// Owner callback used for invalidation and uptime-based animation scheduling.
///
/// Implementations must enqueue work on the real consumer looper; Graphics creates no thread.
pub trait DrawableCallback: Send + Sync {
    /// Requests redraw of this instance.
    fn invalidate(&self);
    /// Forwards the original redraw from a live platform Drawable.
    /// # Safety
    /// The live Drawable and its original callback owner stay rooted through return.
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    unsafe fn invalidate_on_owner(&self, _who: *const std::ffi::c_void)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.invalidate();
        Ok(())
    }
    /// Requests the next animation transition at the supplied uptime deadline.
    fn schedule(&self, uptime_millis: u64);
    /// Cancels outstanding animation work for this instance.
    fn unschedule(&self);
    /// Original typed animation Runnable callback; old unpaired void receivers
    /// cannot silently discard its identity or report successful scheduling.
    /// # Safety
    /// Same original UI owner, live allocating Drawable identity and actual
    /// Runnable/code/source roots through forwarding and release RETURN.
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    unsafe fn schedule_runnable(&self,_who:*const std::ffi::c_void,_task:Arc<super::ContainerAnimationRunnable>,_when:Option<i64>)
        ->Result<(),native_handler_runtime::CallbackFailure>{
        Err(super::owner_abi::property_failure(DrawableError::Invalid("legacy Drawable Runnable callback is not paired".to_owned())))
    }
    /// Reports an Animatable2 start event on the owning consumer thread.
    fn animation_started(&self) {}
    /// Reports natural Animatable2 completion on the owning consumer thread.
    fn animation_ended(&self) {}
}

/// The reached View background callback on the same original Drawable.mCallback field.
/// No APP sees this platform-only contract or the Drawable owner's Rust layout.
#[cfg(any(feature = "owner_abi", native_framework_libcore))]
pub trait BackgroundDrawableCallback: Send + Sync {
    /// Keeps the promoted same View and its Context/component image alive for this call.
    fn retain_view_root(&self,
    )
        -> Result<native_application_abi::Reference, native_handler_runtime::CallbackFailure>;
    /// Executes the original synchronous invalidateDrawable on the same Drawable identity.
    /// # Safety
    /// who is this owner's live unique API allocation, retained through this callback.
    /// The implementation retains its actual View/component source for this
    /// synchronous call and carries that support through any CF release RETURN.
    unsafe fn invalidate(&self, who: *const std::ffi::c_void,
    )
        -> Result<(), native_handler_runtime::CallbackFailure>;
    /// Original scheduleDrawable with the same nonnull actual Runnable.
    /// # Safety
    /// Same whole Drawable/View and UI owner, through queue admission/release.
    /// source is this same callback's already accepted retain_view_root result.
    unsafe fn schedule(&self,who:*const std::ffi::c_void,task:Arc<super::ContainerAnimationRunnable>,when:i64,
        source:&native_application_abi::Reference)
        ->Result<(),native_handler_runtime::CallbackFailure>;
    /// Original unscheduleDrawable(who,what), same identities and source roots.
    /// # Safety
    /// Same actual UI owner and complete source through cancel/retire RETURN.
    /// source is this same callback's already accepted retain_view_root result.
    unsafe fn unschedule(&self,who:*const std::ffi::c_void,task:Arc<super::ContainerAnimationRunnable>,
        source:&native_application_abi::Reference)
        ->Result<(),native_handler_runtime::CallbackFailure>;
}

enum CallbackTarget {
    Legacy(Weak<dyn DrawableCallback>),
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    Background(Weak<dyn BackgroundDrawableCallback>),
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    Parent(Weak<Mutex<DrawableInstance>>),
}

#[cfg(any(feature = "owner_abi", native_framework_libcore))]
#[derive(Clone)]
pub(crate) enum RetainedCallback {
    Legacy(Arc<dyn DrawableCallback>),
    Background(Arc<dyn BackgroundDrawableCallback>),
    Parent(Arc<Mutex<DrawableInstance>>),
}
#[cfg(any(feature = "owner_abi", native_framework_libcore))]
impl RetainedCallback {
    pub(crate) unsafe fn invalidate(self, who: *const std::ffi::c_void,
    )
        -> Result<(), native_handler_runtime::CallbackFailure> {
        match self {
            Self::Legacy(callback) => unsafe { callback.invalidate_on_owner(who) },
            // Weak.get promoted the actual owner. That owner now selects its
            // complete synchronous support and pairs failures; queued/future
            // operations below still acquire their original independent Full.
            Self::Background(view) => view.invalidate(who),
            Self::Parent(parent) => super::owner_abi::progress::invalidate_parent(parent, who),
        }
    }
    pub(crate) unsafe fn schedule(self,who:*const std::ffi::c_void,task:Arc<super::ContainerAnimationRunnable>,when:i64)
        ->Result<(),native_handler_runtime::CallbackFailure>{self.runnable(who,task,Some(when))}
    pub(crate) unsafe fn unschedule(self,who:*const std::ffi::c_void,task:Arc<super::ContainerAnimationRunnable>)
        ->Result<(),native_handler_runtime::CallbackFailure>{self.runnable(who,task,None)}
    unsafe fn runnable(self,who:*const std::ffi::c_void,task:Arc<super::ContainerAnimationRunnable>,when:Option<i64>)
        ->Result<(),native_handler_runtime::CallbackFailure>{match self{
        Self::Legacy(callback)=>callback.schedule_runnable(who,task,when),
        Self::Background(view)=>{let source=view.retain_view_root()?;
            let result=match when{Some(when)=>view.schedule(who,task,when,&source),None=>view.unschedule(who,task,&source)};
            result},
        Self::Parent(parent)=>super::owner_abi::container_fade::forward_schedule(parent,who,task,when),
    }}

}

// The base Drawable's weak mCallback field has a stable address even when its Rust instance
// moves. DrawableWrapper also uses this field to forward child notifications to its CURRENT
// callback. No callback is called under this field's lock and no child strongly retains parent.
#[derive(Default)]
struct DrawableCallbackReference(Mutex<Option<CallbackTarget>>,
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]Mutex<Weak<Mutex<DrawableInstance>>>);

impl DrawableCallbackReference {
    fn get(&self) -> Option<Arc<dyn DrawableCallback>> {
        self.0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .as_ref()
            .and_then(|target| match target {
                CallbackTarget::Legacy(callback) => callback.upgrade(),
                // The selected platform sender uses retained() and its owned CF contract.
                // Unmigrated legacy void senders are not part of that platform capability.
                #[cfg(any(feature = "owner_abi", native_framework_libcore))]
                CallbackTarget::Background(_) => None,
                #[cfg(any(feature = "owner_abi", native_framework_libcore))]
                CallbackTarget::Parent(_) => None,
            })
    }

    fn set(&self, callback: Option<&Arc<dyn DrawableCallback>>) {
        *self.0.lock().unwrap_or_else(|p| p.into_inner()) =
            callback.map(|callback| CallbackTarget::Legacy(Arc::downgrade(callback)));
    }

    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    fn set_background(&self, callback: Option<&Arc<dyn BackgroundDrawableCallback>>) {
        *self.0.lock().unwrap_or_else(|p| p.into_inner()) =
            callback.map(|callback| CallbackTarget::Background(Arc::downgrade(callback)));
    }

    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    fn set_parent(&self, parent: &Arc<Mutex<DrawableInstance>>) {
        *self.0.lock().unwrap_or_else(|p| p.into_inner()) =
            Some(CallbackTarget::Parent(Arc::downgrade(parent)));
    }

    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    fn retained(&self) -> Option<RetainedCallback> {
        self.0.lock().unwrap_or_else(|p| p.into_inner()).as_ref().and_then(|target| match target {
                CallbackTarget::Legacy(callback) => {
                    callback.upgrade().map(RetainedCallback::Legacy)
                }
                CallbackTarget::Background(callback) => {
                    callback.upgrade().map(RetainedCallback::Background)
                }
                CallbackTarget::Parent(parent) => parent.upgrade().map(RetainedCallback::Parent),
            })
    }
}

impl DrawableCallback for DrawableCallbackReference {
    fn invalidate(&self) {
        if let Some(callback) = self.get() {
            callback.invalidate();
        }
    }
    fn schedule(&self, uptime_millis: u64) {
        if let Some(callback) = self.get() {
            callback.schedule(uptime_millis);
        }
    }
    fn unschedule(&self) {
        if let Some(callback) = self.get() {
            callback.unschedule();
        }
    }
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    unsafe fn schedule_runnable(&self,_who:*const std::ffi::c_void,task:Arc<super::ContainerAnimationRunnable>,when:Option<i64>)
        ->Result<(),native_handler_runtime::CallbackFailure>{
        let Some(callback)=self.retained()else{return Ok(())};
        let owner=self.1.lock().unwrap().upgrade().ok_or_else(||super::owner_abi::property_failure(
            DrawableError::Invalid("Drawable callback has no original allocating owner".to_owned())))?;
        let result=match when{Some(when)=>callback.schedule(Arc::as_ptr(&owner).cast(),task,when),None=>callback.unschedule(Arc::as_ptr(&owner).cast(),task)};
        result
    }
    // Animatable2 listeners are not Drawable.Callback and must not be forwarded by a wrapper.
}

#[derive(Clone, Debug)]
pub(crate) struct ImageState {
    // Retain full-path image snapshots; owner_abi does not compile the offscreen reader.
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    pub encoded: Arc<[u8]>,
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    pub width: i32,
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    pub height: i32,
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    pub nine_patch: bool,
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    pub animated: bool,
    pub repeat_count: i32,
    pub auto_start: bool,
    pub frame_durations: Vec<u32>,
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    pub gravity: i32,
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    pub filter: bool,
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    pub tile_x: i32,
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    pub tile_y: i32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ShapeType {
    Rectangle,
    Oval,
    Line,
    Ring,
    Unknown(i32),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum GradientType {
    Linear,
    Radial,
    Sweep,
    Unknown(i32),
}

#[derive(Clone, Debug)]
pub(crate) struct GradientState {
    pub changing_configurations: u32,
    pub shape: ShapeType,
    pub inner_radius: i32,
    pub inner_radius_ratio: f32,
    pub thickness: i32,
    pub thickness_ratio: f32,
    pub use_level_for_shape: bool,
    pub solid: Option<ColorStateList>,
    pub gradient_type: GradientType,
    pub gradient_colors: Option<Vec<ColorStateList>>,
    pub positions: Option<Vec<f32>>,
    pub angle: i32,
    pub orientation_angle: i32,
    pub center_x: f32,
    pub center_y: f32,
    pub radius: f32,
    pub radius_type: i32,
    pub use_level: bool,
    pub stroke_width: i32,
    pub stroke_color: Option<ColorStateList>,
    pub dash_width: f32,
    pub dash_gap: f32,
    pub corner_radius: f32,
    pub corner_radii: Option<[f32; 8]>,
    pub padding: Option<Arc<Mutex<Insets>>>,
    pub optical_insets: Insets,
    pub width: i32,
    pub height: i32,
    pub density: i32,
    pub theme_rows: [Option<Arc<[u32]>>; 7],
    pub tint: Option<ColorStateList>,
    pub blend_mode: Option<i32>,
    pub dither: bool,
    pub opaque_over_shape: bool,
    pub opaque_over_bounds: bool,
}

impl GradientState {
    pub(crate) fn new() -> Self {
        Self {
            changing_configurations: 0,
            shape: ShapeType::Rectangle,
            inner_radius: -1,
            inner_radius_ratio: 3.0,
            thickness: -1,
            thickness_ratio: 9.0,
            use_level_for_shape: true,
            solid: None,
            gradient_type: GradientType::Linear,
            gradient_colors: None,
            positions: None,
            angle: 0,
            orientation_angle: 270,
            center_x: 0.5,
            center_y: 0.5,
            radius: 0.5,
            radius_type: 0,
            use_level: false,
            stroke_width: -1,
            stroke_color: None,
            dash_width: 0.0,
            dash_gap: 0.0,
            corner_radius: 0.0,
            corner_radii: None,
            padding: None,
            optical_insets: Insets::default(),
            width: -1,
            height: -1,
            density: 160,
            theme_rows: std::array::from_fn(|_| None),
            tint: None,
            blend_mode: Some(5),
            dither: false,
            opaque_over_shape: false,
            opaque_over_bounds: false,
        }
    }
    fn can_apply_theme(&self) -> bool {
        // API 34 initializes the gradient flag to array != null, even for plain colors.
        self.gradient_colors.is_some()
            || self.theme_rows.iter().any(Option::is_some)
            || [&self.tint, &self.solid, &self.stroke_color]
                .iter()
                .any(|colors| {
                    colors
                        .as_ref()
                        .map_or(false, ColorStateList::can_apply_theme)
                })
    }

    pub(crate) fn compute_opacity(&mut self) {
        self.opaque_over_shape = false;
        self.opaque_over_bounds = false;
        if self.gradient_colors.as_ref().map_or(false, |colors| {
            colors
                .iter()
                .any(|color| color.default_color() >> 24 != 255)
        }) {
            return;
        }
        if self.gradient_colors.is_none() && self.solid.is_none() {
            return;
        }
        self.opaque_over_shape = true;
        self.opaque_over_bounds = self.shape == ShapeType::Rectangle
            && self.corner_radius <= 0.0
            && self.corner_radii.is_none();
    }

    fn copied(&self) -> Self {
        let mut copy = Self {
            dither: self.dither,
            blend_mode: self.blend_mode,
            opaque_over_shape: self.opaque_over_shape,
            opaque_over_bounds: self.opaque_over_bounds,
            ..self.clone()
        };
        // GradientState's copy constructor makes a new Rect; instance/state sharing
        // remains intact until a factory density copy or mutate explicitly forks it.
        copy.padding = self.padding.as_ref().map(|padding| {
            Arc::new(Mutex::new(
                *padding.lock().unwrap_or_else(|p| p.into_inner()),
            ))
        });
        copy
    }

    fn copied_for_density(&self, density: i32) -> Self {
        let mut copy = self.copied();
        copy.set_density(density);
        copy
    }

    pub(crate) fn set_density(&mut self, target: i32) {
        let source = self.density;
        if source == target {
            return;
        }
        self.density = target;
        let size = |pixels| gradient_scale_pixels(pixels, source, target, true);
        let offset = |pixels| gradient_scale_pixels(pixels, source, target, false);
        let float = |pixels: f32| pixels * target as f32 / source as f32;
        for value in [
            &mut self.inner_radius,
            &mut self.thickness,
            &mut self.stroke_width,
            &mut self.width,
            &mut self.height,
        ] {
            if *value > 0 {
                *value = size(*value);
            }
        }
        let insets = &mut self.optical_insets;
        insets.left = size(insets.left);
        insets.top = size(insets.top);
        insets.right = size(insets.right);
        insets.bottom = size(insets.bottom);
        if let Some(padding) = &self.padding {
            let mut padding = padding.lock().unwrap_or_else(|p| p.into_inner());
            padding.left = offset(padding.left);
            padding.top = offset(padding.top);
            padding.right = offset(padding.right);
            padding.bottom = offset(padding.bottom);
        }
        if self.corner_radius > 0.0 {
            self.corner_radius = float(self.corner_radius);
        }
        if let Some(radii) = &mut self.corner_radii {
            // API 34 scales only the first four array entries, after casting to int.
            for radius in &mut radii[..4] {
                *radius = size(*radius as i32) as f32;
            }
        }
        // Preserve the original width-from-gap assignment, not a corrected algorithm.
        if self.dash_width > 0.0 {
            self.dash_width = float(self.dash_gap);
        }
        if self.dash_gap > 0.0 {
            self.dash_gap = float(self.dash_gap);
        }
        if self.radius_type == 0 {
            self.radius = float(self.radius);
        }
    }

    fn changing_configurations(&self) -> u32 {
        // GradientState deliberately excludes mGradientColors from this union.
        self.changing_configurations
            | self
                .tint
                .as_ref()
                .map_or(0, ColorStateList::changing_configurations)
            | self
                .solid
                .as_ref()
                .map_or(0, ColorStateList::changing_configurations)
            | self
                .stroke_color
                .as_ref()
                .map_or(0, ColorStateList::changing_configurations)
    }

    fn update_paints(
        &self,
        fill: &mut crate::native_graphics_paint::Paint,
        stroke: &mut Option<crate::native_graphics_paint::Paint>,
        current_state: Option<&[u32]>,
    ) -> Result<(), DrawableError> {
        let color = self.solid.as_ref().map_or_else(
            || {
                if self.gradient_colors.is_none() {
                    Ok(0)
                } else {
                    Ok(0xff00_0000)
                }
            },
            |colors| colors.get_color_for_state(current_state, 0),
        )?;
        fill.set_color(color);
        if self.stroke_width >= 0 {
            // updateLocalState replaces the Paint, unlike setStrokeInternal's reuse.
            *stroke = Some(
                crate::native_graphics_paint::Paint::new(0x01).map_err(DrawableError::Original)?,
            );
            let stroke = stroke.as_mut().unwrap();
            stroke.set_stroke_style();
            stroke.set_stroke_width(self.stroke_width as f32);
            if let Some(colors) = &self.stroke_color {
                stroke.set_color(colors.get_color_for_state(current_state, 0)?);
            }
            if self.dash_width != 0.0 {
                let effect = crate::native_graphics_path_effect::PathEffect::dash(
                    &[self.dash_width, self.dash_gap],
                    0.0,
                )
                .map_err(DrawableError::Invalid)?;
                stroke.set_path_effect(Some(&effect));
            }
        }
        Ok(())
    }
}

fn gradient_scale_pixels(pixels: i32, source: i32, target: i32, size: bool) -> i32 {
    if pixels == 0 || source == target {
        return pixels;
    }
    // Drawable.scaleFromDensity multiplies as a Java int before converting to float.
    let result = pixels.wrapping_mul(target) as f32 / source as f32;
    if !size {
        return result as i32;
    }
    // f64 addition avoids rounding the +0.5 itself at the f32 mantissa boundary.
    let rounded = (f64::from(result) + 0.5).floor() as i32;
    if rounded != 0 {
        rounded
    } else if pixels > 0 {
        1
    } else {
        -1
    }
}

#[cfg(any(feature = "owner_abi", native_framework_libcore))]
fn gradient_min(left: f32, right: f32) -> f32 {
    // Math.min propagates NaN and chooses negative zero, unlike Rust min.
    if left.is_nan() { left } else if right.is_nan() { right }
    else if left == 0.0 && right == 0.0 {
        if left.is_sign_negative() || right.is_sign_negative() { -0.0 } else { 0.0 }
    } else if left < right { left } else { right }
}

#[derive(Clone, Debug)]
pub(crate) enum VectorNode {
    // Full-path snapshots remain; owner_abi uses the original live vector owner instead.
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    Group {
        name: Option<String>,
        rotation: f32,
        pivot_x: f32,
        pivot_y: f32,
        scale_x: f32,
        scale_y: f32,
        translate_x: f32,
        translate_y: f32,
        children: Vec<VectorNode>,
    },
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    Path {
        name: Option<String>,
        data: String,
        fill: Option<ColorStateList>,
        fill_alpha: f32,
        stroke: Option<ColorStateList>,
        stroke_alpha: f32,
        stroke_width: f32,
        stroke_cap: u8,
        stroke_join: u8,
        stroke_miter: f32,
        fill_type: u8,
        trim_start: f32,
        trim_end: f32,
        trim_offset: f32,
    },
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    ClipPath {
        name: Option<String>,
        data: String,
        fill_type: u8,
    },
}

#[derive(Clone, Debug)]
pub(crate) enum AnimatorValue {
    // Only the excluded full-path snapshot animator constructs these values.
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    Float(f32),
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    Color(u32),
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    Path(String),
}

#[derive(Clone, Debug)]
pub(crate) struct VectorAnimatorTrack {
    // Preserve all snapshot fields and their drops for the full-path reader.
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    pub target_name: String,
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    pub property_name: String,
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    pub from: AnimatorValue,
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    pub to: AnimatorValue,
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    pub start_delay: u32,
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    pub duration: u32,
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    pub repeat_count: i32,
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    pub repeat_mode: i32,
}

#[derive(Clone, Debug)]
pub(crate) struct VectorState {
    // These full-path geometry snapshots do not replace owner_abi's live vector state.
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    pub viewport_width: f32,
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    pub viewport_height: f32,
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    pub width: i32,
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    pub height: i32,
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    pub root_alpha: f32,
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    pub auto_mirrored: bool,
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    pub nodes: Vec<VectorNode>,
}

#[derive(Clone, Debug)]
pub(crate) struct ContainerItem {
    pub min_level: i32,
    pub max_level: i32,
    // Keep the full-path child reference and its final release, without its old renderer.
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    pub drawable: Arc<DrawableConstantState>,
}

#[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
#[derive(Clone, Debug)]
pub(crate) struct LayerItem {
    pub drawable: Arc<DrawableConstantState>,
    pub insets: Insets,
    pub inset_start: i32,
    pub inset_end: i32,
    pub width: i32,
    pub height: i32,
    pub gravity: i32,
}

// These are the original subclass and DrawableWrapper state rows, not a shared XML replay map.
// Theme rows remain shared references when the original base copy constructor shares them.
#[derive(Clone, Debug)]
pub(crate) struct WrapperState {
    #[allow(dead_code)]
    pub theme_attrs: Option<Arc<[u32]>>,
    #[allow(dead_code)]
    pub density: i32,
    #[allow(dead_code)]
    pub source_density_override: i32,
}

#[derive(Debug)]
pub(crate) struct InsetValue {
    pub fraction: f32,
    pub dimension: AtomicI32,
}

impl InsetValue {
    pub fn new(fraction: f32, dimension: i32) -> Self {
        Self {
            fraction,
            dimension: AtomicI32::new(dimension),
        }
    }

    pub fn dimension(&self, bound: i32) -> i32 {
        ((bound as f32 * self.fraction) as i32).wrapping_add(self.dimension.load(Ordering::Relaxed))
    }

    fn copy_for_density(&self, source: i32, target: i32) -> Self {
        let mut dimension = self.dimension.load(Ordering::Relaxed);
        // Bitmap.scaleFromDensity, not Drawable.scaleFromDensity. Preserve signed overflow
        // and Java integer truncation; the caller uses the original nonzero resource densities.
        if dimension != 0 && source != 0 && target != 0 && source != target {
            dimension = dimension
                .wrapping_mul(target)
                .wrapping_add(source >> 1)
                .wrapping_div(source);
        }
        Self::new(self.fraction, dimension)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct InsetState {
    // L/T/R/B. A common inset shares the same InsetValue; density-copy must clone each edge.
    pub edges: [Arc<InsetValue>; 4],
    #[allow(dead_code)]
    pub theme_attrs: Option<Arc<[u32]>>,
}

impl InsetState {
    fn copy_for_density(&self, source: i32, target: i32) -> Self {
        Self {
            edges: std::array::from_fn(|index| {
                Arc::new(self.edges[index].copy_for_density(source, target))
            }),
            // The AOSP InsetState copy constructor does not copy its subclass theme row.
            // DrawableWrapperState's separate row is copied by the caller.
            theme_attrs: None,
        }
    }

    pub fn intrinsic(&self, child: i32, first: usize, second: usize) -> i32 {
        let fraction = self.edges[first].fraction + self.edges[second].fraction;
        if child < 0 || fraction >= 1.0 {
            return -1;
        }
        ((child as f32 / (1.0 - fraction)) as i32)
            .wrapping_add(self.edges[first].dimension.load(Ordering::Relaxed))
            .wrapping_add(self.edges[second].dimension.load(Ordering::Relaxed))
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ScaleState {
    pub width: f32,
    pub height: f32,
    pub gravity: i32,
    pub use_intrinsic_size_as_min: bool,
    pub initial_level: i32,
    #[allow(dead_code)]
    pub theme_attrs: Option<Arc<[u32]>>,
}

#[derive(Clone, Debug)]
// Clip/Rotate variants retain their original pending owner fields. Their constructors are not
// admitted by the current preload candidates and are not fabricated by the live wrapper path.
#[allow(dead_code)]
pub(crate) enum WrapperKind {
    Inset(InsetState),
    Clip {
        gravity: i32,
        orientation: i32,
    },
    Scale(ScaleState),
    Rotate {
        from: f32,
        to: f32,
        pivot_x: f32,
        pivot_y: f32,
    },
    AnimatedRotate {
        pivot_x: f32,
        pivot_y: f32,
        frames: u32,
        duration: u32,
    },
}

/// One original DrawableWrapperState, shared by its factory and all unmutated instances.
#[derive(Clone, Debug)]
pub(crate) struct WrapperConstantState {
    pub kind: WrapperKind,
    pub child: Option<Arc<DrawableConstantState>>,
    pub base: WrapperState,
    pub changing_configurations: u32,
}

impl WrapperConstantState {
    /// DrawableWrapperState.setDensity and InsetState.onDensityChanged.
    pub(crate) fn set_density(&mut self, target: i32) {
        let source = self.base.density;
        if source == target { return; }
        self.base.density = target;
        if let WrapperKind::Inset(inset) = &self.kind {
            // Original order is left/top/right/bottom, including aliases of one
            // common InsetValue. Do not coalesce repeated references.
            for edge in &inset.edges {
                let scaled = edge.copy_for_density(source, target);
                edge.dimension.store(scaled.dimension.load(Ordering::Relaxed), Ordering::Relaxed);
            }
        }
    }
    pub(crate) fn copied(&self, target_density: i32) -> Self {
        let mut copy = self.clone();
        match &mut copy.kind {
            WrapperKind::Inset(inset) => {
                *inset = inset.copy_for_density(self.base.density, target_density)
            }
            WrapperKind::Scale(scale) => scale.theme_attrs = None,
            _ => {}
        }
        copy.base.density = target_density;
        copy
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ColorState {
    pub base_color: u32,
    pub use_color: u32,
    pub changing_configurations: u32,
    pub theme_attrs: Option<Arc<[u32]>>,
    pub tint: Option<ColorStateList>,
    pub blend_mode: Option<i32>,
}

impl ColorState {
    pub(crate) fn new(color: u32) -> Self {
        Self {
            base_color: color,
            use_color: color,
            changing_configurations: 0,
            theme_attrs: None,
            tint: None,
            blend_mode: Some(5),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) enum DrawableKind {
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    ScrollBar,
    // Drawable()'s own fields, with no Color/Bitmap/Resources superclass substituted.
    // The declaring-class facet lives on the instance, not in a fake ConstantState.
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    DeclaredBase,
    #[cfg(native_framework_libcore)]
    ActionBarBackground(std::sync::Weak<crate::native_toolbar::action_bar_container::ActionBarContainer>),
    // Public DrawableWrapper(Drawable): original mState is null, not an
    // invented WrapperConstantState. Its original mDrawable lives on the instance.
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    PlainWrapper,
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    LiveAdaptive(Arc<Mutex<adaptive::LayerState>>),
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    NativeImage(Arc<Mutex<decoded_image::State>>),
    NativeShape(Arc<Mutex<shape_drawable::State>>),
    ColorStateList(Arc<Mutex<color_state_list::State>>),
    NativeAnimatedVector(Arc<Mutex<Option<animated_vector::State>>>),
    NativeVector(Arc<Mutex<Option<vector::VectorTree>>>),
    LiveContainer(Arc<Mutex<container::ContainerOwnerState>>),
    Color(Arc<Mutex<ColorState>>),
    // Preserve excluded full-path snapshot rows; all live owner rows stay enabled.
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    Bitmap(ImageState),
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    NinePatch(ImageState),
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    AnimatedImage(ImageState),
    Gradient(Arc<Mutex<GradientState>>),
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    Vector(VectorState),
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    AnimatedVector {
        vector: Arc<DrawableConstantState>,
        animations: Vec<VectorAnimatorTrack>,
        total_duration: u32,
        infinite: bool,
    },
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    LevelList {
        items: Vec<ContainerItem>,
    },
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    AnimationList {
        frames: Vec<(Arc<DrawableConstantState>, u32)>,
        one_shot: bool,
    },
    #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
    Transition {
        layers: Vec<LayerItem>,
    },
    Layer(Arc<Mutex<layer::LayerState>>),
    Wrapper {
        state: Arc<Mutex<WrapperConstantState>>,
    },
    Ripple(Arc<Mutex<layer::LayerState>>),
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    AdaptiveIcon {
        background: Arc<DrawableConstantState>,
        foreground: Arc<DrawableConstantState>,
        monochrome: Option<Arc<DrawableConstantState>>,
    },
}

/// Factory state corresponding to API-34 `Drawable.ConstantState`.
/// Wrapper factories retain their original shared mutable state; mutation explicitly copies it.
#[derive(Clone, Debug)]
pub struct DrawableConstantState {
    pub(crate) kind: DrawableKind,
    pub(crate) intrinsic_width: i32,
    pub(crate) intrinsic_height: i32,
    pub(crate) changing_configurations: u32,
    pub(crate) density: u16,
    // Retain the common header's construction/layout and full-path rendering snapshots.
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    pub(crate) auto_mirrored: bool,
    pub(crate) initial_visible: bool,
    pub(crate) tint: Option<ColorStateList>,
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    pub(crate) tint_mode: i32,
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    pub(crate) base_alpha: f32,
}

impl DrawableConstantState {
    /// Queries theme dependencies through the original Color/Wrapper factory state.
    pub fn can_apply_theme(&self) -> Result<bool, DrawableError>
    where
        // Preloaded ConstantStates are shared process-wide, not per-thread factories.
        Self: Send + Sync,
    {
        match &self.kind {
            #[cfg(native_framework_libcore)]
            DrawableKind::ActionBarBackground(_) => Ok(false),
            #[cfg(any(feature = "owner_abi", native_framework_libcore))]
            DrawableKind::DeclaredBase|DrawableKind::PlainWrapper|DrawableKind::ScrollBar=>Ok(false),
            #[cfg(any(feature = "owner_abi", native_framework_libcore))]
            DrawableKind::LiveAdaptive(state)=>state.lock().unwrap().clone().can_apply_theme(),
            #[cfg(any(feature = "owner_abi", native_framework_libcore))]
            DrawableKind::NativeImage(state)=>Ok(state.lock().unwrap().can_apply_theme()),
            DrawableKind::ColorStateList(state) => Ok(state.lock().unwrap().can_apply_theme()),
            DrawableKind::NativeAnimatedVector(state) => {
                let state = state.lock().unwrap().as_ref().unwrap().clone();
                let child = state.vector.lock().unwrap().can_apply_theme()?;
                Ok(child || state.pending.is_some())
            }
            DrawableKind::NativeVector(state) => {
                Ok(state.lock().unwrap().as_ref().unwrap().can_apply_theme())
            }
            DrawableKind::LiveContainer(state) => {
                let state = state.lock().unwrap().clone();
                if state.has_theme_attrs() {
                    return Ok(true);
                }
                for child in state.base.children {
                    let applies = match child {
                        container::ContainerChild::Live(child) => {
                            child.lock().unwrap().can_apply_theme()?
                        }
                        container::ContainerChild::Future(state) => state.can_apply_theme()?,
                    };
                    if applies {
                        return Ok(true);
                    }
                }
                Ok(false)
            }
            DrawableKind::Layer(state) | DrawableKind::Ripple(state) => {
                let state = state.lock().unwrap().clone();
                state.can_apply_theme()
            }
            DrawableKind::Gradient(state) => {
                let state = state.lock().unwrap_or_else(|p| p.into_inner()).clone();
                Ok(state.can_apply_theme())
            }
            DrawableKind::Color(state) => {
                let state = state.lock().unwrap_or_else(|p| p.into_inner()).clone();
                Ok(state.theme_attrs.is_some()
                    || state
                        .tint
                        .as_ref()
                        .map_or(false, ColorStateList::can_apply_theme))
            }
            DrawableKind::Wrapper { state } => {
                let state = state.lock().unwrap_or_else(|p| p.into_inner()).clone();
                // InsetState/ScaleState inherit this query; their distinct subclass theme
                // rows are not part of DrawableWrapperState.canApplyTheme in API 34.
                if state.base.theme_attrs.is_some() {
                    return Ok(true);
                }
                state
                    .child
                    .as_ref()
                    .map_or(Ok(false), |child| child.can_apply_theme())
            }
            _ => Err(DrawableError::Invalid(
                "owner canApplyTheme is not attached".to_owned(),
            )),
        }
    }
    pub(crate) fn wrapper_snapshot(&self) -> Option<WrapperConstantState> {
        match &self.kind {
            DrawableKind::Wrapper { state } => {
                Some(state.lock().unwrap_or_else(|p| p.into_inner()).clone())
            }
            _ => None,
        }
    }

    /// Creates an independent instance sharing this immutable constant state.
    pub fn new_drawable(
        self: &Arc<Self>,
        authority: Arc<DrawableResourceAuthority>,
        uptime_millis: u64,
    ) -> Result<DrawableInstance, DrawableError> {
        DrawableInstance::from_constant_state(Arc::clone(self), authority, uptime_millis)
    }

    /// Configuration-change mask accumulated while resolving XML and referenced assets.
    pub fn changing_configurations(&self) -> u32 {
        #[cfg(any(feature = "owner_abi", native_framework_libcore))]
        if let DrawableKind::NativeImage(state)=&self.kind {
            return self.changing_configurations|state.lock().unwrap().changing_configurations();
        }
        if let DrawableKind::ColorStateList(state) = &self.kind {
            return state.lock().unwrap().configurations();
        }
        if let DrawableKind::NativeAnimatedVector(state) = &self.kind {
            return state
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .changing_configurations;
        }
        if let DrawableKind::NativeVector(state) = &self.kind {
            return state
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .changing_configurations();
        }
        if let DrawableKind::LiveContainer(state) = &self.kind {
            let state = state.lock().unwrap();
            return state.changing_configurations | state.children_configurations;
        }
        if let DrawableKind::Layer(state) | DrawableKind::Ripple(state) = &self.kind {
            let state = {
                let state = state.lock().unwrap();
                if state.transition {
                    // TransitionDrawable.TransitionState returns its own field.
                    return state.changing_configurations;
                }
                state.clone()
            };
            return state.changing_configurations
                | state.children_configurations
                | state
                    .ripple
                    .as_ref()
                    .map_or(0, |ripple| ripple.color.changing_configurations());
        }
        if let DrawableKind::Gradient(state) = &self.kind {
            let state = state.lock().unwrap_or_else(|p| p.into_inner()).clone();
            return self.changing_configurations | state.changing_configurations();
        }
        if let DrawableKind::Color(state) = &self.kind {
            let state = state.lock().unwrap_or_else(|p| p.into_inner()).clone();
            return state.changing_configurations
                | state
                    .tint
                    .as_ref()
                    .map_or(0, ColorStateList::changing_configurations);
        }
        // No state lock is held across a child owner call.
        self.wrapper_snapshot()
            .map_or(self.changing_configurations, |state| {
                state.changing_configurations
                    | state
                        .child
                        .as_ref()
                        .map_or(0, |child| child.changing_configurations())
            })
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct AnimationState {
    pub running: bool,
    #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
    pub reversed: bool,
    pub started_at: u64,
    pub frame: usize,
    pub elapsed_millis: u64,
    #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
    pub duration_millis: u32,
}

/// Constructs the same original Drawable Arc at its existing issuance point.
/// Only inward weak language backedges are bound; no callback, source query,
/// second allocation, registry, identity change or child traversal is added.
pub(crate) fn share_instance(value:DrawableInstance)->Arc<Mutex<DrawableInstance>>{
    let owner=Arc::new(Mutex::new(value));
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    {
        owner.lock().unwrap().bind_allocation(&owner);
    }
    owner
}

/// Read-only observable instance state for owner clients and conformance checks.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DrawableSnapshot {
    /// Current bounds.
    pub bounds: Rect,
    /// Current state attribute set, preserving a null original int[] distinctly.
    pub state: Option<Vec<u32>>,
    /// Current level.
    pub level: i32,
    /// Current visibility.
    pub visible: bool,
    /// Current alpha.
    pub alpha: u8,
    /// Whether an animation state machine is running.
    pub running: bool,
    /// Selected child/frame index for container drawables.
    pub selected_index: Option<usize>,
}

#[cfg(any(feature = "owner_abi", native_framework_libcore))]
pub(crate) struct GradientStroke {
    pub(crate) paint: crate::native_graphics_paint::Paint,
    pub(crate) width: f32,
    pub(crate) alpha: i32,
    pub(crate) previous_alpha: i32,
}

#[cfg(any(feature = "owner_abi", native_framework_libcore))]
pub(crate) struct GradientRecording {
    pub(crate) shape: ShapeType,
    pub(crate) corner_radii: Option<[f32; 8]>,
    pub(crate) bounds:[f32;4],pub(crate) paint:crate::native_graphics_paint::Paint,
    pub(crate) stroke:Option<GradientStroke>,pub(crate) alpha:i32,
    pub(crate) fill_alpha:i32,pub(crate) previous_fill_alpha:i32,
    pub(crate) layer:Option<crate::native_graphics_paint::Paint>,
    pub(crate) radius:f32,pub(crate) dither:bool,
    pub(crate) filter:Option<crate::native_graphics_color_filter::ColorFilter>,pub(crate) solid:bool,
}

/// One mutable Drawable instance created from shared constant state.
pub struct DrawableInstance {
    pub(crate) constant: Arc<DrawableConstantState>,
    // Resources inflation retains its actual loader lease. Original direct ColorDrawable
    // constructors/newDrawable() have no Resources and must not acquire a system authority.
    pub(crate) authority: Option<Arc<DrawableResourceAuthority>>,
    pub(crate) bounds: Rect,
    pub(crate) state: Option<crate::native_state_set::DrawableState>,
    pub(crate) level: i32,
    pub(crate) visible: bool,
    pub(crate) alpha: u8,
    pub(crate) tint: Option<ColorStateList>,
    pub(crate) explicit_color_filter: Option<u32>,
    // RippleDrawable's mPendingX/mPendingY; base Drawable has no hotspot state.
    pub(crate) hotspot: (f32, f32),
    pub(crate) has_pending_hotspot: bool,
    pub(crate) hotspot_bounds: Option<Rect>,
    pub(crate) layout_rtl: bool,
    pub(crate) selected: Option<usize>,
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) container_local: Option<Arc<Mutex<container::ContainerLocal>>>,
    pub(crate) animation: AnimationState,
    #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
    pub(crate) transition_cross_fade: bool,
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) transition: Option<Box<transition::Transition>>,
    pub(crate) source_density_override: i32,
    resource_configurations: u32,
    // ColorDrawable owns a distinct Paint for every instance, including factories.
    // Retaining only color metadata loses Paint's adjusted-locale construction.
    _paint: Option<crate::native_graphics_paint::Paint>,
    _path: Option<crate::native_graphics_path::Path>,
    _stroke_paint: Option<crate::native_graphics_paint::Paint>,
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    gradient_layer_paint: Option<crate::native_graphics_paint::Paint>,
    _gradient_padding: Option<Arc<Mutex<Insets>>>,
    _gradient_is_dirty: bool,
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    gradient_rect: [f32;4],
    _gradient_path_dirty: bool,
    _blend_filter: Option<crate::native_graphics_color_filter::BlendModeColorFilter>,
    layer_callback: Option<Arc<layer::LayerCallback>>,
    container_child_callbacks:
        Mutex<Vec<(Weak<DrawableCallbackReference>, Arc<dyn DrawableCallback>)>>,
    layer_local: Mutex<layer::LayerLocal>,
    vector_local: Mutex<vector::Local>,
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) image_local:Option<decoded_image::Local>,
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) adaptive_local:Option<Arc<adaptive::Local>>,
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) adaptive_callback:Option<Arc<adaptive::ChildCallback>>,
    pub(crate) animated_vector_animator: Option<animated_vector::AnimatorSet>,
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) animated_vector_xml_set: Option<crate::native_value_animator::animator_inflater::Animator>,
    pub(crate) animated_vector_resources: Option<native_framework_resources::ResourceAssets>,
    color_list_child: Option<Box<DrawableInstance>>,
    pub(crate) ripple_mask: Option<Arc<Mutex<DrawableInstance>>>,
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) ripple_local: ripple::RippleLocal,
    _ripple_density: i32,
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) scrollbar: Option<Box<scrollbar::State>>,
    pub(crate) wrapped: Option<Arc<Mutex<DrawableInstance>>>,
    callback: Arc<DrawableCallbackReference>,
    pub(crate) mutated: bool,
    // Drawable's two independent base-method recursion guards.
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(super) tint_mode_calls: u8,
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) application_class: Option<Arc<super::application_class::ApplicationClass>>,
}

#[cfg(any(feature = "owner_abi", native_framework_libcore))]
pub(crate) struct ColorRecording {
    pub(crate) paint: crate::native_graphics_paint::Paint,
    pub(crate) previous_filter: Option<crate::native_graphics_color_filter::ColorFilter>,
    pub(crate) bounds: Rect,
}

impl fmt::Debug for DrawableInstance {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DrawableInstance")
            .field("constant", &self.constant)
            .field("bounds", &self.bounds)
            .field("state", &self.state_values())
            .field("level", &self.level)
            .field("visible", &self.visible)
            .field("alpha", &self.alpha)
            .field("selected", &self.selected)
            .field("animation", &self.animation)
            .finish_non_exhaustive()
    }
}

impl DrawableInstance {
    #[cfg(native_framework_libcore)]
    pub(crate) fn new_action_bar_background(
        owner: std::sync::Weak<crate::native_toolbar::action_bar_container::ActionBarContainer>,
    ) -> Result<Self, DrawableError> {
        let state = super::inflate::simple_constant(DrawableKind::ActionBarBackground(owner), -1, -1);
        Self::construct_with_optional_authority(Arc::new(state), None, 0, None)
    }

    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn new_scrollbar()->Result<Self,DrawableError>{
        let constant=Arc::new(super::inflate::simple_constant(DrawableKind::ScrollBar,-1,-1));
        let mut instance=Self::construct_with_optional_authority(constant,None,0,None)?;
        instance.scrollbar=Some(Box::new(scrollbar::State::new()));
        Ok(instance)
    }
    fn is_declared_base(&self)->bool{
        #[cfg(native_framework_libcore)]
        if matches!(self.constant.kind, DrawableKind::ActionBarBackground(_)) { return true; }
        #[cfg(any(feature = "owner_abi", native_framework_libcore))]
        {matches!(self.constant.kind,DrawableKind::DeclaredBase|DrawableKind::PlainWrapper|DrawableKind::ScrollBar)}
        #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
        {false}
    }
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn new_declared_base(class:Arc<super::application_class::ApplicationClass>,
    )
        ->Result<Self,DrawableError>{
        let constant=Arc::new(super::inflate::simple_constant(DrawableKind::DeclaredBase,-1,-1,
        ));
        let mut instance=Self::construct_with_optional_authority(constant,None,0,None)?;
        instance.application_class=Some(class);
        Ok(instance)
    }
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn new_plain_wrapper(class:Option<Arc<super::application_class::ApplicationClass>>,
    )
        ->Result<Self,DrawableError>{
        let constant=Arc::new(super::inflate::simple_constant(DrawableKind::PlainWrapper,-1,-1,
        ));
        let mut instance=Self::construct_with_optional_authority(constant,None,0,None)?;
        instance.application_class=class;
        Ok(instance)
    }
    fn is_decoded_image(&self)->bool {
        #[cfg(any(feature = "owner_abi", native_framework_libcore))]
        {matches!(self.constant.kind,DrawableKind::NativeImage(_))}
        #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
        {false}
    }
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn begin_color_recording(&mut self,
    ) -> Result<Option<ColorRecording>, DrawableError> {
        let DrawableKind::Color(state) = &self.constant.kind else { unreachable!() };
        let paint = self._paint.as_mut().expect("original ColorDrawable owns its final Paint");
        let previous_filter = paint.color_filter();
        let color = state.lock().unwrap().use_color;
        if color >> 24 == 0 && previous_filter.is_none() && self._blend_filter.is_none() {
            return Ok(None);
        }
        if self.explicit_color_filter.is_some() {
            return Err(DrawableError::Invalid("legacy ARGB ColorFilter metadata is not a retained original ColorFilter".to_owned(),
            ));
        }
        if previous_filter.is_none() {
            paint.set_color_filter(
                self._blend_filter.clone().map(crate::native_graphics_color_filter::ColorFilter::Blend),
            );
        }
        paint.set_color(color);
        let bounds = self.bounds;
        // Original Canvas owns the SW Shader check and Paint.getNativeInstance
        // call after ColorDrawable's field/filter prefix. Do not eagerly refresh
        // under this Drawable field guard before the actual Canvas consumer.
        Ok(Some(ColorRecording { paint: paint.clone(), previous_filter, bounds,
        }))
    }

    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn gradient_outline(&mut self, outline: &crate::native_graphics_outline::Outline)
        -> Result<(), DrawableError> {
        let state = match &self.constant.kind {
            DrawableKind::Gradient(state) => state.lock().unwrap().clone(),
            _ => unreachable!(),
        };
        let fill_alpha = self._paint.as_ref().unwrap().alpha();
        let use_fill = state.opaque_over_shape && (state.stroke_width <= 0
            || self._stroke_paint.as_ref().map_or(true, |paint| paint.alpha() == fill_alpha));
        let scale = i32::from(self.alpha) + (i32::from(self.alpha) >> 7);
        outline.set_alpha(if use_fill { (fill_alpha.wrapping_mul(scale) >> 8) as f32 / 255.0 } else { 0.0 });
        let bounds = self.bounds;
        match state.shape {
            ShapeType::Rectangle => {
                if let Some(radii) = state.corner_radii {
                    if self._gradient_path_dirty {
                        self.ensure_gradient_rect(&state)?;
                    }
                    outline.set_path(self.gradient_corner_path(&radii))
                        .map_err(DrawableError::Invalid)?;
                } else {
                    let radius = if state.corner_radius > 0.0 {
                        gradient_min(state.corner_radius,
                            gradient_min(bounds.width() as f32, bounds.height() as f32) * 0.5)
                    } else { 0.0 };
                    outline.set_round_rect(bounds, radius);
                }
            }
            ShapeType::Oval => outline.set_oval(bounds).map_err(DrawableError::Invalid)?,
            ShapeType::Line => {
                let half_stroke = self._stroke_paint.as_mut().map_or(0.0001, |paint| unsafe {
                    crate::native_graphics_paint::stroke_width(paint.as_native_handle()) * 0.5
                });
                let center = (bounds.top.wrapping_add(bounds.bottom) >> 1) as f32;
                outline.set_rect(Rect { left: bounds.left, top: (center - half_stroke).floor() as i32,
                    right: bounds.right, bottom: (center + half_stroke).ceil() as i32 });
            }
            // Original ring/unknown shapes only write alpha, leaving geometry.
            ShapeType::Ring | ShapeType::Unknown(_) => {}
        }
        Ok(())
    }

    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn gradient_corner_path(&mut self, radii: &[f32; 8]) -> &mut crate::native_graphics_path::Path {
        let path = self._path.as_mut().expect("original GradientDrawable final mPath");
        if self._gradient_path_dirty {
            path.reset();
            path.add_round_rect_radii(self.gradient_rect, radii,
                crate::native_graphics_path::Direction::Clockwise);
            self._gradient_path_dirty = false;
        }
        path
    }

    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    fn ensure_gradient_rect(&mut self, state: &GradientState) -> Result<(), DrawableError> {
        if !self._gradient_is_dirty { return Ok(()); }
        // Original failure prefix: dirty is cleared and mRect is assigned
        // before colors or a Shader constructor can fail.
        self._gradient_is_dirty = false;
        let inset = self._stroke_paint.as_mut().map_or(0.0, |paint| unsafe {
            crate::native_graphics_paint::stroke_width(paint.as_native_handle()) * 0.5
        });
        let r = [self.bounds.left as f32 + inset, self.bounds.top as f32 + inset,
            self.bounds.right as f32 - inset, self.bounds.bottom as f32 - inset];
        self.gradient_rect = r;
        let Some(source) = &state.gradient_colors else { return Ok(()); };
        let mut colors = Vec::new();
        colors.try_reserve_exact(source.len()).map_err(|_| DrawableError::Original(
            native_throwable_sdk::out_of_memory_failure()))?;
        colors.extend(source.iter().map(ColorStateList::default_color));
        let level = if state.use_level { self.level as f32 / 10000.0 } else { 1.0 };
        let shader = match state.gradient_type {
            GradientType::Linear => {
                let points = match state.orientation_angle {
                    270 => [r[0], r[1], r[0], level * r[3]],
                    225 => [r[2], r[1], level * r[0], level * r[3]],
                    180 => [r[2], r[1], level * r[0], r[1]],
                    135 => [r[2], r[3], level * r[0], level * r[1]],
                    90 => [r[0], r[3], r[0], level * r[1]],
                    45 => [r[0], r[3], level * r[2], level * r[1]],
                    0 => [r[0], r[1], level * r[2], r[1]],
                    _ => [r[0], r[1], level * r[2], level * r[3]],
                };
                Some(crate::native_graphics_shader::Shader::linear_colors(points, Some(&colors),
                    state.positions.as_deref(), Some(0)).map_err(DrawableError::Original)?)
            }
            GradientType::Radial | GradientType::Sweep => {
                let center = [r[0] + (r[2] - r[0]) * state.center_x,
                    r[1] + (r[3] - r[1]) * state.center_y];
                let mut positions = None;
                let geometry = if state.gradient_type == GradientType::Radial {
                    let mut radius = state.radius;
                    if state.radius_type == 1 {
                        radius *= gradient_min(if state.width >= 0 { state.width as f32 } else { r[2] - r[0] },
                            if state.height >= 0 { state.height as f32 } else { r[3] - r[1] });
                    } else if state.radius_type == 2 {
                        radius *= gradient_min(r[2] - r[0], r[3] - r[1]);
                    }
                    if state.use_level { radius *= level; }
                    if radius <= 0.0 { radius = 0.001; }
                    crate::native_graphics_shader::GradientGeometry::Radial([
                        center[0], center[1], 0.0, center[0], center[1], radius])
                } else {
                    if state.use_level {
                        let length = colors.len();
                        colors.try_reserve_exact(1).map_err(|_| DrawableError::Original(
                            native_throwable_sdk::out_of_memory_failure()))?;
                        let last = colors.last().copied().ok_or_else(|| DrawableError::Original(
                            native_throwable_sdk::array_index_out_of_bounds_message(None)))?;
                        colors.push(last);
                        let mut stops = Vec::new();
                        stops.try_reserve_exact(colors.len()).map_err(|_| DrawableError::Original(
                            native_throwable_sdk::out_of_memory_failure()))?;
                        let fraction = 1.0 / (length as i32).wrapping_sub(1) as f32;
                        stops.extend((0..length).map(|index| index as f32 * fraction * level));
                        stops.push(1.0);
                        positions = Some(stops);
                    }
                    crate::native_graphics_shader::GradientGeometry::Sweep(center)
                };
                // Original int[] Shader overload converts to packed sRGB first.
                if colors.len() < 2 {
                    return Err(DrawableError::Original(native_throwable_sdk::illegal_argument_message(
                        Some(&"needs >= 2 number of colors".to_utf16_vec()))));
                }
                let mut packed = Vec::new();
                packed.try_reserve_exact(colors.len()).map_err(|_| DrawableError::Original(
                    native_throwable_sdk::out_of_memory_failure()))?;
                packed.extend(colors.iter().map(|&color| u64::from(color) << 32));
                Some(crate::native_graphics_shader::Shader::gradient(geometry, Some(&packed),
                    positions.as_deref(), Some(0)).map_err(DrawableError::Original)?)
            }
            GradientType::Unknown(_) => None,
        };
        if let Some(shader) = shader {
            unsafe { crate::native_graphics_paint::set_shader(self._paint.as_mut().unwrap().as_native_handle(), Some(shader)); }
        }
        if state.solid.is_none() { self._paint.as_mut().unwrap().set_color(0xff00_0000); }
        Ok(())
    }

    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn gradient_recording(&mut self)->Result<Option<GradientRecording>,DrawableError>{
        let DrawableKind::Gradient(shared)=&self.constant.kind else{unreachable!()};
        // Retain the same Paint objects through recording and normal-only restoration.
        let state=shared.lock().unwrap().clone();
        self.ensure_gradient_rect(&state)?;
        let bounds = self.gradient_rect;
        if bounds[0] >= bounds[2] || bounds[1] >= bounds[3] { return Ok(None); }
        if state.gradient_colors.is_some(){return Err(DrawableError::Invalid(
            "GradientDrawable shader construction for recording is not paired".to_owned()));}
        if self.explicit_color_filter.is_some(){return Err(DrawableError::Invalid(
            "legacy ARGB ColorFilter metadata is not a retained original ColorFilter".to_owned()));}
        if matches!(state.shape, ShapeType::Ring) {
            return Err(DrawableError::Invalid(
                "GradientDrawable ring recording owner is not paired".to_owned()));
        }
        let alpha = i32::from(self.alpha);
        let factor = alpha + (alpha >> 7);
        let fill = self._paint.as_mut().expect("original final mFillPaint");
        let previous_fill_alpha = fill.alpha();
        let fill_alpha = (previous_fill_alpha * factor) >> 8;
        let stroke = self._stroke_paint.as_mut().and_then(|paint| {
            let previous_alpha = paint.alpha();
            let alpha = (previous_alpha * factor) >> 8;
            if alpha == 0 { return None; }
            let width = unsafe { crate::native_graphics_paint::stroke_width(paint.as_borrowed_native_handle()) };
            (width > 0.0).then(|| GradientStroke { paint: paint.clone(), width, alpha, previous_alpha })
        });
        let use_layer = !matches!(state.shape, ShapeType::Line) && fill_alpha > 0
            && stroke.as_ref().is_some_and(|stroke| stroke.alpha < 255)
            && (alpha < 255 || self._blend_filter.is_some());
        let layer = if use_layer {
            if self.gradient_layer_paint.is_none() {
                self.gradient_layer_paint = Some(crate::native_graphics_paint::Paint::new(0)
                    .map_err(DrawableError::Original)?);
            }
            self.gradient_layer_paint.clone()
        } else { None };
        let corner_radii = if matches!(state.shape, ShapeType::Rectangle) { state.corner_radii } else { None };
        Ok(Some(GradientRecording{shape: state.shape, corner_radii, bounds,paint:fill.clone(),stroke,alpha,
            layer,previous_fill_alpha,fill_alpha,
            radius:state.corner_radius,dither:state.dither,
            filter:self._blend_filter.clone().map(crate::native_graphics_color_filter::ColorFilter::Blend),
            solid:state.solid.is_some()}))
    }

    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn vector_recording_filter(&self,
    )
        -> Result<Option<crate::native_graphics_color_filter::BlendModeColorFilter>, DrawableError> {
        if self.explicit_color_filter.is_some() {
            return Err(DrawableError::Invalid("legacy ARGB ColorFilter metadata is not a retained original ColorFilter".to_owned(),
            ));
        }
        Ok(self.vector_local.lock().unwrap().recording_filter())
    }

    // Transient read of the actual mutable int[]; no snapshot is stored as another state owner.
    pub(crate) fn state_values(&self) -> Option<Vec<u32>> {
        self.state.as_ref().map(|state| state.lock().unwrap_or_else(|p| p.into_inner()).to_vec())
    }
    pub(crate) fn has_state(&self, state: Option<&crate::native_state_set::DrawableState>) -> bool {
        match (self.state.as_ref(), state) {
            (None, None) => true,
            (Some(left), Some(right)) if Arc::ptr_eq(left, right) => true,
            (Some(left), Some(right)) => {
                *left.lock().unwrap_or_else(|p| p.into_inner())
                == *right.lock().unwrap_or_else(|p| p.into_inner())
            }
            _ => false,
        }
    }
    pub(crate) fn resource_authority(&self,
    ) -> Result<&Arc<DrawableResourceAuthority>, DrawableError> {
        self.authority.as_ref().ok_or_else(|| {
            DrawableError::Invalid(
            "Drawable resource-consuming subclass has no retained Resources owner".to_owned(),
            )
        })
    }

    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn new_declared_color(class:Arc<super::application_class::ApplicationClass>,
    )
        ->Result<Self,DrawableError>{
        // ColorDrawable() initializes the final Paint and ColorState, without
        // going through the distinct ColorDrawable(int) setColor call.
        let constant=Arc::new(super::inflate::simple_constant(
            DrawableKind::Color(Arc::new(Mutex::new(ColorState::new(0)))),-1,-1,
        ));
        let mut instance=Self::construct_with_optional_authority(constant,None,0,None)?;
        instance.application_class=Some(class);
        Ok(instance)
    }
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn new_color_without_resources(color: u32) -> Result<Self, DrawableError> {
        let constant = Arc::new(super::inflate::simple_constant(
            DrawableKind::Color(Arc::new(Mutex::new(ColorState::new(0)))), -1, -1,
        ));
        let mut instance = Self::construct_with_optional_authority(constant, None, 0, None)?;
        instance.set_color(color)?;
        Ok(instance)
    }

    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn new_inset_without_resources(edges: [i32; 4]) -> Result<Self, DrawableError> {
        let inset = InsetState {
            edges: edges.map(|edge| Arc::new(InsetValue::new(0.0, edge))),
            theme_attrs: None,
        };
        let state = WrapperConstantState {
            kind: WrapperKind::Inset(inset),
            child: None,
            base: WrapperState { theme_attrs: None, density: 160, source_density_override: 0 },
            changing_configurations: 0,
        };
        let constant = Arc::new(super::inflate::simple_constant(DrawableKind::Wrapper {
            state: Arc::new(Mutex::new(state)),
        }, -1, -1));
        Self::construct_with_optional_authority(constant, None, 0, None)
    }

    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn color_copy_without_resources(constant: Arc<DrawableConstantState>,
    )
        -> Result<Self, DrawableError> {
        Self::construct_with_optional_authority(constant, None, 0, None)
    }

    /// VectorDrawable's original cache policy, required by AnimatedVectorDrawable.
    pub fn set_vector_allow_caching(&self, allow: bool) -> Result<(), DrawableError> {
        let DrawableKind::NativeVector(state) = &self.constant.kind else {
            return Err(DrawableError::Invalid("VectorDrawable required".to_owned()));
        };
        state
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .set_allow_caching(allow)
    }
    /// Original viewport-to-base-pixel scale, independent of the instance target density.
    pub fn vector_pixel_size(&self) -> Result<f32, DrawableError> {
        let DrawableKind::NativeVector(state) = &self.constant.kind else {
            return Err(DrawableError::Invalid("VectorDrawable required".to_owned()));
        };
        Ok(state.lock().unwrap().as_ref().unwrap().pixel_size())
    }
    /// Original VectorDrawable's density-adjusted optical insets.
    pub fn vector_optical_insets(&self) -> Result<Insets, DrawableError> {
        let DrawableKind::NativeVector(state) = &self.constant.kind else {
            return Err(DrawableError::Invalid("VectorDrawable required".to_owned()));
        };
        let properties = state.lock().unwrap().as_ref().unwrap().properties.clone();
        Ok(self
            .vector_local
            .lock()
            .unwrap()
            .optical_insets(&properties))
    }
    pub(crate) fn vector_update_local(&mut self, density: Option<i32>, inflated: bool,
    )
        -> Result<(), DrawableError> {
        let DrawableKind::NativeVector(state) = &self.constant.kind else { return Ok(()); };
        let properties = state.lock().unwrap().as_ref().unwrap().properties.clone();
        let state_set = self.state_values();
        self.vector_local
            .get_mut()
            .unwrap()
            .update(&properties, density, state_set.as_deref(), inflated,
        )
    }
    fn update_gradient_blend_filter(&mut self, state: &GradientState) -> Result<(), DrawableError> {
        let (Some(tint), Some(mode)) = (&state.tint, state.blend_mode) else {
            self._blend_filter = None; return Ok(());
        };
        let color = tint.get_color_for_state(self.state_values().as_deref(), 0)?;
        if self._blend_filter.as_ref().map_or(true, |filter| {
            filter.color() != color || filter.mode() != mode
        }) {
            self._blend_filter = Some(crate::native_graphics_color_filter::BlendModeColorFilter::new(
                color,
                mode,
            ));
        }
        Ok(())
    }

    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn bind_allocation(&self,owner:&Arc<Mutex<Self>>){
        *self.callback.1.lock().unwrap()=Arc::downgrade(owner);
        if let Some(local)=&self.container_local{
            local.lock().unwrap().owner=Arc::downgrade(owner);
            let task=local.lock().unwrap().runnable.clone();if let Some(task)=task{task.bind(owner);}
        }
    }

    // The selected View background paths end their data mutation at the exact original
    // invalidateSelf point. The opaque instance owner releases its field guard there before
    // invoking View, whose invalidateDrawable re-enters the same Drawable.getDirtyBounds.
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn background_callback(&self) -> Option<RetainedCallback> {
        self.callback.retained()
    }

    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn set_background_callback(&self, callback: Option<&Arc<dyn BackgroundDrawableCallback>>,
    ) {
        self.callback.set_background(callback);
    }

    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn set_parent_callback(&self, parent: &Arc<Mutex<DrawableInstance>>) {
        self.callback.set_parent(parent);
    }
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn clear_parent_callback(&self){self.callback.set(None);}

    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn color_paint(&self)->Option<crate::native_graphics_paint::Paint>{
        if !matches!(self.constant.kind,DrawableKind::Color(_)){return None;}
        self._paint.clone()
    }

    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn platform_children(&self) -> Vec<Arc<Mutex<DrawableInstance>>> {
        match &self.constant.kind {
            DrawableKind::Layer(state) => state.lock().unwrap().children.iter()
                .filter_map(|child| child.drawable.clone()).collect(),
            DrawableKind::Wrapper { .. } => self.wrapped.iter().cloned().collect(),
            #[cfg(any(feature = "owner_abi", native_framework_libcore))]
            DrawableKind::PlainWrapper=>self.wrapped.iter().cloned().collect(),
            DrawableKind::ScrollBar=>self.scrollbar.as_ref().unwrap().children.iter().flatten().cloned().collect(),
            #[cfg(any(feature = "owner_abi", native_framework_libcore))]
            DrawableKind::LiveAdaptive(state)=>state.lock().unwrap().children.iter()
                .filter_map(|child|child.drawable.clone()).collect(),
            DrawableKind::NativeAnimatedVector(_) => {
                self.animated_vector_child().into_iter().collect()
            }
            // Futures acquire their original weak parent in the actual getChild writer.
            DrawableKind::LiveContainer(state) => state.lock().unwrap().children.iter()
                .filter_map(|child| match child {
                    container::ContainerChild::Live(child) => Some(child.clone()),
                    container::ContainerChild::Future(_) => None,
                }).collect(),
            _ => Vec::new(),
        }
    }

    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn platform_gradient_bounds_changed(&mut self) {
        // onBoundsChange clears mRingPath, not the distinct final mPath used
        // by per-corner outlines. Retain that original allocation for rebuilding.
        self._gradient_path_dirty = true;
        self._gradient_is_dirty = true;
    }

    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn platform_is_animatable(&self) -> bool {
        matches!(self.constant.kind, DrawableKind::NativeAnimatedVector(_)
            | DrawableKind::AnimatedImage(_) | DrawableKind::AnimationList { .. })
            || self.constant.wrapper_snapshot().map_or(false, |state| {
            matches!(state.kind, WrapperKind::AnimatedRotate { .. })
        })
    }

    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn platform_vector_set_tint(&mut self, tint: Option<ColorStateList>,
    )
        -> Result<bool, DrawableError> {
        let DrawableKind::NativeVector(shared) = &self.constant.kind else { unreachable!() };
        let properties = {
            let mut shared = shared.lock().unwrap();
            let tree = shared.as_mut().unwrap();
            let equal = match (&tree.properties.tint, &tint) {
                (None, None) => true,
                (Some(old), Some(new)) => unsafe {
                    // Both SDK leases belong to the original resident color owner. Reference
                    // equality is read there, never by casting another crate's Rust layout.
                    crate::native_color_state_list::same_instance_borrowed(
                        old.as_native_handle(), new.as_native_handle(),
                    )
                },
                _ => false,
            };
            if equal { return Ok(false); }
            tree.properties.tint = tint;
            tree.properties.clone()
        };
        let state = self.state_values();
        self.vector_local.get_mut().unwrap().update_filters(&properties, state.as_deref())?;
        Ok(true)
    }

    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn platform_vector_set_tint_mode(&mut self, mode: Option<i32>,
    ) -> Result<bool, DrawableError> {
        let DrawableKind::NativeVector(shared) = &self.constant.kind else { unreachable!() };
        let properties = {
            let mut shared = shared.lock().unwrap();
            let tree = shared.as_mut().unwrap();
            if tree.properties.blend_mode == mode { return Ok(false); }
            tree.properties.blend_mode = mode;
            tree.properties.clone()
        };
        let state = self.state_values();
        self.vector_local.get_mut().unwrap().update_filters(&properties, state.as_deref())?;
        Ok(true)
    }

    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn platform_animated_vector_visibility(&self,
    )
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.animated_vector_animator.as_ref().expect("AVD original RT animator constructor")
            .visibility_changed();
        Ok(())
    }

    pub(crate) fn background_set_state(&mut self, state_set: Option<crate::native_state_set::DrawableState>,
    )
        -> Result<(bool, bool), DrawableError> {
        #[cfg(native_framework_libcore)]
        if matches!(self.constant.kind, DrawableKind::ActionBarBackground(_)) {
            if !self.has_state(state_set.as_ref()) { self.state = state_set; }
            return Ok((false, false));
        }
        if let DrawableKind::NativeShape(shared) = &self.constant.kind {
            if self.has_state(state_set.as_ref()) {
                return Ok((false, false));
            }
            let (tint, mode) = {
                let state = shared.lock().unwrap();
                (state.tint.clone(), state.blend_mode)
            };
            self.state = state_set;
            if tint.is_some() && mode.is_some() {
                self.background_update_filter(tint.as_ref(), mode)?;
                return Ok((true, false));
            }
            return Ok((false, false));
        }
        #[cfg(any(feature = "owner_abi", native_framework_libcore))]
        if let DrawableKind::NativeImage(shared)=&self.constant.kind {
            if self.has_state(state_set.as_ref()){return Ok((false,false));}
            let state=shared.lock().unwrap().clone();
            self.state=state_set;
            if state.tint.is_some()&&state.blend_mode.is_some(){
                let values=self.state_values();
                self.image_local.as_mut().unwrap().update_filter(&state,values.as_deref())?;
                return Ok((true,false));
            }
            return Ok((false,false));
        }
        if !matches!(self.constant.kind, DrawableKind::Color(_) | DrawableKind::Gradient(_)
            | DrawableKind::NativeVector(_)) {
            return Err(DrawableError::Invalid(
                "this background subclass state callback path is not migrated".to_owned(),
            ));
        }
        if self.has_state(state_set.as_ref()) { return Ok((false, false)); }
        if matches!(self.constant.kind, DrawableKind::NativeVector(_)) {
            // The original Vector onStateChange has no invalidateSelf callback.
            return self.set_state_reference(state_set).map(|changed| (changed, false));
        }
        self.state = state_set;
        if let DrawableKind::Color(shared) = &self.constant.kind {
            let (tint, mode) = {
                let state = shared.lock().unwrap_or_else(|p| p.into_inner());
                (state.tint.clone(), state.blend_mode)
            };
            if tint.is_some() && mode.is_some() {
                self.background_update_filter(tint.as_ref(), mode)?;
                return Ok((true, false));
            }
            return Ok((false, false));
        }
        let DrawableKind::Gradient(shared) = &self.constant.kind else { unreachable!() };
        let state = shared.lock().unwrap_or_else(|p| p.into_inner()).clone();
        let state_set = self.state_values();
        let mut changed = false;
        if let Some(colors) = &state.solid {
            let paint = self._paint.as_mut().ok_or_else(|| {
                DrawableError::Invalid("GradientDrawable fill Paint is absent".to_owned())
            })?;
            let color = colors.get_color_for_state(state_set.as_deref(), 0)?;
            if paint.color() != color { paint.set_color(color); changed = true; }
        }
        if let (Some(paint), Some(colors)) = (&mut self._stroke_paint, &state.stroke_color) {
            let color = colors.get_color_for_state(state_set.as_deref(), 0)?;
            if paint.color() != color { paint.set_color(color); changed = true; }
        }
        if state.tint.is_some() && state.blend_mode.is_some() {
            self.update_gradient_blend_filter(&state)?;
            changed = true;
        }
        Ok((changed, changed))
    }

    fn background_update_filter(&mut self, tint: Option<&ColorStateList>, mode: Option<i32>,
    )
        -> Result<(), DrawableError> {
        let (Some(tint), Some(mode)) = (tint, mode) else { self._blend_filter = None; return Ok(()); };
        let color = tint.get_color_for_state(self.state_values().as_deref(), 0)?;
        if self._blend_filter.as_ref().map_or(true, |filter| {
            filter.color() != color || filter.mode() != mode
        }) {
            self._blend_filter = Some(crate::native_graphics_color_filter::BlendModeColorFilter::new(color, mode,
            ));
        }
        Ok(())
    }

    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn background_set_tint(&mut self, tint: Option<ColorStateList>,
    )
        -> Result<(), DrawableError> {
        #[cfg(native_framework_libcore)]
        if matches!(self.constant.kind, DrawableKind::ActionBarBackground(_)) { return Ok(()); }
        if let DrawableKind::NativeImage(shared)=&self.constant.kind {
            let state={let mut state=shared.lock().unwrap();state.tint=tint;state.clone()};
            let values=self.state_values();
            self.image_local.as_mut().unwrap().update_filter(&state,values.as_deref())?;
            return Ok(());
        }
        let mode = match &self.constant.kind {
            DrawableKind::NativeShape(shared) => {
                let mut state = shared.lock().unwrap();
                state.tint = tint.clone();
                state.blend_mode
            }
            DrawableKind::Color(shared) => {
                let mut state = shared.lock().unwrap_or_else(|p| p.into_inner());
                state.tint = tint.clone(); state.blend_mode
            }
            DrawableKind::Gradient(shared) => {
                let mut state = shared.lock().unwrap_or_else(|p| p.into_inner());
                state.tint = tint.clone(); state.blend_mode
            }
            _ => {
                return Err(DrawableError::Invalid(
                "this background subclass tint callback path is not migrated".to_owned(),
                ))
            }
        };
        self.tint = tint.clone();
        self.background_update_filter(tint.as_ref(), mode)?;
        Ok(())
    }

    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn background_set_tint_mode(&mut self, mode: Option<i32>,
    ) -> Result<(), DrawableError> {
        #[cfg(native_framework_libcore)]
        if matches!(self.constant.kind, DrawableKind::ActionBarBackground(_)) { return Ok(()); }
        if let DrawableKind::NativeImage(shared)=&self.constant.kind {
            let state={let mut state=shared.lock().unwrap();state.blend_mode=mode;state.clone()};
            let values=self.state_values();
            self.image_local.as_mut().unwrap().update_filter(&state,values.as_deref())?;
            return Ok(());
        }
        let tint = match &self.constant.kind {
            DrawableKind::NativeShape(shared) => {
                let mut state = shared.lock().unwrap();
                state.blend_mode = mode;
                state.tint.clone()
            }
            DrawableKind::Color(shared) => {
                let mut state = shared.lock().unwrap_or_else(|p| p.into_inner());
                state.blend_mode = mode; state.tint.clone()
            }
            DrawableKind::Gradient(shared) => {
                let mut state = shared.lock().unwrap_or_else(|p| p.into_inner());
                state.blend_mode = mode; state.tint.clone()
            }
            _ => {
                return Err(DrawableError::Invalid(
                "this background subclass tint mode callback path is not migrated".to_owned(),
                ))
            }
        };
        self.background_update_filter(tint.as_ref(), mode)?;
        Ok(())
    }

    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn background_set_visible(&mut self, visible: bool) -> Result<bool, DrawableError> {
        if !self.is_declared_base()&&!matches!(self.constant.kind, DrawableKind::NativeShape(_)
                    | DrawableKind::NativeImage(_) | DrawableKind::Color(_) | DrawableKind::Gradient(_)
            | DrawableKind::NativeVector(_)) {
            return Err(DrawableError::Invalid(
                "this background subclass visibility callback path is not migrated".to_owned(),
            ));
        }
        let changed = self.visible != visible;
        self.visible = visible;
        Ok(changed)
    }

    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn background_set_layout_rtl(&mut self, rtl: bool) -> Result<bool, DrawableError> {
        if self.layout_rtl == rtl { return Ok(false); }
        if !self.is_declared_base()&&!matches!(self.constant.kind, DrawableKind::NativeShape(_)
                    | DrawableKind::NativeImage(_) | DrawableKind::Color(_) | DrawableKind::Gradient(_)
            | DrawableKind::ColorStateList(_) | DrawableKind::NativeVector(_)) {
            return Err(DrawableError::Invalid(
                "this background subclass layout direction path is not migrated".to_owned(),
            ));
        }
        // These original classes inherit Drawable.onLayoutDirectionChanged=false.
        self.layout_rtl = rtl;
        Ok(false)
    }

    pub(crate) fn gradient_update(&mut self, operation: &str) -> Result<(), DrawableError> {
        let invalidate = self.gradient_update_fields(operation)?;
        self.invalidate_if(invalidate);
        Ok(())
    }

    // The same original setter body, split only at invalidateSelf. The platform caller may
    // promote the actual callback and invoke it after ending its additional Rust field guard.
    pub(crate) fn gradient_update_fields(&mut self, operation: &str,
    ) -> Result<bool, DrawableError> {
        let DrawableKind::Gradient(shared) = &self.constant.kind else {
            return Err(DrawableError::Invalid("GradientDrawable state required".to_owned()));
        };
        let state = shared.lock().unwrap_or_else(|p| p.into_inner()).clone();
        let state_set = self.state_values();
        let mut invalidate = false;
        match operation {
            "finish" => {
                self._gradient_padding = state.padding.clone();
                state.update_paints(
                    self._paint.as_mut().unwrap(),
                    &mut self._stroke_paint,
                    state_set.as_deref(),
                )?;
                self._gradient_is_dirty = true;
                self.update_gradient_blend_filter(&state)?;
                if let DrawableKind::Gradient(shared) = &self.constant.kind {
                    shared
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .compute_opacity();
                }
            }
            "stroke" => {
                if self._stroke_paint.is_none() {
                    let mut paint = crate::native_graphics_paint::Paint::new(1)
                        .map_err(DrawableError::Original)?;
                    paint.set_stroke_style();
                    self._stroke_paint = Some(paint);
                }
                let paint = self._stroke_paint.as_mut().unwrap();
                paint.set_stroke_width(state.stroke_width as f32);
                paint.set_color(
                    state
                        .stroke_color
                        .as_ref()
                        .map_or(Ok(0), |colors| {
                    colors.get_color_for_state(state_set.as_deref(), 0)
                })?);
                let effect = if state.dash_width > 0.0 {
                    Some(
                        crate::native_graphics_path_effect::PathEffect::dash(
                            &[state.dash_width, state.dash_gap],
                            0.0,
                        )
                        .map_err(DrawableError::Invalid)?,
                    )
                } else {
                    None
                };
                paint.set_path_effect(effect.as_ref());
                self._gradient_is_dirty = true;
                invalidate = true;
            }
            "solid" => {
                if let Some(colors) = &state.solid {
                    self._paint
                        .as_mut()
                        .unwrap()
                        .set_color(colors.get_color_for_state(state_set.as_deref(), 0)?);
                    invalidate = true;
                }
            }
            "size" | "corners" => {
                self._gradient_path_dirty = true;
                invalidate = true;
            }
            "padding" => self._gradient_padding = state.padding.clone(),
            _ => {}
        }
        Ok(invalidate)
    }
    /// Queries the original Color/Wrapper factory's retained theme dependencies.
    /// Other owners remain explicit until their own theme-state migration.
    pub fn can_apply_theme(&self) -> Result<bool, DrawableError> {
        if matches!(self.constant.kind, DrawableKind::LiveContainer(_)) {
            return self.selector_can_apply_theme();
        }
        self.constant.can_apply_theme()
    }

    /// Applies the same borrowed Resources.Theme to this original Vector/ColorStateList object.
    /// Other subclasses retain their explicit, unimplemented theme-state boundary.
    pub(crate) fn apply_theme(&mut self, theme: super::DrawableThemeRef<'_>) -> Result<(), DrawableError> {
        if let DrawableKind::NativeVector(state) = &self.constant.kind {
            let state_set = self.state_values();
            let state = state.clone();
            let mut state = state.lock().unwrap();
            if let Some(tree) = state.as_mut() {
                super::inflate::vector::apply_theme(tree, self.vector_local.get_mut().unwrap(),
                    state_set.as_deref(), theme,
                )?;
            }
            return Ok(());
        }
        if matches!(self.constant.kind, DrawableKind::ColorStateList(_)) {
            return self.color_list_apply_theme(theme);
        }
        if self.can_apply_theme()? {
            let receiver = match &self.constant.kind {
                #[cfg(native_framework_libcore)]
                DrawableKind::ActionBarBackground(_) => "ActionBarBackgroundDrawable",
                #[cfg(any(feature = "owner_abi", native_framework_libcore))]
                DrawableKind::DeclaredBase => "DeclaredBase",
                #[cfg(any(feature = "owner_abi", native_framework_libcore))]
                DrawableKind::ScrollBar => "ScrollBar",
                #[cfg(any(feature = "owner_abi", native_framework_libcore))]
                DrawableKind::PlainWrapper => "PlainWrapper",
                #[cfg(any(feature = "owner_abi", native_framework_libcore))]
                DrawableKind::LiveAdaptive(_) => "LiveAdaptive",
                #[cfg(any(feature = "owner_abi", native_framework_libcore))]
                DrawableKind::NativeImage(_) => "NativeImage",
                DrawableKind::NativeShape(_) => "NativeShape",
                DrawableKind::ColorStateList(_) => "ColorStateList",
                DrawableKind::NativeAnimatedVector(_) => "NativeAnimatedVector",
                DrawableKind::NativeVector(_) => "NativeVector",
                DrawableKind::LiveContainer(_) => "LiveContainer",
                DrawableKind::Color(_) => "Color",
                DrawableKind::Bitmap(_) => "Bitmap",
                DrawableKind::NinePatch(_) => "NinePatch",
                DrawableKind::AnimatedImage(_) => "AnimatedImage",
                DrawableKind::Gradient(_) => "Gradient",
                DrawableKind::Vector(_) => "Vector",
                DrawableKind::AnimatedVector { .. } => "AnimatedVector",
                DrawableKind::LevelList { .. } => "LevelList",
                DrawableKind::AnimationList { .. } => "AnimationList",
                #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
                DrawableKind::Transition { .. } => "Transition",
                DrawableKind::Layer(_) => "Layer",
                DrawableKind::Wrapper { .. } => "Wrapper",
                DrawableKind::Ripple(_) => "Ripple",
                DrawableKind::AdaptiveIcon { .. } => "AdaptiveIcon",
            };
            return Err(DrawableError::Invalid(format!(
                "Drawable subclass applyTheme receiver is not attached; native_kind={receiver}",
            )));
        }
        Ok(())
    }

    /// Original DrawableContainer membership, excluding LayerDrawable and wrapper owners.
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn is_drawable_container(&self) -> bool {
        matches!(self.constant.kind, DrawableKind::LiveContainer(_))
    }

    /// Changes ColorDrawable's base and effective colors, clobbering prior alpha modulation.
    pub fn set_color(&mut self, color: u32) -> Result<bool, DrawableError> {
        let changed = match &self.constant.kind {
            DrawableKind::Color(state) => {
                let mut state = state.lock().unwrap_or_else(|p| p.into_inner());
                let changed = state.base_color != color || state.use_color != color;
                state.base_color = color;
                state.use_color = color;
                changed
            }
            _ => {
                return Err(DrawableError::Invalid(
                    "setColor requires ColorDrawable".to_owned(),
                ))
            }
        };
        self.invalidate_if(changed);
        Ok(changed)
    }
    pub(crate) fn from_constant_state(
        constant: Arc<DrawableConstantState>,
        authority: Arc<DrawableResourceAuthority>,
        uptime_millis: u64,
    ) -> Result<Self, DrawableError> {
        let density = authority.resources.density_dpi();
        Self::construct(constant, authority, uptime_millis, Some(density))
    }

    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn from_constant_state_without_resources(constant:Arc<DrawableConstantState>,
    )
        ->Result<Self,DrawableError>{
        // Original ConstantState.newDrawable() passes null Resources, not
        // Resources.getSystem and not the Resources that populated PM's cache.
        Self::from_constant_state_with_target_density(constant, None)
    }

    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn from_constant_state_with_target_density(constant:Arc<DrawableConstantState>,density:Option<i32>)
        ->Result<Self,DrawableError>{
        Self::construct_with_optional_authority(constant,None,0,density)
    }

    /// Original no-arg constructors pass null Resources even though inflation will
    /// subsequently receive a real Resources owner. It must not density-copy its fresh state.
    pub(crate) fn uninflated_wrapper(
        constant: Arc<DrawableConstantState>,
        authority: Arc<DrawableResourceAuthority>,
        uptime_millis: u64,
    ) -> Result<Self, DrawableError> {
        Self::construct(constant, authority, uptime_millis, None)
    }

    fn construct(
        constant: Arc<DrawableConstantState>,
        authority: Arc<DrawableResourceAuthority>,
        uptime_millis: u64,
        resource_density: Option<i32>,
    ) -> Result<Self, DrawableError> {
        Self::construct_with_optional_authority(constant, Some(authority), uptime_millis, resource_density,
        )
    }

    fn construct_with_optional_authority(
        constant: Arc<DrawableConstantState>,
        authority: Option<Arc<DrawableResourceAuthority>>,
        uptime_millis: u64,
        resource_density: Option<i32>,
    ) -> Result<Self, DrawableError> {
        let _ripple_super_state = if matches!(constant.kind, DrawableKind::Ripple(_)) {
            // Implicit LayerDrawable() invokes Ripple's virtual createConstantState.
            // Retain its defaults through the derived copy's field initializers.
            Some(ripple::RippleState::new())
        } else {
            None
        };
        let mut constant = constant;
        if let DrawableKind::NativeVector(state) = &constant.kind {
            let state = {
                let state = state.lock().unwrap();
                match state.as_ref() {
                    Some(state) => state.copied()?,
                    None => vector::VectorTree::new()?,
                }
            };
            let mut copy = (*constant).clone();
            copy.kind = DrawableKind::NativeVector(Arc::new(Mutex::new(Some(state))));
            constant = Arc::new(copy);
        }
        if let (DrawableKind::Gradient(state), Some(target)) = (&constant.kind, resource_density) {
            let target = if target == 0 { 160 } else { target };
            let state = state.lock().unwrap_or_else(|p| p.into_inner()).clone();
            if target != state.density {
                let mut copy = (*constant).clone();
                copy.kind =
                    DrawableKind::Gradient(Arc::new(Mutex::new(state.copied_for_density(target))));
                constant = Arc::new(copy);
            }
        }
        // Drawable.mBounds starts at ZERO_BOUNDS_RECT, independently of intrinsic dimensions.
        // A real drawing consumer sets its own bounds; preloading does not invent a canvas size.
        let bounds = Rect::default();
        let mut paint = if matches!(
            constant.kind,
            DrawableKind::Color(_) | DrawableKind::Gradient(_)
        ) {
            Some(crate::native_graphics_paint::Paint::new(0x01).map_err(DrawableError::Original)?)
        } else {
            None
        };
        #[cfg(any(feature = "owner_abi", native_framework_libcore))]
        let adaptive_paint=if matches!(constant.kind,DrawableKind::LiveAdaptive(_)){
            // Original final Paint(ANTI_ALIAS|DITHER|FILTER_BITMAP) precedes
            // createConstantState and all Resources/mask construction.
            Some(crate::native_graphics_paint::Paint::new(7).map_err(DrawableError::Original)?)
        }else{None};
        // GradientDrawable initializes mFillPaint, then mPath, before updateLocalState.
        let mut stroke_paint = None;
        let mut gradient_padding = None;
        let path = if let DrawableKind::Gradient(state) = &constant.kind {
            let path = crate::native_graphics_path::Path::new().map_err(DrawableError::Invalid)?;
            let snapshot = state.lock().unwrap_or_else(|p| p.into_inner()).clone();
            snapshot.update_paints(
                paint.as_mut().expect("GradientDrawable owns a fill Paint"),
                &mut stroke_paint,
                Some(&[]),
            )?;
            gradient_padding = snapshot.padding.clone();
            state
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .compute_opacity();
            Some(path)
        } else {
            None
        };
        let mut constant = constant;
        if let (Some(wrapper), Some(target)) = (constant.wrapper_snapshot(), resource_density) {
            let target = if target == 0 { 160 } else { target };
            if matches!(wrapper.kind, WrapperKind::Inset(_)) && target != wrapper.base.density {
                let mut copy = (*constant).clone();
                copy.kind = DrawableKind::Wrapper {
                    state: Arc::new(Mutex::new(wrapper.copied(target))),
                };
                constant = Arc::new(copy);
            }
        }
        // Drawable's base visibility is instance state, not part of a wrapper's factory.
        let initial_visible = if matches!(
            constant.kind,
            DrawableKind::Wrapper { .. } | DrawableKind::Color(_)
        ) {
            true
        } else {
            constant.initial_visible
        };
        let initial_level = constant
            .wrapper_snapshot()
            .map_or(0, |state| match state.kind {
                WrapperKind::Scale(scale) => scale.initial_level,
                _ => 0,
            });
        let auto_start =
            matches!(&constant.kind, DrawableKind::AnimatedImage(image) if image.auto_start);
        #[cfg(any(feature = "owner_abi", native_framework_libcore))]
        let container_local=if matches!(constant.kind,DrawableKind::LiveContainer(_)){
            Some(Arc::new(Mutex::new(container::ContainerLocal::new())))
        }else{None};
        #[cfg(any(feature = "owner_abi", native_framework_libcore))]
        let transition = match &constant.kind {
            DrawableKind::Layer(state) if state.lock().unwrap().transition => {
                Some(Box::new(transition::Transition::default()))
            }
            _ => None,
        };
        let mut instance = Self {
            constant,
            authority,
            bounds,
            state: Some(crate::native_state_set::wild_card()),
            level: 0,
            visible: initial_visible,
            alpha: u8::MAX,
            tint: None,
            explicit_color_filter: None,
            hotspot: (0.0, 0.0),
            has_pending_hotspot: false,
            hotspot_bounds: None,
            layout_rtl: false,
            selected: None,
            #[cfg(any(feature = "owner_abi", native_framework_libcore))]
            container_local,
            animation: AnimationState {
                running: auto_start && initial_visible,
                started_at: uptime_millis,
                ..AnimationState::default()
            },
            #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
            transition_cross_fade: false,
            #[cfg(any(feature = "owner_abi", native_framework_libcore))]
            transition,
            source_density_override: 0,
            resource_configurations: 0,
            _paint: paint,
            _path: path,
            _stroke_paint: stroke_paint,
            #[cfg(any(feature = "owner_abi", native_framework_libcore))]
            gradient_layer_paint: None,
            _gradient_padding: gradient_padding,
            _gradient_is_dirty: true,
            #[cfg(any(feature = "owner_abi", native_framework_libcore))]
            gradient_rect: [0.0;4],
            _gradient_path_dirty: true,
            _blend_filter: None,
            layer_callback: None,
            container_child_callbacks: Mutex::new(Vec::new()),
            layer_local: Mutex::new(layer::LayerLocal::default()),
            vector_local: Mutex::new(vector::Local::default()),
            #[cfg(any(feature = "owner_abi", native_framework_libcore))]
            image_local:None,
            #[cfg(any(feature = "owner_abi", native_framework_libcore))]
            adaptive_local:None,
            #[cfg(any(feature = "owner_abi", native_framework_libcore))]
            adaptive_callback:None,
            animated_vector_animator: None,
            #[cfg(any(feature = "owner_abi", native_framework_libcore))]
            animated_vector_xml_set: None,
            animated_vector_resources: None,
            color_list_child: None,
            ripple_mask: None,
            #[cfg(any(feature = "owner_abi", native_framework_libcore))]
            ripple_local: ripple::RippleLocal::new(),
            _ripple_density: 160,
            #[cfg(any(feature = "owner_abi", native_framework_libcore))]
            scrollbar: None,
            wrapped: None,
            callback: Arc::new(DrawableCallbackReference::default()),
            mutated: false,
            #[cfg(any(feature = "owner_abi", native_framework_libcore))]
            tint_mode_calls: 0,
            #[cfg(any(feature = "owner_abi", native_framework_libcore))]
            application_class: None,
        };
        #[cfg(any(feature = "owner_abi", native_framework_libcore))]
        if let Some(paint)=adaptive_paint{
            instance.adaptive_initialize(paint,resource_density,uptime_millis)?;
        }
        instance.vector_update_local(resource_density, false)?;
        #[cfg(any(feature = "owner_abi", native_framework_libcore))]
        if let DrawableKind::NativeImage(state)=&instance.constant.kind {
            let state=state.clone();
            let target=match instance.authority.as_ref().and_then(|authority|authority.color_resources.as_ref()) {
                Some(resources)=>Some(resources.density_metrics()?[0]),None=>resource_density,
            };
            instance.image_local=Some(decoded_image::Local::new(&state,target)?);
        }
        instance.animated_vector_initialize(resource_density, uptime_millis)?;
        instance.color_list_initialize(uptime_millis)?;
        if let DrawableKind::Gradient(state) = &instance.constant.kind {
            let state = state.lock().unwrap_or_else(|p| p.into_inner()).clone();
            instance.update_gradient_blend_filter(&state)?;
        }
        if matches!(instance.constant.kind, DrawableKind::Layer(_)) {
            instance.layer_initialize(resource_density, uptime_millis, true)?;
        }
        if matches!(instance.constant.kind, DrawableKind::Ripple(_)) {
            instance.layer_initialize(resource_density, uptime_millis, true)?;
            instance._ripple_density = instance.layer_state().lock().unwrap().density;
            instance.ripple_update_mask();
        }
        if let Some(child) = instance
            .constant
            .wrapper_snapshot()
            .and_then(|state| state.child)
        {
            let child = match instance.authority.as_ref(){
                Some(authority)=>child.new_drawable(authority.clone(),uptime_millis)?,
                None=>Self::construct_with_optional_authority(child,None,uptime_millis,None)?,
            };
            instance.attach_wrapped(Some(Box::new(child)), uptime_millis)?;
        }
        if matches!(instance.constant.kind, DrawableKind::LiveContainer(_)) {
            instance.selector_initialize(resource_density, uptime_millis, false)?;
        }
        // ScaleDrawable.updateLocalState runs after DrawableWrapper's child attachment.
        instance.set_level(initial_level)?;
        if !matches!(instance.constant.kind, DrawableKind::LiveContainer(_)) {
            instance.reselect();
        }
        Ok(instance)
    }

    /// Returns the intrinsic width selected at inflation density, or a non-positive value if none.
    pub fn intrinsic_width(&self) -> Result<i32, DrawableError> {
        self.intrinsic(true)
    }

    /// Returns the intrinsic height selected at inflation density, or a non-positive value if none.
    pub fn intrinsic_height(&self) -> Result<i32, DrawableError> {
        self.intrinsic(false)
    }

    /// Original Drawable.getMinimumWidth, after this subclass's real intrinsic query.
    pub fn minimum_width(&self) -> Result<i32, DrawableError> {
        self.intrinsic_width().map(|width| width.max(0))
    }

    /// Original Drawable.getMinimumHeight, after this subclass's real intrinsic query.
    pub fn minimum_height(&self) -> Result<i32, DrawableError> {
        self.intrinsic_height().map(|height| height.max(0))
    }

    /// Drawable's default returns this receiver's own bounds. All represented
    /// built-in classes inherit it except RippleDrawable's explicit override;
    /// wrappers and containers do not query their children for dirty bounds.
    pub fn dirty_bounds(&self) -> Result<Rect, DrawableError> {
        match &self.constant.kind {
            #[cfg(native_framework_libcore)]
            DrawableKind::ActionBarBackground(_) => Ok(self.bounds),
            #[cfg(any(feature = "owner_abi", native_framework_libcore))]
            DrawableKind::DeclaredBase | DrawableKind::PlainWrapper | DrawableKind::ScrollBar
                | DrawableKind::LiveAdaptive(_) | DrawableKind::NativeImage(_) => Ok(self.bounds),
            DrawableKind::NativeShape(_) | DrawableKind::Color(_) | DrawableKind::ColorStateList(_)
                | DrawableKind::Gradient(_) | DrawableKind::NativeVector(_)
                | DrawableKind::NativeAnimatedVector(_) | DrawableKind::LiveContainer(_)
                | DrawableKind::Bitmap(_) | DrawableKind::NinePatch(_) | DrawableKind::AnimatedImage(_)
                | DrawableKind::Vector(_) | DrawableKind::AnimatedVector { .. }
                | DrawableKind::LevelList { .. } | DrawableKind::AnimationList { .. }
                | DrawableKind::Layer(_)
                | DrawableKind::Wrapper { .. } | DrawableKind::AdaptiveIcon { .. } => Ok(self.bounds),
            #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
            DrawableKind::Transition { .. } => Ok(self.bounds),
            DrawableKind::Ripple(state) => {
                // RippleDrawable.isBounded is exactly getNumberOfLayers() > 0,
                // including any nullable child slots in the original count.
                let (bounded, max_radius) = {
                    let guard = state.lock().unwrap();
                    (
                        !guard.children.is_empty(),
                        guard.ripple.as_ref().map_or(-1, |r| r.radius),
                    )
                };
                if bounded {
                    Ok(self.bounds)
                } else {
                    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
                    {
                        fn union_rect(a: Rect, b: Rect) -> Rect {
                            let a_empty = a.left >= a.right || a.top >= a.bottom;
                            let b_empty = b.left >= b.right || b.top >= b.bottom;
                            if b_empty { return a; }
                            if a_empty { return b; }
                            Rect {
                                left: a.left.min(b.left),
                                top: a.top.min(b.top),
                                right: a.right.max(b.right),
                                bottom: a.bottom.max(b.bottom),
                            }
                        }
                        let mut history = self.ripple_local.bounds_history.lock().unwrap();
                        let mut dirty = history.0;
                        let mut drawing = Rect::default();
                        if self.ripple_local.background_opacity > 0.0
                            || self.ripple_local.target_background_opacity > 0.0
                            || self.ripple_local.active
                        {
                            let hotspot = self.hotspot_bounds.unwrap_or(self.bounds);
                            let cx = (hotspot.left + hotspot.right) >> 1;
                            let cy = (hotspot.top + hotspot.bottom) >> 1;
                            let radius = if max_radius >= 0 {
                                max_radius
                            } else {
                                let hw = (hotspot.right - hotspot.left) as f32 / 2.0;
                                let hh = (hotspot.bottom - hotspot.top) as f32 / 2.0;
                                (hw * hw + hh * hh).sqrt().ceil() as i32
                            };
                            if radius > 0 {
                                drawing = union_rect(
                                    drawing,
                                    Rect {
                                        left: cx - radius,
                                        top: cy - radius,
                                        right: cx + radius,
                                        bottom: cy + radius,
                                    },
                                );
                            }
                        }
                        dirty = union_rect(dirty, drawing);
                        dirty = union_rect(dirty, self.bounds);
                        *history = (drawing, dirty);
                        Ok(dirty)
                    }
                    #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
                    {
                        let _ = max_radius;
                        Ok(self.bounds)
                    }
                }
            }
        }
    }

    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn background_jump_to_current_state(&mut self) -> Result<(), DrawableError> {
        if self.is_declared_base(){return Ok(());}
        match self.constant.kind {
            DrawableKind::NativeShape(_) => Ok(()),
            DrawableKind::NativeImage(_) =>Ok(()),
            DrawableKind::Color(_) | DrawableKind::ColorStateList(_)
                | DrawableKind::Gradient(_) | DrawableKind::NativeVector(_) => Ok(()),
            _ => Err(DrawableError::Invalid(
                "this background subclass jump callback path is not migrated".to_owned(),
            )),
        }
    }

    /// Original selected background owners' getOpacity. Unmigrated subclass overrides are
    /// errors, never an invented opaque/translucent result.
    pub fn opacity(&self) -> Result<i32, DrawableError> {
        if let Some(child) = &self.color_list_child { return child.opacity(); }
        match &self.constant.kind {
            #[cfg(any(feature = "owner_abi", native_framework_libcore))]
            DrawableKind::ScrollBar => Ok(-3),
            DrawableKind::NativeShape(shared) => {
                let state = shared.lock().unwrap();
                if state.shape.is_some() {
                    return Ok(-3);
                }
                let mut paint = state.paint.lock().unwrap();
                if unsafe { crate::native_graphics_paint::xfermode(paint.as_native_handle()) }.is_some() {
                    return Ok(-3);
                }
                Ok(match paint.alpha() {
                    0 => -2,
                    255 => -1,
                    _ => -3,
                })
            }
            #[cfg(any(feature = "owner_abi", native_framework_libcore))]
            DrawableKind::NativeImage(shared)=>{
                let state=shared.lock().unwrap().clone();
                if !state.is_patch&&state.gravity!=119{return Ok(-3);}
                let has_alpha = if state.is_patch {
                    state.patch.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.has_alpha()?
                } else {
                    match state.bitmap.as_ref(){Some(bitmap)=>bitmap.has_alpha()?,None=>true}
                };
                Ok(if has_alpha||self.image_local.as_ref().unwrap().alpha()<255{-3}else{-1})
            }
            DrawableKind::Color(state) => {
                if self._blend_filter.is_some() || self.explicit_color_filter.is_some() {
                    return Ok(-3);
                }
                let color = state.lock().unwrap_or_else(|p| p.into_inner()).use_color;
                Ok(match color >> 24 { 255 => -1, 0 => -2, _ => -3,
                })
            }
            DrawableKind::NativeVector(_) => Ok(if self.alpha() == 0 { -2 } else { -3 }),
            DrawableKind::NativeAnimatedVector(_) => Ok(-3),
            DrawableKind::Ripple(_) => Ok(-3),
            DrawableKind::Layer(_) => self.layer_opacity(),
            DrawableKind::Wrapper { .. } => self.wrapped.as_ref().map_or(Ok(-2),
                |child| child.lock().unwrap().opacity()),
            DrawableKind::Gradient(state) => {
                let (opaque_bounds, stroke_width, has_gradient) = {
                    let state = state.lock().unwrap_or_else(|p| p.into_inner());
                    (state.opaque_over_bounds, state.stroke_width, state.gradient_colors.is_some(),
                    )
                };
                if self.alpha != 255 || !opaque_bounds { return Ok(-3); }
                if stroke_width >= 0 && self._stroke_paint.as_ref()
                    .map_or(false, |paint| paint.color() >> 24 != 255) { return Ok(-3); }
                if !has_gradient && self._paint.as_ref().ok_or_else(|| {
                            DrawableError::Invalid("GradientDrawable fill Paint is absent".to_owned(),
                            )
                        })?
                    .color() >> 24 != 255 { return Ok(-3); }
                Ok(-1)
            }
            _ => {
            let receiver = match &self.constant.kind {
                #[cfg(native_framework_libcore)]
                DrawableKind::ActionBarBackground(_) => "ActionBarBackgroundDrawable",
                #[cfg(any(feature = "owner_abi", native_framework_libcore))]
                DrawableKind::DeclaredBase => "DeclaredBase",
                #[cfg(any(feature = "owner_abi", native_framework_libcore))]
                DrawableKind::ScrollBar => "ScrollBar",
                #[cfg(any(feature = "owner_abi", native_framework_libcore))]
                DrawableKind::PlainWrapper => "PlainWrapper",
                #[cfg(any(feature = "owner_abi", native_framework_libcore))]
                DrawableKind::LiveAdaptive(_) => "LiveAdaptive",
                #[cfg(any(feature = "owner_abi", native_framework_libcore))]
                DrawableKind::NativeImage(_) => "NativeImage",
                DrawableKind::NativeShape(_) => "NativeShape",
                DrawableKind::ColorStateList(_) => "ColorStateList",
                DrawableKind::NativeAnimatedVector(_) => "NativeAnimatedVector",
                DrawableKind::NativeVector(_) => "NativeVector",
                DrawableKind::LiveContainer(_) => "LiveContainer",
                DrawableKind::Color(_) => "Color",
                DrawableKind::Bitmap(_) => "Bitmap",
                DrawableKind::NinePatch(_) => "NinePatch",
                DrawableKind::AnimatedImage(_) => "AnimatedImage",
                DrawableKind::Gradient(_) => "Gradient",
                DrawableKind::Vector(_) => "Vector",
                DrawableKind::AnimatedVector { .. } => "AnimatedVector",
                DrawableKind::LevelList { .. } => "LevelList",
                DrawableKind::AnimationList { .. } => "AnimationList",
                #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
                DrawableKind::Transition { .. } => "Transition",
                DrawableKind::Layer(_) => "Layer",
                DrawableKind::Wrapper { .. } => "Wrapper",
                DrawableKind::Ripple(_) => "Ripple",
                DrawableKind::AdaptiveIcon { .. } => "AdaptiveIcon",
            };
                Err(DrawableError::Invalid(format!(
                    "this subclass getOpacity owner is not migrated; resident_kind={receiver}")))
            },
        }
    }

    /// Writes the original owner's padding into the caller's reusable rectangle.
    /// A null wrapper child leaves the rectangle unchanged while returning false.
    pub fn get_padding(&self, padding: &mut Insets) -> Result<bool, DrawableError> {
        if self.is_declared_base() {
            *padding = Insets::default();
            return Ok(false);
        }
        if matches!(self.constant.kind, DrawableKind::NativeShape(_)){*padding=Insets::default();return Ok(false);}
        #[cfg(any(feature = "owner_abi", native_framework_libcore))]
        if let DrawableKind::NativeImage(shared)=&self.constant.kind {
            let state=shared.lock().unwrap();
            let value=self.image_local.as_ref().unwrap().padding;
            *padding=value.unwrap_or_default();
            return Ok(state.is_patch&&(padding.left|padding.top|padding.right|padding.bottom)!=0);
        }
        if matches!(self.constant.kind, DrawableKind::NativeAnimatedVector(_)) {
            *padding = Insets::default();
            return Ok(false);
        }
        match &self.constant.kind {
            DrawableKind::LiveContainer(_) => self.selector_padding(padding),
            DrawableKind::Layer(_) | DrawableKind::Ripple(_) => self.layer_padding(padding),
            DrawableKind::Color(_)
            | DrawableKind::ColorStateList(_)
            | DrawableKind::NativeVector(_) => {
                *padding = Insets::default();
                Ok(false)
            }
            DrawableKind::Gradient(_) => {
                if let Some(shared) = &self._gradient_padding {
                    *padding = *shared.lock().unwrap_or_else(|p| p.into_inner());
                    // Even an explicitly empty GradientDrawable padding Rect returns true.
                    Ok(true)
                } else {
                    *padding = Insets::default();
                    Ok(false)
                }
            }
            DrawableKind::Wrapper { .. } => {
                let child_padding = match &self.wrapped {
                    Some(child) => child.lock().unwrap().get_padding(padding)?,
                    None => false,
                };
                let wrapper = self.constant.wrapper_snapshot().unwrap();
                if let WrapperKind::Inset(state) = wrapper.kind {
                    let width = self.bounds.right.wrapping_sub(self.bounds.left);
                    let height = self.bounds.bottom.wrapping_sub(self.bounds.top);
                    let left = state.edges[0].dimension(width);
                    let top = state.edges[1].dimension(height);
                    let right = state.edges[2].dimension(width);
                    let bottom = state.edges[3].dimension(height);
                    padding.left = padding.left.wrapping_add(left);
                    padding.top = padding.top.wrapping_add(top);
                    padding.right = padding.right.wrapping_add(right);
                    padding.bottom = padding.bottom.wrapping_add(bottom);
                    Ok(child_padding || (left | top | right | bottom) != 0)
                } else {
                    Ok(child_padding)
                }
            }
            _ => Err(DrawableError::Invalid(
                "original child padding owner is not attached".to_owned(),
            )),
        }
    }

    fn intrinsic(&self, horizontal: bool) -> Result<i32, DrawableError> {
        if let DrawableKind::NativeShape(state) = &self.constant.kind {
            let state = state.lock().unwrap();
            return Ok(if horizontal {
                state.intrinsic_width
            } else {
                state.intrinsic_height
            });
        }
        #[cfg(any(feature = "owner_abi", native_framework_libcore))]
        if let Some(local)=&self.image_local{return Ok(if horizontal{local.width}else{local.height});}
        if let Some(child) = self.animated_vector_child() {
            return child.lock().unwrap().intrinsic(horizontal);
        }
        if let DrawableKind::NativeVector(state) = &self.constant.kind {
            let properties = state.lock().unwrap().as_ref().unwrap().properties.clone();
            return Ok(self
                .vector_local
                .lock()
                .unwrap()
                .size(&properties, horizontal));
        }
        if let DrawableKind::LiveContainer(state) = &self.constant.kind {
            if state.lock().unwrap().constant_size {
                return Err(DrawableError::Invalid(
                    "DrawableContainer constant-size query is not attached".to_owned(),
                ));
            }
            return match self.selected {
                Some(index) => self
                    .selector_child(index, self.animation.started_at)?
                    .lock()
                    .unwrap()
                    .intrinsic(horizontal),
                None => Ok(-1),
            };
        }
        if matches!(self.constant.kind, DrawableKind::Layer(_) | DrawableKind::Ripple(_)) {
            return self.layer_intrinsic(horizontal);
        }
        if let DrawableKind::Gradient(state) = &self.constant.kind {
            let state = state.lock().unwrap_or_else(|p| p.into_inner());
            return Ok(if horizontal {
                state.width
            } else {
                state.height
            });
        }
        if let Some(wrapper) = self.constant.wrapper_snapshot() {
            let kind = &wrapper.kind;
            let size = match &self.wrapped {
                Some(child) => child.lock().unwrap().intrinsic(horizontal)?,
                None if matches!(kind, WrapperKind::Inset(_)) => {
                    return Err(DrawableError::Invalid(
                        "InsetDrawable intrinsic size requires a child".to_owned(),
                    ))
                }
                None => -1,
            };
            return Ok(match kind {
                WrapperKind::Inset(state) => {
                    if horizontal {
                        state.intrinsic(size, 0, 2)
                    } else {
                        state.intrinsic(size, 1, 3)
                    }
                }
                _ => size,
            });
        }
        Ok(if horizontal {
            self.constant.intrinsic_width
        } else {
            self.constant.intrinsic_height
        })
    }

    /// Returns this instance's current observable state.
    pub fn snapshot(&self) -> DrawableSnapshot {
        DrawableSnapshot {
            bounds: self.bounds,
            state: self.state_values(),
            level: self.level,
            visible: self.visible,
            alpha: self.alpha(),
            running: self.animation.running,
            selected_index: self.selected,
        }
    }

    /// Replaces the weak callback only; the consumer must retain its own callback object.
    pub fn set_callback(&mut self, callback: Option<Arc<dyn DrawableCallback>>) {
        self.callback.set(callback.as_ref());
    }

    pub(crate) fn attach_wrapped(
        &mut self,
        child: Option<Box<DrawableInstance>>,
        _uptime_millis: u64,
    ) -> Result<(), DrawableError> {
        if let Some(old) = &mut self.wrapped {
            old.lock().unwrap().set_callback(None);
        }
        self.wrapped = child.map(|child| share_instance(*child));
        #[cfg(any(feature = "owner_abi", native_framework_libcore))]
        if let Some(child)=self.wrapped.clone(){
            {let mut child=child.lock().unwrap();let callback:Arc<dyn DrawableCallback>=self.callback.clone();child.set_callback(Some(callback));}
            let d=unsafe{super::borrow_instance(Arc::as_ptr(&child).cast())};
            d.set_visible(self.visible,true).map_err(DrawableError::Original)?;
            d.set_state(self.state.clone()).map_err(DrawableError::Original)?;
            d.set_level(self.level).map_err(DrawableError::Original)?;
            d.set_bounds(self.bounds).map_err(DrawableError::Original)?;
            d.set_layout_direction(self.layout_rtl).map_err(DrawableError::Original)?;
            if let DrawableKind::Wrapper{state}=&self.constant.kind{
                let child_state=d.original_constant_state().map_err(DrawableError::Original)?.map(|state|state.0);
                let retired=std::mem::replace(&mut state.lock().unwrap().child,child_state);drop(retired);
            }
        }
        #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
        if let Some(child) = &mut self.wrapped {
            let mut child = child.lock().unwrap();
            let callback: Arc<dyn DrawableCallback> = self.callback.clone();
            child.set_callback(Some(callback));
            child.set_visible(self.visible, true, _uptime_millis)?;
            child.set_state_reference(self.state.clone())?;
            child.set_level(self.level)?;
            child.set_bounds(self.bounds)?;
            child.set_layout_rtl(self.layout_rtl);
            // setDrawable only writes mDrawableState for a non-null child. A later null
            // replacement leaves that state entry as AOSP does; do not silently clear it.
            let child_state = child.constant_state()?;
            if let DrawableKind::Wrapper { state } = &self.constant.kind {
                state.lock().unwrap_or_else(|p| p.into_inner()).child = child_state;
            }
        }
        self.invalidate_if(true);
        Ok(())
    }

    /// Returns the original factory, or null when this owner cannot provide constant state.
    /// Unmigrated container/HWUI factories remain errors, not metadata-only substitutes.
    pub fn constant_state(&self) -> Result<Option<Arc<DrawableConstantState>>, DrawableError> {
        match &self.constant.kind {
            #[cfg(native_framework_libcore)]
            DrawableKind::ActionBarBackground(_) => Ok(None),
            #[cfg(any(feature = "owner_abi", native_framework_libcore))]
            DrawableKind::PlainWrapper|DrawableKind::DeclaredBase|DrawableKind::ScrollBar=>Ok(None),
            #[cfg(any(feature = "owner_abi", native_framework_libcore))]
            DrawableKind::NativeImage(shared)=>{
                let changes=self.changing_configurations()?;
                shared.lock().unwrap().configurations=changes;
                Ok(Some(self.constant.clone()))
            }
            DrawableKind::ColorStateList(_) => Ok(Some(self.color_list_constant_state())),
            DrawableKind::NativeAnimatedVector(state) => {
                let changes = self.changing_configurations()?;
                state
                    .lock()
                    .unwrap()
                    .as_mut()
                    .unwrap()
                    .changing_configurations = changes;
                Ok(Some(self.constant.clone()))
            }
            DrawableKind::NativeVector(state) => {
                let changes = self.changing_configurations()?;
                state
                    .lock()
                    .unwrap()
                    .as_mut()
                    .unwrap()
                    .properties
                    .changing_configurations = changes;
                Ok(Some(self.constant.clone()))
            }
            DrawableKind::LiveContainer(_) => self.selector_constant_state(),
            DrawableKind::Ripple(_) => Ok(Some(self.constant.clone())),
            DrawableKind::Layer(state) => {
                let snapshot = state.lock().unwrap().clone();
                if !snapshot.can_constant_state()? {
                    return Ok(None);
                }
                let configurations = self.changing_configurations()?;
                state.lock().unwrap().changing_configurations = configurations;
                Ok(Some(self.constant.clone()))
            }
            DrawableKind::Wrapper { state } => {
                if state
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .child
                    .is_none()
                {
                    return Ok(None);
                }
                let changes = self.changing_configurations()?;
                state
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .changing_configurations = changes;
                Ok(Some(Arc::clone(&self.constant)))
            }
            DrawableKind::Gradient(state) => {
                let changes = self.changing_configurations()?;
                state
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .changing_configurations = changes;
                Ok(Some(Arc::clone(&self.constant)))
            }
            DrawableKind::Color(_) => Ok(Some(Arc::clone(&self.constant))),
            _ => Err(DrawableError::Invalid(
                "original child ConstantState factory is not attached".to_owned(),
            )),
        }
    }

    /// Reads the base/state/live-child configuration union without holding an owner lock.
    /// Original Drawable superclass flags, without a subclass/child getter.
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn base_resource_configurations(&self)->u32{self.resource_configurations}

    /// Returns this receiver's original changing-configuration flags.
    pub fn changing_configurations(&self) -> Result<u32, DrawableError> {
        #[cfg(any(feature = "owner_abi", native_framework_libcore))]
        if let DrawableKind::LiveAdaptive(state)=&self.constant.kind{
            let state=state.lock().unwrap();return Ok(self.resource_configurations|
                state.configurations|state.children_configurations);
        }
        if matches!(self.constant.kind, DrawableKind::ColorStateList(_)) {
            return Ok(self.resource_configurations | self.constant.changing_configurations());
        }
        if matches!(self.constant.kind, DrawableKind::NativeAnimatedVector(_)) {
            return Ok(self.resource_configurations | self.constant.changing_configurations());
        }
        if let DrawableKind::NativeVector(_) = &self.constant.kind {
            return Ok(self.resource_configurations | self.constant.changing_configurations());
        }
        if let DrawableKind::LiveContainer(state) = &self.constant.kind {
            let state = state.lock().unwrap();
            return Ok(self.resource_configurations
                | state.changing_configurations
                | state.children_configurations);
        }
        if matches!(
            self.constant.kind,
            DrawableKind::Color(_)
                | DrawableKind::Gradient(_)
                | DrawableKind::Layer(_)
                | DrawableKind::Ripple(_)
        ) {
            return Ok(self.resource_configurations | self.constant.changing_configurations());
        }
        let own = self.resource_configurations | self.constant.changing_configurations;
        if matches!(self.constant.kind, DrawableKind::Wrapper { .. }) {
            let child = self.wrapped.as_ref().ok_or_else(|| {
                DrawableError::Invalid(
                    "DrawableWrapper configuration query requires a child".to_owned(),
                )
            })?;
            Ok(own | self.constant.changing_configurations() | child.lock().unwrap().changing_configurations()?)
        } else {
            Ok(own)
        }
    }

    /// ResourcesImpl sets per-instance value flags after loading, independently of state.
    pub fn set_changing_configurations(&mut self, configurations: u32) {
        self.resource_configurations = configurations;
    }

    fn update_wrapped_bounds(&mut self) -> Result<(), DrawableError> {
        let Some(wrapper) = self.constant.wrapper_snapshot() else { return Ok(()); };
        let kind = &wrapper.kind;
        let bounds = match kind {
            WrapperKind::Inset(inset) => Rect {
                left: self
                    .bounds
                    .left
                    .wrapping_add(inset.edges[0].dimension(self.bounds.width())),
                top: self
                    .bounds
                    .top
                    .wrapping_add(inset.edges[1].dimension(self.bounds.height())),
                right: self
                    .bounds
                    .right
                    .wrapping_sub(inset.edges[2].dimension(self.bounds.width())),
                bottom: self
                    .bounds
                    .bottom
                    .wrapping_sub(inset.edges[3].dimension(self.bounds.height())),
            },
            WrapperKind::Scale(scale) => {
                let size =
                    |extent: i32, factor: f32, horizontal: bool| -> Result<i32, DrawableError> {
                        if factor <= 0.0 || factor.is_nan() {
                            return Ok(extent);
                        }
                        let minimum = if scale.use_intrinsic_size_as_min {
                            let child = self.wrapped.as_ref().ok_or_else(|| {
                                DrawableError::Invalid(
                                    "ScaleDrawable intrinsic minimum requires a child".to_owned(),
                                )
                            })?;
                            if horizontal {
                                child.lock().unwrap().intrinsic_width()?
                            } else {
                                child.lock().unwrap().intrinsic_height()?
                            }
                        } else {
                            0
                        };
                        Ok(extent.wrapping_sub(
                            (extent
                                .wrapping_sub(minimum)
                                .wrapping_mul(10_000_i32.wrapping_sub(self.level))
                                as f32
                                * factor
                                / 10_000.0) as i32,
                        ))
                    };
                let width = size(self.bounds.width(), scale.width, true)?;
                let height = size(self.bounds.height(), scale.height, false)?;
                let [left, top, right, bottom] = crate::native_view_gravity::apply(
                    scale.gravity,
                    width,
                    height,
                    [
                        self.bounds.left,
                        self.bounds.top,
                        self.bounds.right,
                        self.bounds.bottom,
                    ],
                    self.layout_rtl,
                );
                // Nonpositive results leave the previous child bounds untouched. Even a null
                // child is legal here unless an intrinsic query or setBounds dereferences it.
                if width <= 0 || height <= 0 {
                    return Ok(());
                }
                if self.wrapped.is_none() {
                    return Err(DrawableError::Invalid(
                        "ScaleDrawable bounds require a child".to_owned(),
                    ));
                }
                Rect {
                    left,
                    top,
                    right,
                    bottom,
                }
            }
            _ => self.bounds,
        };
        if let Some(child) = &mut self.wrapped {
            child.lock().unwrap().set_bounds(bounds)?;
        }
        Ok(())
    }

    /// Queries the actual subclass stateful source, not another resolved resource value.
    pub fn is_stateful(&self) -> Result<bool, DrawableError> {
        #[cfg(native_framework_libcore)]
        if matches!(self.constant.kind, DrawableKind::ActionBarBackground(_)) { return Ok(false); }
        if let DrawableKind::NativeShape(state) = &self.constant.kind {
            return state
                .lock()
                .unwrap()
                .tint
                .as_ref()
                .map_or(Ok(false), ColorStateList::is_stateful)
                .map_err(DrawableError::Original);
        }
        #[cfg(any(feature = "owner_abi", native_framework_libcore))]
        if let DrawableKind::NativeImage(shared)=&self.constant.kind {
            return shared.lock().unwrap().tint.as_ref().map_or(Ok(false),ColorStateList::is_stateful)
                .map_err(DrawableError::Original);
        }
        if let DrawableKind::ColorStateList(state) = &self.constant.kind {
            return state.lock().unwrap().is_stateful();
        }
        if let Some(child) = self.animated_vector_child() {
            return child.lock().unwrap().is_stateful();
        }
        if let DrawableKind::NativeVector(state) = &self.constant.kind {
            return state.lock().unwrap().as_ref().unwrap().is_stateful();
        }
        match &self.constant.kind {
            DrawableKind::Wrapper { .. } => self
                .wrapped
                .as_ref()
                .map_or(Ok(false), |child| child.lock().unwrap().is_stateful()),
            DrawableKind::LiveContainer(_) => self.container_is_stateful(),
            DrawableKind::Ripple(_) => Ok(true),
            DrawableKind::Layer(_) => self.layer_is_stateful(),
            DrawableKind::Color(state) => {
                let state = state.lock().unwrap_or_else(|p| p.into_inner()).clone();
                state
                    .tint
                    .as_ref()
                    .map_or(Ok(false), ColorStateList::is_stateful).map_err(DrawableError::Original)
            }
            DrawableKind::Bitmap(_) => self.tint.as_ref().or(self.constant.tint.as_ref())
                .map_or(Ok(false), ColorStateList::is_stateful).map_err(DrawableError::Original),
            DrawableKind::Gradient(state) => {
                let state = state.lock().unwrap_or_else(|p| p.into_inner()).clone();
                // Original super.isStateful() is false. Read solid, stroke and
                // tint exactly once in that order, preserving failures and ||.
                Ok(state
                    .solid
                    .as_ref()
                    .map_or(Ok(false), ColorStateList::is_stateful)?
                    || state
                        .stroke_color
                        .as_ref()
                        .map_or(Ok(false), ColorStateList::is_stateful)?
                    || state
                        .tint
                        .as_ref()
                        .map_or(Ok(false), ColorStateList::is_stateful)?)
            }
            // The remaining owner states are not yet migrated. In particular, do not replace
            // DrawableContainer.createAllFutures or the HWUI vector tree with a metadata query.
            _ => Err(DrawableError::Invalid(
                "original child isStateful owner path is not attached".to_owned(),
            )),
        }
    }

    /// Original subclass hasFocusStateSpecified, without forcing deferred
    /// children or resolving another resource/Theme at this pure query point.
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub fn has_focus_state_specified(&self) -> Result<bool, DrawableError> {
        #[cfg(native_framework_libcore)]
        if matches!(self.constant.kind, DrawableKind::ActionBarBackground(_)) { return Ok(false); }
        if let DrawableKind::NativeShape(state) = &self.constant.kind {
            return Ok(state.lock().unwrap().tint.as_ref().map_or(false, color_has_focus));
        }
        match &self.constant.kind {
            DrawableKind::NativeImage(shared)=>Ok(shared.lock().unwrap().tint.as_ref().map_or(false,color_has_focus)),
            DrawableKind::ColorStateList(state) => {
                let state = state.lock().unwrap();
                Ok(state.color.as_ref().map_or(false, color_has_focus)
                    || state.tint.as_ref().map_or(false, color_has_focus))
            }
            DrawableKind::NativeVector(state) => state.lock().unwrap().as_ref()
                .map_or(Ok(false), vector::VectorTree::has_focus_state_specified),
            DrawableKind::Wrapper { .. } => self.wrapped.as_ref()
                .map_or(Ok(false), |child| {
                child.lock().unwrap().has_focus_state_specified()
            }),
            DrawableKind::LiveContainer(shared) => {
                let child = {
                    let state = shared.lock().unwrap();
                    if let container::ContainerSelection::StateList(state) = &state.selection {
                        let specs = state.state_sets.lock().unwrap();
                        return Ok(crate::native_state_set::contains_focus_attribute(Some(specs.as_slice(),
                        )));
                    }
                    match self.selected {
                        None => None,
                        Some(index) => match &state.children[index] {
                            container::ContainerChild::Live(child) => Some(child.clone()),
                            container::ContainerChild::Future(_) => {
                                return Err(DrawableError::Invalid(
                                "DrawableContainer current child has not been realized".to_owned(),
                                ))
                            }
                        },
                    }
                };
                // The existing container rejects fading before selected-store;
                // no mLastDrawable has been issued by this original no-fade path.
                child.map_or(Ok(false), |child| {
                    child.lock().unwrap().has_focus_state_specified()
                })
            }
            DrawableKind::Ripple(_) => Ok(true),
            DrawableKind::Layer(_) => {
                let shared = self.layer_state();
                let children = shared.lock().unwrap().children.iter()
                    .filter_map(|child| child.drawable.clone()).collect::<Vec<_>>();
                for child in children {
                    if child.lock().unwrap().has_focus_state_specified()? { return Ok(true); }
                }
                Ok(false)
            }
            DrawableKind::Color(state) => Ok(state.lock().unwrap().tint.as_ref().map_or(false, color_has_focus)),
            DrawableKind::Bitmap(_) | DrawableKind::NinePatch(_) => Ok(self.tint.as_ref()
                .or(self.constant.tint.as_ref()).map_or(false, color_has_focus)),
            DrawableKind::Gradient(state) => {
                let state = state.lock().unwrap();
                Ok(state.solid.as_ref().map_or(false, color_has_focus)
                    || state.stroke_color.as_ref().map_or(false, color_has_focus)
                    || state.tint.as_ref().map_or(false, color_has_focus))
            }
            // Neither original class overrides Drawable.hasFocusStateSpecified,
            // even though AnimatedVectorDrawable DOES delegate isStateful.
            DrawableKind::NativeAnimatedVector(_) | DrawableKind::AnimatedImage(_) => Ok(false),
            _ => Err(DrawableError::Invalid(
                "original hasFocusStateSpecified owner is not attached".to_owned(),
            )),
        }
    }

    pub(super) fn update_color_list_bounds(&mut self, bounds: Rect) -> Result<(), DrawableError> {
        if let Some(child) = &mut self.color_list_child {
            child.set_bounds(bounds)?;
        }
        Ok(())
    }

    /// Sets bounds and invalidates only when they change.
    pub fn set_bounds(&mut self, bounds: Rect) -> Result<bool, DrawableError> {
        if let Some(child) = self.animated_vector_child() {
            let changed = self.bounds != bounds;
            if changed {
                self.invalidate_if(
                    self.bounds.left < self.bounds.right && self.bounds.top < self.bounds.bottom,
                );
                self.bounds = bounds;
                child.lock().unwrap().set_bounds(bounds)?;
            }
            return Ok(changed);
        }
        let changed = self.bounds != bounds;
        if changed
            && matches!(
                self.constant.kind,
                DrawableKind::Layer(_) | DrawableKind::Ripple(_)
            )
        {
            return Err(DrawableError::Invalid(
                "LayerDrawable nontrivial bounds update is not attached".to_owned(),
            ));
        }
        if changed {
            self.invalidate_if(
                self.bounds.left < self.bounds.right && self.bounds.top < self.bounds.bottom,
            );
            self.bounds = bounds;
            if let DrawableKind::NativeShape(state) = &self.constant.kind {
                state.lock().unwrap().resize(bounds);
            }
            if matches!(self.constant.kind, DrawableKind::ColorStateList(_)) {
                self.update_color_list_bounds(bounds)?;
                return Ok(true);
            }
            if matches!(self.constant.kind, DrawableKind::LiveContainer(_)) {
                if let Some(index) = self.selected {
                    self.selector_child(index, self.animation.started_at)?
                        .lock()
                        .unwrap()
                        .set_bounds(bounds)?;
                }
                return Ok(true);
            }
            self.update_wrapped_bounds()?;
        }
        Ok(changed)
    }

    /// Sets alpha in the Android inclusive 0..=255 range.
    pub fn set_alpha(&mut self, alpha: u8) -> Result<bool, DrawableError> {
        if let DrawableKind::NativeShape(state) = &self.constant.kind {
            state.lock().unwrap().alpha = i32::from(alpha);
            self.invalidate_if(true);
            // The native return is the OUTSIDE-lock invalidation signal,
            // not ShapeDrawable's public (void) setter result. Its View/Parent
            // callback must run even when the stored alpha had the same value.
            return Ok(true);
        }
        #[cfg(any(feature = "owner_abi", native_framework_libcore))]
        if let DrawableKind::NativeImage(state)=&self.constant.kind {
            let patch=state.lock().unwrap().is_patch;
            let changed=self.image_local.as_mut().unwrap().set_alpha(i32::from(alpha),patch)?;
            self.invalidate_if(changed);
            return Ok(changed);
        }
        if matches!(self.constant.kind, DrawableKind::ColorStateList(_)) {
            return self.color_list_set_alpha(alpha);
        }
        if let Some(child) = self.animated_vector_child() {
            return child.lock().unwrap().set_alpha(alpha);
        }
        if let DrawableKind::NativeVector(state) = &self.constant.kind {
            let changed = state
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .set_alpha(f32::from(alpha) / 255.0)
                .expect("owned Vector tree is live");
            self.invalidate_if(changed);
            return Ok(changed);
        }
        if let DrawableKind::Color(state) = &self.constant.kind {
            let changed = {
                let mut state = state.lock().unwrap_or_else(|p| p.into_inner());
                let alpha = u32::from(alpha) + (u32::from(alpha) >> 7);
                let use_alpha = ((state.base_color >> 24) * alpha) >> 8;
                let use_color = (state.base_color & 0x00ff_ffff) | (use_alpha << 24);
                let changed = state.use_color != use_color;
                state.use_color = use_color;
                changed
            };
            self.invalidate_if(changed);
            return Ok(changed);
        }
        if matches!(self.constant.kind, DrawableKind::Wrapper { .. }) {
            return self
                .wrapped
                .as_mut()
                .map_or(Ok(false), |child| child.lock().unwrap().set_alpha(alpha));
        }
        let changed = self.alpha != alpha;
        self.alpha = alpha;
        self.invalidate_if(changed);
        Ok(changed)
    }

    /// DrawableWrapper reads child alpha, or 255 when its child is null.
    pub fn alpha(&self) -> u8 {
        if let DrawableKind::NativeShape(state) = &self.constant.kind {
            return state.lock().unwrap().alpha as u8;
        }
        #[cfg(any(feature = "owner_abi", native_framework_libcore))]
        if let Some(local)=&self.image_local{return local.alpha();}
        if let Some(child) = &self.color_list_child {
            return child.alpha();
        }
        if let Some(child) = self.animated_vector_child() {
            return child.lock().unwrap().alpha();
        }
        if let DrawableKind::NativeVector(state) = &self.constant.kind {
            let alpha = state
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .alpha()
                .expect("owned Vector tree is live");
            return ((alpha * 255.0) as i32) as u8;
        }
        if let DrawableKind::Color(state) = &self.constant.kind {
            return (state.lock().unwrap_or_else(|p| p.into_inner()).use_color >> 24) as u8;
        }
        if matches!(self.constant.kind, DrawableKind::Wrapper { .. }) {
            self.wrapped.as_ref().map_or(255, |child| child.lock().unwrap().alpha())
        } else {
            self.alpha
        }
    }

    /// Sets or clears a packed ARGB color filter; an explicit filter overrides tint.
    pub fn set_color_filter(&mut self, color: Option<u32>) -> bool {
        if matches!(self.constant.kind, DrawableKind::Wrapper { .. }) {
            return self
                .wrapped
                .as_mut()
                .map_or(false, |child| child.lock().unwrap().set_color_filter(color));
        }
        let changed = self.explicit_color_filter != color;
        self.explicit_color_filter = color;
        // ColorDrawable.setColorFilter only updates Paint; it does not invalidate itself.
        if !matches!(self.constant.kind, DrawableKind::Color(_)) {
            self.invalidate_if(changed);
        }
        changed
    }

    /// Sets or clears the stateful tint list.
    pub fn set_tint_colors(&mut self, entries: Vec<(Vec<i32>, u32)>) {
        if matches!(self.constant.kind, DrawableKind::Wrapper { .. }) {
            if let Some(child) = &mut self.wrapped {
                child.lock().unwrap().set_tint_colors(entries);
            }
            return;
        }
        self.tint = Some(ColorStateList::from_entries(&entries));
        if let DrawableKind::Color(state) = &self.constant.kind {
            state.lock().unwrap_or_else(|p| p.into_inner()).tint = self.tint.clone();
        }
        if let DrawableKind::Gradient(state) = &self.constant.kind {
            state.lock().unwrap_or_else(|p| p.into_inner()).tint = self.tint.clone();
            let state = state.lock().unwrap_or_else(|p| p.into_inner()).clone();
            // This setter has just replaced the list with from_entries' N
            // nonnull rows/N colours. Its query cannot encounter nullable or
            // short Parcel arrays; preserve this original infallible carrier.
            self.update_gradient_blend_filter(&state).expect("paired tint entry arrays");
        }
        self.invalidate_if(true);
    }

    /// Clears tint without affecting an explicit color filter.
    pub fn clear_tint(&mut self) {
        if matches!(self.constant.kind, DrawableKind::Wrapper { .. }) {
            if let Some(child) = &mut self.wrapped {
                child.lock().unwrap().clear_tint();
            }
            return;
        }
        let changed = self.tint.take().is_some();
        if let DrawableKind::Gradient(state) = &self.constant.kind {
            state.lock().unwrap_or_else(|p| p.into_inner()).tint = None;
            self._blend_filter = None;
            self.invalidate_if(true);
            return;
        }
        if let DrawableKind::Color(state) = &self.constant.kind {
            state.lock().unwrap_or_else(|p| p.into_inner()).tint = None;
            self.invalidate_if(true);
            return;
        }
        self.invalidate_if(changed);
    }

    /// Updates the current Android state set and runs selector/transition selection.
    pub fn set_state(&mut self, state: Vec<u32>) -> Result<bool, DrawableError> {
        self.set_state_reference(Some(crate::native_state_set::new_drawable_state(state)))
    }

    pub(crate) fn set_state_reference(&mut self, state_set: Option<crate::native_state_set::DrawableState>,
    ) -> Result<bool, DrawableError> {
        let equal = self.has_state(state_set.as_ref());
        if self.is_decoded_image()||matches!(self.constant.kind,
                DrawableKind::NativeShape(_) | DrawableKind::Color(_) | DrawableKind::Gradient(_)) {
            let (changed, invalidate) = self.background_set_state(state_set)?;
            self.invalidate_if(invalidate);
            return Ok(changed);
        }
        if matches!(self.constant.kind, DrawableKind::ColorStateList(_)) {
            if equal {
                return Ok(false);
            }
            self.state = state_set;
            return self.color_list_on_state_change();
        }
        if let Some(child) = self.animated_vector_child() {
            if equal {
                return Ok(false);
            }
            self.state = state_set;
            return child.lock().unwrap().set_state_reference(self.state.clone());
        }
        let changed = !equal;
        if matches!(self.constant.kind, DrawableKind::NativeVector(_)) {
            if !changed {
                return Ok(false);
            }
            self.state = state_set;
            if self.is_stateful()? {
                self.mutate()?;
            }
            let (changed, tint) = {
                let DrawableKind::NativeVector(state) = &self.constant.kind else { unreachable!() };
                let mut state = state.lock().unwrap();
                let state = state.as_mut().unwrap();
                (
                    state.on_state_change(self.state_values().as_deref())?,
                    state.properties.tint.is_some() && state.properties.blend_mode.is_some(),
                )
            };
            if tint {
                let DrawableKind::NativeVector(state) = &self.constant.kind else { unreachable!() };
                let properties = state.lock().unwrap().as_ref().unwrap().properties.clone();
                let state_set = self.state_values();
                self.vector_local
                    .get_mut()
                    .unwrap()
                    .update_filters(&properties, state_set.as_deref())?;
            }
            // VectorDrawable.onStateChange does not invalidateSelf.
            return Ok(changed || tint);
        }
        if matches!(self.constant.kind, DrawableKind::LiveContainer(_)) {
            if !changed {
                return Ok(false);
            }
            self.state = state_set;
            return self.selector_on_state_change(self.animation.started_at);
        }
        if changed
            && matches!(
                self.constant.kind,
                DrawableKind::Layer(_) | DrawableKind::Ripple(_)
            )
        {
            return Err(DrawableError::Invalid(
                "Layer/Ripple nonempty state propagation and activation are not attached"
                    .to_owned(),
            ));
        }
        if changed {
            self.state = state_set;
            if matches!(self.constant.kind, DrawableKind::Wrapper { .. }) {
                let changed = match &mut self.wrapped {
                    Some(child) if child.lock().unwrap().is_stateful()? => child.lock().unwrap().set_state_reference(self.state.clone())?,
                    _ => false,
                };
                if changed {
                    self.update_wrapped_bounds()?;
                }
                return Ok(changed);
            }
            self.reselect();
            self.invalidate_if(true);
        }
        Ok(changed)
    }

    /// Updates state using explicit caller uptime for animated-selector transition deadlines.
    pub fn set_state_at(
        &mut self,
        state: Vec<u32>,
        uptime_millis: u64,
    ) -> Result<bool, DrawableError> {
        self.animation.started_at = uptime_millis;
        let changed = self.set_state(state)?;
        if changed && self.animation.running {
            if let Some(callback) = self.callback.get() {
                callback.schedule(uptime_millis.saturating_add(16));
            }
        }
        Ok(changed)
    }

    /// Updates Drawable's signed integer level; 0..10000 is conventional, not enforced.
    pub fn set_level(&mut self, level: i32) -> Result<bool, DrawableError> {
        if let Some(child) = self.animated_vector_child() {
            if self.level == level {
                return Ok(false);
            }
            self.level = level;
            return child.lock().unwrap().set_level(level);
        }
        if matches!(
            self.constant.kind,
            DrawableKind::NativeVector(_) | DrawableKind::ColorStateList(_)
        ) {
            self.level = level;
            return Ok(false); // Drawable.onLevelChange is inherited.
        }
        let changed = self.level != level;
        if changed
            && matches!(
                self.constant.kind,
                DrawableKind::Layer(_) | DrawableKind::Ripple(_)
            )
        {
            return Err(DrawableError::Invalid(
                "Layer/Ripple changed-level owner is not attached".to_owned(),
            ));
        }
        if changed {
            self.level = level;
            if matches!(self.constant.kind, DrawableKind::LiveContainer(_)) {
                return match self.selected {
                    Some(index) => self
                        .selector_child(index, self.animation.started_at)?
                        .lock()
                        .unwrap()
                        .set_level(level),
                    None => Ok(false),
                };
            }
            if matches!(self.constant.kind, DrawableKind::Wrapper { .. }) {
                let changed = match &mut self.wrapped {
                    Some(child) => child.lock().unwrap().set_level(level)?,
                    None => false,
                };
                if self
                    .constant
                    .wrapper_snapshot()
                    .map_or(false, |state| matches!(state.kind, WrapperKind::Scale(_)))
                {
                    self.update_wrapped_bounds()?;
                    self.invalidate_if(true);
                    return Ok(true);
                }
                return Ok(changed);
            }
            self.reselect();
            self.invalidate_if(true);
        }
        Ok(changed)
    }

    /// Updates dithering through the original owner; Paint application remains draw-time.
    pub fn set_dither(&mut self, dither: bool) -> Result<(), DrawableError> {
        #[cfg(any(feature = "owner_abi", native_framework_libcore))]
        if let Some(local)=self.image_local.as_mut() {
            let changed=local.set_dither(dither)?;
            self.invalidate_if(changed);
            return Ok(());
        }
        if matches!(self.constant.kind, DrawableKind::NativeAnimatedVector(_)) {
            return Ok(());
        }
        match &self.constant.kind {
            DrawableKind::LiveContainer(state) => {
                let changed = {
                    let mut state = state.lock().unwrap();
                    let changed = state.dither != dither;
                    state.dither = dither;
                    changed
                };
                if changed {
                    if let Some(index) = self.selected {
                        self.selector_child(index, self.animation.started_at)?
                            .lock()
                            .unwrap()
                            .set_dither(dither)?;
                    }
                }
            }
            // These owners inherit Drawable's no-op, including DrawableWrapper.
            DrawableKind::Color(_)
            | DrawableKind::ColorStateList(_)
            | DrawableKind::NativeVector(_)
            | DrawableKind::Wrapper { .. } => {}
            DrawableKind::Gradient(state) => {
                let changed = {
                    let mut state = state.lock().unwrap_or_else(|p| p.into_inner());
                    let changed = state.dither != dither;
                    state.dither = dither;
                    changed
                };
                self.invalidate_if(changed);
            }
            DrawableKind::Layer(_) | DrawableKind::Ripple(_) => {
                let children = self.layer_state().lock().unwrap().children.clone();
                for child in children {
                    if let Some(child) = child.drawable {
                        child.lock().unwrap().set_dither(dither)?;
                    }
                }
            }
            _ => {
                return Err(DrawableError::Invalid(
                    "drawable dithering owner is not attached".to_owned(),
                ))
            }
        }
        Ok(())
    }

    /// Sets auto-mirroring only on owners that override Drawable's base no-op.
    pub fn set_auto_mirrored(&mut self, mirrored: bool) -> Result<(), DrawableError> {
        if matches!(self.constant.kind, DrawableKind::NativeAnimatedVector(_)) {
            return Ok(());
        }
        match &self.constant.kind {
            DrawableKind::NativeVector(state) => {
                let changed = {
                    let mut state = state.lock().unwrap();
                    let state = &mut state.as_mut().unwrap().properties;
                    let changed = state.auto_mirrored != mirrored;
                    state.auto_mirrored = mirrored;
                    changed
                };
                self.invalidate_if(changed);
            }
            DrawableKind::LiveContainer(state) => {
                let changed = {
                    let mut state = state.lock().unwrap();
                    let changed = state.auto_mirrored != mirrored;
                    state.auto_mirrored = mirrored;
                    changed
                };
                if changed {
                    if let Some(index) = self.selected {
                        self.selector_child(index, self.animation.started_at)?
                            .lock()
                            .unwrap()
                            .set_auto_mirrored(mirrored)?;
                    }
                }
            }
            DrawableKind::Color(_)
            | DrawableKind::ColorStateList(_)
            | DrawableKind::Gradient(_)
            | DrawableKind::Wrapper { .. } => {}
            DrawableKind::Layer(state) | DrawableKind::Ripple(state) => {
                let children = {
                    let mut state = state.lock().unwrap();
                    state.auto_mirrored = mirrored;
                    state.children.clone()
                };
                // LayerDrawable propagates even an unchanged value and does not invalidate.
                for child in children {
                    if let Some(child) = child.drawable {
                        child.lock().unwrap().set_auto_mirrored(mirrored)?;
                    }
                }
            }
            _ => {
                return Err(DrawableError::Invalid(
                    "drawable auto-mirroring owner is not attached".to_owned(),
                ))
            }
        }
        Ok(())
    }

    /// Applies the original owner visibility order; unported animation owners fail explicitly.
    pub fn set_visible(
        &mut self,
        visible: bool,
        _restart: bool,
        _uptime_millis: u64,
    ) -> Result<bool, DrawableError> {
        if let Some(child) = self.animated_vector_child() {
            // The uninitialized RT controller is neither infinite nor started.
            child
                .lock()
                .unwrap()
                .set_visible(visible, _restart, _uptime_millis)?;
            let changed = self.visible != visible;
            self.visible = visible;
            self.invalidate_if(changed);
            return Ok(changed);
        }
        if !matches!(
            self.constant.kind,
            DrawableKind::Color(_)
                | DrawableKind::ColorStateList(_)
                | DrawableKind::Gradient(_)
                | DrawableKind::Wrapper { .. }
                | DrawableKind::Layer(_)
                | DrawableKind::Ripple(_)
                | DrawableKind::LiveContainer(_)
                | DrawableKind::NativeVector(_)
                // Bitmap/NinePatch/Shape/Vector/ScrollBar/AnimatedImage Drawables do not
                // override setVisible; they use the base flag and invalidate below.
                | DrawableKind::Bitmap(_)
                | DrawableKind::NinePatch(_)
                | DrawableKind::NativeImage(_)
                | DrawableKind::NativeShape(_)
                | DrawableKind::Vector(_)
                | DrawableKind::ScrollBar
                | DrawableKind::AnimatedImage(_)
        ) {
            return Err(DrawableError::Invalid(
                "drawable visibility owner is not attached".to_owned(),
            ));
        }
        let changed = self.visible != visible;
        self.visible = visible;
        // Drawable.setVisible invalidates before any subclass child propagation.
        self.invalidate_if(changed);
        if matches!(self.constant.kind, DrawableKind::LiveContainer(_)) {
            if let Some(index) = self.selected {
                self.selector_child(index, _uptime_millis)?
                    .lock()
                    .unwrap()
                    .set_visible(visible, _restart, _uptime_millis)?;
            }
            return Ok(changed);
        }
        if matches!(self.constant.kind, DrawableKind::Wrapper { .. }) {
            let child_changed = match &mut self.wrapped {
                Some(child) => {
                    child.lock().unwrap().set_visible(visible, _restart, _uptime_millis)?
                }
                None => false,
            };
            return Ok(changed | child_changed);
        }
        if matches!(
            self.constant.kind,
            DrawableKind::Layer(_) | DrawableKind::Ripple(_)
        ) {
            let children = self.layer_state().lock().unwrap().children.clone();
            for child in children {
                if let Some(child) = child.drawable {
                    child
                        .lock()
                        .unwrap()
                        .set_visible(visible, _restart, _uptime_millis)?;
                }
            }
            if matches!(self.constant.kind, DrawableKind::Ripple(_)) {
                if !visible {
                    // No active ripple/background/sessions exist on the constructor path.
                    // clearHotspots -> cancelExitingRipples always requests a clean frame.
                    self.invalidate_if(true);
                } else if changed {
                    self.jump_to_current_state()?;
                }
            }
        }
        Ok(changed)
    }

    /// Jumps constructor-time children to their final state without starting an animation.
    pub fn jump_to_current_state(&mut self) -> Result<(), DrawableError> {
        // AnimatedVector inherits Drawable's no-op, not an RT animator end operation.
        if matches!(self.constant.kind, DrawableKind::NativeAnimatedVector(_)) {
            return Ok(());
        }
        match &self.constant.kind {
            DrawableKind::LiveContainer(_) => {
                if let Some(index) = self.selected {
                    self.selector_child(index, self.animation.started_at)?
                        .lock()
                        .unwrap()
                        .jump_to_current_state()?;
                }
            }
            DrawableKind::Color(_)
            | DrawableKind::ColorStateList(_)
            | DrawableKind::Gradient(_)
            | DrawableKind::NativeVector(_) => {}
            DrawableKind::Wrapper { .. } => {
                if let Some(child) = &mut self.wrapped {
                    child.lock().unwrap().jump_to_current_state()?;
                }
            }
            DrawableKind::Layer(_) | DrawableKind::Ripple(_) => {
                let children = self.layer_state().lock().unwrap().children.clone();
                for child in children {
                    if let Some(child) = child.drawable {
                        child.lock().unwrap().jump_to_current_state()?;
                    }
                }
                if matches!(self.constant.kind, DrawableKind::Ripple(_)) {
                    // The idle cancelExitingRipples branch invalidates even with zero entries.
                    self.invalidate_if(true);
                }
            }
            _ => {
                return Err(DrawableError::Invalid(
                    "drawable jumpToCurrentState owner is not attached".to_owned(),
                ))
            }
        }
        Ok(())
    }

    /// Sets layout direction used by auto-mirrored content.
    pub fn set_layout_rtl(&mut self, rtl: bool) -> bool {
        if let Some(child) = self.animated_vector_child() {
            let changed = self.layout_rtl != rtl;
            self.layout_rtl = rtl;
            return changed && child.lock().unwrap().set_layout_rtl(rtl);
        }
        let changed = self.layout_rtl != rtl;
        self.layout_rtl = rtl;
        if matches!(
            self.constant.kind,
            DrawableKind::NativeVector(_) | DrawableKind::ColorStateList(_)
        ) {
            return false;
        }
        if let DrawableKind::LiveContainer(state) = &self.constant.kind {
            if !changed {
                return false;
            }
            let children = state.lock().unwrap().children.clone();
            let mut selected_changed = false;
            for (index, child) in children.into_iter().enumerate() {
                if let container::ContainerChild::Live(child) = child {
                    let changed = child.lock().unwrap().set_layout_rtl(rtl);
                    if self.selected == Some(index) {
                        selected_changed = changed;
                    }
                }
            }
            state.lock().unwrap().layout_rtl = rtl;
            return selected_changed;
        }
        if matches!(self.constant.kind, DrawableKind::Wrapper { .. }) {
            return changed
                && self
                    .wrapped
                    .as_mut()
                    .map_or(false, |child| child.lock().unwrap().set_layout_rtl(rtl));
        }
        self.invalidate_if(changed);
        changed
    }

    /// Original base no-op and Ripple's constructor-time pending coordinates.
    /// Resident composite virtual calls use DrawableBorrow so no parent storage
    /// guard can cover a child callback or final child-source release.
    pub fn set_hotspot(&mut self, x: f32, y: f32) -> Result<(), DrawableError> {
        if let Some(child) = self.animated_vector_child() {
            return child.lock().unwrap().set_hotspot(x, y);
        }
        if matches!(self.constant.kind, DrawableKind::Wrapper { .. } | DrawableKind::PlainWrapper) {
            return self.wrapped.as_ref().map_or(Ok(()), |child| child.lock().unwrap().set_hotspot(x, y));
        }
        if matches!(self.constant.kind, DrawableKind::Ripple(_)) {
            self.hotspot = (x, y);
            // The current owner has no accepted active RippleForeground or
            // RippleBackground producer: nonempty activation still fails in
            // set_state_reference. Both original fields are null in this
            // constructor-time branch, so mHasPending is set after XY.
            self.has_pending_hotspot = true;
        }
        // Drawable.setHotspot accepts all float values and does not invalidate.
        // Active RippleForeground.move remains outside the represented state.
        Ok(())
    }

    /// Sets explicit ripple hotspot bounds.
    pub fn set_hotspot_bounds(&mut self, bounds: Rect) -> Result<(), DrawableError> {
        if matches!(self.constant.kind, DrawableKind::ColorStateList(_)) {
            return Ok(());
        }
        if let Some(child) = self.animated_vector_child() {
            return child.lock().unwrap().set_hotspot_bounds(bounds);
        }
        if matches!(self.constant.kind, DrawableKind::NativeVector(_)) {
            return Ok(());
        }
        if matches!(self.constant.kind, DrawableKind::Wrapper { .. }) {
            return self
                .wrapped
                .as_mut()
                .map_or(Ok(()), |child| {
                child.lock().unwrap().set_hotspot_bounds(bounds)
            });
        }
        if matches!(self.constant.kind,DrawableKind::Ripple(_)){
            self.hotspot_bounds=Some(bounds);
            #[cfg(any(feature = "owner_abi", native_framework_libcore))]{self.ripple_local.override_bounds=true;}
            // Original onHotspotBoundsChanged has no invalidateSelf or bounds
            // validation; its represented foreground/background/session lists are empty.
            return Ok(());
        }
        if bounds.right < bounds.left || bounds.bottom < bounds.top {
            return Err(DrawableError::Invalid(
                "hotspot bounds are inverted".to_owned(),
            ));
        }
        self.hotspot_bounds = Some(bounds);
        self.invalidate_if(matches!(self.constant.kind, DrawableKind::Ripple(_)));
        Ok(())
    }

    /// Starts an animatable drawable using caller uptime; no thread is created.
    pub fn start(&mut self, uptime_millis: u64) -> bool {
        if !self.visible || !self.is_animatable() || self.animation.running {
            return false;
        }
        self.animation.running = true;
        self.animation.started_at = uptime_millis;
        self.animation.frame = 0;
        self.invalidate_if(true);
        if let Some(callback) = self.callback.get() {
            callback.animation_started();
            callback.schedule(self.next_deadline(uptime_millis));
        }
        true
    }

    /// Starts a `TransitionDrawable` fade using API-34 duration semantics.
    #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
    pub fn start_transition(&mut self, duration_millis: u32, uptime_millis: u64) -> bool {
        if !matches!(self.constant.kind, DrawableKind::Transition { .. }) || !self.visible {
            return false;
        }
        self.animation.running = true;
        self.animation.reversed = false;
        self.animation.started_at = uptime_millis;
        self.animation.elapsed_millis = 0;
        self.animation.duration_millis = duration_millis;
        self.animation.frame = 0;
        self.invalidate_if(true);
        if let Some(callback) = self.callback.get() {
            callback.animation_started();
            callback.schedule(uptime_millis.saturating_add(16));
        }
        true
    }

    /// Reverses a `TransitionDrawable`, continuing from its current alpha.
    #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
    pub fn reverse_transition(&mut self, duration_millis: u32, uptime_millis: u64) -> bool {
        if !matches!(self.constant.kind, DrawableKind::Transition { .. }) || !self.visible {
            return false;
        }
        self.animation.reversed = !self.animation.reversed;
        self.animation.running = true;
        self.animation.started_at = uptime_millis;
        self.animation.elapsed_millis = 0;
        self.animation.duration_millis = duration_millis;
        self.invalidate_if(true);
        if let Some(callback) = self.callback.get() {
            callback.schedule(uptime_millis.saturating_add(16));
        }
        true
    }

    /// Resets a `TransitionDrawable` to its first layer.
    #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
    pub fn reset_transition(&mut self) -> bool {
        if !matches!(self.constant.kind, DrawableKind::Transition { .. }) {
            return false;
        }
        self.animation.running = false;
        self.animation.frame = 0;
        self.animation.elapsed_millis = 0;
        if let Some(callback) = self.callback.get() {
            callback.unschedule();
        }
        self.invalidate_if(true);
        true
    }

    /// Enables or disables `TransitionDrawable` cross-fade.
    #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
    pub fn set_transition_cross_fade(&mut self, enabled: bool) -> bool {
        if !matches!(self.constant.kind, DrawableKind::Transition { .. }) {
            return false;
        }
        let changed = self.transition_cross_fade != enabled;
        self.transition_cross_fade = enabled;
        self.invalidate_if(changed);
        changed
    }

    /// Stops animation and cancels the owner callback deadline.
    pub fn stop(&mut self) -> bool {
        let changed = self.animation.running;
        self.animation.running = false;
        if changed {
            if let Some(callback) = self.callback.get() {
                callback.unschedule();
            }
            self.invalidate_if(true);
        }
        changed
    }

    /// Advances the animation state machine to caller uptime and schedules the next deadline.
    pub fn advance_to(&mut self, uptime_millis: u64) -> bool {
        if !self.animation.running || uptime_millis < self.animation.started_at {
            return false;
        }
        let old = self.animation.frame;
        self.animation.elapsed_millis = uptime_millis - self.animation.started_at;
        match &self.constant.kind {
            DrawableKind::AnimationList { frames, one_shot } if !frames.is_empty() => {
                let total = frames
                    .iter()
                    .map(|(_, duration)| u64::from(*duration))
                    .sum::<u64>();
                if total == 0 {
                    self.animation.running = false;
                } else {
                    let elapsed = uptime_millis - self.animation.started_at;
                    if *one_shot && elapsed >= total {
                        self.animation.frame = frames.len() - 1;
                        self.animation.running = false;
                    } else {
                        let mut within = elapsed % total;
                        self.animation.frame = 0;
                        for (index, (_, duration)) in frames.iter().enumerate() {
                            if within < u64::from(*duration) {
                                self.animation.frame = index;
                                break;
                            }
                            within -= u64::from(*duration);
                        }
                    }
                }
            }
            DrawableKind::Wrapper { .. } => {
                if let Some(WrapperConstantState {
                    kind:
                        WrapperKind::AnimatedRotate {
                            frames, duration, ..
                        },
                    ..
                }) = self.constant.wrapper_snapshot()
                {
                    if frames > 0 && duration > 0 {
                        self.animation.frame =
                            ((uptime_millis - self.animation.started_at) / u64::from(duration)
                                % u64::from(frames)) as usize;
                    }
                }
            }
            #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
            DrawableKind::Transition { .. } => {
                let duration = self.animation.duration_millis;
                if duration == 0 {
                    self.animation.frame = if self.animation.reversed { 0 } else { 255 };
                    self.animation.running = false;
                } else {
                    let fraction =
                        (self.animation.elapsed_millis as f32 / duration as f32).clamp(0.0, 1.0);
                    let alpha = (fraction * 255.0).round() as usize;
                    self.animation.frame = if self.animation.reversed {
                        255 - alpha
                    } else {
                        alpha
                    };
                    if fraction >= 1.0 {
                        self.animation.running = false;
                    }
                }
            }
            DrawableKind::AnimatedVector {
                total_duration,
                infinite,
                ..
            } => {
                self.animation.frame = self.animation.frame.saturating_add(1);
                if !*infinite && self.animation.elapsed_millis >= u64::from(*total_duration) {
                    self.animation.running = false;
                }
            }
            DrawableKind::AnimatedImage(image) => {
                self.animation.frame = self.animation.frame.saturating_add(1);
                let plays = if image.repeat_count < 0 {
                    usize::MAX
                } else {
                    image.repeat_count as usize + 1
                };
                let total_frames = image.frame_durations.len().saturating_mul(plays);
                if self.animation.frame >= total_frames {
                    self.animation.frame = total_frames.saturating_sub(1);
                    self.animation.running = false;
                }
            }
            _ => self.animation.running = false,
        }
        let changed = old != self.animation.frame || !self.animation.running;
        self.invalidate_if(changed);
        if self.animation.running {
            if let Some(callback) = self.callback.get() {
                callback.schedule(self.next_deadline(uptime_millis));
            }
        } else if let Some(callback) = self.callback.get() {
            callback.unschedule();
            callback.animation_ended();
        }
        changed
    }

    /// Creates a private constant-state copy, preserving current instance properties.
    pub fn mutate(&mut self) -> Result<(), DrawableError> {
        if matches!(self.constant.kind, DrawableKind::ColorStateList(_)) {
            self.color_list_mutate();
            return Ok(());
        }
        if matches!(self.constant.kind, DrawableKind::NativeAnimatedVector(_)) {
            return self.animated_vector_mutate();
        }
        if self.mutated {
            if matches!(self.constant.kind, DrawableKind::Ripple(_)) {
                self.ripple_update_mask();
            }
            return Ok(());
        }
        if let DrawableKind::NativeVector(state) = &self.constant.kind {
            let copied = state
                .lock()
                .unwrap()
                .as_ref()
                .ok_or_else(|| {
                    DrawableError::Invalid("VectorDrawable tree is not constructed".to_owned())
                })?
                .copied()?;
            let mut constant = (*self.constant).clone();
            constant.kind = DrawableKind::NativeVector(Arc::new(Mutex::new(Some(copied))));
            self.constant = Arc::new(constant);
            self.mutated = true;
            return Ok(());
        }
        if matches!(self.constant.kind, DrawableKind::LiveContainer(_)) {
            self.selector_initialize(None, self.animation.started_at, true)?;
            self.mutated = true;
            return Ok(());
        }
        if matches!(
            self.constant.kind,
            DrawableKind::Layer(_) | DrawableKind::Ripple(_)
        ) {
            self.layer_initialize(None, self.animation.started_at, false)?;
            let children = self.layer_state().lock().unwrap().children.clone();
            for child in children {
                if let Some(child) = child.drawable {
                    child.lock().unwrap().mutate()?;
                }
            }
            self.mutated = true;
            if matches!(self.constant.kind, DrawableKind::Ripple(_)) {
                self.ripple_update_mask();
            }
            return Ok(());
        }
        let mut copy = (*self.constant).clone();
        #[cfg(any(feature = "owner_abi", native_framework_libcore))]
        if let DrawableKind::NativeImage(shared)=&self.constant.kind {
            let state=shared.lock().unwrap().copied()?;
            if !state.is_patch{self.image_local.as_mut().unwrap().paint=state.paint.clone();}
            copy.kind=DrawableKind::NativeImage(Arc::new(Mutex::new(state)));
        }
        if let DrawableKind::Color(state) = &self.constant.kind {
            copy.kind = DrawableKind::Color(Arc::new(Mutex::new(
                state.lock().unwrap_or_else(|p| p.into_inner()).clone(),
            )));
        }
        if let DrawableKind::Gradient(state) = &self.constant.kind {
            // Vecs are copied; ColorStateList handles retain the original shared owner.
            copy.kind = DrawableKind::Gradient(Arc::new(Mutex::new(
                state.lock().unwrap_or_else(|p| p.into_inner()).copied(),
            )));
        }
        if let Some(wrapper) = self.constant.wrapper_snapshot() {
            copy.kind = DrawableKind::Wrapper {
                state: Arc::new(Mutex::new(wrapper.copied(wrapper.base.density))),
            };
        }
        self.constant = Arc::new(copy);
        if matches!(self.constant.kind, DrawableKind::Gradient(_)) {
            self.gradient_update("finish")?;
        }
        if let DrawableKind::Wrapper { state } = &self.constant.kind {
            let child_state = if let Some(child) = &mut self.wrapped {
                let mut child = child.lock().unwrap();
                child.mutate()?;
                child.constant_state()?
            } else {
                None
            };
            state.lock().unwrap_or_else(|p| p.into_inner()).child = child_state;
        }
        self.mutated = true;
        Ok(())
    }

    /// Clears mutation bookkeeping recursively on the original wrapper child, as preloading does.
    pub fn clear_mutated(&mut self) {
        if matches!(self.constant.kind, DrawableKind::NativeAnimatedVector(_)) {
            let state = self.animated_vector_state();
            let child = state.lock().unwrap().as_ref().unwrap().vector.clone();
            child.lock().unwrap().clear_mutated();
        }
        if matches!(self.constant.kind, DrawableKind::LiveContainer(_)) {
            self.selector_clear_mutated();
        }
        if matches!(
            self.constant.kind,
            DrawableKind::Layer(_) | DrawableKind::Ripple(_)
        ) {
            let children = self.layer_state().lock().unwrap().children.clone();
            for child in children {
                if let Some(child) = child.drawable {
                    child.lock().unwrap().clear_mutated();
                }
            }
        }
        if let Some(child) = &mut self.wrapped {
            child.lock().unwrap().clear_mutated();
        }
        self.mutated = false;
    }

    /// Draws software ARGB_8888 pixels into the exact current bounds.
    #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
    pub fn draw_argb8888(&self) -> Result<Vec<u8>, DrawableError> {
        super::render::draw(self, false).map(|result| result.argb8888)
    }

    /// Draws software pixels and encodes them as lossless PNG (maximum zlib compression).
    #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
    pub fn draw_png_quality_100(&self) -> Result<Vec<u8>, DrawableError> {
        super::render::draw(self, true).map(|result| result.png)
    }

    /// Draws once and returns dimensions, ARGB_8888 pixels, and lossless PNG.
    #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
    pub fn render(&self) -> Result<super::RenderedDrawable, DrawableError> {
        super::render::draw(self, true)
    }

    // Original Animatable membership is independent of the legacy animation executor below.
    // In particular TransitionDrawable does not implement Animatable.
    pub(crate) fn implements_animatable(&self) -> bool {
        if let DrawableKind::LiveContainer(state) = &self.constant.kind {
            return matches!(
                state.lock().unwrap().selection,
                container::ContainerSelection::AnimationScaleList(_)
            );
        }
        matches!(
            self.constant.kind,
            DrawableKind::NativeAnimatedVector(_)
                | DrawableKind::AnimatedVector { .. }
                | DrawableKind::AnimatedImage(_)
                | DrawableKind::AnimationList { .. }
        ) || self.constant.wrapper_snapshot().map_or(false, |state| {
            matches!(state.kind, WrapperKind::AnimatedRotate { .. })
        })
    }

    fn is_animatable(&self) -> bool {
        let animated = match self.constant.kind {
            DrawableKind::AnimatedImage(_)
                | DrawableKind::AnimatedVector { .. }
                | DrawableKind::AnimationList { .. } => true,
            #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
            DrawableKind::Transition { .. } => true,
            _ => false,
        };
        animated || self.constant.wrapper_snapshot().map_or(false, |state| {
            matches!(state.kind, WrapperKind::AnimatedRotate { .. })
        })
    }

    fn next_deadline(&self, now: u64) -> u64 {
        let delay = match &self.constant.kind {
            DrawableKind::AnimationList { frames, .. } => frames
                .get(self.animation.frame)
                .map_or(16, |(_, duration)| (*duration).max(1)),
            DrawableKind::Wrapper { .. } => {
                self.constant
                    .wrapper_snapshot()
                    .map_or(16, |state| match state.kind {
                        WrapperKind::AnimatedRotate { duration, .. } => duration.max(1),
                        _ => 16,
                    })
            }
            DrawableKind::AnimatedImage(image) => image
                .frame_durations
                .get(self.animation.frame % image.frame_durations.len().max(1))
                .copied()
                .unwrap_or(16)
                .max(1),
            DrawableKind::AnimatedVector { total_duration, .. } => (*total_duration).min(16).max(1),
            _ => 16,
        };
        now.saturating_add(u64::from(delay))
    }

    fn reselect(&mut self) {
        self.selected = match &self.constant.kind {
            DrawableKind::LevelList { items } => items
                .iter()
                .position(|item| self.level >= item.min_level && self.level <= item.max_level),
            DrawableKind::AnimationList { frames, .. } => {
                (!frames.is_empty()).then_some(self.animation.frame.min(frames.len() - 1))
            }
            _ => None,
        };
    }

    fn invalidate_if(&self, condition: bool) {
        if condition {
            if let Some(callback) = self.callback.get() {
                callback.invalidate();
            }
        }
    }
}

pub(crate) fn state_spec_matches(spec: &[i32], state: Option<&[u32]>) -> bool {
    crate::native_state_set::matches(spec, state)
}
