// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0


#[cfg(native_framework_libcore)]
use crate::native_system_properties;
#[cfg(native_framework_libcore)]
use crate::native_system;
#[cfg(not(native_framework_libcore))]
use native_system_sdk as native_system;

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{Transformation, scale::Scale};
use native_core_libart::native_close_guard as guard;
use native_handler_runtime::CallbackFailure;
use crate::native_interpolator_owner::SharedInterpolator as Interpolator;
use std::sync::{Arc, Mutex};

// Original NoImagePreloadHolder: read this process property only at the first
// started transformation, not in ProgressBar/AlphaAnimation construction.
static USE_CLOSEGUARD: std::sync::OnceLock<Result<bool, CallbackFailure>> =
    std::sync::OnceLock::new();

fn use_closeguard() -> Result<bool, CallbackFailure> {
    USE_CLOSEGUARD.get_or_init(|| native_system_properties::get_boolean(
        "log.closeguard.Animation", false).map_err(CallbackFailure::new))
        .as_ref().copied().map_err(Clone::clone)
}


#[derive(Clone)]
struct Fields {
    ended: bool,
    started: bool,
    cycle_flip: bool,
    _initialized: bool,
    fill_before: bool,
    fill_after: bool,
    fill_enabled: bool,
    start_time: i64,
    start_offset: i64,
    duration: i64,
    scale_factor: f32,
    repeat_count: i32,
    repeated: i32,
    repeat_mode: i32,
    interpolator: Option<Interpolator>,
    more: bool,
    one_more_time: bool,
    previous_region: [f32; 4],
    // These original field objects are constructed even though ProgressBar
    // never calls Animation.getInvalidateRegion/initializeInvalidateRegion.
    _region: [f32; 4],
    z_adjustment: i32,
    backdrop_color: i32,
    show_wallpaper: bool,
    has_rounded_corners: bool,
    show_backdrop: bool,
}

/// Original Animation size description: absolute, relative-to-self or parent.
#[derive(Clone, Copy, Default)]
pub struct Description {
    /// Original ABSOLUTE=0, RELATIVE_TO_SELF=1, RELATIVE_TO_PARENT=2.
    pub kind: i32,
    /// Original unscaled float value, decoded by TypedValue's shared owner.
    pub value: f32,
}
impl Description {
    pub(super) fn resolve(self, size: i32, parent: i32) -> f32 {
        match self.kind { 1 => size as f32 * self.value,
            2 => parent as f32 * self.value, _ => self.value }
    }
}

#[derive(Clone)]
struct Translate {
    descriptions: [Description; 4],
    deltas: [f32; 4],
    width: i32,
    parent_width: i32,
}
#[derive(Clone)]
struct Extend {
    descriptions: [Description; 8],
    from_insets: [i32; 4],
    to_insets: [i32; 4],
}

#[derive(Clone, Copy, Default)]
struct Rotate {
    degrees: [f32; 2],
    pivots: [Description; 2],
    resolved_pivots: [f32; 2],
}
struct Set {
    flags: i32,
    children: Vec<Arc<Animation>>,
    temp: Option<Arc<Transformation>>,
    stored_offsets: Option<Arc<Mutex<Vec<i64>>>>,
    last_end: i64,
}
enum Kind { Alpha(f32, f32), Translate(Translate), Scale(Scale), Rotate(Rotate), Extend(Extend), Set(Set) }

/// Actual XML subclasses currently required by the selected Framework resource.
#[derive(Clone, Copy)]
pub enum XmlAnimationKind {
    /// Original AlphaAnimation.
    Alpha,
    /// Original TranslateAnimation.
    Translate,
    /// Original ScaleAnimation.
    Scale,
    /// Original RotateAnimation.
    Rotate,
    /// Original ExtendAnimation.
    Extend,
    /// Original AnimationSet.
    Set,
}

/// Same Animation superclass state used by ProgressBar and XML animations.
/// No listener-registration issuer is published by this finite platform surface;
/// its original listener/handler remain null. WM's animator callbacks are separate.
pub struct Animation {
    fields: Mutex<Fields>,
    _transformation: Transformation,
    previous_transformation: Transformation,
    guard: Arc<guard::CloseGuard>,
    kind: Mutex<Kind>,
}

