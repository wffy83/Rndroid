// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/ProgressBar.java
// Copyright (C) 2006 The Android Open Source Project

//! Original ProgressBar XML construction for the finishing-boot hierarchy. The
//! current/progress/indeterminate fields alias their actual Drawable allocations;
//! detached construction does not substitute a View or skip Drawable inflation.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::Reference;
use native_color_state_list_client::ColorStateList;
use crate::native_graphics_drawable::{BackgroundDrawableCallback, DrawableBorrow, Rect};
use native_handler_runtime::{CallbackFailure, CallbackToken};
use native_system_resources_client::{styleables as r, XmlResourceParser};
use crate::native_view::{ConstructorResources, DrawableReference, View, ViewContext, ViewObject};
use std::ffi::c_void;
use std::sync::{Arc, Mutex, Weak};
mod saved_state;
pub use saved_state::create_saved_state_from_parcel;

#[derive(Clone, Default)]
struct Tint { list: Option<ColorStateList>, mode: Option<i32>, has_list: bool, has_mode: bool }
#[allow(dead_code)]
struct Fields {
    ui_thread: i64, minimum: i32, maximum: i32, progress: i32, secondary: i32,
    min_initialized: bool, max_initialized: bool, indeterminate: bool, only_indeterminate: bool,
    duration: i32, behavior: i32, min_width: i32, max_width: i32, min_height: i32, max_height: i32,
    progress_drawable: Option<DrawableReference>, indeterminate_drawable: Option<DrawableReference>,
    current_drawable: Option<DrawableReference>, interpolator: Option<native_interpolator_client::Interpolator>,
    no_invalidate: bool, mirror_rtl: bool, visual_progress: f32, in_drawing: bool,
    has_animation: bool, should_start_animation_drawable: bool, tints: Option<[Tint; 4]>,
    transformation: Option<Arc<crate::native_view_animation::Transformation>>,
    animation: Option<Arc<crate::native_view_animation::AlphaAnimation>>,
    attached: bool, aggregated_is_visible: bool,
    refresh_data: Vec<Arc<RefreshData>>, refresh_progress_runnable: Option<Arc<RefreshProgressRunnable>>, refresh_is_posted: bool,
}
#[derive(Clone, Copy)]
struct RefreshValues { id: i32, progress: i32, from_user: bool, animate: bool }
struct RefreshData { values: Mutex<RefreshValues> }
static REFRESH_POOL: once_cell::sync::OnceCell<crate::native_pools::SynchronizedPool<RefreshData>> =
    once_cell::sync::OnceCell::new();
impl RefreshData {
    fn pool() -> Result<&'static crate::native_pools::SynchronizedPool<Self>, CallbackFailure> {
        REFRESH_POOL.get_or_try_init(|| crate::native_pools::SynchronizedPool::new(24))
    }
    fn obtain(values: RefreshValues) -> Result<Arc<Self>, CallbackFailure> {
        let value = Self::pool()?.acquire()?.unwrap_or_else(||
            Arc::new(Self { values: Mutex::new(values) }));
        *value.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = values;
        Ok(value)
    }
    fn recycle(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        Self::pool()?.release(Some(self)).map(|_| ())
    }
}
struct RefreshProgressRunnable {
    same: Weak<RefreshProgressRunnable>, widget: Weak<ProgressBar>, token: CallbackToken,
}
impl crate::native_view::QueuedViewAction for RefreshProgressRunnable {
    fn callback_class_name(&self) -> Option<Vec<u16>> {
        Some("android.widget.ProgressBar$RefreshProgressRunnable".encode_utf16().collect())
    }
    fn snapshot_root(&self)->Result<Option<crate::native_view::QueuedActionRoot>,CallbackFailure>{
        let runnable=self.same.upgrade().ok_or_else(||unpaired("resident refresh Runnable lost its same allocation"))?;
        let widget=self.widget.upgrade().ok_or_else(||unpaired("resident refresh Runnable lost original ProgressBar"))?;
        let source=widget.view.reference()?;
        Ok(Some(crate::native_view::QueuedActionRoot::new(runnable, Some(source.source_lease()))))
    }

    fn callback_token(&self) -> CallbackToken { self.token }

    unsafe fn run(&self) -> Result<(), CallbackFailure> {
        let widget = self.widget.upgrade().ok_or_else(||
            unpaired("queued refresh Runnable lost its whole ProgressBar root"))?;
        let _source = widget.view.reference()?;
        let _monitor = widget.monitor.lock();
        widget.drain_refresh_data()?;
        widget.fields.lock().unwrap().refresh_is_posted = false;
        Ok(())
    }
}
impl Fields {
    fn new(ui_thread: i64) -> Self {
        Self { ui_thread, minimum: 0, maximum: 100, progress: 0, secondary: 0,
            min_initialized: false, max_initialized: false, indeterminate: false,
            only_indeterminate: false, duration: 4000, behavior: 1, min_width: 24,
            max_width: 48, min_height: 24, max_height: 48, progress_drawable: None,
            indeterminate_drawable: None, current_drawable: None, interpolator: None,
            no_invalidate: false, mirror_rtl: false, visual_progress: 0.0, in_drawing: false,
            has_animation: false, should_start_animation_drawable: false, tints: None,
            transformation: None, animation: None,
            attached: false, aggregated_is_visible: false, refresh_data: Vec::new(),
            refresh_progress_runnable: None, refresh_is_posted: false }
    }
}

