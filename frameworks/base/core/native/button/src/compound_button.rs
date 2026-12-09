// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/CheckBox.java
//   Copyright (C) 2006 The Android Open Source Project
// frameworks/base/core/java/android/widget/CompoundButton.java
//   Copyright (C) 2007 The Android Open Source Project

//! CompoundButton's original state, drawable, listeners and TextView superclass.
use super::r;
use crate::{
    native_autofill_manager::value::AutofillValue,
    native_graphics_drawable::{BackgroundDrawableCallback, Rect},
    native_spannable::{PlainText, TextLease, TextRef},
    native_text_view::{TextView, TextViewParentMethods},
    native_view::{
        object_owner::check_ui_owner, with_drawable, ConstructorResources, DrawableReference,
        DrawableState, DrawingCanvas, ViewContext, ViewObject, ViewReadLoan, ViewReference,
    },
};
use native_color_state_list_client::ColorStateList;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::XmlResourceParser;
use std::{
    ffi::c_void,
    sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError},
};

mod sdk;

type Result<T> = std::result::Result<T, CallbackFailure>;
pub(crate) type CheckedListener =
    dyn Fn(&ViewReference, bool) -> Result<()> + Send + Sync;

static CHECKED_STATE: LazyLock<DrawableState> =
    LazyLock::new(|| crate::native_view::new_drawable_state(vec![r::STATE_CHECKED]));

#[derive(Default)]
struct Fields {
    checked: bool,
    checked_from_resource: bool,
    broadcasting: bool,
    custom_state_description: Option<TextRef>,
    drawable: Option<DrawableReference>,
    tint: Option<Option<ColorStateList>>,
    blend_mode: Option<Option<i32>>,
    listener: Option<Arc<CheckedListener>>,
    widget_listener: Option<Arc<CheckedListener>>,
}

/// The actual common superclass fields embedded by each CompoundButton subclass.
#[derive(Default)]
pub struct CompoundButtonState(Mutex<Fields>);