impl Animation {
    /// The Android class of this animation for the WMS animation trace.
    pub fn class_name(&self) -> &'static str {
        match &*self.kind.lock().unwrap_or_else(std::sync::PoisonError::into_inner) {
            Kind::Alpha(..) => "android.view.animation.AlphaAnimation",
            Kind::Translate(..) => "android.view.animation.TranslateAnimation",
            Kind::Scale(..) => "android.view.animation.ScaleAnimation",
            Kind::Rotate(..) => "android.view.animation.RotateAnimation",
            Kind::Extend(..) => "android.view.animation.ExtendAnimation",
            Kind::Set(..) => "android.view.animation.AnimationSet",
        }
    }

    /// Original Animation field objects/CloseGuard/default interpolator precede
    /// the subclass's two alpha field assignments.
    pub(in crate::native_view_animation) fn alpha_value(from_alpha: f32, to_alpha: f32) -> Self {
        Self::new(Kind::Alpha(from_alpha, to_alpha), true)
    }

    pub(in crate::native_view_animation) fn scale_value(scale: Scale) -> Self { Self::new(Kind::Scale(scale), true) }

    fn new(kind: Kind, ensure: bool) -> Self {
        let transformation = Transformation::new();
        let previous_transformation = Transformation::new();
        let guard = Arc::new(guard::CloseGuard::get());
        let interpolator = ensure.then(crate::native_interpolator_owner::shared_accelerate_decelerate);
        Self { fields: Mutex::new(Fields { ended: false, started: false,
            cycle_flip: false, _initialized: false, fill_before: true,
            fill_after: false, fill_enabled: false, start_time: -1,
            start_offset: 0, duration: 0, scale_factor: 1.0, repeat_count: 0, repeated: 0,
            repeat_mode: 1, interpolator, more: true, one_more_time: true,
            previous_region: [0.0; 4], _region: [0.0; 4], z_adjustment: 0,
            backdrop_color: 0, show_wallpaper: false, has_rounded_corners: false,
            show_backdrop: false }),
            _transformation: transformation, previous_transformation, guard,
            kind: Mutex::new(kind) }
    }

    /// Original field objects precede XML reads. Its default interpolator is
    /// ensured only after the XML superclass's optional resource load.
    pub fn new_xml(kind: XmlAnimationKind) -> Arc<Self> {
        Arc::new(Self::new(match kind {
            XmlAnimationKind::Alpha => Kind::Alpha(0.0, 0.0),
            XmlAnimationKind::Translate => Kind::Translate(Translate {
                descriptions: [Description::default(); 4], deltas: [0.0; 4], width: 0, parent_width: 0 }),
            XmlAnimationKind::Scale => Kind::Scale(Scale::default()),
            XmlAnimationKind::Rotate => Kind::Rotate(Rotate::default()),
            XmlAnimationKind::Extend => Kind::Extend(Extend {
                descriptions: [Description::default(); 8], from_insets: [0; 4], to_insets: [0; 4] }),
            XmlAnimationKind::Set => Kind::Set(Set { flags: 0, children: Vec::new(),
                temp: None, stored_offsets: None, last_end: 0 }),
        }, false))
    }

    /// ScaleAnimation's final Resources assignment occurs after XML super returns.
    pub fn set_scale_resources(&self, resources: Option<native_system_resources_client::Resources>) {
        let resources = resources.map(Arc::new);
        let retired = match &mut *self.kind.lock().unwrap() {
            Kind::Scale(scale) => std::mem::replace(&mut scale.resources, resources),
            _ => None,
        };
        drop(retired);
    }
    /// Original one peekValue, zero float assignment, then FLOAT or raw type/data store.
    pub fn set_scale_xml_value(&self, index: usize, value: Option<(u32, u32)>) {
        if let Kind::Scale(scale) = &mut *self.kind.lock().unwrap() {
            scale.values[index] = 0.0;
            if let Some((kind, data)) = value {
                if kind == 4 { scale.values[index] = f32::from_bits(data); }
                else { scale.types[index] = kind; scale.data[index] = data; }
            }
        }
    }
    /// Original pivot Description store, preserving x then y constructor reads.
    pub fn set_scale_xml_pivot(&self, index: usize, pivot: Description) {
        if let Kind::Scale(scale) = &mut *self.kind.lock().unwrap() { scale.pivots[index] = pivot; }
    }
    /// Normal-only TypedArray.recycle precedes initializePivotPoint.
    pub fn finish_scale_xml(&self) {
        if let Kind::Scale(scale) = &mut *self.kind.lock().unwrap() { scale.initialize_pivot_point(); }
    }

    /// Original RotateAnimation's XML fields are written by the subclass, after Animation.
    pub fn set_rotate_xml_degrees(&self, index: usize, degrees: f32) {
        if let Kind::Rotate(rotate) = &mut *self.kind.lock().unwrap() { rotate.degrees[index] = degrees; }
    }

    /// Stores the original pivot description before TypedArray.recycle.
    pub fn set_rotate_xml_pivot(&self, index: usize, pivot: Description) {
        if let Kind::Rotate(rotate) = &mut *self.kind.lock().unwrap() { rotate.pivots[index] = pivot; }
    }

    /// The constructor resolves only absolute pivots. Relative values wait for initialize.
    pub fn finish_rotate_xml(&self) {
        if let Kind::Rotate(rotate) = &mut *self.kind.lock().unwrap() {
            for (resolved, pivot) in rotate.resolved_pivots.iter_mut().zip(rotate.pivots) {
                if pivot.kind == 0 { *resolved = pivot.value; }
            }
        }
    }

    /// AlphaAnimation's two fields are assigned only after its XML superclass returns.
    pub fn set_alpha_values(&self, from: f32, to: f32) {
        if let Kind::Alpha(old_from, old_to) = &mut *self.kind.lock().unwrap() {
            *old_from = from; *old_to = to;
        }
    }
    /// TranslateAnimation's four original descriptions, in fromX/toX/fromY/toY order.
    pub fn set_translate_descriptions(&self, descriptions: [Description; 4]) {
        if let Kind::Translate(t) = &mut *self.kind.lock().unwrap() { t.descriptions = descriptions; }
    }
    /// ExtendAnimation's eight original descriptions, in from(L,T,R,B) then to(L,T,R,B) order.
    pub fn set_extend_descriptions(&self, descriptions: [Description; 8]) {
        if let Kind::Extend(e) = &mut *self.kind.lock().unwrap() { e.descriptions = descriptions; }
    }
    /// AnimationSet's field initializers run after the XML superclass returns,
    /// before its second TypedArray acquisition. Super's virtual-setter flags
    /// are reset by the original explicit mFlags=0 initializer.
    pub fn initialize_xml_set_fields(&self) {
        if let Kind::Set(s) = &mut *self.kind.lock().unwrap() { s.flags = 0; }
        let temp = Arc::new(Transformation::new());
        if let Kind::Set(s) = &mut *self.kind.lock().unwrap() {
            s.temp = Some(temp);
        }
    }
    /// AnimationSet's constructor share flag/init and target-SDK XML flags.
    pub fn finish_xml_set(&self, share: bool, explicit_flags: i32) {
        if let Kind::Set(s) = &mut *self.kind.lock().unwrap() {
            s.flags = explicit_flags | if share { 16 } else { 0 };
        }
        self.fields.lock().unwrap().start_time = 0;
    }

    /// Original reset does not clear started/ended/startTime or close the guard.
    pub fn reset(&self) {
        self.fields.lock().unwrap().previous_region = [0.0; 4];
        self.previous_transformation.clear();
        let mut fields = self.fields.lock().unwrap();
        fields._initialized = false;
        fields.cycle_flip = false;
        fields.repeated = 0;
        fields.more = true;
        fields.one_more_time = true;
        // The original listenerHandler stays null for the selected typed issuers.
        drop(fields);
        let restore = match &*self.kind.lock().unwrap() {
            Kind::Set(s) => s.stored_offsets.as_ref().map(|offsets| (s.children.clone(), offsets.clone())),
            _ => None,
        };
        if let Some((children, offsets)) = restore {
            let values = offsets.lock().unwrap().clone();
            for (child, offset) in children.iter().zip(values) { child.set_start_offset(offset); }
        }
    }

    /// Original setRepeatMode stores the supplied value without validation.
    pub fn set_repeat_mode(&self, value: i32) {
        self.set_flag(4); self.fields.lock().unwrap().repeat_mode = value;
    }

    /// Original negative repeat counts are normalized to INFINITE (-1).
    pub fn set_repeat_count(&self, value: i32) {
        self.fields.lock().unwrap().repeat_count = if value < 0 { -1 } else { value };
    }

    /// Original negative-duration exception occurs before duration is changed.
    pub fn set_duration(&self, value: i64) -> Result<(), CallbackFailure> {
        self.set_flag(32);
        if value < 0 {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"Animation duration cannot be negative".to_utf16_vec())));
        }
        self.fields.lock().unwrap().duration = value;
        if let Kind::Set(s) = &mut *self.kind.lock().unwrap() {
            s.last_end = self.fields.lock().unwrap().start_offset.wrapping_add(value);
        }
        Ok(())
    }

    /// Keeps the exact original shared Interpolator, not a local curve copy.
    pub fn set_interpolator(&self, value: Interpolator) {
        let old = self.fields.lock().unwrap().interpolator.replace(value);
        drop(old);
    }

    /// Same original ensureInterpolator after the optional XML resource return.
    pub fn ensure_interpolator(&self) {
        if self.fields.lock().unwrap().interpolator.is_none() {
            self.set_interpolator(crate::native_interpolator_owner::shared_accelerate_decelerate());
        }
    }

    /// Original setStartTime resets the cycle but not oneMoreTime or CloseGuard.
    pub fn set_start_time(&self, value: i64) {
        let mut fields = self.fields.lock().unwrap();
        fields.start_time = value;
        fields.started = false;
        fields.ended = false;
        fields.cycle_flip = false;
        fields.repeated = 0;
        fields.more = true;
        drop(fields);
        if let Some(children) = self.children() {
            for child in children { child.set_start_time(value); }
        }
    }

    /// Original three-argument getTransformation assigns mScaleFactor then calls
    /// the same virtual timing path. Reset/initialize do not reset this field.
    pub fn get_transformation_scaled(&self, time: i64, output: &Transformation, scale: f32)
        -> Result<bool, CallbackFailure> {
        self.fields.lock().unwrap().scale_factor = scale;
        self.get_transformation(time, output)
    }
    /// Original protected scale factor, copied by clone with the other scalar fields.
    pub fn scale_factor(&self) -> f32 { self.fields.lock().unwrap().scale_factor }

    /// Original time/cycle machine and AlphaAnimation.applyTransformation.
    /// Storage loans end before interpolation/CloseGuard/output calls. The
    /// receiver and output are the exact private ProgressBar field objects.
    pub fn get_transformation(&self, current_time: i64, output: &Transformation)
        -> Result<bool, CallbackFailure> {
        if let Some((children, temp)) = self.set_parts() {
            output.clear();
            let (mut more, mut started, mut ended) = (false, false, true);
            for child in children.iter().rev() {
                temp.clear();
                more = child.get_transformation_scaled(current_time, &temp, self.scale_factor())? || more;
                output.compose(&temp);
                started = started || child.has_started();
                ended = child.has_ended() && ended;
            }
            let mut f = self.fields.lock().unwrap();
            if started && !f.started { f.started = true; }
            if ended != f.ended { f.ended = ended; }
            return Ok(more);
        }
        let (start, offset, duration) = {
            let mut fields = self.fields.lock().unwrap();
            if fields.start_time == -1 { fields.start_time = current_time; }
            (fields.start_time, fields.start_offset, fields.duration)
        };
        let mut normalized = if duration != 0 {
            current_time.wrapping_sub(start.wrapping_add(offset)) as f32 / duration as f32
        } else if current_time < start { 0.0 } else { 1.0 };
        let expired = normalized >= 1.0 || self.fields.lock().unwrap().start_time == i64::MIN;
        self.fields.lock().unwrap().more = !expired;
        if !self.fields.lock().unwrap().fill_enabled { normalized = clamp(normalized); }
        let before = normalized >= 0.0 || self.fields.lock().unwrap().fill_before;
        if before && (normalized <= 1.0 || self.fields.lock().unwrap().fill_after) {
            if !self.fields.lock().unwrap().started {
                // fireAnimationStart has no listener for the actual issuer.
                self.fields.lock().unwrap().started = true;
                if use_closeguard()? {
                    if let Err(status) = self.guard.open_literal(
                        guard::Closer::AnimationFinish, None,
                    ) {
                        return Err(if status == -12 { native_throwable_sdk::out_of_memory_failure() }
                            else { CallbackFailure::new(std::io::Error::from_raw_os_error(-status)) });
                    }
                }
            }
            if self.fields.lock().unwrap().fill_enabled { normalized = clamp(normalized); }
            if self.fields.lock().unwrap().cycle_flip { normalized = 1.0 - normalized; }
            let interpolator = self.fields.lock().unwrap().interpolator.clone()
                .expect("completed original Animation constructor");
            let interpolated = interpolator.get_interpolation(normalized);
            self.apply_transformation(interpolated, output);
        }
        if expired {
            let finish = {
                let fields = self.fields.lock().unwrap();
                fields.repeat_count == fields.repeated || fields.start_time == i64::MIN
            };
            if finish {
                let ended = self.fields.lock().unwrap().ended;
                if !ended {
                    self.fields.lock().unwrap().ended = true;
                    self.guard.close();
                    // fireAnimationEnd has the original null listener.
                }
            } else {
                let mut fields = self.fields.lock().unwrap();
                if fields.repeat_count > 0 { fields.repeated = fields.repeated.wrapping_add(1); }
                if fields.repeat_mode == 2 { fields.cycle_flip = !fields.cycle_flip; }
                fields.start_time = -1;
                fields.more = true;
                // fireAnimationRepeat likewise has no published listener.
            }
        }
        let mut fields = self.fields.lock().unwrap();
        if !fields.more && fields.one_more_time {
            fields.one_more_time = false;
            return Ok(true);
        }
        Ok(fields.more)
    }

    fn set_flag(&self, flag: i32) {
        if let Kind::Set(s) = &mut *self.kind.lock().unwrap() { s.flags |= flag; }
    }

    /// Original unvalidated fill/repeat/start-offset field assignments.
    pub fn set_fill_enabled(&self, value: bool) { self.fields.lock().unwrap().fill_enabled = value; }
    /// AnimationSet records this property's explicit propagation bit.
    pub fn set_fill_before(&self, value: bool) {
        self.set_flag(2); self.fields.lock().unwrap().fill_before = value;
    }
    /// AnimationSet records this property's explicit propagation bit.
    pub fn set_fill_after(&self, value: bool) {
        self.set_flag(1); self.fields.lock().unwrap().fill_after = value;
    }
    /// Original long offset; negative values are not rejected.
    pub fn set_start_offset(&self, value: i64) {
        self.set_flag(8); self.fields.lock().unwrap().start_offset = value;
    }
    /// Original setZAdjustment field.
    pub fn set_z_adjustment(&self, value: i32) { self.fields.lock().unwrap().z_adjustment = value; }
    /// Original backdrop color (distinct from deprecated no-op setBackgroundColor).
    pub fn set_backdrop_color(&self, value: i32) { self.fields.lock().unwrap().backdrop_color = value; }
    /// Original show-wallpaper field.
    pub fn set_show_wallpaper(&self, value: bool) { self.fields.lock().unwrap().show_wallpaper = value; }
    /// Original rounded-corners metadata.
    pub fn set_has_rounded_corners(&self, value: bool) { self.fields.lock().unwrap().has_rounded_corners = value; }
    /// Original show-backdrop field.
    pub fn set_show_backdrop(&self, value: bool) { self.fields.lock().unwrap().show_backdrop = value; }
    /// Original metadata getters read this object, not a selected-resource table.
    pub fn z_adjustment(&self) -> i32 { self.fields.lock().unwrap().z_adjustment }
    /// Same original backdrop color.
    pub fn backdrop_color(&self) -> i32 { self.fields.lock().unwrap().backdrop_color }
    /// Same original wallpaper flag.
    pub fn show_wallpaper(&self) -> bool { self.fields.lock().unwrap().show_wallpaper }
    /// Same original rounded corners flag, including AnimationSet's own base field.
    pub fn has_rounded_corners(&self) -> bool { self.fields.lock().unwrap().has_rounded_corners }
    /// Same original show-backdrop flag.
    pub fn show_backdrop(&self) -> bool { self.fields.lock().unwrap().show_backdrop }
    /// Base Alpha/Translate/Scale do not extend bounds; Extend checks negative fromInsets; Set queries children.
    pub fn has_extension(&self) -> bool {
        let children = match &*self.kind.lock().unwrap() {
            Kind::Extend(e) => return e.from_insets.iter().any(|&v| v < 0),
            Kind::Set(s) => s.children.clone(),
            _ => return false,
        };
        children.iter().any(|child| child.has_extension())
    }
    /// Original mStarted/mEnded state after the most recent real transformation.
    pub fn has_started(&self) -> bool { self.fields.lock().unwrap().started }
    /// Original hasEnded.
    pub fn has_ended(&self) -> bool { self.fields.lock().unwrap().ended }
    /// Original startOffset, including offsets installed by AnimationSet.initialize.
    pub fn start_offset(&self) -> i64 { self.fields.lock().unwrap().start_offset }
    /// AnimationSet without an explicit duration returns max child duration, not hint.
    pub fn duration(&self) -> i64 {
        let children = match &*self.kind.lock().unwrap() {
            Kind::Set(s) if s.flags & 32 == 0 => Some(s.children.clone()), _ => None,
        };
        children.map_or_else(|| self.fields.lock().unwrap().duration,
            |children| children.iter().fold(0, |max, child| max.max(child.duration())))
    }
    /// Same owner curve used by the real animation and status-bar offset search.
    pub fn interpolation(&self, input: f32) -> f32 {
        self.interpolator().get_interpolation(input)
    }
    /// Original getInterpolator. Retain only the curve when the Animation is temporary.
    pub fn interpolator(&self) -> Interpolator {
        self.fields.lock().unwrap().interpolator.clone()
            .expect("completed original Animation constructor")
    }
    /// Direct children only; never flatten nested Sets for status-bar selection.
    pub fn children(&self) -> Option<Vec<Arc<Self>>> {
        match &*self.kind.lock().unwrap() { Kind::Set(s) => Some(s.children.clone()), _ => None }
    }
    fn set_parts(&self) -> Option<(Vec<Arc<Self>>, Arc<Transformation>)> {
        match &*self.kind.lock().unwrap() { Kind::Set(s) =>
            Some((s.children.clone(), s.temp.as_ref().expect("completed AnimationSet constructor").clone())), _ => None }
    }
    /// Same Set child insertion and duration/flags prefix, preserving list order.
    pub fn add_animation(&self, animation: Arc<Self>) {
        let (matrix, bounds) = {
            let kind = animation.kind.lock().unwrap();
            match &*kind {
                Kind::Alpha(..) => (false, false),
                Kind::Extend(..) => (false, true),
                Kind::Translate(..) | Kind::Scale(..) | Kind::Rotate(..) => (true, true),
                Kind::Set(s) => (s.flags & 64 != 0, s.flags & 128 != 0),
            }
        };
        let end = animation.start_offset().wrapping_add(animation.duration());
        let mut kind = self.kind.lock().unwrap();
        if let Kind::Set(s) = &mut *kind {
            s.children.push(animation);
            if matrix { s.flags |= 64; }
            if bounds { s.flags |= 128; }
            let mut f = self.fields.lock().unwrap();
            if s.flags & 32 != 0 { s.last_end = f.start_offset.wrapping_add(f.duration); }
            else if s.children.len() == 1 {
                f.duration = end; s.last_end = f.start_offset.wrapping_add(f.duration);
            } else {
                s.last_end = s.last_end.max(f.start_offset.wrapping_add(end));
                f.duration = s.last_end.wrapping_sub(f.start_offset);
            }
        }
    }

    /// Original duration restriction, then Set children in insertion order.
    pub fn restrict_duration(&self, maximum: i64) -> Result<(), CallbackFailure> {
        {
            let mut f = self.fields.lock().unwrap();
            if f.start_offset > maximum {
                f.start_offset = maximum; f.duration = 0; f.repeat_count = 0;
            } else {
                let mut dur = f.duration.wrapping_add(f.start_offset);
                if dur > maximum { f.duration = maximum.wrapping_sub(f.start_offset); dur = maximum; }
                if f.duration <= 0 { f.duration = 0; f.repeat_count = 0; }
                else if f.repeat_count < 0 || i64::from(f.repeat_count) > maximum
                    || dur.wrapping_mul(i64::from(f.repeat_count)) > maximum {
                    if dur == 0 {
                        drop(f);
                        return Err(native_throwable_sdk::arithmetic_message(Some(
                            &"/ by zero".to_utf16_vec())));
                    }
                    f.repeat_count = (maximum.wrapping_div(dur) as i32).wrapping_sub(1).max(0);
                }
            }
        }
        if let Some(children) = self.children() {
            for child in children { child.restrict_duration(maximum)?; }
        }
        Ok(())
    }
    /// Set scales children only; the base method scales duration and offset in float space.
    pub fn scale_current_duration(&self, scale: f32) {
        if let Some(children) = self.children() {
            for child in children { child.scale_current_duration(scale); }
        } else {
            let mut f = self.fields.lock().unwrap();
            f.duration = (f.duration as f32 * scale) as i64;
            f.start_offset = (f.start_offset as f32 * scale) as i64;
        }
    }
    /// Original hint: Set max(reverse children); base virtual-duration formula.
    pub fn compute_duration_hint(&self) -> i64 {
        if let Some(children) = self.children() {
            children.iter().rev().fold(0, |max, child| max.max(child.compute_duration_hint()))
        } else {
            let f = self.fields.lock().unwrap();
            f.start_offset.wrapping_add(f.duration).wrapping_mul(i64::from(f.repeat_count.wrapping_add(1)))
        }
    }

    /// Same original reset/initialized prefix, property propagation and resolved
    /// dimensions. No storage loan is held across child/interpolator operations.
    pub fn initialize(&self, width: i32, height: i32, parent_width: i32, parent_height: i32)
        -> Result<(), CallbackFailure> {
        self.reset();
        self.fields.lock().unwrap()._initialized = true;
        if matches!(&*self.kind.lock().unwrap(), Kind::Scale(_)) {
            // Resolve each component at its original read/store point; no field
            // guard spans Resources/metrics/TypedValue or its failure release.
            for (index, size, parent) in [(0, width, parent_width), (1, width, parent_width),
                (2, height, parent_height), (3, height, parent_height)] {
                let (value, kind, data, resources) = match &*self.kind.lock().unwrap() {
                    Kind::Scale(s) => (s.values[index], s.types[index], s.data[index], s.resources.clone()),
                    _ => unreachable!("same immutable Animation subclass"),
                };
                let value = Scale::resolve(value, kind, data, size, parent, resources)?;
                if let Kind::Scale(s) = &mut *self.kind.lock().unwrap() { s.values[index] = value; }
            }
            let pivots = match &*self.kind.lock().unwrap() {
                Kind::Scale(s) => s.pivots, _ => unreachable!("same immutable Animation subclass"),
            };
            if let Kind::Scale(s) = &mut *self.kind.lock().unwrap() {
                s.resolved_pivots[0] = pivots[0].resolve(width, parent_width);
                s.resolved_pivots[1] = pivots[1].resolve(height, parent_height);
            }
            return Ok(());
        }
        let set = {
            let mut kind = self.kind.lock().unwrap();
            match &mut *kind {
                Kind::Translate(t) => {
                    let d = t.descriptions;
                    t.deltas = [d[0].resolve(width, parent_width), d[1].resolve(width, parent_width),
                        d[2].resolve(height, parent_height), d[3].resolve(height, parent_height)];
                    t.width = width; t.parent_width = parent_width;
                    None
                }
                Kind::Rotate(rotate) => {
                    rotate.resolved_pivots = [rotate.pivots[0].resolve(width, parent_width),
                        rotate.pivots[1].resolve(height, parent_height)];
                    None
                }
                Kind::Extend(e) => {
                    let d = e.descriptions;
                    let clamp_extend = |v: f32| (v as i32).wrapping_neg().min(0);
                    e.from_insets = [
                        clamp_extend(d[0].resolve(width, parent_width)),
                        clamp_extend(d[1].resolve(height, parent_height)),
                        clamp_extend(d[2].resolve(width, parent_width)),
                        clamp_extend(d[3].resolve(height, parent_height)),
                    ];
                    e.to_insets = [
                        clamp_extend(d[4].resolve(width, parent_width)),
                        clamp_extend(d[5].resolve(height, parent_height)),
                        clamp_extend(d[6].resolve(width, parent_width)),
                        clamp_extend(d[7].resolve(height, parent_height)),
                    ];
                    None
                }
                Kind::Set(s) => {
                    if s.flags & 8 != 0 {
                        if s.stored_offsets.as_ref().map_or(true, |v| v.lock().unwrap().len() != s.children.len()) {
                            s.stored_offsets = Some(Arc::new(Mutex::new(vec![0; s.children.len()])));
                        }
                    } else { s.stored_offsets = None; }
                    Some((s.flags, s.children.clone(), s.stored_offsets.clone()))
                }
                _ => None,
            }
        };
        if let Some((flags, children, offsets)) = set {
            if flags & 16 != 0 { self.ensure_interpolator(); }
            let f = self.fields.lock().unwrap().clone();
            for (index, child) in children.iter().enumerate() {
                if flags & 32 != 0 { child.set_duration(f.duration)?; }
                if flags & 1 != 0 { child.set_fill_after(f.fill_after); }
                if flags & 2 != 0 { child.set_fill_before(f.fill_before); }
                if flags & 4 != 0 { child.set_repeat_mode(f.repeat_mode); }
                if flags & 16 != 0 { child.set_interpolator(f.interpolator.clone().expect("ensured")); }
                if flags & 8 != 0 {
                    let offset = child.start_offset();
                    child.set_start_offset(offset.wrapping_add(f.start_offset));
                    offsets.as_ref().expect("original stored offsets").lock().unwrap()[index] = offset;
                }
                child.initialize(width, height, parent_width, parent_height)?;
            }
        }
        Ok(())
    }

    fn apply_transformation(&self, time: f32, output: &Transformation) {
        enum Frame {
            Alpha(f32, f32),
            Translate([f32; 4]),
            Scale([f32; 4], [f32; 2]),
            Rotate(Rotate),
            Extend([i32; 4], [i32; 4]),
        }
        let frame = match &*self.kind.lock().unwrap() {
            Kind::Alpha(from, to) => Frame::Alpha(*from, *to),
            Kind::Translate(t) => Frame::Translate(t.deltas),
            Kind::Scale(s) => Frame::Scale(s.values, s.resolved_pivots),
            Kind::Rotate(rotate) => Frame::Rotate(*rotate),
            Kind::Extend(e) => Frame::Extend(e.from_insets, e.to_insets),
            Kind::Set(_) => return,
        };
        match frame {
            Frame::Alpha(from, to) => output.set_alpha(from + (to - from) * time),
            Frame::Translate([from_x, to_x, from_y, to_y]) => {
                let x = if from_x == to_x { from_x } else { from_x + (to_x - from_x) * time };
                let y = if from_y == to_y { from_y } else { from_y + (to_y - from_y) * time };
                output.set_translate(x, y);
            }
            Frame::Scale(values, pivots) => Scale::apply(values, pivots, self.scale_factor(), time, output),
            Frame::Rotate(rotate) => {
                let [from, to] = rotate.degrees;
                let [px, py] = rotate.resolved_pivots;
                let degrees = from + (to - from) * time;
                if px == 0.0 && py == 0.0 {
                    output.set_rotate_origin(degrees);
                } else {
                    let scale = self.scale_factor();
                    output.set_rotate(degrees, px * scale, py * scale);
                }
            }
            Frame::Extend(from, to) => {
                let insets = std::array::from_fn(|i|
                    from[i].wrapping_add(((to[i].wrapping_sub(from[i])) as f32 * time) as i32));
                output.set_insets(insets);
            }
        }
    }

    /// Exact TranslateAnimation predicates after initialize; not resource-ID heuristics.
    pub fn translate_info(&self) -> Option<TranslateInfo> {
        match &*self.kind.lock().unwrap() {
            Kind::Translate(t) => {
                let [from, to, from_y, to_y] = t.deltas;
                let starts_enclosed = t.width <= t.parent_width && from + t.width as f32 <= t.parent_width as f32 && from >= 0.0;
                let ends_enclosed = t.width <= t.parent_width && to + t.width as f32 <= t.parent_width as f32 && to >= 0.0;
                let slide = (from <= -(t.width as f32) && ends_enclosed)
                    || (starts_enclosed && to >= t.parent_width as f32)
                    || (from >= t.parent_width as f32 && ends_enclosed)
                    || (starts_enclosed && to <= -(t.width as f32));
                Some(TranslateInfo { is_x_axis: from - to != 0.0 && from_y - to_y == 0.0,
                    full_width: t.width == t.parent_width && slide })
            }
            _ => None,
        }
    }

    /// Original clone copies base scalar/curve/guard references, replaces its
    /// geometry scratch objects, and deep-clones only Set's child animations.
    pub fn clone_animation(&self) -> Arc<Self> {
        let mut fields = self.fields.lock().unwrap().clone();
        fields.previous_region = [0.0; 4]; fields._region = [0.0; 4];
        let kind = match &*self.kind.lock().unwrap() {
            Kind::Alpha(from, to) => Kind::Alpha(*from, *to),
            Kind::Translate(t) => Kind::Translate(t.clone()),
            Kind::Scale(s) => Kind::Scale(s.clone()),
            Kind::Rotate(rotate) => Kind::Rotate(*rotate),
            Kind::Extend(e) => Kind::Extend(e.clone()),
            Kind::Set(s) => Kind::Set(Set { flags: s.flags,
                children: s.children.iter().map(|child| child.clone_animation()).collect(),
                temp: Some(Arc::new(Transformation::new())), stored_offsets: s.stored_offsets.clone(), last_end: s.last_end }),
        };
        Arc::new(Self { fields: Mutex::new(fields), kind: Mutex::new(kind),
            _transformation: Transformation::new(), previous_transformation: Transformation::new(),
            guard: self.guard.clone() })
    }
    /// Same cancel prefix and CloseGuard close; selected listener is original null.
    pub fn cancel(&self) {
        let close = { let f = self.fields.lock().unwrap(); f.started && !f.ended };
        if close { self.fields.lock().unwrap().ended = true;
            self.guard.close();
        }
        let mut f = self.fields.lock().unwrap();
        f.start_time = i64::MIN; f.more = false; f.one_more_time = false;
    }
    /// Same detach end/guard ordering, without recursively cancelling Set children.
    pub fn detach(&self) {
        let close = { let f = self.fields.lock().unwrap(); f.started && !f.ended };
        if close { self.fields.lock().unwrap().ended = true;
            self.guard.close();
        }
    }

    fn finalize(&self) -> Result<(), CallbackFailure> {
        let failure = self.guard.warn_if_open().err()
            .map_or_else(guard::Failure::success, guard::ReportFailure::into_abi);
        if failure.payload.is_null() { Ok(()) } else { Err(reporter_failure(failure)) }
    }
}