/// One real ProgressBar allocation with its inherited View and original monitor.
pub struct ProgressBar {
    view: Arc<View>, fields: Mutex<Fields>, monitor: parking_lot::ReentrantMutex<()>,
    same_allocation: Weak<Self>,
}
impl ViewObject for ProgressBar {
    fn accessibility_class_name(&self) -> &'static [u16] {
        crate::native_view::declaration_name!("android.widget.ProgressBar")
    }
    fn declaration_name(&self) -> std::result::Result<&'static [u16], CallbackFailure> {
        Ok(crate::native_view::declaration_name!("android.widget.ProgressBar"))
    }
    fn progress_bar_superclass(&self) -> Option<&dyn crate::native_view::ProgressBarSuperclass> { Some(self) }
    unsafe fn on_save_instance_state(&self)
        -> Result<Option<crate::native_abs_saved_state::SavedStateLease>, CallbackFailure> {
        self.save_progress_state()
    }
    unsafe fn on_restore_instance_state(&self, state: Option<&crate::native_abs_saved_state::SavedStateLease>)
        -> Result<(), CallbackFailure> {
        self.restore_progress_state(state)
    }
    unsafe fn on_size_changed(&self, width: i32, height: i32, _old_width: i32, _old_height: i32)
        -> Result<(), CallbackFailure> { self.update_drawable_bounds(width, height) }
    unsafe fn on_measure(&self, width_spec: i32, height_spec: i32) -> Result<(), CallbackFailure> {
        let _original_monitor = self.monitor.lock();
        let mut width = 0i32;
        let mut height = 0i32;
        let drawable = self.fields.lock().unwrap().current_drawable.clone();
        if let Some(drawable) = drawable {
            let min_width = self.fields.lock().unwrap().min_width;
            let max_width = self.fields.lock().unwrap().max_width;
            width = min_width.max(max_width.min(with_drawable(&drawable, |drawable| drawable.intrinsic_width())?));
            let min_height = self.fields.lock().unwrap().min_height;
            let max_height = self.fields.lock().unwrap().max_height;
            height = min_height.max(max_height.min(with_drawable(&drawable, |drawable| drawable.intrinsic_height())?));
        }
        self.update_drawable_state(None)?;
        let padding = self.view.padding();
        width = width.wrapping_add(padding[0].wrapping_add(padding[2]));
        height = height.wrapping_add(padding[1].wrapping_add(padding[3]));
        let width = crate::native_view::resolve_size_and_state(width, width_spec, 0);
        let height = crate::native_view::resolve_size_and_state(height, height_spec, 0);
        self.view.set_measured_dimension(self, width, height)
    }
    unsafe fn on_draw(&self, canvas: &crate::native_view::DrawingCanvas<'_>) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.lock();
        <View as ViewObject>::on_draw(self.view.as_ref(), canvas)?;
        let drawable = self.fields.lock().unwrap().current_drawable.clone();
        if let Some(drawable) = drawable {
            let save_count = canvas.save();
            if self.view.layout_direction()? == 1 && self.fields.lock().unwrap().mirror_rtl {
                let padding = self.view.padding();
                canvas.translate(self.view.width().wrapping_sub(padding[2]) as f32, padding[1] as f32);
                canvas.scale(-1.0, 1.0);
            } else {
                let padding = self.view.padding();
                canvas.translate(padding[0] as f32, padding[1] as f32);
            }
            let time = self.view.drawing_time();
            if self.fields.lock().unwrap().has_animation {
                let animation = self.fields.lock().unwrap().animation.clone()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let transformation = self.fields.lock().unwrap().transformation.clone()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                animation.get_transformation(time, &transformation)?;
                // Re-read the actual field after the original virtual method.
                let scale = self.fields.lock().unwrap().transformation.clone()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?.alpha();
                self.fields.lock().unwrap().in_drawing = true;
                let result = with_drawable(&drawable, |drawable|
                    drawable.set_level((scale * 10000.0) as i32));
                // The original finally applies even when setLevel/callback fails.
                self.fields.lock().unwrap().in_drawing = false;
                result?;
                self.view.post_invalidate_on_animation()?;
            }
            with_drawable(&drawable, |drawable| drawable.draw(canvas))?;
            canvas.restore_to_count(save_count)?;
            if self.fields.lock().unwrap().should_start_animation_drawable
                && with_drawable(&drawable, |drawable| drawable.is_animatable())? {
                with_drawable(&drawable, |drawable| drawable.animatable_start())?;
                self.fields.lock().unwrap().should_start_animation_drawable = false;
            }
        }
        Ok(())
    }
    fn inherited_view(&self) -> Arc<View> { self.view.clone() }
    fn inherited_group(&self) -> Option<Arc<crate::native_view::ViewGroup>> { None }
    fn group_layout(&self) -> Option<&dyn crate::native_view::ViewGroupLayout> { None }
    fn on_finish_inflate(&self) -> Result<(), CallbackFailure> { Ok(()) }
    fn resolve_layout_params(&self) -> Result<(), CallbackFailure> {
        self.view.resolve_layout_params_super()
    }
    fn on_set_alpha(&self, _alpha: i32) -> Result<bool, CallbackFailure> { Ok(false) }
    fn has_transient_state(&self) -> bool { self.view.has_transient_state() }
    unsafe fn on_attached_to_window_in_read(&self, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        self.view.on_attached_to_window_super(self, read)?;
        if self.fields.lock().unwrap().indeterminate { self.start_animation()?; }
        {
            let _monitor = self.monitor.lock();
            self.drain_refresh_data()?;
        }
        self.fields.lock().unwrap().attached = true;
        Ok(())
    }
    unsafe fn on_detached_from_window(&self) -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap().indeterminate { self.stop_animation()?; }
        let runnable = self.fields.lock().unwrap().refresh_progress_runnable.clone();
        if let Some(runnable) = runnable {
            self.view.reference()?.remove_queued_action(runnable.as_ref())?;
            self.fields.lock().unwrap().refresh_is_posted = false;
        }
        // View's protected superclass body is empty; internal cleanup runs later
        // and removes the stopAnimation invalidate on the same original H.
        self.fields.lock().unwrap().attached = false;
        Ok(())
    }
    unsafe fn jump_drawables_to_current_state(&self, source: Option<&crate::native_view::ViewReadLoan<'_>>) -> Result<(), CallbackFailure> {
        <View as ViewObject>::jump_drawables_to_current_state(self.view.as_ref(), source)?;
        let progress = self.fields.lock().unwrap().progress_drawable.clone();
        if let Some(drawable) = progress { with_drawable(&drawable, |d| d.jump_to_current_state())?; }
        let indeterminate = self.fields.lock().unwrap().indeterminate_drawable.clone();
        if let Some(drawable) = indeterminate { with_drawable(&drawable, |d| d.jump_to_current_state())?; }
        Ok(())
    }
    unsafe fn drawable_state_changed(&self, source: Option<&crate::native_view::ViewReadLoan<'_>>) -> Result<(), CallbackFailure> {
        self.view.drawable_state_changed_super(self,source)?;
        self.update_drawable_state(source)
    }
    unsafe fn on_visibility_aggregated(&self, visible: bool) -> Result<(), CallbackFailure> {
        self.view.on_visibility_aggregated_super(self, visible)?;
        let changed = {
            let mut fields = self.fields.lock().unwrap();
            if fields.aggregated_is_visible == visible { false }
            else { fields.aggregated_is_visible = visible; true }
        };
        if changed {
            if self.fields.lock().unwrap().indeterminate {
                if visible { self.start_animation()?; } else { self.stop_animation()?; }
            }
            let current = self.fields.lock().unwrap().current_drawable.clone();
            if let Some(drawable) = current {
                with_drawable(&drawable, |d| d.set_visible(visible, false).map(|_| ()))?;
            }
        }
        Ok(())
    }
    unsafe fn verify_drawable(&self,who:*const c_void)->Result<bool,CallbackFailure>{
        if let Some(result)=self.view.application_class().and_then(|class|class.verify_drawable(&self.view,who)){return result;}
        let drawables={let fields=self.fields.lock().unwrap();[fields.progress_drawable.clone(),fields.indeterminate_drawable.clone()]};
        Ok(drawables.iter().flatten().any(|drawable|raw_handle(drawable)==who)||self.view.verify_drawable(who))
    }
    unsafe fn invalidate_drawable(&self, who: *const c_void) -> Result<(), CallbackFailure> {
        self.invalidate_drawable_body(who)
    }
}
impl crate::native_view::ProgressBarSuperclass for ProgressBar {
    unsafe fn set_indeterminate_api(&self, indeterminate: bool) -> Result<(), CallbackFailure> {
        self.set_indeterminate(indeterminate)
    }
    unsafe fn set_progress_api(&self, progress: i32) -> Result<(), CallbackFailure> {
        // Original setProgress(int) is setProgressInternal(progress, false, false).
        self.set_progress(progress)
    }
}

