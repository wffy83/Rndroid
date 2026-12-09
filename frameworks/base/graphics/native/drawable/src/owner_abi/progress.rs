// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/drawable/Drawable.java
// Copyright (C) 2006 The Android Open Source Project

//! The original reached composite Drawable operations. All callback boundaries occur after
//! field guards end; a child local and its promoted original parent are real object leases.
use super::{property_failure, DrawableBorrow, DrawableChild, Instance};
use super::super::model::{container::ContainerSelection, DrawableKind, WrapperKind};
use super::super::{DrawableError, Insets, Rect};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::Arc};

struct RippleBackgroundUpdate { owner: std::sync::Weak<Instance> }
impl crate::native_value_animator::AnimatorUpdateListener for RippleBackgroundUpdate {
    fn on_update(&self,animator:&Arc<crate::native_value_animator::ValueAnimator>)->Result<(),CallbackFailure>{
        let owner=self.owner.upgrade().ok_or_else(||unsupported("Ripple background update owner retired"))?;
        let value=animator.animated_value();
        owner.lock().unwrap().ripple_local.background_opacity=value;
        borrowed(&owner).invalidate_self()
    }
}

pub(crate) fn bind_children(parent: &Arc<Instance>) {
    parent.lock().unwrap().bind_allocation(parent);
    let children = parent.lock().unwrap().platform_children();
    for child in children {
        child.lock().unwrap().set_parent_callback(parent);
        bind_children(&child);
    }
}

pub(crate) unsafe fn invalidate_parent(parent: Arc<Instance>, who: *const c_void,
)
    -> Result<(), CallbackFailure> {
    let callback = {
        let instance = parent.lock().unwrap();
        let forward = match &instance.constant.kind {
            DrawableKind::Layer(_) | DrawableKind::Ripple(_) => instance.layer_child_invalidate(),
            DrawableKind::LiveAdaptive(_)=> {
                instance.adaptive_local.as_ref().unwrap().child_invalidate()
            }
            DrawableKind::LiveContainer(_) => instance.platform_current_child_is(who),
            DrawableKind::Wrapper { .. } | DrawableKind::PlainWrapper | DrawableKind::ScrollBar | DrawableKind::NativeAnimatedVector(_) => true,
            _ => {
                return Err(property_failure(DrawableError::Invalid(
                "unmigrated composite child callback receiver".to_owned(),
                )))
            }
        };
        if forward { instance.background_callback() } else { None }
    };
    if let Some(callback) = callback {
        // parent is the original weak-get promotion, live until foreign return. No model
        // guard survives. It forwards parent, not the original child's who, just as Java.
        callback.invalidate(Arc::as_ptr(&parent).cast()).map_err(|error| {
            if borrowed(&parent).is_scrollbar() {
                // SAFETY: same standard parent/code remains alive through failed callback RETURN.
                error
            } else { error }
        })?;
    }
    Ok(())
}

fn unsupported(operation: &str) -> CallbackFailure {
    property_failure(DrawableError::Invalid(format!(
        "this Drawable subclass {operation} receiver is not migrated")))
}

pub(in super::super) fn borrowed(child: &Arc<Instance>) -> DrawableBorrow<'_> {
    DrawableBorrow { handle: Arc::as_ptr(child), lease: std::marker::PhantomData,
    }
}