impl CompoundButtonState {
    fn fields(&self) -> MutexGuard<'_, Fields> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn is_checked(&self) -> bool {
        self.fields().checked
    }

    /// # Safety
    /// Retain the original TextView and its declaration on their Looper through isChecked.
    pub(crate) unsafe fn autofill_value(&self, owner: &TextView) -> Result<Option<AutofillValue>> {
        if !owner.inherited_view().is_enabled() {
            return Ok(None);
        }
        let checked = unsafe { owner.checked_with_default(|| self.is_checked())? };
        Ok(Some(AutofillValue::Toggle(checked)))
    }

    /// # Safety
    /// Same complete TextView and original owner through checked-change callbacks.
    pub(crate) unsafe fn autofill(
        &self,
        owner: &TextView,
        value: Option<&AutofillValue>,
    ) -> Result<()> {
        if !owner.inherited_view().is_enabled() {
            return Ok(());
        }
        let value = value.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if let AutofillValue::Toggle(checked) = value {
            return unsafe { owner.set_checked_if_checkable(*checked) }.map(|_| ());
        }
        let mut message: Vec<u16> = value.java_string()?.encode_utf16().collect();
        message.extend_from_slice(crate::native_view::declaration_name!(
            " could not be autofilled into "
        ));
        message.extend(owner.to_string_utf16()?);
        crate::log_println::println(
            5,
            crate::native_view::declaration_name!("CompoundButton"),
            &message,
        );
        Ok(())
    }

    pub(crate) fn drawable(&self) -> Option<DrawableReference> {
        self.fields().drawable.clone()
    }

    /// Applies the Icon through the original View Context and Drawable setter.
    /// # Safety
    /// This TextView and its original Context are retained on the owner Looper.
    unsafe fn set_icon(&self, owner: &TextView, icon: Option<&crate::native_icon_owner::Icon>) -> Result<()> {
        let drawable = match icon {
            Some(icon) => {
                let view = owner.inherited_view();
                let context = view.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                icon.load_drawable(context.as_ref())?.map(|drawable| unsafe {
                    crate::native_graphics_drawable::sdk::acquire(drawable.as_reference())
                }).transpose()?
            }
            None => None,
        };
        unsafe { self.set_drawable(owner, drawable) }
    }

    /// Changes the original checked field and dispatches the same owner callbacks.
    ///
    /// # Safety
    /// Same complete TextView allocation and original UI owner through callbacks.
    pub(crate) unsafe fn set_checked(&self, owner: &TextView, checked: bool) -> Result<()> {
        let changed = {
            let mut fields = self.fields();
            if fields.checked == checked {
                false
            } else {
                fields.checked = checked;
                fields.checked_from_resource = false;
                true
            }
        };
        if changed {
            unsafe { owner.refresh_drawable_state()? };
            let broadcast = {
                let mut fields = self.fields();
                !std::mem::replace(&mut fields.broadcasting, true)
            };
            if broadcast {
                let listener = self.fields().listener.clone();
                if let Some(listener) = listener {
                    listener(&owner.inherited_view().reference()?, self.is_checked())?;
                }
                let listener = self.fields().widget_listener.clone();
                if let Some(listener) = listener {
                    listener(&owner.inherited_view().reference()?, self.is_checked())?;
                }
                let view = owner.inherited_view();
                let context = view.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if let Some(manager) = context.autofill_manager()? {
                    unsafe {
                        crate::native_autofill_manager::AutofillManager::from_reference(&manager)
                            .notify_value_changed(owner)?
                    };
                }
                // The original assignment follows all callbacks and Autofill.
                self.fields().broadcasting = false;
            }
        }
        unsafe {
            self.refresh_state_description(owner)?;
            owner.parent_methods().compound_checked_changed(owner)
        }
    }

    /// # Safety
    /// Same TextView, Context and original owner through accessibility callbacks.
    pub(crate) unsafe fn set_state_description(
        &self,
        owner: &TextView,
        value: Option<TextLease>,
    ) -> Result<()> {
        let old = std::mem::replace(
            &mut self.fields().custom_state_description,
            value.as_ref().map(TextLease::resident),
        );
        drop(old);
        if value.is_some() {
            unsafe { owner.inherited_view().set_state_description_super(value) }
        } else {
            unsafe { self.refresh_state_description(owner) }
        }
    }

    unsafe fn refresh_state_description(&self, owner: &TextView) -> Result<()> {
        if self.fields().custom_state_description.is_some() {
            return Ok(());
        }
        let checked = unsafe { owner.checked_with_default(|| self.is_checked())? };
        let description = unsafe {
            owner
                .parent_methods()
                .compound_state_description(owner, checked)?
        };
        unsafe {
            owner
                .inherited_view()
                .set_state_description_super(Some(description))
        }
    }

    pub(in crate::native_button) fn set_listener(&self, listener: Option<Arc<CheckedListener>>) {
        let old = std::mem::replace(&mut self.fields().listener, listener);
        drop(old);
    }

    /// The independent listener installed and removed by the owning widget.
    #[allow(dead_code, reason = "RadioGroup is the original caller and is outside this widget batch")]
    pub(crate) fn set_widget_listener(&self, listener: Option<Arc<CheckedListener>>) {
        let previous = std::mem::replace(&mut self.fields().widget_listener, listener);
        drop(previous);
    }

    pub(in crate::native_button) unsafe fn initialize(
        &self,
        owner: &TextView,
        context: &dyn ViewContext,
        parser: Option<&mut XmlResourceParser>,
        style: [u32; 2],
    ) -> Result<()> {
        let theme = unsafe { context.view_theme()? }
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut attrs = match parser {
            Some(parser) => theme.obtain_styled_attributes_xml_classified(
                parser,
                &r::COMPOUNDBUTTON,
                style[0],
                style[1],
            )?,
            None => theme.obtain_styled_attributes_null_classified(
                &r::COMPOUNDBUTTON,
                style[0],
                style[1],
            )?,
        };
        let view = owner.inherited_view();
        view.save_attribute_data_for_styleable()?;
        if let Some(drawable) =
            crate::native_system_resources::styled_drawable(&attrs, r::COMPOUNDBUTTON_BUTTON)?
        {
            unsafe { self.set_drawable(owner, Some(Arc::new(Mutex::new(drawable))))? };
        }
        if attrs.has_value_classified(r::COMPOUNDBUTTON_BUTTONTINTMODE)? {
            let mode = attrs.get_int(r::COMPOUNDBUTTON_BUTTONTINTMODE, -1)?;
            self.fields().blend_mode = Some(crate::native_graphics_drawable::parse_blend_mode(
                mode, None,
            ));
        }
        if attrs.has_value_classified(r::COMPOUNDBUTTON_BUTTONTINT)? {
            self.fields().tint = Some(attrs.get_color_state_list(r::COMPOUNDBUTTON_BUTTONTINT)?);
        }
        let checked = attrs.get_boolean_classified(r::COMPOUNDBUTTON_CHECKED, false)?;
        unsafe { owner.set_checked_if_checkable(checked)? };
        self.fields().checked_from_resource = true;
        attrs.recycle_classified()?;
        unsafe { self.apply_tint(owner) }
    }

    pub(in crate::native_button) unsafe fn set_drawable(
        &self,
        owner: &TextView,
        drawable: Option<DrawableReference>,
    ) -> Result<()> {
        let view = owner.inherited_view();
        let current = self.drawable();
        match (&current, &drawable) {
            (None, None) => return Ok(()),
            (Some(current), Some(next)) if super::same_drawable(current, next) => return Ok(()),
            _ => {}
        }
        if let Some(current) = current {
            unsafe {
                with_drawable(&current, |button| {
                    button.set_callback(None);
                    Ok(())
                })?;
                view.unschedule_drawable_all(&current)?;
            }
        }
        let previous = std::mem::replace(&mut self.fields().drawable, drawable.clone());
        drop(previous);
        if let Some(drawable) = drawable {
            let callback: Arc<dyn BackgroundDrawableCallback> = view.clone();
            let height = unsafe {
                with_drawable(&drawable, |button| {
                    button.set_callback(Some(callback));
                    button.set_layout_direction(view.layout_direction()? == 1)?;
                    if button.is_stateful()? {
                        button.set_state(view.drawable_state()?)?;
                    }
                    button.set_visible(view.visibility() == 0, false)?;
                    button.intrinsic_height()
                })?
            };
            unsafe {
                owner.set_min_height(height)?;
                self.apply_tint(owner)?;
            }
        }
        Ok(())
    }

    pub(in crate::native_button) fn tint(&self) -> Option<ColorStateList> {
        self.fields().tint.clone().flatten()
    }

    pub(in crate::native_button) unsafe fn set_tint(
        &self,
        owner: &TextView,
        tint: Option<ColorStateList>,
    ) -> Result<()> {
        let old = self.fields().tint.replace(tint);
        drop(old);
        unsafe { self.apply_tint(owner) }
    }

    pub(in crate::native_button) fn blend_mode(&self) -> Option<i32> {
        self.fields().blend_mode.flatten()
    }

    pub(in crate::native_button) unsafe fn set_blend_mode(
        &self,
        owner: &TextView,
        mode: Option<i32>,
    ) -> Result<()> {
        self.fields().blend_mode = Some(mode);
        unsafe { self.apply_tint(owner) }
    }

    unsafe fn apply_tint(&self, owner: &TextView) -> Result<()> {
        let drawable = {
            let fields = self.fields();
            if fields.tint.is_none() && fields.blend_mode.is_none() {
                return Ok(());
            }
            fields.drawable.clone()
        };
        let Some(drawable) = drawable else {
            return Ok(());
        };
        unsafe { with_drawable(&drawable, |button| button.mutate().map(|_| ()))? };
        // The supported Drawable classes return this receiver from mutate().
        // Store that result before the tint setters, even if a child call reentered.
        let retired = self.fields().drawable.replace(drawable);
        drop(retired);

        let tint = {
            let fields = self.fields();
            fields.tint.clone().map(|tint| (fields.drawable.clone(), tint))
        };
        if let Some((drawable, tint)) = tint {
            let drawable = drawable.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            unsafe { with_drawable(&drawable, |button| button.set_tint_list(tint))? };
        }
        // A Drawable setter can invalidate the View synchronously. Read the
        // current target and blend mode after the tint-list callback returns.
        let blend_mode = {
            let fields = self.fields();
            fields.blend_mode.map(|mode| (fields.drawable.clone(), mode))
        };
        if let Some((drawable, mode)) = blend_mode {
            let drawable = drawable.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            unsafe { with_drawable(&drawable, |button| button.set_tint_blend_mode(mode))? };
        }
        let drawable = self.drawable().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if unsafe { with_drawable(&drawable, |button| button.is_stateful())? } {
            let recipient = self.drawable().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let state = owner.inherited_view().drawable_state()?;
            unsafe { with_drawable(&recipient, |button| button.set_state(state))? };
        }
        Ok(())
    }

    pub(crate) fn resolve_drawable(&self, direction: i32) -> Result<()> {
        if let Some(drawable) = self.drawable() {
            unsafe {
                with_drawable(&drawable, |button| {
                    button.set_layout_direction(direction == 1)
                })?
            };
        }
        Ok(())
    }

    pub(crate) fn hotspot(&self, x: f32, y: f32) -> Result<()> {
        if let Some(drawable) = self.drawable() {
            unsafe { with_drawable(&drawable, |button| button.set_hotspot(x, y))? };
        }
        Ok(())
    }

    pub(in crate::native_button) fn padding(&self, owner: &TextView) -> Result<[i32; 4]> {
        let rtl = owner.inherited_view().layout_direction()? == 1;
        let width = self.horizontal_offset_for_drawables()?;
        Ok(if rtl {
            [0, 0, width, 0]
        } else {
            [width, 0, 0, 0]
        })
    }

    /// Inset for the TextView's other horizontal drawables, measured on the same button.
    pub(crate) fn horizontal_offset_for_drawables(&self) -> Result<i32> {
        let Some(drawable) = self.drawable() else { return Ok(0); };
        unsafe { with_drawable(&drawable, |button| button.intrinsic_width()) }
    }

    pub(in crate::native_button) fn create_drawable_state(
        &self,
        owner: &TextView,
        extra_space: i32,
    ) -> Result<Option<DrawableState>> {
        let state = owner.create_drawable_state_super(extra_space.wrapping_add(1))?;
        if unsafe { owner.checked_with_default(|| self.is_checked())? } {
            crate::native_view::merge_drawable_states(state.as_ref(), Some(&CHECKED_STATE))?;
        }
        Ok(state)
    }

    pub(in crate::native_button) unsafe fn drawable_state_changed(
        &self,
        owner: &TextView,
        read: Option<&ViewReadLoan<'_>>,
    ) -> Result<()> {
        unsafe { owner.drawable_state_changed_super(read)? };
        let view = owner.inherited_view();
        if let Some(drawable) = self.drawable() {
            let changed = unsafe {
                with_drawable(&drawable, |button| {
                    Ok(button.is_stateful()? && button.set_state(view.drawable_state_in_source(read)?)?)
                })?
            };
            if changed {
                unsafe { owner.invalidate_drawable(crate::native_view::drawable_handle(&drawable))? };
            }
        }
        Ok(())
    }

    pub(in crate::native_button) unsafe fn jump(
        &self,
        owner: &TextView,
        read: Option<&ViewReadLoan<'_>>,
    ) -> Result<()> {
        unsafe { owner.jump_drawables_to_current_state_super(read)? };
        if let Some(drawable) = self.drawable() {
            unsafe { with_drawable(&drawable, |button| button.jump_to_current_state())? };
        }
        Ok(())
    }

    pub(in crate::native_button) unsafe fn verify_drawable(
        &self,
        owner: &TextView,
        who: *const c_void,
    ) -> Result<bool> {
        Ok(unsafe { owner.verify_compound_drawable_super(who)? } || self.owns_drawable(who))
    }

    pub(crate) fn owns_drawable(&self, who: *const c_void) -> bool {
        self.drawable().is_some_and(|button| crate::native_view::drawable_handle(&button) == who)
    }

    pub(in crate::native_button) unsafe fn draw(
        &self,
        owner: &TextView,
        canvas: &DrawingCanvas<'_>,
        read: &ViewReadLoan<'_>,
    ) -> Result<()> {
        let drawable = self.drawable();
        let view = owner.inherited_view();
        if let Some(drawable) = drawable.as_ref() {
            let gravity = owner.gravity() & 0x70;
            let bounds = unsafe {
                with_drawable(drawable, |button| {
                    let height = button.intrinsic_height()?;
                    let width = button.intrinsic_width()?;
                    let top = match gravity {
                        0x50 => view.height().wrapping_sub(height),
                        0x10 => view.height().wrapping_sub(height) / 2,
                        _ => 0,
                    };
                    let left = if view.layout_direction()? == 1 {
                        view.width().wrapping_sub(width)
                    } else {
                        0
                    };
                    let bounds = Rect {
                        left,
                        top,
                        right: left.wrapping_add(width),
                        bottom: top.wrapping_add(height),
                    };
                    button.set_bounds(bounds)?;
                    Ok(bounds)
                })?
            };
            if let Some(background) = view.background() {
                unsafe { with_drawable(&background, |value| value.set_hotspot_bounds(bounds))? };
            }
        }
        unsafe { owner.on_draw_super(canvas, read)? };
        if let Some(drawable) = drawable {
            let [x, y] = view.scroll();
            unsafe {
                if x != 0 || y != 0 {
                    canvas.translate(x as f32, y as f32);
                }
                let result = with_drawable(&drawable, |button| button.draw(canvas));
                if x != 0 || y != 0 {
                    canvas.translate(x.wrapping_neg() as f32, y.wrapping_neg() as f32);
                }
                result?;
            }
        }
        Ok(())
    }

    pub(in crate::native_button) unsafe fn perform_click(&self, owner: &TextView) -> Result<bool> {
        unsafe { owner.toggle_if_checkable()? };
        let handled = unsafe { owner.perform_click_super()? };
        if !handled {
            unsafe { owner.inherited_view().play_sound_effect(0)? };
        }
        Ok(handled)
    }
}