/// Original ProgressBar SDK on the actual ProgressBar allocation.
pub mod sdk {
    use native_handler_runtime::CallbackFailure;
    use std::ffi::c_void;

    unsafe fn with_progress_bar(view: *const native_application_abi::Reference,
        call: impl FnOnce(&dyn crate::native_view::ProgressBarSuperclass) -> Result<(), CallbackFailure>)
        -> *mut c_void {
        let result = (|| {
            let view = crate::native_view::acquire_view_reference(view)?;
            let object = view.allocation()?;
            let widget = object.progress_bar_superclass()
                .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
            call(widget)
        })();
        result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
    }

    /// # Safety
    /// Live ProgressBar View Reference on its UI thread through return.
    // API: M:android.widget.ProgressBar#setProgress(int)
    #[no_mangle]
    pub unsafe extern "C" fn native_progress_bar_sdk_set_progress(
        view: *const native_application_abi::Reference, progress: i32) -> *mut c_void {
        with_progress_bar(view, |widget| widget.set_progress_api(progress))
    }

    /// # Safety
    /// Live ProgressBar View Reference on its UI thread through return.
    // API: M:android.widget.ProgressBar#setIndeterminate(boolean)
    #[no_mangle]
    pub unsafe extern "C" fn native_progress_bar_sdk_set_indeterminate(
        view: *const native_application_abi::Reference, indeterminate: bool) -> *mut c_void {
        with_progress_bar(view, |widget| widget.set_indeterminate_api(indeterminate))
    }
}