#[allow(clippy::result_large_err)]
impl DrawableBorrow<'_> {
    /// Original Drawable.setHotspot dispatch on this same resident receiver.
    /// Each child/root is retained until return, with no parent/array storage
    /// guard across child virtual calls or final retirement. Base inheritors
    /// retain Drawable's no-op; coordinates are never finite-checked here.
    pub fn set_hotspot(&self, x: f32, y: f32) -> Result<(), CallbackFailure> {
        match self.kind() {
            DrawableKind::LiveContainer(_) => {
                if let Some(child) = self.container_current()? { borrowed(&child).set_hotspot(x, y)?; }
            }
            DrawableKind::Layer(_) => {
                let state = self.instance().lock().unwrap().layer_state();
                let count = state.lock().unwrap().children.len();
                // The original array/N stay fixed; read the next slot only
                // after the preceding callback may have replaced its Drawable.
                for index in 0..count {
                    let child = state.lock().unwrap().children[index].drawable.clone();
                    if let Some(child) = child { borrowed(&child).set_hotspot(x, y)?; }
                }
            }
            DrawableKind::LiveAdaptive(_) => {
                let state = self.instance().lock().unwrap().adaptive_state();
                for index in 0..3 {
                    let child = state.lock().unwrap().children[index].drawable.clone();
                    if let Some(child) = child { borrowed(&child).set_hotspot(x, y)?; }
                }
            }
            DrawableKind::PlainWrapper | DrawableKind::Wrapper { .. } => {
                if let Some(child) = self.child() { borrowed(&child).set_hotspot(x, y)?; }
            }
            DrawableKind::NativeAnimatedVector(_) => {
                let child = self.child().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                borrowed(&child).set_hotspot(x, y)?;
            }
            // Ripple's real pending-field body and the original base no-op
            // do not synchronously invoke children or invalidateSelf.
            _ => self.instance().lock().unwrap().set_hotspot(x, y).map_err(property_failure)?,
        }
        Ok(())
    }
    /// Original getCurrent null predicate: only DrawableContainer overrides
    /// the base return-this body, and its null selection remains null.
    pub fn has_current(&self) -> bool {
        let instance = self.instance().lock().unwrap();
        match &instance.constant.kind {
            DrawableKind::LiveContainer(_) => instance.container_local.as_ref().unwrap().lock().unwrap().current.is_some(),
            _ => true,
        }
    }
    fn kind(&self) -> DrawableKind {
        self.instance().lock().unwrap().constant.kind.clone()
    }

    // Original applyTheme dispatch. The selected layer/scale XML has null root/item
    // theme rows but genuinely themeable child Gradient/Vector objects. Read those fields;
    // a different, still unported wrapper/root row is never treated as empty/default.
    pub(super) fn apply_theme(&self, theme: super::super::DrawableThemeRef<'_>,
    )
        -> Result<(), CallbackFailure> {
        match self.kind() {
            DrawableKind::LiveContainer(state) => self.container_apply_theme(&state, theme),
            DrawableKind::NativeAnimatedVector(state) => {
                let child = state.lock().unwrap().as_ref().unwrap().vector.clone();
                let can_apply = child.lock().unwrap().can_apply_theme().map_err(property_failure)?;
                if can_apply { borrowed(&child).apply_theme(theme)?; }
                // PendingAnimator list clears before its first load; failure keeps the already
                // committed prefix, and never restores the original pending queue.
                let pending = state.lock().unwrap().as_mut().unwrap().pending.take();
                if let Some(pending) = pending {
                    for pending in pending {
                        // Original applyTheme uses t.getResources, not the earlier inflating
                        // Resources wrapper. Theme owns that actual original overload/callee.
                        let animator = theme.load_animator(pending.resource_id, pending.path_error_scale)?;
                        if let Some(animator) = &animator {
                            let ignore = state.lock().unwrap().as_ref().unwrap().should_ignore_invalid_anim;
                            animator.update_vector_properties(&mut |property| {
                                let tree = { let child = child.lock().unwrap();
                                    let DrawableKind::NativeVector(tree) = &child.constant.kind else { return None; };
                                    tree.clone() };
                                let tree = tree.lock().unwrap();
                                tree.as_ref().and_then(|tree| tree.target_property(pending.target.as_deref(), property))
                            }, ignore)?;
                        }
                        let mut state = state.lock().unwrap();
                        let state = state.as_mut().unwrap();
                        state.animators.get_or_insert_with(|| Vec::with_capacity(1)).push(animator.clone());
                        let names = state.target_names.get_or_insert_with(|| Vec::with_capacity(1));
                        let old = names.iter().position(|(old, _)| match (&animator, old) {
                            (Some(left), Some(right)) => left.same_object(right), (None, None) => true, _ => false,
                        });
                        if let Some(index) = old { names[index].1 = pending.target.clone(); }
                        else { names.push((animator, pending.target.clone())); }
                    }
                }
                if state.lock().unwrap().as_ref().unwrap().pending.is_none() {
                    self.instance().lock().unwrap().animated_vector_resources = None;
                }
                Ok(())
            }
            DrawableKind::NativeImage(_) => {
                super::super::inflate::bitmap::apply_theme(self.instance(),theme).map_err(property_failure)
            }
            DrawableKind::Gradient(_) => {
                super::super::inflate::gradient::apply_theme(self.instance(), theme)
                .map_err(property_failure)
            }
            DrawableKind::Layer(shared) => self.layer_apply_theme(&shared,theme),
            DrawableKind::Ripple(shared) => {
                // RippleDrawable's real override first invokes the SAME LayerDrawable super.
                self.layer_apply_theme(&shared,theme)?;
                // Ripple obtains its mState AFTER its superclass/child callbacks.
                let shared=self.instance().lock().unwrap().layer_state();
                super::super::inflate::ripple::apply_theme(&shared,theme).map_err(property_failure)?;
                self.ripple_update_local_state();
                Ok(())
            }
            DrawableKind::Wrapper { .. } => self.wrapper_apply_theme(theme),
            _ => self.instance().lock().unwrap().apply_theme(theme).map_err(property_failure),
        }
    }

    fn layer_apply_theme(&self,shared:&Arc<std::sync::Mutex<super::super::model::layer::LayerState>>,
        theme:super::super::DrawableThemeRef<'_>)->Result<(),CallbackFailure>{
        let density=theme.resources().density_dpi();let density=if density==0{160}else{density};
        shared.lock().unwrap().set_density(density);
        let attrs=shared.lock().unwrap().theme_attrs.clone();
        if let Some(attrs)=attrs{
            let row=super::super::inflate::layer::resolve_row("layer-list",super::super::inflate::layer::ROOT,&attrs,theme)
                .map_err(property_failure)?;
            super::super::inflate::layer::update_root(shared,&row,&mut|u,v|theme.apply_dimension(u,v))
                .map_err(property_failure)?;
        }
        // Retain the original LayerState/array across child callbacks. Mutate can
        // replace this receiver's current State without changing this captured super call.
        let count=shared.lock().unwrap().children.len();
        for index in 0..count{
            shared.lock().unwrap().children[index].set_density(density);
            let attrs=shared.lock().unwrap().children[index].theme_attrs.clone();
            if let Some(attrs)=attrs{
                let row=super::super::inflate::layer::resolve_row("item",super::super::inflate::layer::ITEM,&attrs,theme)
                    .map_err(property_failure)?;
                let source=super::super::inflate::layer::update_item(shared,index,&row,theme).map_err(property_failure)?;
                if let Some(source)=source{
                    let uptime=native_handler_runtime::uptime_millis();
                    if let Some(handle)=theme.load_drawable(&source,0,uptime)?{
                        // Same resident owner unique transfer from actual themed ResourcesImpl.
                        let child=Arc::new(std::sync::Mutex::new(super::into_instance(handle)));
                        let old=shared.lock().unwrap().children[index].drawable.clone();
                        if let Some(old)=&old{old.lock().unwrap().clear_parent_callback();}
                        let retired=std::mem::replace(&mut shared.lock().unwrap().children[index].drawable,Some(child.clone()));
                        child.lock().unwrap().set_parent_callback(&self.retained_object());
                        bind_children(&child);
                        let changes=child.lock().unwrap().changing_configurations().map_err(property_failure)?;
                        shared.lock().unwrap().children_configurations|=changes;
                        drop(retired);drop(old);
                    }
                }
            }
            let child=shared.lock().unwrap().children[index].drawable.clone();
            if let Some(child)=child{
                if child.lock().unwrap().can_apply_theme().map_err(property_failure)?{
                    borrowed(&child).apply_theme(theme)?;
                    let changes=child.lock().unwrap().changing_configurations().map_err(property_failure)?;
                    shared.lock().unwrap().children_configurations|=changes;
                }
            }
        }Ok(())
    }

    fn ripple_update_local_state(&self){
        let shared=self.instance().lock().unwrap().layer_state();
        let count=shared.lock().unwrap().children.len();let mut mask=None;
        for index in(0..count).rev(){let row=shared.lock().unwrap().children[index].clone();
            if row.id==0x0102002e{mask=row.drawable;break;}}
        let old=std::mem::replace(&mut self.instance().lock().unwrap().ripple_mask,mask);drop(old);
    }

    fn container_create_all_futures(&self,
        shared: &Arc<std::sync::Mutex<super::super::model::container::ContainerOwnerState>>,
        parent: &Arc<Instance>,
    ) -> Result<(), CallbackFailure> {
        // DrawableContainerState.createAllFutures publishes each child in order,
        // but only clears the original future map after the whole pass succeeds.
        let future_count = {
            let mut state = shared.lock().unwrap();
            if state.futures.is_none() {
                let futures = state.children.iter().enumerate().filter_map(|(index, child)| {
                    match child {
                        super::super::model::container::ContainerChild::Future(factory) =>
                            Some((index, factory.clone())),
                        _ => None,
                    }
                }).collect::<Vec<_>>();
                if !futures.is_empty() { state.futures = Some(futures); }
            }
            state.futures.as_ref().map_or(0, Vec::len)
        };
        for key in 0..future_count {
            let (index, factory) = shared.lock().unwrap().futures.as_ref().unwrap()[key].clone();
            self.container_prepare_future(shared, parent, index, factory)?;
        }
        let futures = shared.lock().unwrap().futures.take();
        drop(futures);
        Ok(())
    }

    // No receiver/state storage guard spans concrete child construction/getters.
    // Existing parent/child leases remain the original objects through RETURN.
    pub(super) fn composite_opacity(&self) -> Option<Result<i32, CallbackFailure>> {
        match self.kind() {
            DrawableKind::LiveContainer(_) => Some(self.container_opacity()),
            DrawableKind::Ripple(_) => Some(Ok(-3)), // original RippleDrawable override
            DrawableKind::Layer(shared) => Some(super::super::model::layer::opacity_with_child_reader(
                &shared, &mut |child| borrowed(child).opacity().map_err(DrawableError::Original))
                .map_err(property_failure)),
            DrawableKind::Wrapper { .. } => Some((||{
                let state=self.wrapper_state().unwrap();
                let scale=matches!(state.lock().unwrap().kind,WrapperKind::Scale(_));
                let child=self.child().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if scale&&child.lock().unwrap().level==0{return Ok(-2);}
                let opacity=borrowed(&child).opacity()?;
                if scale{
                    if opacity== -1&&child.lock().unwrap().level<10000{return Ok(-3);}
                }else{
                    let insets=self.wrapper_insets();
                    if opacity== -1&&(insets.left>0||insets.top>0||insets.right>0||insets.bottom>0){return Ok(-3);}
                }
                Ok(opacity)
            })()),
            _ => None,
        }
    }

    fn container_opacity(&self) -> Result<i32, CallbackFailure> {
        let current = self.container_current()?;
        let Some(current) = current else { return Ok(-2); };
        if !current.lock().unwrap().visible { return Ok(-2); }
        // Read the receiver's current state after the visibility predicate.
        let parent = self.retained_object();
        let shared = parent.lock().unwrap().selector_state();
        let cache = shared.lock().unwrap().cache.clone();
        if let Some(opacity) = cache.checked_opacity() { return Ok(opacity); }
        self.container_create_all_futures(&shared, &parent)?;
        let count = shared.lock().unwrap().children.len();
        let mut opacity = if count > 0 {
            let child = self.container_child(&shared, &parent, 0)?;
            borrowed(&child).opacity()?
        } else { -2 };
        for index in 1..count {
            let child = self.container_child(&shared, &parent, index)?;
            let next = borrowed(&child).opacity()?;
            // Drawable.resolveOpacity, including UNKNOWN's precedence.
            opacity = if opacity == next { opacity }
                else if opacity == 0 || next == 0 { 0 }
                else if opacity == -3 || next == -3 { -3 }
                else if opacity == -2 || next == -2 { -2 }
                else { -1 };
        }
        cache.set_checked_opacity(opacity);
        Ok(opacity)
    }

    fn container_apply_theme(&self,
        shared: &Arc<std::sync::Mutex<super::super::model::container::ContainerOwnerState>>,
        theme: super::super::DrawableThemeRef<'_>,
    ) -> Result<(), CallbackFailure> {
        let parent = self.retained_object();
        self.container_create_all_futures(shared, &parent)?;
        let count = shared.lock().unwrap().children.len();
        for index in 0..count {
            let child = self.container_child(shared, &parent, index)?;
            let applies = child.lock().unwrap().can_apply_theme().map_err(property_failure)?;
            if applies {
                borrowed(&child).apply_theme(theme)?;
                let changes = child.lock().unwrap().changing_configurations().map_err(property_failure)?;
                shared.lock().unwrap().children_configurations |= changes;
            }
        }
        // updateDensity occurs after every child call, using this same Theme's
        // actual Resources. Old Resources retire after the state borrow ends.
        let resources = theme.resources();
        let density = resources.density_dpi();
        let density = if density == 0 { 160 } else { density };
        let old_resources = {
            let mut state = shared.lock().unwrap();
            let old = state.source_resources.replace(resources);
            if state.density != density {
                state.density = density;
                state.checked_padding = false;
                // Constant dimensions are recomputed on every query by this owner.
            }
            old
        };
        drop(old_resources);
        // Both existing StateListDrawable and AnimationScaleListDrawable call
        // their actual onStateChange after DrawableContainer.applyTheme.
        self.container_on_state_change(&parent)?;
        let animated_attrs = {
            let current = parent.lock().unwrap().selector_state();
            let state = current.lock().unwrap();
            match &state.selection {
                ContainerSelection::StateList(state) =>
                    state.animated.as_ref().and_then(|state| state.theme_attrs.clone()),
                ContainerSelection::AnimationScaleList(_) => None,
            }
        };
        if let Some(values) = animated_attrs {
            // AOSP AnimatedStateListDrawable uses AnimatedRotateDrawable here.
            // Its existing inflater produces the seven-entry AnimatedStateList row;
            // Theme.resolveAttributes rejects it against this original six-entry row
            // before a TypedArray is obtained, updateStateFromTypedArray or init.
            const ANIMATED_ROTATE: [u32; 6] = [
                0x01010194, 0x01010199, 0x010101b5, 0x010101b6, 0x01120058, 0x01120059,
            ];
            theme.resolve_attributes(&values, &ANIMATED_ROTATE).map_err(|error|
                property_failure(DrawableError::Resource(error)))?;
            return Err(unsupported("AnimatedStateListDrawable resolver accepted a mismatched row"));
        }
        Ok(())
    }

    fn container_prepare_future(&self,
        shared: &Arc<std::sync::Mutex<super::super::model::container::ContainerOwnerState>>,
        parent: &Arc<Instance>, index: usize, factory: Arc<super::super::DrawableConstantState>,
    ) -> Result<Arc<Instance>, CallbackFailure> {
        let (source, rtl) = {
            let state = shared.lock().unwrap();
            (state.source_resources.clone(), state.layout_rtl)
        };
        let instance = if let Some(source) = source {
            let (mut authority, uptime) = {
                let instance = parent.lock().unwrap();
                ((**instance.resource_authority().map_err(property_failure)?).clone(),
                    instance.animation.started_at)
            };
            authority.resources = source;
            super::super::DrawableInstance::from_constant_state(factory, Arc::new(authority), uptime)
        } else {
            super::super::DrawableInstance::from_constant_state_without_resources(factory)
        }.map_err(property_failure)?;
        let child = Arc::new(std::sync::Mutex::new(instance));
        borrowed(&child).set_layout_direction(rtl)?;
        borrowed(&child).mutate()?;
        child.lock().unwrap().set_parent_callback(parent);
        bind_children(&child);
        let previous = std::mem::replace(&mut shared.lock().unwrap().children[index],
            super::super::model::container::ContainerChild::Live(child.clone()));
        drop(previous);
        Ok(child)
    }

    pub(super) fn container_child(&self,
        shared: &Arc<std::sync::Mutex<super::super::model::container::ContainerOwnerState>>,
        parent: &Arc<Instance>, index: usize,
    ) -> Result<Arc<Instance>, CallbackFailure> {
        let child = shared.lock().unwrap().children[index].clone();
        match child {
            super::super::model::container::ContainerChild::Live(child) => Ok(child),
            super::super::model::container::ContainerChild::Future(factory) => {
                let child = self.container_prepare_future(shared, parent, index, factory)?;
                let removed = {
                    let mut state = shared.lock().unwrap();
                    state.futures.as_mut().and_then(|futures|
                        futures.iter().position(|(key, _)| *key == index)
                            .map(|position| futures.remove(position)))
                };
                drop(removed);
                Ok(child)
            }
        }
    }

    pub(super) fn container_current(&self)->Result<Option<Arc<Instance>>,CallbackFailure>{
        Ok(self.container_local().lock().unwrap().current.clone())
    }

    fn container_on_state_change(&self, parent: &Arc<Instance>,
    ) -> Result<bool, CallbackFailure> {
        let shared = parent.lock().unwrap().selector_state();
        let state_set=parent.lock().unwrap().state.clone();
        let animated = {
            let state = shared.lock().unwrap();
            match &state.selection {
                ContainerSelection::StateList(state) => state.animated.clone(),
                ContainerSelection::AnimationScaleList(_) => None,
            }
        };
        // Ordinary StateList/AnimationScaleList first call DrawableContainer's
        // onStateChange. AnimatedStateList deliberately skips that superclass call.
        let changed=if animated.is_none(){
            let local=self.container_local();
            let last=local.lock().unwrap().last.clone();
            let current=match last{Some(last)=>Some(last),None=>local.lock().unwrap().current.clone()};
            match current{Some(child)=>borrowed(&child).set_state(state_set.clone())?,None=>false}
        }else{false};
        let state_values = state_set.as_ref().map(|state| state.lock().unwrap().to_vec());
        // A child callback may have replaced the receiver's constant state.
        // Re-read its actual current field at the original indexOfStateSet point.
        let shared = parent.lock().unwrap().selector_state();
        let (selection, count) = {
            let state = shared.lock().unwrap();
            (state.selection.clone(), state.children.len())
        };
        let index = match selection {
            ContainerSelection::AnimationScaleList(scale) => scale.current_index(),
            ContainerSelection::StateList(state) => state.index_of_state_set(count, state_values.as_deref(), true),
        };
        let selected = parent.lock().unwrap().selected;
        let selection_changed = if index == selected { false }
            else if let Some(animated) = animated.as_ref() {
                self.animated_selector_transition(animated, selected, index)? || self.container_select(index)?
            } else { self.container_select(index)? };
        if animated.is_some() {
            let child_changed=match self.container_current()?{Some(child)=>borrowed(&child).set_state(state_set)?,None=>false};
            Ok(selection_changed | child_changed)
        } else { Ok(selection_changed | changed) }
    }

    fn animated_selector_transition(&self, state: &super::super::model::animated_selector::AnimatedState,
        selected: Option<usize>, target: Option<usize>) -> Result<bool, CallbackFailure> {
        use super::super::model::animated_selector::ActiveVectorTransition;
        let local = self.container_local();
        let active = local.lock().unwrap().transition.as_deref().cloned();
        let from = if let Some(active) = active {
            if target == Some(active.to) { return Ok(true); }
            borrowed(&active.child).stop_animatable()?;
            local.lock().unwrap().transition = None;
            Some(active.to)
        } else { selected };
        let Some(to) = target else { return Ok(false); };
        let Some((index, reversed)) = state.transition(from, to) else { return Ok(false); };
        let parent = self.retained_object();
        let shared = parent.lock().unwrap().selector_state();
        let child = self.container_child(&shared, &parent, index)?;
        if reversed || !matches!(borrowed(&child).kind(), DrawableKind::NativeAnimatedVector(_)) {
            return Ok(false);
        }
        self.container_select(Some(index))?;
        borrowed(&child).animatable_start()?;
        local.lock().unwrap().transition = Some(Box::new(ActiveVectorTransition { child, to }));
        Ok(true)
    }

    pub(super) fn container_initialize_child(&self, parent: &Arc<Instance>, child: &Arc<Instance>,
    ) -> Result<(), CallbackFailure> {
        let _block = super::super::model::container::ContainerCallbackBlock::new(child)
            .map_err(property_failure)?;
        let local=self.container_local();
        let state=parent.lock().unwrap().selector_state();let enter=state.lock().unwrap().enter_fade;
        if enter<=0&&local.lock().unwrap().has_alpha{let alpha=local.lock().unwrap().alpha;borrowed(child).set_alpha(alpha)?;}
        let state=parent.lock().unwrap().selector_state();let style=state.lock().unwrap().style.clone();
        if style.has_filter{borrowed(child).set_filter_virtual(style.filter.as_ref())?;}
        else{
            if style.has_tint{borrowed(child).set_tint_list(style.tint)?;}
            let state=parent.lock().unwrap().selector_state();let style=state.lock().unwrap().style.clone();
            if style.has_mode{borrowed(child).set_tint_blend_mode(style.mode)?;}
        }
        let visible = parent.lock().unwrap().visible;
        borrowed(child).set_visible(visible, true)?;
        let shared = parent.lock().unwrap().selector_state();
        let dither = shared.lock().unwrap().dither;
        borrowed(child).set_dither(dither)?;
        let state = parent.lock().unwrap().state.clone();
        borrowed(child).set_state(state)?;
        let level = parent.lock().unwrap().level;
        borrowed(child).set_level(level)?;
        let bounds = parent.lock().unwrap().bounds;
        borrowed(child).set_bounds(bounds)?;
        let rtl = parent.lock().unwrap().layout_rtl;
        borrowed(child).set_layout_direction(rtl)?;
        let shared = parent.lock().unwrap().selector_state();
        let mirrored = shared.lock().unwrap().auto_mirrored;
        borrowed(child).container_initialize_auto_mirrored(mirrored)?;
        let hotspot = parent.lock().unwrap().hotspot_bounds;
        if let Some(hotspot) = hotspot {
            borrowed(child).container_initialize_hotspot_bounds(hotspot)?;
        }
        Ok(())
    }

    pub(super) fn composite_set_layout(&self, rtl: bool) -> Option<Result<bool, CallbackFailure>> {
        let kind = self.kind();
        if let DrawableKind::LiveContainer(shared) = &kind {
            return Some((|| {
                let selected = {
                    let mut instance = self.instance().lock().unwrap();
                    if instance.layout_rtl == rtl { return Ok(false); }
                    instance.layout_rtl = rtl;
                    instance.selected
                };
                let count = shared.lock().unwrap().children.len();
                let mut selected_changed = false;
                for index in 0..count {
                    let child = shared.lock().unwrap().children[index].clone();
                    if let super::super::model::container::ContainerChild::Live(child) = child {
                        let changed = borrowed(&child).set_layout_direction(rtl)?;
                        if selected == Some(index) { selected_changed = changed; }
                    }
                }
                shared.lock().unwrap().layout_rtl = rtl;
                Ok(selected_changed)
            })());
        }
        if !matches!(kind, DrawableKind::Layer(_) | DrawableKind::Ripple(_) | DrawableKind::Wrapper { .. } | DrawableKind::PlainWrapper
            | DrawableKind::NativeAnimatedVector(_)) { return None; }
        Some((|| {
            {
                let mut instance = self.instance().lock().unwrap();
                if instance.layout_rtl == rtl { return Ok(false); }
                instance.layout_rtl = rtl;
            }
            let mut changed = false;
            match kind {
                DrawableKind::Layer(shared) | DrawableKind::Ripple(shared) => {
                    let count=shared.lock().unwrap().children.len();
                    for index in 0..count {let child=shared.lock().unwrap().children[index].drawable.clone();
                        if let Some(child)=child{changed |= borrowed(&child).set_layout_direction(rtl)?;}}
                    self.update_layer_bounds(self.bounds()?)?;
                }
                _ => {
                    if let Some(child) = self.child() {
                    changed = borrowed(&child).set_layout_direction(rtl)?;
                }
                }
            }
            Ok(changed)
        })())
    }

    pub(super) fn composite_set_state(&self, state: Option<crate::native_state_set::DrawableState>,
    )
        -> Option<Result<bool, CallbackFailure>> {
        if self.is_adaptive(){return Some(self.adaptive_set_state(state));}
        let kind = self.kind();
        if matches!(kind, DrawableKind::LiveContainer(_)) {
            return Some((|| {
                let previous = {
                    let mut instance = self.instance().lock().unwrap();
                    if instance.has_state(state.as_ref()) { return Ok(false); }
                    std::mem::replace(&mut instance.state, state)
                };
                drop(previous);
                self.container_on_state_change(&self.retained_object())
            })());
        }
        if !matches!(kind, DrawableKind::Layer(_) | DrawableKind::Ripple(_) | DrawableKind::Wrapper { .. } | DrawableKind::PlainWrapper
            | DrawableKind::NativeAnimatedVector(_)) { return None; }
        Some((|| {
            {
                let mut instance = self.instance().lock().unwrap();
                if instance.has_state(state.as_ref()) {
                    return Ok(false);
                }
                instance.state = state.clone();
            }
            match kind {
                DrawableKind::Layer(shared) | DrawableKind::Ripple(shared) => {
                    let count=shared.lock().unwrap().children.len();let mut changed=false;
                    for index in 0..count{
                        let child=shared.lock().unwrap().children[index].drawable.clone();
                        if let Some(child)=child{
                            if borrowed(&child).is_stateful()?&&borrowed(&child).set_state(state.clone())?{
                                self.layer_refresh_child_padding(&shared,index)?;changed=true;
                            }
                        }
                    }
                    if changed{self.update_layer_bounds(self.bounds()?)?;}
                    if shared.lock().unwrap().ripple.is_some(){self.ripple_on_state_change(&shared,state.as_ref())?;}
                    Ok(changed)
                }
                DrawableKind::NativeAnimatedVector(_) => match self.child() {
                    Some(child) => borrowed(&child).set_state(state), None => Ok(false),
                },
                _ => {
                    let Some(child) = self.child() else { return Ok(false) };
                    if !borrowed(&child).is_stateful()? { return Ok(false); }
                    let changed = borrowed(&child).set_state(state)?;
                    if changed { self.on_bounds_change(self.bounds()?)?; }
                    Ok(changed)
                }
            }
        })())
    }

    fn ripple_on_state_change(&self,shared:&Arc<std::sync::Mutex<super::super::model::layer::LayerState>>,
        state:Option<&crate::native_state_set::DrawableState>)->Result<(),CallbackFailure>{
        let(mut enabled,mut pressed,mut focused,mut hovered,mut window_focused)=(false,false,false,false,false);
        if let Some(state)=state{for value in state.lock().unwrap().iter(){match *value{
            0x0101009e=>enabled=true,0x010100a7=>pressed=true,0x0101009c=>focused=true,
            0x01010367=>hovered=true,0x0101009d=>window_focused=true,_=>{}}}}
        let style=shared.lock().unwrap().ripple.as_ref().unwrap().style;
        let active=enabled&&pressed;
        let changed={let mut instance=self.instance().lock().unwrap();let old=instance.ripple_local.active;
            instance.ripple_local.active=active;old!=active};
        if changed{
            {let mut instance=self.instance().lock().unwrap();if active{instance.ripple_local.add_ripple=true;}
                else{instance.ripple_local.exiting_animation=true;}}
            self.invalidate_self()?;
        }
        if style==0{
            if focused||hovered{
                let mut instance=self.instance().lock().unwrap();
                instance.ripple_local.background_opacity=if focused{if window_focused{0.6}else{0.2}}else{0.2};
            } else {
                self.instance().lock().unwrap().ripple_local.background_opacity=0.0;
            }
            return Ok(());
        }
        if focused||hovered{if pressed{return Ok(());}
            let mut instance=self.instance().lock().unwrap();instance.ripple_local.background_opacity=0.0;
            instance.ripple_local.target_background_opacity=if focused{if window_focused{0.6}else{0.2}}
                else if hovered{0.2}else{0.0};
        }else{self.instance().lock().unwrap().ripple_local.target_background_opacity=0.0;}
        let previous=self.instance().lock().unwrap().ripple_local.background_animation.clone();
        if let Some(previous)=previous{previous.cancel()?;}
        self.instance().lock().unwrap().ripple_local.run_background_animation=true;
        self.invalidate_self()
    }

    pub(super) fn ripple_start_background_animation(&self)->Result<(),CallbackFailure>{
        self.instance().lock().unwrap().ripple_local.run_background_animation=false;
        if native_handler_runtime::Looper::current_queue().is_none(){
            crate::native_log_output::warning(0,"RippleDrawable","Thread doesn't have a looper. Skipping animation.");
            return Ok(());
        }
        let(start,end)={let instance=self.instance().lock().unwrap();
            (instance.ripple_local.background_opacity,instance.ripple_local.target_background_opacity)};
        let animator=crate::native_value_animator::ValueAnimator::of_float_pair(start,end);
        let old=std::mem::replace(&mut self.instance().lock().unwrap().ripple_local.background_animation,Some(animator.clone()));drop(old);
        animator.set_interpolator(Some(crate::native_interpolator_owner::linear()));
        animator.set_duration(80)?;
        let owner=self.retained_object();
        animator.add_update_listener(Arc::new(RippleBackgroundUpdate{owner:Arc::downgrade(&owner)}));
        // Only the active AnimationHandler callback roots this same drawable.
        // The listener's member edge is weak, so the stored animator creates no cycle.
        animator.start(&native_application_abi::SourceLease::Rust(owner))
    }

    pub(super) fn composite_set_visible(&self, visible: bool, restart: bool,
    )
        -> Option<Result<bool, CallbackFailure>> {
        if self.is_adaptive(){return Some((||{
            let changed={let mut instance=self.instance().lock().unwrap();
                let changed=instance.visible!=visible;if changed{instance.visible=visible;}changed};
            if changed{self.invalidate_self()?;}
            for index in 0..3{if let Some(child)=self.adaptive_child(index){child.borrowed().set_visible(visible,restart)?;}}
            Ok(changed)
        })());}
        let kind = self.kind();
        if matches!(kind, DrawableKind::LiveContainer(_)) {
            return Some((|| {
                let changed = {
                    let mut instance = self.instance().lock().unwrap();
                    let changed = instance.visible != visible;
                    instance.visible = visible;
                    changed
                };
                if changed { self.invalidate_self()?; }
                let last=self.container_local().lock().unwrap().last.clone();
                if let Some(last)=last{borrowed(&last).set_visible(visible,restart)?;}
                if let Some(child) = self.container_current()? {
                    borrowed(&child).set_visible(visible, restart)?;
                }
                if changed || restart {
                    let local = self.container_local();
                    let active = local.lock().unwrap().transition.as_deref().cloned();
                    if let Some(active) = active {
                        if visible { borrowed(&active.child).animatable_start()?; }
                        else { self.container_jump()?; }
                    }
                }
                Ok(changed)
            })());
        }
        if !matches!(kind, DrawableKind::Layer(_) | DrawableKind::Ripple(_) | DrawableKind::Wrapper { .. } | DrawableKind::PlainWrapper
            | DrawableKind::NativeAnimatedVector(_)) { return None; }
        Some((|| {
            if matches!(kind, DrawableKind::NativeAnimatedVector(_)) {
                self.vector_visibility(visible)?;
                if let Some(child) = self.child() { borrowed(&child).set_visible(visible, restart)?; }
            }
            let changed = {
                let mut instance = self.instance().lock().unwrap();
                let changed = instance.visible != visible;
                if changed { instance.visible = visible; }
                changed
            };
            if changed { self.invalidate_self()?; }
            match kind {
                DrawableKind::Layer(shared) | DrawableKind::Ripple(shared) => {
                    let count=shared.lock().unwrap().children.len();
                    for index in 0..count{let child=shared.lock().unwrap().children[index].drawable.clone();
                        if let Some(child)=child{borrowed(&child).set_visible(visible,restart)?;}}
                    if shared.lock().unwrap().ripple.is_some(){
                        if !visible{self.invalidate_self()?;}else if changed{
                            let active=self.instance().lock().unwrap().ripple_local.active;
                            if active{self.invalidate_self()?;}
                            self.composite_jump().unwrap()?;
                        }
                    }Ok(changed)
                }
                DrawableKind::Wrapper { .. } | DrawableKind::PlainWrapper => {
                    let child_changed = match self.child() {
                        Some(child) => borrowed(&child).set_visible(visible, restart)?,
                        None => false,
                    };
                    Ok(changed | child_changed)
                }
                _ => Ok(changed),
            }
        })())
    }

    pub(super) fn composite_set_tint(&self, tint: Option<native_color_state_list_client::ColorStateList>,
    )
        -> Option<Result<(), CallbackFailure>> {
        if let DrawableKind::LiveContainer(state)=self.kind(){return Some((||{
            state.lock().unwrap().style.has_tint=true;
            let different={let state=state.lock().unwrap();state.style.tint.as_ref().map(|v|v.as_native_handle())!=tint.as_ref().map(|v|v.as_native_handle())};
            if different{
                let retired=std::mem::replace(&mut state.lock().unwrap().style.tint,tint.clone());drop(retired);
                if let Some(child)=self.container_current()?{borrowed(&child).set_tint_list(tint)?;}
            }Ok(())
        })());}
        if self.is_adaptive(){return Some((||{
            for index in 0..3{if let Some(child)=self.adaptive_child(index){child.borrowed().set_tint_list(tint.clone())?;}}Ok(())
        })());}
        let kind = self.kind();
        if !matches!(kind, DrawableKind::Layer(_) | DrawableKind::Ripple(_) | DrawableKind::Wrapper { .. } | DrawableKind::PlainWrapper
            | DrawableKind::NativeAnimatedVector(_) | DrawableKind::NativeVector(_)) { return None; }
        Some((|| {
            match kind {
                DrawableKind::Layer(shared) | DrawableKind::Ripple(shared) => {
                    let count=shared.lock().unwrap().children.len();
                    for index in 0..count{let child=shared.lock().unwrap().children[index].drawable.clone();
                        if let Some(child)=child{borrowed(&child).set_tint_list(tint.clone())?;}}
                }
                DrawableKind::NativeVector(_) => {
                    let changed = self.instance().lock().unwrap().platform_vector_set_tint(tint)
                        .map_err(property_failure)?;
                    if changed { self.invalidate_self()?; }
                }
                _ => {
                    if let Some(child) = self.child() { borrowed(&child).set_tint_list(tint)?; }
                }
            }
            Ok(())
        })())
    }

    pub(super) fn composite_set_tint_mode(&self, mode: Option<i32>,
    )
        -> Option<Result<(), CallbackFailure>> {
        if let DrawableKind::LiveContainer(state)=self.kind(){return Some((||{
            state.lock().unwrap().style.has_mode=true;
            let different=state.lock().unwrap().style.mode!=mode;
            if different{state.lock().unwrap().style.mode=mode;
                if let Some(child)=self.container_current()?{borrowed(&child).set_tint_blend_mode(mode)?;}}
            Ok(())
        })());}
        if self.is_adaptive(){return Some((||{
            for index in 0..3{if let Some(child)=self.adaptive_child(index){child.borrowed().set_tint_blend_mode(mode)?;}}Ok(())
        })());}
        let kind = self.kind();
        if !matches!(kind, DrawableKind::Layer(_) | DrawableKind::Ripple(_) | DrawableKind::Wrapper { .. } | DrawableKind::PlainWrapper
            | DrawableKind::NativeAnimatedVector(_) | DrawableKind::NativeVector(_)) { return None; }
        Some((|| {
            match kind {
                DrawableKind::Layer(shared) | DrawableKind::Ripple(shared) => {
                    let count=shared.lock().unwrap().children.len();
                    for index in 0..count{let child=shared.lock().unwrap().children[index].drawable.clone();
                        if let Some(child)=child{borrowed(&child).set_tint_blend_mode(mode)?;}}
                }
                DrawableKind::NativeVector(_) => {
                    let changed = self.instance().lock().unwrap().platform_vector_set_tint_mode(mode)
                        .map_err(property_failure)?;
                    if changed { self.invalidate_self()?; }
                }
                _ => {
                    if let Some(child) = self.child() { borrowed(&child).set_tint_blend_mode(mode)?; }
                }
            }
            Ok(())
        })())
    }

    pub(super) fn composite_jump(&self) -> Option<Result<(), CallbackFailure>> {
        if self.instance().lock().unwrap().container_local.is_some(){return Some(self.container_jump());}
        if self.is_adaptive(){return Some((||{
            for index in 0..3{if let Some(child)=self.adaptive_child(index){child.borrowed().jump_to_current_state()?;}}Ok(())
        })());}
        let kind = self.kind();
        if !matches!(kind, DrawableKind::Layer(_) | DrawableKind::Ripple(_) | DrawableKind::Wrapper { .. } | DrawableKind::PlainWrapper
            | DrawableKind::NativeAnimatedVector(_)) { return None; }
        Some((|| {
            if let DrawableKind::Layer(shared)|DrawableKind::Ripple(shared)=kind{
                let count=shared.lock().unwrap().children.len();
                for index in 0..count{let child=shared.lock().unwrap().children[index].drawable.clone();
                    if let Some(child)=child{borrowed(&child).jump_to_current_state()?;}}
                if shared.lock().unwrap().ripple.is_some(){self.invalidate_self()?;}
            }else if !matches!(kind,DrawableKind::NativeAnimatedVector(_)){
                if let Some(child)=self.child(){borrowed(&child).jump_to_current_state()?;}
            }
            Ok(())
        })())
    }

    pub(crate) fn invalidate_self(&self) -> Result<(), CallbackFailure> {
        let adaptive=self.instance().lock().unwrap().adaptive_local.clone();
        if let Some(adaptive)=adaptive{adaptive.invalidate();}
        let callback = self.instance().lock().unwrap().background_callback();
        if let Some(callback) = callback { unsafe { callback.invalidate(self.handle.cast())?; } }
        Ok(())
    }

    // The constructor transferred exactly one strong reference for this address. Borrowing
    // clients keep that reference alive; this local promotion never consumes their ownership.
    pub(super) fn retained_object(&self) -> Arc<Instance> {
        unsafe {
            Arc::increment_strong_count(self.handle);
            Arc::from_raw(self.handle)
        }
    }

    fn child(&self) -> Option<Arc<Instance>> {
        let instance = self.instance().lock().unwrap();
        if let Some(child) = instance.animated_vector_child() { Some(child) }
        else { instance.wrapped.clone() }
    }

    /// Copies the current original Drawable.getBounds coordinates at the caller's read point.
    pub fn bounds(&self) -> Result<Rect, CallbackFailure> {
        Ok(self.instance().lock().unwrap().bounds)
    }

    /// Original instanceof LayerDrawable, including its RippleDrawable subclass.
    pub fn is_layer_drawable(&self) -> Result<bool, CallbackFailure> {
        Ok(matches!(self.instance().lock().unwrap().constant.kind,
            DrawableKind::Layer(_) | DrawableKind::Ripple(_)))
    }

    /// Original instanceof StateListDrawable on its actual live container state.
    pub fn is_state_list_drawable(&self) -> Result<bool, CallbackFailure> {
        let state = {
            let instance = self.instance().lock().unwrap();
            match &instance.constant.kind {
                DrawableKind::LiveContainer(state) => Some(state.clone()),
                _ => None,
            }
        };
        Ok(state.map_or(false, |state| {
            matches!(state.lock().unwrap().selection, ContainerSelection::StateList(_))
        }))
    }

    /// Original instanceof BitmapDrawable, not NinePatchDrawable.
    pub fn is_bitmap_drawable(&self) -> Result<bool, CallbackFailure> {
        let instance=self.instance().lock().unwrap();
        Ok(match &instance.constant.kind {
            DrawableKind::Bitmap(_)=>true,
            DrawableKind::NativeImage(state)=>!state.lock().unwrap().is_patch,
            _=>false,
        })
    }

    /// Actual Animatable class membership; merely being a wrapper is not Animatable.
    pub fn is_animatable(&self) -> Result<bool, CallbackFailure> {
        let instance = self.instance().lock().unwrap();
        if let DrawableKind::LiveContainer(state) = &instance.constant.kind {
            return Ok(matches!(state.lock().unwrap().selection, ContainerSelection::AnimationScaleList(_)));
        }
        Ok(instance.platform_is_animatable())
    }

    /// Original Animatable.stop dispatch; current child remains leased while its
    /// owner is called without a parent field guard.
    pub fn stop_animatable(&self) -> Result<(), CallbackFailure> {
        match self.kind() {
            DrawableKind::NativeAnimatedVector(_) => self.vector_request(4),
            DrawableKind::LiveContainer(state) => {
                if !matches!(state.lock().unwrap().selection, ContainerSelection::AnimationScaleList(_)) {
                    return Err(unsupported("Animatable.stop class receiver"));
                }
                let child=self.container_current()?;
                if let Some(child) = child {
                    if borrowed(&child).is_animatable()? { borrowed(&child).stop_animatable()?; }
                }
                Ok(())
            }
            _ => Err(unsupported("Animatable.stop")),
        }
    }

    /// Actual AnimationDrawable class membership used by the original ProgressBar guard.
    pub fn is_animation_drawable(&self) -> Result<bool, CallbackFailure> {
        Ok(matches!(self.instance().lock().unwrap().constant.kind,
            DrawableKind::AnimationList { .. }))
    }

    /// Reads this LayerDrawable's actual original child count.
    pub fn layer_count(&self) -> Result<usize, CallbackFailure> {
        let shared = {
            let instance = self.instance().lock().unwrap();
            if !matches!(instance.constant.kind, DrawableKind::Layer(_) | DrawableKind::Ripple(_)) {
                return Err(unsupported("getNumberOfLayers"));
            }
            instance.layer_state()
        };
        let count = shared.lock().unwrap().children.len();
        Ok(count)
    }

    /// Retains exactly the selected original LayerDrawable child, with no unique adoption.
    pub fn layer_child(&self, index: usize) -> Result<Option<DrawableChild>, CallbackFailure> {
        let shared = {
            let instance = self.instance().lock().unwrap();
            if !matches!(instance.constant.kind, DrawableKind::Layer(_) | DrawableKind::Ripple(_)) {
                return Err(unsupported("getDrawable"));
            }
            instance.layer_state()
        };
        let object = shared.lock().unwrap().children.get(index)
            .ok_or_else(|| unsupported("getDrawable index error"))?.drawable.clone();
        Ok(object.map(|object| DrawableChild { object, thread: std::marker::PhantomData,
        }))
    }

    /// Original highest-index matching layer ID; a matching null child remains null.
    pub fn find_drawable_by_layer_id(&self, id: i32,
    )
        -> Result<Option<DrawableChild>, CallbackFailure> {
        let shared = {
            let instance = self.instance().lock().unwrap();
            if !matches!(instance.constant.kind, DrawableKind::Layer(_) | DrawableKind::Ripple(_)) {
                return Err(unsupported("findDrawableByLayerId"));
            }
            instance.layer_state()
        };
        let object = shared.lock().unwrap().children.iter().rev()
            .find(|child| child.id == id).and_then(|child| child.drawable.clone());
        Ok(object.map(|object| DrawableChild { object, thread: std::marker::PhantomData,
        }))
    }

    /// Reads the original StateListDrawable's actual count, not materialized-child count.
    pub fn state_count(&self) -> Result<usize, CallbackFailure> {
        let shared = {
            let instance = self.instance().lock().unwrap();
            match &instance.constant.kind {
                DrawableKind::LiveContainer(state) => state.clone(),
                _ => return Err(unsupported("getStateCount")),
            }
        };
        let state = shared.lock().unwrap();
        if !matches!(state.selection, ContainerSelection::StateList(_)) {
            return Err(unsupported("getStateCount"));
        }
        Ok(state.children.len())
    }

    /// Same first matching entry as StateListDrawable.findStateDrawableIndex.
    pub(crate) fn state_drawable_index(&self, states: &[u32]) -> Result<Option<usize>, CallbackFailure> {
        let shared = {
            let instance = self.instance().lock().unwrap();
            match &instance.constant.kind {
                DrawableKind::LiveContainer(state) => state.clone(),
                _ => return Err(unsupported("findStateDrawableIndex")),
            }
        };
        let owner = shared.lock().unwrap();
        match &owner.selection {
            ContainerSelection::StateList(state) => Ok(state.index_of_state_set(owner.children.len(), Some(states), false)),
            _ => Err(unsupported("findStateDrawableIndex")),
        }
    }

    /// Uses original getChild, including realizing the same ConstantState future once.
    pub fn state_child(&self, index: usize) -> Result<Option<DrawableChild>, CallbackFailure> {
        self.state_count()?;
        let parent = self.retained_object();
        let object = {
            let instance = parent.lock().unwrap();
            if index >= instance.selector_state().lock().unwrap().children.len() {
                return Err(unsupported("getStateDrawable index error"));
            }
            instance.selector_child(index, instance.animation.started_at).map_err(property_failure)?
        };
        object.lock().unwrap().set_parent_callback(&parent);
        bind_children(&object);
        Ok(Some(DrawableChild { object, thread: std::marker::PhantomData,
        }))
    }

    /// Runs original mutate on the same receiver and binds any newly copied real children.
    pub fn mutate(&self) -> Result<&Self, CallbackFailure> {
        if self.is_scrollbar(){self.scrollbar_mutate()?;return Ok(self);}
        if self.is_adaptive(){self.adaptive_mutate()?;return Ok(self);}
        if self.instance().lock().unwrap().container_local.is_some(){self.container_mutate()?;return Ok(self);}
        if self.is_plain_wrapper(){
            if !self.instance().lock().unwrap().mutated{
                if let Some(child)=self.plain_child(){child.borrowed().mutate()?;}
                self.instance().lock().unwrap().mutated=true;
            }
            return Ok(self);
        }
        if self.wrapper_state().is_some(){self.wrapper_mutate()?;return Ok(self);}
        self.instance().lock().unwrap().mutate().map_err(property_failure)?;
        let parent = self.retained_object();
        bind_children(&parent);
        Ok(self)
    }

    /// Base setBounds invalidates old nonempty bounds before assignment/onBoundsChange.
    pub fn set_bounds(&self, bounds: Rect) -> Result<(), CallbackFailure> {
        if let Some(class) = self.application_class() {
            class.ensure_current_owner()?;
        }
        let old = self.instance().lock().unwrap().bounds;
        if old == bounds { return Ok(()); }
        if old.left < old.right && old.top < old.bottom { self.invalidate_self()?; }
        {
            let mut instance = self.instance().lock().unwrap();
            instance.bounds = bounds;
            if matches!(instance.constant.kind, DrawableKind::Gradient(_)) {
                instance.platform_gradient_bounds_changed();
            }
        }
        self.on_bounds_change(bounds)
    }

    fn on_bounds_change(&self, bounds: Rect) -> Result<(), CallbackFailure> {
        if let Some(class)=self.application_class(){if class.operations().on_bounds_change.is_some()||self.is_declared_base(){
            return class.bounds(self.handle.cast(),bounds);}}
        if self.is_plain_wrapper(){if let Some(child)=self.plain_child(){child.borrowed().set_bounds(bounds)?;}return Ok(());}
        let kind = self.instance().lock().unwrap().constant.kind.clone();
        match kind {
            #[cfg(native_framework_libcore)]
            DrawableKind::ActionBarBackground(_) => Ok(()),
            DrawableKind::ScrollBar => {self.instance().lock().unwrap().scrollbar.as_mut().unwrap().bounds_changed=true;Ok(())},
            DrawableKind::LiveContainer(_) => {
                let last=self.container_local().lock().unwrap().last.clone();
                if let Some(last)=last{borrowed(&last).set_bounds(bounds)?;}
                if let Some(child)=self.container_current()?{borrowed(&child).set_bounds(bounds)?;}Ok(())
            }
            DrawableKind::LiveAdaptive(_)=>self.adaptive_update_bounds(bounds),
            DrawableKind::NativeShape(state) => {
                state.lock().unwrap().resize(bounds);
                self.invalidate_self()
            }
            DrawableKind::Layer(_) => self.update_layer_bounds(bounds),
            DrawableKind::Ripple(_) => {
                self.update_layer_bounds(bounds)?;
                {let mut instance=self.instance().lock().unwrap();
                    if !instance.ripple_local.override_bounds{instance.hotspot_bounds=Some(bounds);}}
                // No foreground/background/session object has been issued by the
                // admitted idle path. Their positive bounds callbacks remain unpaired.
                self.invalidate_self()
            },
            DrawableKind::Wrapper { .. } => {
                let wrapper = self.instance().lock().unwrap().constant.wrapper_snapshot().unwrap();
                if matches!(wrapper.kind,WrapperKind::Inset(_)) {
                    let insets=self.wrapper_insets();
                    if let Some(child)=self.child(){borrowed(&child).set_bounds(Rect{
                        left:bounds.left.wrapping_add(insets.left),top:bounds.top.wrapping_add(insets.top),
                        right:bounds.right.wrapping_sub(insets.right),bottom:bounds.bottom.wrapping_sub(insets.bottom)})?;}
                    return Ok(());
                }
                if let WrapperKind::Scale(scale) = wrapper.kind {
                    let child = self.child();
                    let min = scale.use_intrinsic_size_as_min;
                    let level = self.instance().lock().unwrap().level;
                    let current_scale = || {
                        let state=self.wrapper_state().unwrap();let state=state.lock().unwrap();
                        let WrapperKind::Scale(scale)=&state.kind else{unreachable!()};
                        (scale.width,scale.height,scale.gravity)
                    };
                    let mut width = bounds.width();
                    if current_scale().0 > 0.0 {
                        let minimum = if min {
                            borrowed(child.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?).intrinsic_width()?
                        } else { 0 };
                        width = width.wrapping_sub((width.wrapping_sub(minimum)
                            .wrapping_mul(10000i32.wrapping_sub(level)) as f32
                            * current_scale().0 / 10000.0) as i32);
                    }
                    let mut height = bounds.height();
                    if current_scale().1 > 0.0 {
                        let minimum = if min {
                            borrowed(child.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?).intrinsic_height()?
                        } else { 0 };
                        height = height.wrapping_sub((height.wrapping_sub(minimum)
                            .wrapping_mul(10000i32.wrapping_sub(level)) as f32
                            * current_scale().1 / 10000.0) as i32);
                    }
                    let rtl = self.instance().lock().unwrap().layout_rtl;
                    let [left, top, right, bottom] = crate::native_view_gravity::apply(current_scale().2,
                        width, height, [bounds.left, bounds.top, bounds.right, bounds.bottom], rtl);
                    if width > 0 && height > 0 {
                        borrowed(child.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)
                            .set_bounds(Rect { left, top, right, bottom })?;
                    }
                    Ok(())
                } else { Err(unsupported("onBoundsChange wrapper")) }
            }
            DrawableKind::NativeAnimatedVector(_) => {
                if let Some(child) = self.child() { borrowed(&child).set_bounds(bounds)?; }
                Ok(())
            }
            DrawableKind::ColorStateList(_) => self.instance().lock().unwrap()
                .update_color_list_bounds(bounds).map_err(property_failure),
            DrawableKind::NativeImage(_) | DrawableKind::Color(_) | DrawableKind::Gradient(_) | DrawableKind::NativeVector(_) => Ok(()),
            _ => Err(unsupported("onBoundsChange")),
        }
    }

    pub(super) fn layer_intrinsic_borrowed(&self,horizontal:bool)->Result<Option<i32>,CallbackFailure>{
        let kind=self.kind();let shared=match kind{DrawableKind::Layer(s)|DrawableKind::Ripple(s)=>s,_=>return Ok(None)};
        let mut size=-1;let(mut leading,mut trailing)=(0_i32,0_i32);
        let nested=shared.lock().unwrap().padding_mode==0;
        let rtl=self.instance().lock().unwrap().layout_rtl;
        let count=shared.lock().unwrap().children.len();
        for index in 0..count{let row=shared.lock().unwrap().children[index].clone();
            let Some(child)=row.drawable else{continue;};
            let(before,after)=if horizontal{let(start,end)=if rtl{(row.insets[5],row.insets[4])}else{(row.insets[4],row.insets[5])};
                (if start==i32::MIN{row.insets[0]}else{start},if end==i32::MIN{row.insets[2]}else{end})}
                else{(row.insets[1],row.insets[3])};
            let explicit=if horizontal{row.width}else{row.height};
            let minimum=if explicit>=0{explicit}else if horizontal{borrowed(&child).intrinsic_width()?}
                else{borrowed(&child).intrinsic_height()?};
            // Height reads r.mInsetT/B after the virtual getIntrinsicHeight;
            // width had already resolved its relative/absolute insets before its getter.
            let(before,after)=if horizontal{(before,after)}else{
                let row=&shared.lock().unwrap().children[index];(row.insets[1],row.insets[3])};
            let extent=if minimum<0{-1}else{minimum.wrapping_add(before).wrapping_add(after)
                .wrapping_add(leading).wrapping_add(trailing)};size=size.max(extent);
            if nested{let pad=self.instance().lock().unwrap().layer_padding_at(index);
                leading=leading.wrapping_add(if horizontal{pad.left}else{pad.top});
                trailing=trailing.wrapping_add(if horizontal{pad.right}else{pad.bottom});}
        }Ok(Some(size))
    }
    fn layer_refresh_child_padding(&self,shared:&Arc<std::sync::Mutex<super::super::model::layer::LayerState>>,
        index:usize)->Result<(),CallbackFailure>{
        // refreshChildPadding reads the current child of the captured same array;
        // a prior setState/setLevel callback may have replaced this slot.
        let child=shared.lock().unwrap().children[index].drawable.clone();
        if let Some(child)=child{
            let mut pad=self.instance().lock().unwrap().layer_scratch();
            let result=borrowed(&child).get_padding(&mut pad);
            self.instance().lock().unwrap().layer_commit_scratch(pad);
            result?;
            self.instance().lock().unwrap().layer_store_padding(index,pad);
        }Ok(())
    }
    pub(super) fn layer_padding_borrowed(&self,padding:&mut Insets)->Result<Option<bool>,CallbackFailure>{
        let shared=match self.kind(){DrawableKind::Layer(s)|DrawableKind::Ripple(s)=>s,_=>return Ok(None)};
        let nested=shared.lock().unwrap().padding_mode==0;
        let count=shared.lock().unwrap().children.len();*padding=Insets::default();
        for index in 0..count{
            self.layer_refresh_child_padding(&shared,index)?;
            let pad=self.instance().lock().unwrap().layer_padding_at(index);
            if nested{padding.left=padding.left.wrapping_add(pad.left);padding.top=padding.top.wrapping_add(pad.top);
                padding.right=padding.right.wrapping_add(pad.right);padding.bottom=padding.bottom.wrapping_add(pad.bottom);}
            else{padding.left=padding.left.max(pad.left);padding.top=padding.top.max(pad.top);
                padding.right=padding.right.max(pad.right);padding.bottom=padding.bottom.max(pad.bottom);}}
        let[left,top,right,bottom,start,end]=shared.lock().unwrap().padding;
        let rtl=self.instance().lock().unwrap().layout_rtl;let(left,right)=if rtl{(if end>=0{end}else{left},if start>=0{start}else{right})}
            else{(if start>=0{start}else{left},if end>=0{end}else{right})};
        if left>=0{padding.left=left;}
        if top>=0{padding.top=top;}
        if right>=0{padding.right=right;}
        if bottom>=0{padding.bottom=bottom;}
        Ok(Some((padding.left|padding.top|padding.right|padding.bottom)!=0))
    }

    fn update_layer_bounds(&self, bounds: Rect) -> Result<(), CallbackFailure> {
        self.instance().lock().unwrap().layer_suspend_invalidation();
        let result = self.update_layer_bounds_internal(bounds);
        let invalidate = self.instance().lock().unwrap().layer_resume_invalidation();
        // Original finally always resumes, and its exception supersedes an earlier error.
        if invalidate { self.invalidate_self()?; }
        result
    }

    fn update_layer_bounds_internal(&self, bounds: Rect) -> Result<(), CallbackFailure> {
        let (shared, rtl) = {
            let instance = self.instance().lock().unwrap();
            (instance.layer_state(), instance.layout_rtl)
        };
        let nested=shared.lock().unwrap().padding_mode==0;
        let count=shared.lock().unwrap().children.len();
        let mut padding = Insets::default();
        for index in 0..count {
            let row=shared.lock().unwrap().children[index].clone();
            let Some(child) = &row.drawable else { continue };
            let (relative_left, relative_right) = if rtl { (row.insets[5], row.insets[4]) }
                else { (row.insets[4], row.insets[5]) };
            let inset_left = if relative_left == i32::MIN { row.insets[0] } else { relative_left };
            let inset_right = if relative_right == i32::MIN { row.insets[2] } else { relative_right };
            let container = [bounds.left.wrapping_add(inset_left).wrapping_add(padding.left),
                bounds.top.wrapping_add(row.insets[1]).wrapping_add(padding.top),
                bounds.right.wrapping_sub(inset_right).wrapping_sub(padding.right),
                bounds.bottom.wrapping_sub(row.insets[3]).wrapping_sub(padding.bottom),
            ];
            let width = borrowed(child).intrinsic_width()?;
            let height = borrowed(child).intrinsic_height()?;
            let row=shared.lock().unwrap().children[index].clone();
            let mut gravity = row.gravity;
            if gravity <= 0 || gravity & 0x800007 == 0 {
                gravity |= if row.width < 0 { 7 } else { 0x800003 };
            }
            if gravity <= 0 || gravity & 0x70 == 0 {
                gravity |= if row.height < 0 { 0x70 } else { 0x30 };
            }
            if row.width < 0 && width < 0 { gravity |= 7; }
            if row.height < 0 && height < 0 { gravity |= 0x70; }
            let [left, top, right, bottom] = crate::native_view_gravity::apply(gravity,
                if row.width < 0 { width } else { row.width },
                if row.height < 0 { height } else { row.height }, container, rtl,
            );
            borrowed(child).set_bounds(Rect { left, top, right, bottom,
            })?;
            if nested {
                let next = self.instance().lock().unwrap().layer_padding_at(index);
                padding.left = padding.left.wrapping_add(next.left);
                padding.top = padding.top.wrapping_add(next.top);
                padding.right = padding.right.wrapping_add(next.right);
                padding.bottom = padding.bottom.wrapping_add(next.bottom);
            }
        }
        Ok(())
    }

    /// The original Drawable level after any subclass callback.
    pub fn level(&self) -> i32 { self.instance().lock().unwrap().level }

    /// Commits the base signed level before original subclass onLevelChange.
    pub fn set_level(&self, level: i32) -> Result<bool, CallbackFailure> {
        if self.is_adaptive(){return self.adaptive_set_level(level);}
        let kind = {
            let mut instance = self.instance().lock().unwrap();
            if instance.level == level { return Ok(false); }
            instance.level = level;
            instance.constant.kind.clone()
        };
        match kind {
            DrawableKind::LiveContainer(_) => {
                let local=self.container_local();let last=local.lock().unwrap().last.clone();
                let child=match last{Some(last)=>Some(last),None=>local.lock().unwrap().current.clone()};
                match child{Some(child)=>borrowed(&child).set_level(level),None=>Ok(false)}
            },
            DrawableKind::PlainWrapper=>self.plain_child().map_or(Ok(false),|child|child.borrowed().set_level(level)),
            DrawableKind::ScrollBar | DrawableKind::Color(_) | DrawableKind::NativeVector(_)
            | DrawableKind::ColorStateList(_) | DrawableKind::NativeImage(_)
            | DrawableKind::NativeShape(_) => Ok(false),
            DrawableKind::Gradient(_) => {
                self.instance().lock().unwrap().platform_gradient_bounds_changed();
                self.invalidate_self()?;
                Ok(true)
            }
            DrawableKind::NativeAnimatedVector(_) => match self.child() {
                Some(child) => borrowed(&child).set_level(level), None => Ok(false),
            },
            DrawableKind::Wrapper { .. } => {
                let changed=match self.child(){Some(child)=>borrowed(&child).set_level(level)?,None=>false};
                let wrapper = self.instance().lock().unwrap().constant.wrapper_snapshot().unwrap();
                if matches!(wrapper.kind,WrapperKind::Inset(_)){return Ok(changed);}
                if !matches!(wrapper.kind, WrapperKind::Scale(_)) {
                    return Err(unsupported("onLevelChange wrapper"));
                }
                self.on_bounds_change(self.bounds()?)?;
                self.invalidate_self()?;
                Ok(true)
            }
            DrawableKind::Layer(shared) | DrawableKind::Ripple(shared) => {
                let count=shared.lock().unwrap().children.len();
                let mut changed = false;
                for index in 0..count {
                    let child=shared.lock().unwrap().children[index].drawable.clone();
                    if let Some(child) = &child {
                        if borrowed(child).set_level(level)? {
                            self.layer_refresh_child_padding(&shared,index)?;
                            changed = true;
                        }
                    }
                }
                if changed { self.update_layer_bounds(self.bounds()?)?; }
                Ok(changed)
            }
            _ => Err(unsupported("onLevelChange")),
        }
    }
}