/// # Safety
/// Same TextView and its original owner across the virtual Context resource read.
pub(crate) unsafe fn state_description_string(
    owner: &TextView,
    resource: u32,
) -> Result<TextLease> {
    let view = owner.inherited_view();
    let context = view
        .context()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let resources = unsafe { context.view_resources()? }
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let value = unsafe { crate::native_system_resources::resources_text(&resources, resource)? };
    // Resources.getString strips spans. A plain resource already has its
    // immutable UTF-16 representation and can be retained directly.
    if value.text().as_any().is::<PlainText>() {
        return Ok(value);
    }
    Ok(PlainText::from_value(value.text().string_value()?).rooted())
}

pub(crate) fn checked_description_resource(checked: bool) -> u32 {
    if checked {
        r::CHECKED_LABEL
    } else {
        r::NOT_CHECKED_LABEL
    }
}

struct Methods {
    state: CompoundButtonState,
    radio: bool,
}

impl TextViewParentMethods for Methods {
    fn accessibility_class_name(&self) -> &'static [u16] {
        if self.radio {
            crate::native_view::declaration_name!("android.widget.RadioButton")
        } else {
            crate::native_view::declaration_name!("android.widget.CheckBox")
        }
    }
    fn compound_button(&self) -> Option<&CompoundButtonState> {
        Some(&self.state)
    }
    fn is_radio_button(&self) -> bool {
        self.radio
    }
    fn declaration_name(&self) -> Result<&'static [u16]> {
        Ok(if self.radio {
            crate::native_view::declaration_name!("android.widget.RadioButton")
        } else {
            crate::native_view::declaration_name!("android.widget.CheckBox")
        })
    }
    fn is_button(&self) -> bool {
        true
    }

    fn extra_compound_padding(&self, owner: &TextView) -> Result<[i32; 4]> {
        self.state.padding(owner)
    }

    unsafe fn draw_text_view(
        &self,
        owner: &TextView,
        canvas: &DrawingCanvas<'_>,
        read: &ViewReadLoan<'_>,
    ) -> Result<()> {
        unsafe { self.state.draw(owner, canvas, read) }
    }
    fn create_drawable_state(
        &self,
        owner: &TextView,
        extra_space: i32,
    ) -> Result<Option<DrawableState>> {
        self.state.create_drawable_state(owner, extra_space)
    }
    unsafe fn drawable_state_changed(
        &self,
        owner: &TextView,
        read: Option<&ViewReadLoan<'_>>,
    ) -> Result<()> {
        unsafe { self.state.drawable_state_changed(owner, read) }
    }
    unsafe fn jump_drawables_to_current_state(
        &self,
        owner: &TextView,
        read: Option<&ViewReadLoan<'_>>,
    ) -> Result<()> {
        unsafe { self.state.jump(owner, read) }
    }
    unsafe fn verify_drawable(&self, owner: &TextView, who: *const c_void) -> Result<bool> {
        unsafe { self.state.verify_drawable(owner, who) }
    }
    unsafe fn perform_click(&self, owner: &TextView) -> Result<bool> {
        unsafe { self.state.perform_click(owner) }
    }
}