/// Original TranslateAnimation's two status-bar query results.
#[derive(Clone, Copy)]
pub struct TranslateInfo {
    /// True only for a nonzero X translation and zero Y translation.
    pub is_x_axis: bool,
    /// Original four slide/enclosure predicates and equal child/parent widths.
    pub full_width: bool,
}

fn clamp(value: f32) -> f32 {
    // Java Math.max(Math.min(value, 1), 0) preserves NaN and chooses positive
    // zero even for -0. The remaining clamp has finite, ordered endpoints.
    if value.is_nan() { value } else if value == 0.0 { 0.0 } else { value.clamp(0.0, 1.0) }
}

impl Drop for Animation {
    fn drop(&mut self) {
        if let Err(cause) = self.finalize() {
            let message: Vec<u16> = "Uncaught exception thrown by finalizer".to_utf16_vec();
            if let Some(readout) = native_throwable_sdk::borrowed_readout(&cause) {
                let _ = unsafe { native_system::log_error_with_exception(&message, readout) };
            } else {
                let mut message = message;
                message.extend(": ".encode_utf16());
                message.extend(cause.to_string().encode_utf16());
                native_system::log_error_record(&message);
            }
        }
        // Original finalizer boundary precedes the guard's final reference drop.
    }
}

struct ReporterFailure(guard::Failure);
unsafe impl Send for ReporterFailure {}
unsafe impl Sync for ReporterFailure {}
impl std::fmt::Debug for ReporterFailure {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, output)
    }
}
impl std::fmt::Display for ReporterFailure {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(describe) = self.0.describe {
            let length = unsafe { describe(self.0.payload, std::ptr::null_mut(), 0) };
            let mut bytes = vec![0; length];
            unsafe { describe(self.0.payload, bytes.as_mut_ptr(), length); }
            output.write_str(&String::from_utf8_lossy(&bytes))
        } else { output.write_str("Original CloseGuard reporter failure") }
    }
}
impl std::error::Error for ReporterFailure {}
impl Drop for ReporterFailure {
    fn drop(&mut self) { unsafe {
        (self.0.destroy.expect("original reporter release"))(self.0.payload);
    } }
}
fn reporter_failure(failure: guard::Failure) -> CallbackFailure {
    let owner = ReporterFailure(failure);
    if owner.0.callback_failure.is_null() { return CallbackFailure::new(owner); }
    let cause = unsafe { CallbackFailure::from_borrowed_handle(owner.0.callback_failure) };
    drop(owner);
    cause
}
