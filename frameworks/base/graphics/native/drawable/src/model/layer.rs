// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LayerDrawable's live children, constructor copies and per-instance padding cache.
use super::*;
mod constructor;
use std::ffi::c_char;
use std::sync::atomic::AtomicBool;

extern "C" {
    fn __android_log_write(priority: i32, tag: *const c_char, text: *const c_char) -> i32;
}

#[derive(Debug, Default)]
pub(crate) struct LayerCache {
    opacity_checked: AtomicBool,
    stateful_checked: AtomicBool,
    opacity: AtomicI32,
    stateful: AtomicBool,
}

impl LayerCache {
    fn copied(&self) -> Self {
        Self {
            opacity_checked: AtomicBool::new(self.opacity_checked.load(Ordering::Relaxed)),
            stateful_checked: AtomicBool::new(self.stateful_checked.load(Ordering::Relaxed)),
            opacity: AtomicI32::new(self.opacity.load(Ordering::Relaxed)),
            stateful: AtomicBool::new(self.stateful.load(Ordering::Relaxed)),
        }
    }
    pub(crate) fn invalidate(&self) {
        self.opacity_checked.store(false, Ordering::Relaxed);
        self.stateful_checked.store(false, Ordering::Relaxed);
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ChildDrawable {
    pub drawable: Option<Arc<Mutex<DrawableInstance>>>,
    pub theme_attrs: Option<Arc<[u32]>>,
    pub density: i32,
    pub insets: [i32; 6], // L/T/R/B/start/end
    pub width: i32,
    pub height: i32,
    pub gravity: i32,
    pub id: i32,
}

impl ChildDrawable {
    pub(crate) fn new(density: i32) -> Self {
        Self {
            drawable: None,
            theme_attrs: None,
            density,
            insets: [0, 0, 0, 0, i32::MIN, i32::MIN],
            width: -1,
            height: -1,
            gravity: 0,
            id: -1,
        }
    }
    pub(crate) fn set_density(&mut self, target: i32) {
        let source = self.density;
        self.density = target;
        for (index, value) in self.insets.iter_mut().enumerate() {
            if index < 4 || *value != i32::MIN {
                *value = gradient_scale_pixels(*value, source, target, false);
            }
        }
        if self.width > 0 {
            self.width = gradient_scale_pixels(self.width, source, target, true);
        }
        if self.height > 0 {
            self.height = gradient_scale_pixels(self.height, source, target, true);
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct LayerState {
    pub children: Vec<ChildDrawable>,
    pub density: i32,
    pub padding: [i32; 6],
    pub opacity_override: i32,
    pub changing_configurations: u32,
    pub children_configurations: u32,
    pub theme_attrs: Option<Arc<[u32]>>,
    pub auto_mirrored: bool,
    pub padding_mode: i32,
    pub cache: Arc<LayerCache>,
    pub ripple: Option<super::ripple::RippleState>,
    pub transition: bool,
}

impl LayerState {
    pub(crate) fn new() -> Self {
        Self {
            children: Vec::new(),
            density: 160,
            padding: [-1; 6],
            opacity_override: 0,
            changing_configurations: 0,
            children_configurations: 0,
            theme_attrs: None,
            auto_mirrored: false,
            padding_mode: 0,
            cache: Arc::new(LayerCache::default()),
            ripple: None,
            transition: false,
        }
    }
    pub(crate) fn set_density(&mut self, target: i32) {
        let source = self.density;
        self.density = target;
        for value in &mut self.padding {
            if *value > 0 {
                *value = gradient_scale_pixels(*value, source, target, false);
            }
        }
        if let Some(ripple) = &mut self.ripple {
            ripple.scale_density(source, target);
        }
    }
    pub(crate) fn can_apply_theme(&self) -> Result<bool, DrawableError> {
        if let Some(ripple) = &self.ripple {
            if ripple.touch_theme_attrs.is_some() || ripple.color.can_apply_theme() {
                return Ok(true);
            }
        }
        if self.theme_attrs.is_some() {
            return Ok(true);
        }
        for child in &self.children {
            if child.theme_attrs.is_some() {
                return Ok(true);
            }
            if let Some(child) = &child.drawable {
                if child.lock().unwrap().can_apply_theme()? {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
    pub(crate) fn can_constant_state(&self) -> Result<bool, DrawableError> {
        for child in &self.children {
            if let Some(child) = &child.drawable {
                if child.lock().unwrap().constant_state()?.is_none() {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }
}

pub(crate) struct LayerCallback {
    base: Arc<DrawableCallbackReference>,
    cache: Arc<LayerCache>,
}
impl DrawableCallback for LayerCallback {
    fn invalidate(&self) {
        self.cache.invalidate();
        self.base.invalidate();
    }
    fn schedule(&self, when: u64) {
        self.base.schedule(when);
    }
    fn unschedule(&self) {
        self.base.unschedule();
    }
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    unsafe fn schedule_runnable(&self,who:*const std::ffi::c_void,task:Arc<super::super::ContainerAnimationRunnable>,when:Option<i64>)
        ->Result<(),native_handler_runtime::CallbackFailure>{self.base.schedule_runnable(who,task,when)}

}

#[derive(Default)]
pub(crate) struct LayerLocal {
    scratch: Insets,
    padding: Vec<Insets>,
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    suspend_child_invalidation: bool,
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    child_requested_invalidation: bool,
}

/// The same LayerState opacity override/cache/ordered reduction. Callers leave
/// all instance/state borrows before invoking a concrete child's virtual getter.
pub(crate) fn opacity_with_child_reader(shared: &Arc<Mutex<LayerState>>,
    child_opacity: &mut dyn FnMut(&Arc<Mutex<DrawableInstance>>) -> Result<i32, DrawableError>,
) -> Result<i32, DrawableError> {
    let (cache, count) = {
        let state = shared.lock().unwrap();
        if state.opacity_override != 0 { return Ok(state.opacity_override); }
        if state.cache.opacity_checked.load(Ordering::Relaxed) {
            return Ok(state.cache.opacity.load(Ordering::Relaxed));
        }
        (state.cache.clone(), state.children.len())
    };
    // Same retained LayerState/child-array allocation for supported slot updates.
    // Do not snapshot later mDrawable values before an earlier child callback.
    let mut first = None;
    for index in 0..count {
        let child = shared.lock().unwrap().children[index].drawable.clone();
        if let Some(child) = child { first = Some((index, child)); break; }
    }
    let (mut opacity, remaining) = match first {
        Some((index, child)) => (child_opacity(&child)?, index + 1),
        None => (-2, 0),
    };
    for index in remaining..count {
        let child = shared.lock().unwrap().children.get(index)
            .ok_or_else(|| DrawableError::Invalid(
                "LayerDrawable getOpacity child-array resizing is not migrated".to_owned()))?
            .drawable.clone();
        if let Some(child) = child {
            let next = child_opacity(&child)?;
            opacity = match opacity {
                old if old == next => old,
                old if old == 0 || next == 0 => 0,
                old if old == -3 || next == -3 => -3,
                old if old == -2 || next == -2 => -2,
                _ => -1,
            };
        }
    }
    cache.opacity.store(opacity, Ordering::Relaxed);
    cache.opacity_checked.store(true, Ordering::Relaxed);
    Ok(opacity)
}

impl DrawableInstance {
    pub(crate) fn layer_is_stateful(&self) -> Result<bool, DrawableError> {
        let shared = self.layer_state();
        let (cache, children) = {
            let state = shared.lock().unwrap();
            (state.cache.clone(), state.children.iter().filter_map(|child|
                child.drawable.clone()).collect::<Vec<_>>())
        };
        if cache.stateful_checked.load(Ordering::Relaxed) {
            return Ok(cache.stateful.load(Ordering::Relaxed));
        }
        let mut stateful = false;
        for child in children {
            if child.lock().unwrap().is_stateful()? { stateful = true; break; }
        }
        cache.stateful.store(stateful, Ordering::Relaxed);
        cache.stateful_checked.store(true, Ordering::Relaxed);
        Ok(stateful)
    }

    pub(crate) fn layer_opacity(&self) -> Result<i32, DrawableError> {
        opacity_with_child_reader(&self.layer_state(), &mut |child| child.lock().unwrap().opacity())
    }

    pub(crate) fn layer_intrinsic(&self, horizontal: bool) -> Result<i32, DrawableError> {
        let state = self.layer_state().lock().unwrap().clone();
        let mut size = -1;
        let (mut leading, mut trailing) = (0i32, 0i32);
        for (index, row) in state.children.iter().enumerate() {
            let Some(child) = &row.drawable else { continue };
            let explicit = if horizontal { row.width } else { row.height };
            let minimum = if explicit < 0 { child.lock().unwrap().intrinsic(horizontal)? }
                else { explicit };
            let (before, after) = if horizontal {
                let (start, end) = if self.layout_rtl { (row.insets[5], row.insets[4]) }
                    else { (row.insets[4], row.insets[5]) };
                (if start == i32::MIN { row.insets[0] } else { start },
                 if end == i32::MIN { row.insets[2] } else { end })
            } else { (row.insets[1], row.insets[3]) };
            let extent = if minimum < 0 { -1 } else {
                minimum.wrapping_add(before).wrapping_add(after)
                    .wrapping_add(leading).wrapping_add(trailing)
            };
            size = size.max(extent);
            if state.padding_mode == 0 {
                let padding = self.layer_padding_at(index);
                leading = leading.wrapping_add(if horizontal { padding.left } else { padding.top });
                trailing = trailing.wrapping_add(if horizontal { padding.right } else { padding.bottom });
            }
        }
        Ok(size)
    }

    pub(crate) fn layer_padding_at(&self, index: usize) -> Insets {
        let mut local = self.layer_local.lock().unwrap();
        if local.padding.len() <= index { local.padding.resize(index + 1, Insets::default()); }
        local.padding[index]
    }

    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn layer_scratch(&self)->Insets{self.layer_local.lock().unwrap().scratch}
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn layer_commit_scratch(&self,padding:Insets){self.layer_local.lock().unwrap().scratch=padding;}

    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn layer_store_padding(&self, index: usize, padding: Insets) {
        let mut local = self.layer_local.lock().unwrap();
        if local.padding.len() <= index { local.padding.resize(index + 1, Insets::default()); }
        local.scratch = padding;
        local.padding[index] = padding;
    }

    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn layer_suspend_invalidation(&self) {
        self.layer_local.lock().unwrap().suspend_child_invalidation = true;
    }

    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn layer_resume_invalidation(&self) -> bool {
        let mut local = self.layer_local.lock().unwrap();
        local.suspend_child_invalidation = false;
        std::mem::take(&mut local.child_requested_invalidation)
    }

    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn layer_child_invalidate(&self) -> bool {
        {
            let mut local = self.layer_local.lock().unwrap();
            if local.suspend_child_invalidation {
                local.child_requested_invalidation = true;
                return false;
            }
        }
        self.layer_state().lock().unwrap().cache.invalidate();
        true
    }

    pub(crate) fn layer_state(&self) -> Arc<Mutex<LayerState>> {
        match &self.constant.kind {
            DrawableKind::Layer(state) | DrawableKind::Ripple(state) => state.clone(),
            _ => unreachable!(),
        }
    }
    pub(crate) fn layer_attach(&self, child: &mut DrawableInstance) {
        let callback: Arc<dyn DrawableCallback> = self.layer_callback.as_ref().unwrap().clone();
        child.set_callback(Some(callback));
    }
    pub(crate) fn layer_initialize(
        &mut self,
        resource_density: Option<i32>,
        uptime: u64,
        refresh: bool,
    ) -> Result<(), DrawableError> {
        let original = self.layer_state().lock().unwrap().clone();
        let mut state = original.clone();
        state.ripple = None;
        state.cache = Arc::new(original.cache.copied());
        state.children.clear();
        self.layer_callback = Some(Arc::new(LayerCallback {
            base: self.callback.clone(),
            cache: state.cache.clone(),
        }));
        let target =
            resource_density.map_or(
                original.density,
                |density| if density == 0 { 160 } else { density },
            );
        state.set_density(target);
        for original_child in original.children.iter().cloned() {
            let mut child = original_child.clone();
            if let Some(drawable) = original_child.drawable {
                let factory = drawable.lock().unwrap().constant_state()?;
                let clone = if let Some(factory) = factory {
                    share_instance(Self::construct_with_optional_authority(
                        factory,
                        self.authority.clone(),
                        uptime,
                        resource_density,
                    )?)
                } else {
                    if drawable.lock().unwrap().callback.get().is_some() {
                        // SAFETY: Static NUL-terminated strings; original warning and reuse path.
                        unsafe {
                            __android_log_write(5, b"LayerDrawable\0".as_ptr().cast(),
                            b"Invalid drawable added to LayerDrawable! Drawable already belongs to another owner but does not expose a constant state.\0".as_ptr().cast())
                        };
                    }
                    drawable.clone()
                };
                let layout = drawable.lock().unwrap().layout_rtl;
                #[cfg(any(feature = "owner_abi", native_framework_libcore))]
                {
                    let clone = super::super::owner_abi::progress::borrowed(&clone);
                    clone.set_layout_direction(layout)?;
                    let bounds = drawable.lock().unwrap().bounds;
                    clone.set_bounds(bounds)?;
                    let level = drawable.lock().unwrap().level;
                    clone.set_level(level)?;
                }
                #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
                {
                    let (bounds, level) = {
                        let source = drawable.lock().unwrap();
                        (source.bounds, source.level)
                    };
                    let mut instance = clone.lock().unwrap();
                    instance.set_layout_rtl(layout);
                    instance.set_bounds(bounds)?;
                    instance.set_level(level)?;
                }
                // The original copy restores the child's virtual properties before
                // connecting invalidation to the new parent's ConstantState.
                self.layer_attach(&mut clone.lock().unwrap());
                child.drawable = Some(clone);
            }
            child.set_density(
                resource_density.map_or(child.density, |d| if d == 0 { 160 } else { d }),
            );
            state.children.push(child);
        }
        state.ripple = original
            .ripple
            .as_ref()
            .map(|ripple| ripple.copied(original.density, target));
        let mut constant = (*self.constant).clone();
        constant.kind = if state.ripple.is_some() {
            DrawableKind::Ripple(Arc::new(Mutex::new(state)))
        } else {
            DrawableKind::Layer(Arc::new(Mutex::new(state)))
        };
        self.constant = Arc::new(constant);
        if refresh && !self.layer_state().lock().unwrap().children.is_empty() {
            self.layer_refresh_padding()?;
        }
        Ok(())
    }
    pub(crate) fn ripple_update_mask(&mut self) {
        let children = self.layer_state().lock().unwrap().children.clone();
        self.ripple_mask = children
            .iter()
            .rev()
            .find(|child| child.id == 0x0102002e)
            .and_then(|child| child.drawable.clone());
    }
    pub(crate) fn layer_refresh_padding(&self) -> Result<(), DrawableError> {
        let children = self.layer_state().lock().unwrap().children.clone();
        {
            let mut local = self.layer_local.lock().unwrap();
            if local.padding.len() < children.len() {
                local.padding.resize(children.len(), Insets::default());
            }
        }
        for (index, child) in children.iter().enumerate() {
            if let Some(child) = &child.drawable {
                let mut rect = self.layer_local.lock().unwrap().scratch;
                child.lock().unwrap().get_padding(&mut rect)?;
                let mut local = self.layer_local.lock().unwrap();
                local.scratch = rect;
                local.padding[index] = rect;
            }
        }
        Ok(())
    }
    pub(crate) fn layer_padding(&self, padding: &mut Insets) -> Result<bool, DrawableError> {
        self.layer_refresh_padding()?;
        let state = self.layer_state().lock().unwrap().clone();
        *padding = Insets::default();
        for child in &self.layer_local.lock().unwrap().padding[..state.children.len()] {
            if state.padding_mode == 0 {
                padding.left = padding.left.wrapping_add(child.left);
                padding.top = padding.top.wrapping_add(child.top);
                padding.right = padding.right.wrapping_add(child.right);
                padding.bottom = padding.bottom.wrapping_add(child.bottom);
            } else {
                padding.left = padding.left.max(child.left);
                padding.top = padding.top.max(child.top);
                padding.right = padding.right.max(child.right);
                padding.bottom = padding.bottom.max(child.bottom);
            }
        }
        let [left, top, right, bottom, start, end] = state.padding;
        let (rel_left, rel_right) = if self.layout_rtl {
            (end, start)
        } else {
            (start, end)
        };
        let left = if rel_left >= 0 { rel_left } else { left };
        let right = if rel_right >= 0 { rel_right } else { right };
        if left >= 0 {
            padding.left = left;
        }
        if top >= 0 {
            padding.top = top;
        }
        if right >= 0 {
            padding.right = right;
        }
        if bottom >= 0 {
            padding.bottom = bottom;
        }
        Ok((padding.left | padding.top | padding.right | padding.bottom) != 0)
    }
}