pub(in crate::native_button) unsafe fn new_button(
    context: Arc<dyn ViewContext>,
    ids: &ConstructorResources,
    mut parser: Option<&mut XmlResourceParser>,
    source: u32,
    style: [u32; 2],
    radio: bool,
) -> Result<(Arc<TextView>, ViewReference)> {
    let methods = Arc::new(Methods {
        state: CompoundButtonState::default(),
        radio,
    });
    let class = methods.declaration_name()?;
    let (owner, reference) = unsafe {
        TextView::new_styled_with_parent(
            context.clone(),
            ids,
            parser.as_deref_mut(),
            source,
            style,
            class,
            (None, methods.clone()),
        )?
    };
    unsafe {
        methods
            .state
            .initialize(&owner, context.as_ref(), parser, style)?
    };
    Ok((owner, reference))
}

/// Original CheckBox constructor on the common TextView/CompoundButton allocation.
pub struct CheckBox;

impl CheckBox {
    /// # Safety
    /// Same live Context/parser on the constructing View owner.
    pub unsafe fn new_xml(
        context: Arc<dyn ViewContext>,
        ids: &ConstructorResources,
        parser: &mut XmlResourceParser,
        source: u32,
    ) -> Result<(Arc<TextView>, ViewReference)> {
        unsafe {
            new_button(
                context,
                ids,
                Some(parser),
                source,
                [r::CHECKBOXSTYLE, 0],
                false,
            )
        }
    }
}

pub(in crate::native_button) fn with_compound_button<T>(
    view: &ViewReference,
    call: impl FnOnce(&TextView, &CompoundButtonState) -> Result<T>,
) -> Result<T> {
    check_ui_owner(view.view())?;
    let allocation = view.allocation()?;
    let (owner, state) = compound_button(allocation.as_ref())
        .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
    call(owner, state)
}

pub(crate) fn compound_button(view: &dyn ViewObject) -> Option<(&TextView, &CompoundButtonState)> {
    let owner = view.text_view_superclass()?.text_view_owner();
    Some((owner, owner.parent_methods().compound_button()?))
}