impl ProgressBar {
    /// ProgressBar(Context,attrs), including the actual progressBarStyle and the
    /// original no-invalidate prefix. Unreached tiling/animated/A11y paths
    /// remain explicitly unpaired; the parsed Drawables are never made null.
    /// # Safety
    /// The actual inflater owns this START_TAG and serializes the same View and
    /// Context, with its parser/component/image leased through all callbacks.
    pub unsafe fn new_xml(context: Arc<dyn ViewContext>, ids: &ConstructorResources,
        parser: &mut XmlResourceParser, source_layout: u32) -> Result<Arc<Self>, CallbackFailure> {
        let view = View::new_styled_xml_with_style(context.clone(),
            &"android.widget.ProgressBar".to_utf16_vec(), ids, parser,
            source_layout, r::PROGRESSBARSTYLE, 0)?;
        let thread = native_thread_client::Thread::current().identity_fields()
            .expect("the original current Thread owns its identity").id;
        let widget = Arc::new_cyclic(|same_allocation| Self { view, fields: Mutex::new(Fields::new(thread)),
            monitor: parking_lot::ReentrantMutex::new(()), same_allocation: same_allocation.clone() });
        let allocation: Arc<dyn ViewObject> = widget.clone();
        widget.view.bind_allocation(&allocation);
        let theme = context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut array = theme.obtain_styled_attributes_xml_classified(parser, &r::PROGRESSBAR,
            r::PROGRESSBARSTYLE, 0)?;
        widget.view.save_attribute_data_for_styleable()?;
        widget.fields.lock().unwrap().no_invalidate = true;
        if let Some(drawable) = crate::native_system_resources::styled_drawable(&array, r::PROGRESSBAR_PROGRESSDRAWABLE)? {
            let drawable = Arc::new(Mutex::new(drawable));
            if with_drawable(&drawable, needs_tileify)? {
                return Err(unpaired("ProgressBar.tileify BitmapDrawable"));
            }
            widget.set_progress_drawable(Some(drawable))?;
        }
        let fallback = widget.fields.lock().unwrap().duration;
        let duration = array.get_int(r::PROGRESSBAR_INDETERMINATEDURATION, fallback)?;
        widget.fields.lock().unwrap().duration = duration;
        for (index, slot) in [(r::PROGRESSBAR_MINWIDTH, 0), (r::PROGRESSBAR_MAXWIDTH, 1),
            (r::PROGRESSBAR_MINHEIGHT, 2), (r::PROGRESSBAR_MAXHEIGHT, 3)] {
            let fallback = { let fields = widget.fields.lock().unwrap(); match slot {
                0 => fields.min_width, 1 => fields.max_width, 2 => fields.min_height, _ => fields.max_height } };
            let value = array.get_dimension_pixel_size(index, fallback)?;
            let mut fields = widget.fields.lock().unwrap();
            match slot { 0 => fields.min_width = value, 1 => fields.max_width = value,
                2 => fields.min_height = value, _ => fields.max_height = value }
        }
        let fallback = widget.fields.lock().unwrap().behavior;
        let behavior = array.get_int(r::PROGRESSBAR_INDETERMINATEBEHAVIOR, fallback)?;
        widget.fields.lock().unwrap().behavior = behavior;
        let interpolator = array.get_resource_id_classified(r::PROGRESSBAR_INTERPOLATOR,
            r::LINEAR_INTERPOLATOR as i32)?;
        if interpolator > 0 {
            // This same Context is passed once. The loader preserves its original
            // Resources.getAnimation, second Resources, then Theme evaluations.
            let interpolator = crate::native_animation_utils_interpolator_client::load_interpolator_classified(
                &InterpolatorContext(context.as_ref()), interpolator as u32)?;
            widget.fields.lock().unwrap().interpolator = interpolator;
        }
        let fallback = widget.fields.lock().unwrap().minimum;
        widget.set_min(array.get_int(r::PROGRESSBAR_MIN, fallback)?)?;
        let fallback = widget.fields.lock().unwrap().maximum;
        widget.set_max(array.get_int(r::PROGRESSBAR_MAX, fallback)?)?;
        let fallback = widget.fields.lock().unwrap().progress;
        widget.set_progress(array.get_int(r::PROGRESSBAR_PROGRESS, fallback)?)?;
        let fallback = widget.fields.lock().unwrap().secondary;
        widget.set_secondary(array.get_int(r::PROGRESSBAR_SECONDARYPROGRESS, fallback)?)?;
        if let Some(drawable) = crate::native_system_resources::styled_drawable(&array, r::PROGRESSBAR_INDETERMINATEDRAWABLE)? {
            let drawable = Arc::new(Mutex::new(drawable));
            if with_drawable(&drawable, needs_tileify)? {
                return Err(unpaired("ProgressBar.tileifyIndeterminate AnimationDrawable/BitmapDrawable"));
            }
            widget.set_indeterminate_drawable(Some(drawable))?;
        }
        let fallback = widget.fields.lock().unwrap().only_indeterminate;
        let only = array.get_boolean_classified(r::PROGRESSBAR_INDETERMINATEONLY, fallback)?;
        widget.fields.lock().unwrap().only_indeterminate = only;
        widget.fields.lock().unwrap().no_invalidate = false;
        let indeterminate = if only { true } else {
            let fallback = widget.fields.lock().unwrap().indeterminate;
            array.get_boolean_classified(r::PROGRESSBAR_INDETERMINATE, fallback)?
        };
        widget.set_indeterminate(indeterminate)?;
        let fallback = widget.fields.lock().unwrap().mirror_rtl;
        let mirror = array.get_boolean_classified(r::PROGRESSBAR_MIRRORFORRTL, fallback)?;
        widget.fields.lock().unwrap().mirror_rtl = mirror;
        for (slot, mode, list) in [(0, r::PROGRESSBAR_PROGRESSTINTMODE, r::PROGRESSBAR_PROGRESSTINT),
            (1, r::PROGRESSBAR_PROGRESSBACKGROUNDTINTMODE, r::PROGRESSBAR_PROGRESSBACKGROUNDTINT),
            (2, r::PROGRESSBAR_SECONDARYPROGRESSTINTMODE, r::PROGRESSBAR_SECONDARYPROGRESSTINT),
            (3, r::PROGRESSBAR_INDETERMINATETINTMODE, r::PROGRESSBAR_INDETERMINATETINT)] {
            if array.has_value_classified(mode)? {
                widget.fields.lock().unwrap().tints.get_or_insert_with(Default::default);
                let mode = crate::native_graphics_drawable::parse_blend_mode(array.get_int(mode, -1)?, None);
                let mut fields = widget.fields.lock().unwrap();
                let tint = &mut fields.tints.as_mut().unwrap()[slot];
                tint.mode = mode; tint.has_mode = true;
            }
            if array.has_value_classified(list)? {
                widget.fields.lock().unwrap().tints.get_or_insert_with(Default::default);
                let list = array.get_color_state_list(list)?;
                let mut fields = widget.fields.lock().unwrap();
                let tint = &mut fields.tints.as_mut().unwrap()[slot];
                tint.list = list; tint.has_list = true;
            }
        }
        array.recycle_classified()?;
        widget.apply_progress_tints()?;
        widget.apply_indeterminate_tint()?;
        if widget.view.important_for_accessibility() == 0 {
            widget.view.set_important_for_accessibility(1)?;
        }
        Ok(widget)
    }

    fn callback(&self) -> Result<Arc<dyn BackgroundDrawableCallback>, CallbackFailure> {
        self.same_allocation.upgrade().map(|widget| widget as Arc<dyn BackgroundDrawableCallback>)
            .ok_or_else(|| unpaired("ProgressBar callback lost its actual retained allocation"))
    }
    unsafe fn prepare_drawable(&self, drawable: &DrawableReference) -> Result<(), CallbackFailure> {
        with_drawable(drawable, |drawable| { drawable.set_callback(Some(self.callback()?)); Ok(()) })?;
        let direction = self.view.layout_direction()?;
        with_drawable(drawable, |drawable| drawable.set_layout_direction(direction == 1).map(|_| ()))?;
        if with_drawable(drawable, |drawable| drawable.is_stateful())? {
            let state = self.view.drawable_state()?;
            with_drawable(drawable, |drawable| drawable.set_state(state).map(|_| ()))?;
        }
        Ok(())
    }
    unsafe fn set_progress_drawable(&self, drawable: Option<DrawableReference>) -> Result<(), CallbackFailure> {
        let old = self.fields.lock().unwrap().progress_drawable.clone();
        if same_drawable(old.as_ref(), drawable.as_ref()) { return Ok(()); }
        // Retire the replaced field outside its Rust storage lock, including
        // failures after cancellation/new-field publication.
        if let Some(old) = &old {
            with_drawable(old, |drawable| { drawable.set_callback(None); Ok(()) })?;
            self.view.unschedule_drawable_all(old)?;
        }
        self.fields.lock().unwrap().progress_drawable = drawable.clone();
        if let Some(drawable) = &drawable {
            self.prepare_drawable(drawable)?;
            let minimum = with_drawable(drawable, |drawable| drawable.minimum_height())?;
            let update = { let mut fields = self.fields.lock().unwrap();
                if fields.max_height < minimum { fields.max_height = minimum; true } else { false } };
            if update { self.view.request_layout()?; }
            self.apply_progress_tints()?;
        }
        if !self.fields.lock().unwrap().indeterminate {
            self.swap_current_drawable(drawable)?;
            self.post_invalidate()?;
        }
        self.update_drawable_bounds(self.view.width(), self.view.height())?;
        self.update_drawable_state(None)?;
        let primary = self.fields.lock().unwrap().progress;
        self.do_refresh_progress(r::PROGRESS_ID as i32, primary, false)?;
        let secondary = self.fields.lock().unwrap().secondary;
        self.do_refresh_progress(r::SECONDARYPROGRESS_ID as i32, secondary, false)
    }
    unsafe fn set_indeterminate_drawable(&self, drawable: Option<DrawableReference>) -> Result<(), CallbackFailure> {
        let old = self.fields.lock().unwrap().indeterminate_drawable.clone();
        if same_drawable(old.as_ref(), drawable.as_ref()) { return Ok(()); }
        if let Some(old) = &old {
            with_drawable(old, |drawable| { drawable.set_callback(None); Ok(()) })?;
            self.view.unschedule_drawable_all(old)?;
        }
        self.fields.lock().unwrap().indeterminate_drawable = drawable.clone();
        if let Some(drawable) = &drawable {
            self.prepare_drawable(drawable)?;
            self.apply_indeterminate_tint()?;
        }
        if self.fields.lock().unwrap().indeterminate {
            self.swap_current_drawable(drawable)?;
            self.post_invalidate()?;
        }
        Ok(())
    }
    fn swap_current_drawable(&self, drawable: Option<DrawableReference>) -> Result<(), CallbackFailure> {
        let old = { let mut fields = self.fields.lock().unwrap();
            std::mem::replace(&mut fields.current_drawable, drawable.clone()) };
        if !same_drawable(old.as_ref(), drawable.as_ref()) {
            if let Some(old) = old { with_drawable(&old, |drawable| drawable.set_visible(false, false).map(|_| ()))?; }
            if let Some(drawable) = drawable {
                let visible = self.view.window_visibility()? == 0 && self.view.is_shown()?;
                with_drawable(&drawable, |drawable| drawable.set_visible(visible, false).map(|_| ()))?;
            }
        }
        Ok(())
    }
    unsafe fn set_indeterminate(&self, value: bool) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.lock();
        let change = { let mut fields = self.fields.lock().unwrap();
            if (!fields.only_indeterminate || !fields.indeterminate) && value != fields.indeterminate {
                fields.indeterminate = value; true
            } else { false } };
        if change {
            let drawable = { let fields = self.fields.lock().unwrap();
                if value { fields.indeterminate_drawable.clone() } else { fields.progress_drawable.clone() } };
            self.swap_current_drawable(drawable)?;
            if value { self.start_animation()?; }
            else { self.stop_animation()?; }
            self.view.notify_accessibility_state_changed(0)?;
        }
        Ok(())
    }
    fn start_animation(&self) -> Result<(), CallbackFailure> {
        if self.view.visibility() != 0 || self.view.window_visibility()? != 0 { return Ok(()); }
        let drawable = self.fields.lock().unwrap().indeterminate_drawable.clone();
        if let Some(drawable) = drawable {
            if with_drawable(&drawable, |drawable| drawable.is_animatable())? {
                let mut fields = self.fields.lock().unwrap();
                fields.should_start_animation_drawable = true; fields.has_animation = false;
                drop(fields);
                return self.post_invalidate();
            }
        }
        self.fields.lock().unwrap().has_animation = true;
        if self.fields.lock().unwrap().interpolator.is_none() {
            let interpolator = crate::native_interpolator_owner::linear();
            self.fields.lock().unwrap().interpolator = Some(interpolator);
        }
        let transformation = self.fields.lock().unwrap().transformation.clone();
        if let Some(transformation) = transformation { transformation.clear(); }
        else {
            let transformation = Arc::new(crate::native_view_animation::Transformation::new());
            self.fields.lock().unwrap().transformation = Some(transformation);
        }
        let animation = self.fields.lock().unwrap().animation.clone();
        if let Some(animation) = animation { animation.reset(); }
        else {
            let animation = Arc::new(crate::native_view_animation::AlphaAnimation::new(0.0, 1.0));
            self.fields.lock().unwrap().animation = Some(animation);
        }
        let animation = self.fields.lock().unwrap().animation.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        animation.set_repeat_mode(self.fields.lock().unwrap().behavior);
        animation.set_repeat_count(-1);
        animation.set_duration(i64::from(self.fields.lock().unwrap().duration))?;
        let interpolator = self.fields.lock().unwrap().interpolator.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        animation.set_interpolator(interpolator);
        animation.set_start_time(-1);
        self.post_invalidate()
    }
    fn post_invalidate(&self) -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap().no_invalidate { Ok(()) }
        else { self.view.post_invalidate() }
    }

    fn stop_animation(&self) -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap().has_animation = false;
        let drawable = self.fields.lock().unwrap().indeterminate_drawable.clone();
        if let Some(drawable) = drawable {
            if with_drawable(&drawable, |d| d.is_animatable())? {
                with_drawable(&drawable, |d| d.stop_animatable())?;
                self.fields.lock().unwrap().should_start_animation_drawable = false;
            }
        }
        self.post_invalidate()
    }

    unsafe fn set_min(&self, mut value: i32) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.lock();
        let changed = { let mut fields = self.fields.lock().unwrap();
            if fields.max_initialized && value > fields.maximum { value = fields.maximum; }
            fields.min_initialized = true;
            let changed = fields.max_initialized && value != fields.minimum;
            fields.minimum = value; changed };
        if changed { self.post_invalidate()?;
            let progress = { let mut fields = self.fields.lock().unwrap();
                if fields.progress < value { fields.progress = value; } fields.progress };
            self.refresh_progress(r::PROGRESS_ID as i32, progress)?;
        }
        Ok(())
    }
    unsafe fn set_max(&self, mut value: i32) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.lock();
        let changed = { let mut fields = self.fields.lock().unwrap();
            if fields.min_initialized && value < fields.minimum { value = fields.minimum; }
            fields.max_initialized = true;
            let changed = fields.min_initialized && value != fields.maximum;
            fields.maximum = value; changed };
        if changed { self.post_invalidate()?;
            let progress = { let mut fields = self.fields.lock().unwrap();
                if fields.progress > value { fields.progress = value; } fields.progress };
            self.refresh_progress(r::PROGRESS_ID as i32, progress)?;
        }
        Ok(())
    }
    unsafe fn set_progress(&self, value: i32) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.lock();
        let progress = { let mut fields = self.fields.lock().unwrap();
            if fields.indeterminate { return Ok(()); }
            let value = value.max(fields.minimum).min(fields.maximum);
            if value == fields.progress { return Ok(()); }
            fields.progress = value; value };
        self.refresh_progress(r::PROGRESS_ID as i32, progress)
    }
    unsafe fn set_secondary(&self, value: i32) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.lock();
        let progress = { let mut fields = self.fields.lock().unwrap();
            if fields.indeterminate { return Ok(()); }
            let value = value.max(fields.minimum).min(fields.maximum);
            if value == fields.secondary { return Ok(()); }
            fields.secondary = value; value };
        self.refresh_progress(r::SECONDARYPROGRESS_ID as i32, progress)
    }
    unsafe fn refresh_progress(&self, id: i32, progress: i32) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.lock();
        let ui_thread = self.fields.lock().unwrap().ui_thread;
        let current = native_thread_client::Thread::current().identity_fields()
            .expect("the original current Thread owns its identity").id;
        if ui_thread == current { return self.do_refresh_progress(id, progress, true); }
        let existing = self.fields.lock().unwrap().refresh_progress_runnable.clone();
        if existing.is_none() {
            let runnable = Arc::new_cyclic(|same: &Weak<RefreshProgressRunnable>| RefreshProgressRunnable {
                same: same.clone(), widget: self.same_allocation.clone(), token: CallbackToken::new() });
            self.fields.lock().unwrap().refresh_progress_runnable = Some(runnable);
        }
        // These actual selected setters pass fromUser=false/animate=false.
        // No public animated-progress or subclass override is fabricated here.
        let data = RefreshData::obtain(RefreshValues {
            id, progress, from_user: false, animate: false })?;
        {
            let mut fields = self.fields.lock().unwrap();
            fields.refresh_data.try_reserve(1)
                .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            fields.refresh_data.push(data);
        }
        let post = { let fields = self.fields.lock().unwrap();
            fields.attached && !fields.refresh_is_posted };
        if post {
            let runnable = self.fields.lock().unwrap().refresh_progress_runnable.clone()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            // Original post's false-on-quit result is deliberately ignored.
            self.view.reference()?.post_queued_action(runnable, 0)?;
            self.fields.lock().unwrap().refresh_is_posted = true;
        }
        Ok(())
    }
    unsafe fn drain_refresh_data(&self) -> Result<(), CallbackFailure> {
        let count = self.fields.lock().unwrap().refresh_data.len();
        for index in 0..count {
            // ArrayList.get is live, not a cloned entry array across callbacks.
            let data = {
                let fields = self.fields.lock().unwrap();
                fields.refresh_data.get(index).cloned().ok_or_else(||
                    native_throwable_sdk::index_out_of_bounds_message(Some(
                        &format!("Index: {index}, Size: {}", fields.refresh_data.len())
                            .to_utf16_vec())))?
            };
            let values = *data.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if values.animate { return Err(unpaired("ProgressBar animated progress actual ObjectAnimator producer")); }
            let _from_user = values.from_user; // Base onProgressRefresh does not read it.
            self.do_refresh_progress(values.id, values.progress, true)?;
            data.recycle()?;
        }
        // Original ArrayList.clear retains the same backing capacity. These
        // entries contain primitive RefreshData only, never foreign source or
        // callback/code roots whose release could reenter this field guard.
        self.fields.lock().unwrap().refresh_data.clear();
        Ok(())
    }
    unsafe fn do_refresh_progress(&self, id: i32, progress: i32, callback_to_app: bool)
        -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.lock();
        let scale = { let fields = self.fields.lock().unwrap();
            let range = fields.maximum.wrapping_sub(fields.minimum);
            if range > 0 { progress.wrapping_sub(fields.minimum) as f32 / range as f32 } else { 0.0 } };
        self.fields.lock().unwrap().visual_progress = scale;
        let drawable = self.fields.lock().unwrap().current_drawable.clone();
        if let Some(drawable) = drawable {
            let layer = with_drawable(&drawable, |drawable| {
                if drawable.is_layer_drawable()? { drawable.find_drawable_by_layer_id(id) } else { Ok(None) } })?;
            let level = (scale * 10000.0) as i32;
            if let Some(layer) = layer { layer.borrowed().set_level(level)?; }
            else { with_drawable(&drawable, |drawable| drawable.set_level(level))?; }
        } else { self.view.invalidate()?; }
        // ProgressBar.onVisualProgressChanged is originally an empty body.
        if id == r::PROGRESS_ID as i32 && callback_to_app {
            let context = self.view.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if context.accessibility_enabled()? && !self.fields.lock().unwrap().indeterminate {
                return Err(unpaired("ProgressBar onProgressRefresh state-description accessibility event"));
            }
        }
        Ok(())
    }

    unsafe fn apply_progress_tints(&self) -> Result<(), CallbackFailure> {
        let (drawable, tints) = { let fields = self.fields.lock().unwrap();
            (fields.progress_drawable.clone(), fields.tints.clone()) };
        let (Some(drawable), Some(tints)) = (drawable, tints) else { return Ok(()); };
        for (slot, id, fallback) in [(0, r::PROGRESS_ID, true), (1, r::BACKGROUND_ID, false),
            (2, r::SECONDARYPROGRESS_ID, false)] {
            let tint = &tints[slot];
            if !tint.has_list && !tint.has_mode { continue; }
            let target = with_drawable(&drawable, |drawable| {
                drawable.mutate()?;
                if drawable.is_layer_drawable()? { drawable.find_drawable_by_layer_id(id as i32) } else { Ok(None) }
            })?;
            if let Some(target) = target { self.apply_tint(&target.borrowed(), tint)?; }
            else if fallback { with_drawable(&drawable, |drawable| self.apply_tint(drawable, tint))?; }
        }
        Ok(())
    }
    unsafe fn apply_indeterminate_tint(&self) -> Result<(), CallbackFailure> {
        let (drawable, tint) = { let fields = self.fields.lock().unwrap();
            (fields.indeterminate_drawable.clone(), fields.tints.as_ref().map(|tints| tints[3].clone())) };
        if let (Some(drawable), Some(tint)) = (drawable, tint) {
            if tint.has_list || tint.has_mode {
                with_drawable(&drawable, |drawable| { drawable.mutate()?; self.apply_tint(drawable, &tint) })?;
            }
        }
        Ok(())
    }
    fn apply_tint(&self, drawable: &DrawableBorrow<'_>, tint: &Tint) -> Result<(), CallbackFailure> {
        if tint.has_list { drawable.set_tint_list(tint.list.clone())?; }
        if tint.has_mode { drawable.set_tint_blend_mode(tint.mode)?; }
        if drawable.is_stateful()? { drawable.set_state(self.view.drawable_state()?)?; }
        Ok(())
    }
    fn update_drawable_state(&self, source: Option<&crate::native_view::ViewReadLoan<'_>>) -> Result<(), CallbackFailure> {
        let state = self.view.drawable_state_in_source(source)?;
        let mut changed = false;
        for slot in 0..2 {
            let drawable = { let fields = self.fields.lock().unwrap();
                if slot == 0 { fields.progress_drawable.clone() } else { fields.indeterminate_drawable.clone() } };
            if let Some(drawable) = drawable {
                if with_drawable(&drawable, |drawable| drawable.is_stateful())? {
                    changed |= with_drawable(&drawable, |drawable| drawable.set_state(state.clone()))?;
                }
            }
        }
        if changed { self.view.invalidate()?; }
        Ok(())
    }
    fn update_drawable_bounds(&self, width: i32, height: i32) -> Result<(), CallbackFailure> {
        let padding = self.view.padding();
        let width = width.wrapping_sub(padding[2].wrapping_add(padding[0]));
        let height = height.wrapping_sub(padding[1].wrapping_add(padding[3]));
        let (drawables, only, mirror) = { let fields = self.fields.lock().unwrap();
            ([fields.indeterminate_drawable.clone(), fields.progress_drawable.clone()],
                fields.only_indeterminate, fields.mirror_rtl) };
        let mut bounds = Rect { left: 0, top: 0, right: width, bottom: height };
        if let Some(drawable) = &drawables[0] {
            if only && !with_drawable(drawable, |drawable| drawable.is_animation_drawable())? {
                let intrinsic_width = with_drawable(drawable, |drawable| drawable.intrinsic_width())?;
                let intrinsic_height = with_drawable(drawable, |drawable| drawable.intrinsic_height())?;
                let intrinsic_aspect = intrinsic_width as f32 / intrinsic_height as f32;
                let bound_aspect = width as f32 / height as f32;
                if intrinsic_aspect != bound_aspect {
                    if bound_aspect > intrinsic_aspect {
                        let adjusted_width = (height as f32 * intrinsic_aspect) as i32;
                        bounds.left = width.wrapping_sub(adjusted_width) / 2;
                        bounds.right = bounds.left.wrapping_add(adjusted_width);
                    } else {
                        let adjusted_height = (width as f32 * (1.0 / intrinsic_aspect)) as i32;
                        bounds.top = height.wrapping_sub(adjusted_height) / 2;
                        bounds.bottom = bounds.top.wrapping_add(adjusted_height);
                    }
                }
            }
            if self.view.layout_direction()? == 1 && mirror {
                let left = bounds.left; bounds.left = width.wrapping_sub(bounds.right);
                bounds.right = width.wrapping_sub(left);
            }
            with_drawable(drawable, |drawable| drawable.set_bounds(bounds))?;
        }
        if let Some(drawable) = &drawables[1] {
            with_drawable(drawable, |drawable| drawable.set_bounds(Rect {
                left: 0, top: 0, right: bounds.right, bottom: bounds.bottom }))?;
        }
        Ok(())
    }
}

impl ProgressBar {
    unsafe fn invalidate_drawable_body(&self, who: *const c_void) -> Result<(), CallbackFailure> {
        let (in_drawing, drawables) = { let fields = self.fields.lock().unwrap();
            (fields.in_drawing, [fields.progress_drawable.clone(), fields.indeterminate_drawable.clone()]) };
        if in_drawing { return Ok(()); }
        if drawables.iter().flatten().any(|drawable| raw_handle(drawable) == who)
            || self.view.verify_drawable(who) {
            let bounds = crate::native_graphics_drawable::borrow_instance(who).bounds()?;
            let scroll = self.view.scroll(); let padding = self.view.padding();
            let x = scroll[0].wrapping_add(padding[0]); let y = scroll[1].wrapping_add(padding[1]);
            self.view.invalidate_rect([bounds.left.wrapping_add(x), bounds.top.wrapping_add(y),
                bounds.right.wrapping_add(x), bounds.bottom.wrapping_add(y)])
        } else { self.view.invalidate_drawable_super(who) }
    }
}

impl BackgroundDrawableCallback for ProgressBar {
    fn retain_view_root(&self) -> Result<Reference, CallbackFailure> {
        Ok(self.view.reference()?.as_reference())
    }
    unsafe fn schedule(&self,who:*const c_void,task:Arc<crate::native_graphics_drawable::ContainerAnimationRunnable>,when:i64,
        source:&Reference)->Result<(),CallbackFailure>{
        let receiver = crate::native_view::ViewReference::from_borrowed_reference(source)
            .filter(|receiver| Arc::ptr_eq(receiver.view(), &self.view))
            .ok_or_else(|| unpaired("Drawable callback source names another actual ProgressBar View"))?;
        receiver.with_read(|read| self.view.schedule_drawable(who,task,when,read))
    }
    unsafe fn unschedule(&self,who:*const c_void,task:Arc<crate::native_graphics_drawable::ContainerAnimationRunnable>,
        source:&Reference)->Result<(),CallbackFailure>{
        let receiver = crate::native_view::ViewReference::from_borrowed_reference(source)
            .filter(|receiver| Arc::ptr_eq(receiver.view(), &self.view))
            .ok_or_else(|| unpaired("Drawable callback source names another actual ProgressBar View"))?;
        receiver.with_read(|read| self.view.unschedule_drawable(who,task,read))
    }
    unsafe fn invalidate(&self, who: *const c_void) -> Result<(), CallbackFailure> {
        self.view.with_drawable_invalidation_source(|| self.invalidate_drawable_body(who))
    }
}
fn raw_handle(drawable: &DrawableReference) -> *const c_void {
    drawable.lock().unwrap().as_native_handle()
}
fn with_drawable<R>(drawable: &DrawableReference,
    action: impl FnOnce(&DrawableBorrow<'_>) -> Result<R, CallbackFailure>) -> Result<R, CallbackFailure> {
    // The local original Arc retains the unique API lease; its storage guard is
    // gone before any Drawable method, synchronous callback or final release.
    let handle = raw_handle(drawable);
    unsafe { action(&crate::native_graphics_drawable::borrow_instance(handle)) }
}
fn same_drawable(left: Option<&DrawableReference>, right: Option<&DrawableReference>) -> bool {
    match (left, right) { (None, None) => true, (Some(left), Some(right)) => Arc::ptr_eq(left, right), _ => false }
}
fn needs_tileify(drawable: &DrawableBorrow<'_>) -> Result<bool, CallbackFailure> {
    if drawable.is_layer_drawable()? {
        for index in 0..drawable.layer_count()? {
            if let Some(child) = drawable.layer_child(index)? {
                if needs_tileify(&child.borrowed())? { return Ok(true); }
            }
        }
        return Ok(false);
    }
    if drawable.is_state_list_drawable()? {
        for index in 0..drawable.state_count()? {
            if let Some(child) = drawable.state_child(index)? {
                if needs_tileify(&child.borrowed())? { return Ok(true); }
            }
        }
        return Ok(false);
    }
    drawable.is_bitmap_drawable()
}
struct InterpolatorContext<'a>(&'a dyn ViewContext);
impl crate::native_animation_utils_interpolator_client::InterpolatorContext for InterpolatorContext<'_> {
    fn interpolator_resources(&self) -> Result<Option<native_system_resources_client::Resources>, CallbackFailure> {
        unsafe { self.0.view_resources() }
    }
    fn interpolator_theme(&self) -> Result<Option<native_system_resources_client::Theme>, CallbackFailure> {
        unsafe { self.0.view_theme() }
    }
}
fn unpaired(operation: &'static str) -> CallbackFailure { CallbackFailure::new(Unpaired(operation)) }
#[derive(Debug)]
struct Unpaired(&'static str);
impl std::fmt::Display for Unpaired {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(output, "original {} is not paired", self.0)
    }
}
impl std::error::Error for Unpaired {}
