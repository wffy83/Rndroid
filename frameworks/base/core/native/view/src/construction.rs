// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/view/View.java
//   Copyright (C) 2006 The Android Open Source Project

//! Actual superclass construction used by ViewGroup and original compiled-XML inflation.
//! Styled input is obtained from the real Context Theme, not an imagined empty array.
use super::{ConstructorResources, DrawableReference, View, ViewConstructorOverrides, ViewContext,
    DEBUG_VIEW_ATTRIBUTES};
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::{styleables as r, ThemedTypedArray};
use super::construction_properties::{table_value, Transform};
use std::cell::Cell;
use std::sync::{atomic::Ordering, Arc, Mutex};

// The one original View.sThreadLocal Rect is shared by padding and legacy Insets.
// Inset callbacks can reenter on the same thread, so read and write snapshots
// without holding an exclusive borrow across a callback.
thread_local! {
    pub(super) static THREAD_LOCAL_RECT: Cell<crate::native_rect::Rect> = const {
        Cell::new(crate::native_rect::Rect { left: 0, top: 0, right: 0, bottom: 0 })
    };
}

unsafe fn background_padding(background: &DrawableReference)
    -> Result<(bool, crate::native_rect::Rect), CallbackFailure> {
    THREAD_LOCAL_RECT.with(|rect| {
        let value = rect.get();
        // Drawable's existing same-owner value adaptor borrows four coordinates.
        // Its actual getPadding algorithms have no outward View callback/retention.
        let mut padding = crate::native_graphics_drawable::Insets {
            left: value.left, top: value.top, right: value.right, bottom: value.bottom };
        let result = with_drawable(background, |drawable| drawable.get_padding(&mut padding));
        let value = crate::native_rect::Rect {
            left: padding.left, top: padding.top, right: padding.right, bottom: padding.bottom };
        // Retain original partial writes even on failure, before the caller's catch.
        rect.set(value);
        result.map(|has_padding| (has_padding, value))
    })
}

impl View {
    pub(crate) unsafe fn resolve_padding(&self) -> Result<(), CallbackFailure> {
        let direction = self.layout_direction()?;
        let context = self.context.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let compatibility = context.application_target_sdk()? < 17
            || context.application_flags()? & (1 << 22) == 0;
        if !compatibility {
            let background = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .background.clone();
            let missing = {
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                !fields.left_padding_defined || !fields.right_padding_defined
            };
            if let Some(background) = background.filter(|_| missing) {
                // Original resolvePadding ignores getPadding's boolean.
                let (_, padding) = background_padding(&background)?;
                let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if !fields.left_padding_defined { fields.user_padding_left_initial = padding.left; }
                if !fields.right_padding_defined { fields.user_padding_right_initial = padding.right; }
            }
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if direction == 1 {
                fields.user_padding_right = if fields.user_padding_start != i32::MIN {
                    fields.user_padding_start } else { fields.user_padding_right_initial };
                fields.user_padding_left = if fields.user_padding_end != i32::MIN {
                    fields.user_padding_end } else { fields.user_padding_left_initial };
            } else {
                fields.user_padding_left = if fields.user_padding_start != i32::MIN {
                    fields.user_padding_start } else { fields.user_padding_left_initial };
                fields.user_padding_right = if fields.user_padding_end != i32::MIN {
                    fields.user_padding_end } else { fields.user_padding_right_initial };
            }
            if fields.user_padding_bottom < 0 { fields.user_padding_bottom = fields.padding[3]; }
        }
        let padding = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            [fields.user_padding_left, fields.padding[1], fields.user_padding_right,
                fields.user_padding_bottom]
        };
        self.internal_set_padding(padding)?;
        self.original_allocation_for_rtl()?.on_rtl_properties_changed(direction)?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .private_flags2 |= 0x2000_0000;
        Ok(())
    }

    /// Original View(Context,null,0,0) superclass call made by the cold Decor's ViewGroup.
    /// The non-null AttributeSet constructor remains a distinct actual inflation path.
    /// # Safety
    /// Every virtual Context operation runs on its original synchronous caller with
    /// this component/image rooted throughout construction and all failing prefixes.
    pub unsafe fn new_styled_null(context: Arc<dyn ViewContext>, class_name: &[u16],
        ids: &ConstructorResources) -> Result<Arc<Self>, CallbackFailure> {
        Self::new_styled(context, class_name, ids, None, 0, 0, 0, None, None)
    }

    /// The original View(Context, AttributeSet) path over this live XmlBlock cursor.
    /// The cursor is not replaced with a null AttributeSet or copied into a new parser.
    /// # Safety
    /// Invoke on the actual inflater owner with its current START_TAG and live Context;
    /// source_layout_id is this parser's original resource ID, not a re-resolved child ID.
    pub unsafe fn new_styled_xml(context: Arc<dyn ViewContext>, class_name: &[u16],
        ids: &ConstructorResources, parser: &mut native_system_resources_client::XmlResourceParser,
        source_layout_id: u32) -> Result<Arc<Self>, CallbackFailure> {
        Self::new_styled(context, class_name, ids, Some(parser), source_layout_id, 0, 0, None, None)
    }

    /// TextView/ProgressBar's real superclass receives the original default style,
    /// rather than interpreting the widget's XML as an unstyled plain View.
    /// # Safety
    /// Same inflater caller, START_TAG cursor and actual Context/component root.
    pub unsafe fn new_styled_xml_with_style(context: Arc<dyn ViewContext>, class_name: &[u16],
        ids: &ConstructorResources, parser: &mut native_system_resources_client::XmlResourceParser,
        source_layout_id: u32, def_style_attribute: u32, def_style_resource: u32)
        -> Result<Arc<Self>, CallbackFailure> {
        Self::new_styled(context, class_name, ids, Some(parser), source_layout_id,
            def_style_attribute, def_style_resource, None, None)
    }

    /// Same original styled superclass constructor for both null and real XML
    /// attributes. `style` is [defStyleAttr, defStyleRes], not invented defaults.
    /// # Safety
    /// Same retained Context/component and original constructor call stack.
    /// Some(parser) is its actual START_TAG cursor, never a synthetic null parser.
    pub unsafe fn new_styled_with_style(context: Arc<dyn ViewContext>, class_name: &[u16],
        ids: &ConstructorResources, parser: Option<&mut native_system_resources_client::XmlResourceParser>,
        source_layout_id: u32, style: [u32; 2]) -> Result<Arc<Self>, CallbackFailure> {
        Self::new_styled(context, class_name, ids, parser, source_layout_id, style[0], style[1], None, None)
    }

    /// Same superclass body with concrete FrameLayout/Decor constructor dispatch.
    /// It does not allocate a second View or replace non-null XML with null.
    /// # Safety
    /// Methods belong to this constructor and remain on the original call stack
    /// throughout every successful and failing prefix.
    pub unsafe fn new_styled_with_overrides(context: Arc<dyn ViewContext>, class_name: &[u16],
        ids: &ConstructorResources, parser: Option<&mut native_system_resources_client::XmlResourceParser>,
        source_layout_id: u32, overrides: &dyn ViewConstructorOverrides)
        -> Result<Arc<Self>, CallbackFailure> {
        Self::new_styled(context, class_name, ids, parser, source_layout_id, 0, 0, Some(overrides), None)
    }

    /// Same selected superclass body and original style arguments with the
    /// actual declaring class's pre-initializer virtual methods.
    /// # Safety
    /// Same retained constructor Context, XML cursor and synchronous overrides.
    pub unsafe fn new_styled_with_style_and_overrides(context: Arc<dyn ViewContext>, class_name: &[u16],
        ids: &ConstructorResources, parser: Option<&mut native_system_resources_client::XmlResourceParser>,
        source_layout_id: u32, style:[u32;2], overrides:&dyn ViewConstructorOverrides)
        ->Result<Arc<Self>,CallbackFailure>{
        Self::new_styled(context,class_name,ids,parser,source_layout_id,style[0],style[1],Some(overrides),None)
    }

    /// The same styled superclass body with the actual derived class's
    /// pre-initializer drawable-state override. It is retired on bind_allocation.
    /// # Safety
    /// Same constructor stack and original class fields; the projection must not
    /// capture an outward View/component lease back into this View.
    pub unsafe fn new_styled_with_initial_drawable_state(context: Arc<dyn ViewContext>,
        class_name: &[u16], ids: &ConstructorResources,
        parser: Option<&mut native_system_resources_client::XmlResourceParser>,
        source_layout_id: u32, style: [u32; 2], initial: Arc<dyn super::InitialDrawableState>)
        -> Result<Arc<Self>, CallbackFailure> {
        Self::new_styled(context, class_name, ids, parser, source_layout_id,
            style[0], style[1], None, Some(initial))
    }

    /// Same TextView pre-initializer state with this actual APP subclass's
    /// constructor methods. It installs no replacement View or class registry.
    /// # Safety
    /// The tuple carries the same initial state and synchronous overrides on
    /// their original constructor stack through every successful or failing prefix.
    pub unsafe fn new_styled_with_initial_state_and_overrides(context:Arc<dyn ViewContext>,
        class_name:&[u16],ids:&ConstructorResources,
        parser:Option<&mut native_system_resources_client::XmlResourceParser>,source_layout_id:u32,
        style:[u32;2],initial_and_overrides:(Arc<dyn super::InitialDrawableState>,&dyn ViewConstructorOverrides))
        ->Result<Arc<Self>,CallbackFailure>{
        let(initial,overrides)=initial_and_overrides;
        Self::new_styled(context,class_name,ids,parser,source_layout_id,style[0],style[1],
            Some(overrides),Some(initial))
    }

    // Keep the original styled-constructor boundary and its synchronous subclass override.
    #[allow(clippy::too_many_arguments)]
    unsafe fn new_styled(context: Arc<dyn ViewContext>, class_name: &[u16],
        ids: &ConstructorResources, parser: Option<&mut native_system_resources_client::XmlResourceParser>,
        source_layout_id: u32, def_style_attribute: u32, def_style_resource: u32,
        overrides: Option<&dyn ViewConstructorOverrides>,
        initial_drawable_state: Option<Arc<dyn super::InitialDrawableState>>)
        -> Result<Arc<Self>, CallbackFailure> {
        let class = overrides.and_then(ViewConstructorOverrides::application_class);
        let view = Self::new_context_with_class(Some(context.clone()), class_name, ids, class)?;
        *view.initial_drawable_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = initial_drawable_state;
        view.fields.lock().unwrap_or_else(|e| e.into_inner()).source_layout_id = source_layout_id;
        let theme = context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut attributes = match parser {
            Some(parser) => theme.obtain_styled_attributes_xml_classified(parser, &r::VIEW,
                def_style_attribute, def_style_resource),
            None => theme.obtain_styled_attributes_null_classified(&r::VIEW,
                def_style_attribute, def_style_resource),
        }?;
        // Java evaluates context.getTheme before retrieveExplicitStyle can inspect
        // its debug guard. This second virtual call is not folded into the first.
        let _explicit_style_theme = context.view_theme()?;
        view.save_attribute_data_for_styleable()?;
        if DEBUG_VIEW_ATTRIBUTES.load(Ordering::Relaxed) {
            return Err(unpaired("View.saveAttributeData debug inspection"));
        }
        let mut values = 0x10;
        let mut masks = 0x10;
        let mut padding = -1;
        let mut horizontal = -1;
        let mut vertical = -1;
        let mut edges = [-1; 4];
        let mut start = i32::MIN;
        let mut end = i32::MIN;
        let mut start_defined = false;
        let mut end_defined = false;
        let mut left_padding_defined = false;
        let mut right_padding_defined = false;
        let mut background = None;
        let mut over_scroll = view.fields.lock().unwrap_or_else(|e| e.into_inner()).over_scroll_mode;
        let mut scroll = [0; 2];
        let mut transform = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0];
        let mut transform_set = false;
        let mut scroll_container_set = false;
        let mut scrollbar_style = 0;
        let mut initialize_scrollbars = false;
        let mut initialize_indicators = false;
        let target_sdk = context.application_target_sdk()?;
        let count = attributes.get_index_count()?;
        for at in 0..count {
            let index = attributes.get_index(at)?;
            match index {
                r::VIEW_BACKGROUND => {
                    background = crate::native_system_resources::styled_drawable(&attributes, index)?;
                }
                r::VIEW_SCROLLX => scroll[0] = attributes.get_dimension_pixel_offset(index, 0)?,
                r::VIEW_SCROLLY => scroll[1] = attributes.get_dimension_pixel_offset(index, 0)?,
                r::VIEW_ALPHA => view.set_constructor_alpha(attributes.get_float_classified(index, 1.0)?, overrides)?,
                r::VIEW_TRANSFORMPIVOTX | r::VIEW_TRANSFORMPIVOTY => {
                    view.set_constructor_transform(if index == r::VIEW_TRANSFORMPIVOTX {
                        Transform::PivotX } else { Transform::PivotY },
                        attributes.get_dimension_classified(index, 0.0)?)?;
                }
                r::VIEW_TRANSLATIONX | r::VIEW_TRANSLATIONY | r::VIEW_TRANSLATIONZ | r::VIEW_ELEVATION => {
                    let slot = if index == r::VIEW_TRANSLATIONX { 0 } else if index == r::VIEW_TRANSLATIONY { 1 }
                        else if index == r::VIEW_TRANSLATIONZ { 2 } else { 3 };
                    transform[slot] = attributes.get_dimension_classified(index, 0.0)?;
                    transform_set = true;
                }
                r::VIEW_ROTATION | r::VIEW_ROTATIONX | r::VIEW_ROTATIONY | r::VIEW_SCALEX | r::VIEW_SCALEY => {
                    let slot = if index == r::VIEW_ROTATION { 4 } else if index == r::VIEW_ROTATIONX { 5 }
                        else if index == r::VIEW_ROTATIONY { 6 } else if index == r::VIEW_SCALEX { 7 } else { 8 };
                    transform[slot] = attributes.get_float_classified(index, if slot >= 7 { 1.0 } else { 0.0 })?;
                    transform_set = true;
                }
                r::VIEW_BACKGROUNDTINT => {
                    // The original constructor allocates TintInfo before the
                    // TypedArray getter, and applies it only at setBackground.
                    let tint = view.background_tint_info();
                    let value = attributes.get_color_state_list(index)?;
                    let previous = {
                        let mut fields = tint.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                        let previous = std::mem::replace(&mut fields.tint, value);
                        fields.has_tint = true;
                        previous
                    };
                    drop(previous);
                }
                r::VIEW_BACKGROUNDTINTMODE => {
                    let tint = view.background_tint_info();
                    let mode = crate::native_graphics_drawable::parse_blend_mode(
                        attributes.get_int(index, -1)?, None);
                    let mut fields = tint.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    fields.blend_mode = mode;
                    fields.has_blend_mode = true;
                }
                r::VIEW_PADDING => {
                    padding = attributes.get_dimension_pixel_size(index, -1)?;
                    let mut fields = view.fields.lock().unwrap_or_else(|e| e.into_inner());
                    fields.user_padding_left_initial = padding;
                    fields.user_padding_right_initial = padding;
                    left_padding_defined = true;
                    right_padding_defined = true;
                }
                r::VIEW_PADDINGHORIZONTAL => {
                    horizontal = attributes.get_dimension_pixel_size(index, -1)?;
                    let mut fields = view.fields.lock().unwrap_or_else(|e| e.into_inner());
                    fields.user_padding_left_initial = horizontal;
                    fields.user_padding_right_initial = horizontal;
                    left_padding_defined = true;
                    right_padding_defined = true;
                }
                r::VIEW_PADDINGVERTICAL => vertical = attributes.get_dimension_pixel_size(index, -1)?,
                r::VIEW_PADDINGLEFT => {
                    edges[0] = attributes.get_dimension_pixel_size(index, -1)?;
                    let mut fields = view.fields.lock().unwrap_or_else(|e| e.into_inner());
                    fields.user_padding_left_initial = edges[0]; left_padding_defined = true;
                }
                r::VIEW_PADDINGTOP => edges[1] = attributes.get_dimension_pixel_size(index, -1)?,
                r::VIEW_PADDINGRIGHT => {
                    edges[2] = attributes.get_dimension_pixel_size(index, -1)?;
                    let mut fields = view.fields.lock().unwrap_or_else(|e| e.into_inner());
                    fields.user_padding_right_initial = edges[2]; right_padding_defined = true;
                }
                r::VIEW_PADDINGBOTTOM => edges[3] = attributes.get_dimension_pixel_size(index, -1)?,
                r::VIEW_PADDINGSTART => { start = attributes.get_dimension_pixel_size(index, i32::MIN)?;
                    start_defined = start != i32::MIN; }
                r::VIEW_PADDINGEND => { end = attributes.get_dimension_pixel_size(index, i32::MIN)?;
                    end_defined = end != i32::MIN; }
                r::VIEW_ID => view.fields.lock().unwrap_or_else(|e| e.into_inner()).id =
                    attributes.get_resource_id_classified(index, -1)?,
                r::VIEW_VISIBILITY => {
                    let value = attributes.get_int(index, 0)?;
                    if value != 0 { values |= table_value(&[0, 4, 8], value)?; masks |= 0x0c; }
                }
                r::VIEW_LAYOUTDIRECTION => {
                    // These are raw constructor writes, not setLayoutDirection's later
                    // resolve/invalidate callbacks. Clear commits before the TypedArray read.
                    view.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags2 &= !0x3c;
                    let direction = attributes.get_int(index, -1)?;
                    let direction = if direction == -1 { 2 } else { table_value(&[0, 1, 2, 3], direction)? };
                    view.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags2 |= direction << 2;
                }
                r::VIEW_TEXTDIRECTION => {
                    view.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags2 &= !0x01c0;
                    let direction = attributes.get_int(index, -1)?;
                    if direction != -1 {
                        let direction = table_value(&[0, 1, 2, 3, 4, 5, 6, 7], direction)?;
                        view.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags2 |= direction << 6;
                    }
                }
                r::VIEW_TEXTALIGNMENT => {
                    view.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags2 &= !0xe000;
                    let alignment = table_value(&[0, 1, 2, 3, 4, 5, 6], attributes.get_int(index, 1)?)?;
                    view.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags2 |= alignment << 13;
                }
                r::VIEW_DRAWINGCACHEQUALITY => {
                    let quality = attributes.get_int(index, 0)?;
                    if quality != 0 { values |= table_value(&[0, 0x80000, 0x100000], quality)?; masks |= 0x180000; }
                }
                r::VIEW_CONTENTDESCRIPTION => view.set_content_description(
                    attributes.get_string_units_classified(index)?.map(Arc::new), None)?,
                r::VIEW_ACCESSIBILITYTRAVERSALBEFORE | r::VIEW_ACCESSIBILITYTRAVERSALAFTER =>
                    view.set_constructor_traversal(usize::from(index == r::VIEW_ACCESSIBILITYTRAVERSALAFTER),
                        attributes.get_resource_id_classified(index, -1)?)?,
                r::VIEW_LABELFOR => view.set_constructor_label_for(attributes.get_resource_id_classified(index, -1)?)?,
                r::VIEW_NEXTFOCUSLEFT | r::VIEW_NEXTFOCUSRIGHT | r::VIEW_NEXTFOCUSUP
                    | r::VIEW_NEXTFOCUSDOWN | r::VIEW_NEXTFOCUSFORWARD | r::VIEW_NEXTCLUSTERFORWARD => {
                    let slot = if index == r::VIEW_NEXTFOCUSLEFT { 0 } else if index == r::VIEW_NEXTFOCUSRIGHT { 1 }
                        else if index == r::VIEW_NEXTFOCUSUP { 2 } else if index == r::VIEW_NEXTFOCUSDOWN { 3 }
                        else if index == r::VIEW_NEXTFOCUSFORWARD { 4 } else { 5 };
                    let id = attributes.get_resource_id_classified(index, -1)?;
                    view.fields.lock().unwrap_or_else(|e| e.into_inner()).next_focus_ids[slot] = id;
                }
                r::VIEW_ALLOWCLICKWHENDISABLED => view.set_constructor_flag4(0x1000,
                    attributes.get_boolean_classified(index, false)?),
                r::VIEW_FITSSYSTEMWINDOWS => add_boolean_flag(&attributes, index, false, 2,
                    &mut values, &mut masks)?,
                r::VIEW_FOCUSABLE => {
                    let focusable = if attributes.get_type(index)? == 18 {
                        i32::from(attributes.get_boolean_classified(index, false)?)
                    } else { attributes.get_int(index, 0x10)? };
                    values = (values & !0x11) | focusable;
                    if values & 0x10 == 0 { masks |= 0x11; }
                }
                r::VIEW_FOCUSABLEINTOUCHMODE => {
                    if attributes.get_boolean_classified(index, false)? {
                        values = (values & !0x10) | 0x0004_0001; masks |= 0x0004_0011;
                    }
                }
                r::VIEW_CLICKABLE => add_boolean_flag(&attributes, index, false, 0x4000,
                    &mut values, &mut masks)?,
                r::VIEW_LONGCLICKABLE => add_boolean_flag(&attributes, index, false, 0x200000,
                    &mut values, &mut masks)?,
                r::VIEW_CONTEXTCLICKABLE => add_boolean_flag(&attributes, index, false, 0x800000,
                    &mut values, &mut masks)?,
                r::VIEW_SAVEENABLED => {
                    if !attributes.get_boolean_classified(index, true)? { values |= 0x10000; masks |= 0x10000; }
                }
                r::VIEW_DUPLICATEPARENTSTATE => add_boolean_flag(&attributes, index, false, 0x400000,
                    &mut values, &mut masks)?,
                r::VIEW_SOUNDEFFECTSENABLED => {
                    if !attributes.get_boolean_classified(index, true)? { values &= !0x08000000; masks |= 0x08000000; }
                }
                r::VIEW_HAPTICFEEDBACKENABLED => {
                    if !attributes.get_boolean_classified(index, true)? { values &= !0x10000000; masks |= 0x10000000; }
                }
                r::VIEW_KEEPSCREENON => add_boolean_flag(&attributes, index, false, 0x4000000,
                    &mut values, &mut masks)?,
                r::VIEW_FILTERTOUCHESWHENOBSCURED => add_boolean_flag(&attributes, index, false, 0x400,
                    &mut values, &mut masks)?,
                r::VIEW_OVERSCROLLMODE => over_scroll = attributes.get_int(index, 1)?,
                r::VIEW_ISSCROLLCONTAINER => {
                    scroll_container_set = true;
                    if attributes.get_boolean_classified(index, false)? { view.set_scroll_container(true)?; }
                }
                r::VIEW_SCROLLBARS => {
                    let bars = attributes.get_int(index, 0)?;
                    if bars != 0 { values |= bars; masks |= 0x0300; initialize_scrollbars = true; }
                }
                r::VIEW_SCROLLBARSTYLE => {
                    scrollbar_style = attributes.get_int(index, 0)?;
                    if scrollbar_style != 0 { values |= scrollbar_style & 0x0300_0000; masks |= 0x0300_0000; }
                }
                r::VIEW_FADINGEDGE | r::VIEW_REQUIRESFADINGEDGE => {
                    if index != r::VIEW_FADINGEDGE || target_sdk < 14 {
                        let fading = attributes.get_int(index, 0)?;
                        if fading != 0 {
                            values |= fading;
                            masks |= super::scrollbars::FADING_EDGE_MASK;
                            view.initialize_fading_edge(&attributes)?;
                        }
                    }
                }
                r::VIEW_SCROLLINDICATORS => {
                    let indicators = attributes.get_int(index, 0)?.wrapping_shl(8) & super::scrollbars::SCROLL_INDICATOR_MASK;
                    if indicators != 0 {
                        view.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags3 |= indicators;
                        initialize_indicators = true;
                    }
                }
                r::VIEW_IMPORTANTFORACCESSIBILITY => view.set_important_for_accessibility(attributes.get_int(index, 0)?)?,
                r::VIEW_ACCESSIBILITYDATASENSITIVE => view.set_accessibility_data_sensitive(attributes.get_int(index, 0)?)?,
                r::VIEW_ACCESSIBILITYLIVEREGION => view.set_constructor_live_region(attributes.get_int(index, 0)?)?,
                r::VIEW_TRANSITIONNAME => view.set_transition_name(attributes.get_string_units_classified(index)?.map(Arc::new)),
                r::VIEW_NESTEDSCROLLINGENABLED => view.set_nested_scrolling_enabled(
                    attributes.get_boolean_classified(index, false)?)?,
                r::VIEW_SCREENREADERFOCUSABLE => {
                    if attributes.peek_value_is_some(index)? { view.set_constructor_accessibility_flag(
                        0x1000_0000, attributes.get_boolean_classified(index, false)?)?; }
                }
                r::VIEW_ACCESSIBILITYHEADING => view.set_constructor_accessibility_flag(i32::MIN,
                    attributes.get_boolean_classified(index, false)?)?,
                r::VIEW_KEYBOARDNAVIGATIONCLUSTER => {
                    if attributes.peek_value_is_some(index)? { view.set_constructor_flag3(0x8000,
                        attributes.get_boolean_classified(index, true)?); }
                }
                r::VIEW_FOCUSEDBYDEFAULT => {
                    if attributes.peek_value_is_some(index)? { view.set_constructor_focused_by_default(
                        attributes.get_boolean_classified(index, true)?)?; }
                }
                r::VIEW_IMPORTANTFORAUTOFILL => {
                    if attributes.peek_value_is_some(index)? { view.set_important_for_autofill(attributes.get_int(index, 0)?); }
                }
                r::VIEW_IMPORTANTFORCONTENTCAPTURE => {
                    if attributes.peek_value_is_some(index)? { view.set_important_for_content_capture(attributes.get_int(index, 0)?); }
                }
                r::VIEW_ISCREDENTIAL => {
                    if attributes.peek_value_is_some(index)? { view.set_constructor_flag4(0x20000,
                        attributes.get_boolean_classified(index, false)?); }
                }
                r::VIEW_SCROLLCAPTUREHINT => view.set_constructor_scroll_capture_hint(attributes.get_int(index, 0)?),
                r::VIEW_CLIPTOOUTLINE => view.set_clip_to_outline(attributes.get_boolean_classified(index, false)?)?,
                r::VIEW_PREFERKEEPCLEAR => view.set_prefer_keep_clear(attributes.get_boolean_classified(index, false)?)?,
                r::VIEW_AUTOHANDWRITINGENABLED => view.set_auto_handwriting_enabled(attributes.get_boolean_classified(index, true)?)?,
                r::VIEW_FORCEDARKALLOWED => { view.constructor_render_node()?.set_force_dark_allowed(attributes.get_boolean_classified(index, true)?); }
                r::VIEW_OUTLINESPOTSHADOWCOLOR => {
                    if view.constructor_render_node()?.set_spot_shadow_color(attributes.get_color(index, 0xff00_0000u32 as i32)?) {
                        view.invalidate_view_property(true, true)?;
                    }
                }
                r::VIEW_OUTLINEAMBIENTSHADOWCOLOR => {
                    if view.constructor_render_node()?.set_ambient_shadow_color(attributes.get_color(index, 0xff00_0000u32 as i32)?) {
                        view.invalidate_view_property(true, true)?;
                    }
                }
                r::VIEW_LAYERTYPE => view.set_constructor_layer_type(attributes.get_int(index, 0)?)?,
                r::VIEW_VERTICALSCROLLBARPOSITION => {
                    let position = attributes.get_int(index, 0)?;
                    view.fields.lock().unwrap_or_else(|e| e.into_inner()).vertical_scrollbar_position = position;
                }
                r::VIEW_MINWIDTH => {
                    let minimum = attributes.get_dimension_pixel_size(index, 0)?;
                    view.fields.lock().unwrap_or_else(|e| e.into_inner()).minimum_width = minimum;
                }
                r::VIEW_MINHEIGHT => {
                    let minimum = attributes.get_dimension_pixel_size(index, 0)?;
                    view.fields.lock().unwrap_or_else(|e| e.into_inner()).minimum_height = minimum;
                }
                r::VIEW_FOREGROUND => {
                    if target_sdk >= 23 || overrides.map_or(false, |methods| methods.is_frame_layout()) {
                        let foreground = crate::native_system_resources::styled_drawable(&attributes, index)?
                            .map(|drawable| Arc::new(Mutex::new(drawable)));
                        view.set_foreground(foreground)?;
                    }
                }
                r::VIEW_FOREGROUNDGRAVITY => {
                    if target_sdk >= 23 || overrides.map_or(false, |methods| methods.is_frame_layout()) {
                        let gravity = attributes.get_int(index, 0)?;
                        match overrides {
                            Some(methods) => methods.set_foreground_gravity(&view, gravity)?,
                            None => view.set_foreground_gravity(gravity)?,
                        }
                    }
                }
                r::VIEW_FOREGROUNDTINT => {
                    if target_sdk >= 23 || overrides.map_or(false, |methods| methods.is_frame_layout()) {
                        view.set_foreground_tint_list(attributes.get_color_state_list(index)?)?;
                    }
                }
                r::VIEW_FOREGROUNDTINTMODE => {
                    if target_sdk >= 23 || overrides.map_or(false, |methods| methods.is_frame_layout()) {
                        view.set_foreground_tint_blend_mode(crate::native_graphics_drawable::parse_blend_mode(
                            attributes.get_int(index, -1)?, None))?;
                    }
                }
                r::VIEW_FOREGROUNDINSIDEPADDING => {
                    if target_sdk >= 23 || overrides.map_or(false, |methods| methods.is_frame_layout()) {
                        let current = {
                            let mut fields = view.fields.lock().unwrap_or_else(|error| error.into_inner());
                            fields.foreground_info.get_or_insert_with(super::ForegroundInfo::default)
                                .inside_padding
                        };
                        let inside = attributes.get_boolean_classified(index, current)?;
                        view.fields.lock().unwrap_or_else(|error| error.into_inner())
                            .foreground_info.as_mut().unwrap().inside_padding = inside;
                    }
                }
                r::VIEW_FORCEHASOVERLAPPINGRENDERING => {
                    if attributes.peek_value_is_some(index)? {
                        view.force_has_overlapping_rendering(
                            attributes.get_boolean_classified(index, true)?);
                    }
                }
                r::VIEW_DEFAULTFOCUSHIGHLIGHTENABLED => {
                    if attributes.peek_value_is_some(index)? {
                        view.set_default_focus_highlight_enabled(
                            attributes.get_boolean_classified(index, true)?);
                    }
                }
                r::VIEW_OUTLINEPROVIDER => view.set_outline_provider_from_attribute(
                    attributes.get_int(index, 0)?)?,
                r::VIEW_HANDWRITINGBOUNDSOFFSETLEFT | r::VIEW_HANDWRITINGBOUNDSOFFSETTOP
                    | r::VIEW_HANDWRITINGBOUNDSOFFSETRIGHT | r::VIEW_HANDWRITINGBOUNDSOFFSETBOTTOM => {
                    let offset = attributes.get_dimension_classified(index, 0.0)?;
                    let slot = if index == r::VIEW_HANDWRITINGBOUNDSOFFSETLEFT { 0 }
                        else if index == r::VIEW_HANDWRITINGBOUNDSOFFSETTOP { 1 }
                        else if index == r::VIEW_HANDWRITINGBOUNDSOFFSETRIGHT { 2 } else { 3 };
                    view.fields.lock().unwrap_or_else(|error| error.into_inner())
                        .handwriting_bounds_offsets[slot] = offset;
                }
                r::VIEW_FADINGEDGELENGTH | r::VIEW_SCROLLBARSIZE | r::VIEW_SCROLLBARTHUMBHORIZONTAL
                    | r::VIEW_SCROLLBARTHUMBVERTICAL | r::VIEW_SCROLLBARTRACKHORIZONTAL
                    | r::VIEW_SCROLLBARTRACKVERTICAL | r::VIEW_SCROLLBARFADEDURATION
                    | r::VIEW_SCROLLBARDEFAULTDELAYBEFOREFADE => {
                    // Original constructor switch has no cases for these values.
                    // The original fading-edge and scrollbar initializers read these attributes.
                }
                r::VIEW_STATELISTANIMATOR => {
                    let id = attributes.get_resource_id_classified(index, 0)? as u32;
                    let animator = view.load_state_list_animator(id)?;
                    view.set_state_list_animator(animator)?;
                }
                r::VIEW_TOOLTIPTEXT => view.set_tooltip_text(
                    crate::native_system_resources::styled_text(&attributes, index)?
                        .map(|text| text.resident()))?,
                r::VIEW_POINTERICON => {
                    if attributes.get_resource_id_classified(index, 0)? != 0 {
                        return Err(unpaired_attribute(index, class_name, def_style_attribute,
                            def_style_resource, source_layout_id, "PointerIcon XML resource"));
                    }
                    let icon = attributes.get_int(index, 1)?; // TYPE_NOT_SPECIFIED
                    view.fields.lock().unwrap_or_else(|error| error.into_inner()).pointer_icon_type =
                        (icon != 1).then_some(icon);
                }
                r::VIEW_TAG => view.set_tag(
                    crate::native_system_resources::styled_text(&attributes, index)?
                        .map(super::ViewTag::from_xml_text).transpose()?)?,
                r::VIEW_ONCLICK => return Err(unpaired_attribute(index, class_name,
                        def_style_attribute, def_style_resource, source_layout_id, "direct")),
                r::VIEW_ACCESSIBILITYPANETITLE => {
                    if attributes.peek_value_is_some(index)? {
                        view.set_accessibility_pane_title(
                            attributes.get_string_units_classified(index)?.map(Arc::new))?;
                    }
                }
                r::VIEW_AUTOFILLHINTS => {
                    if attributes.peek_value_is_some(index)? {
                        return Err(unpaired_attribute(index, class_name,
                            def_style_attribute, def_style_resource, source_layout_id, "nullable-present"));
                    }
                }
                // This is Java's genuinely absent switch case, not a fallback for a
                // missing setter: every original API34 switch case is paired above
                // or explicitly reports its still-unissued positive receiver.
                _ => {},
            }
        }
        view.set_over_scroll_mode(over_scroll)?;
        {
            let mut fields = view.fields.lock().unwrap_or_else(|e| e.into_inner());
            fields.user_padding_start = start; fields.user_padding_end = end;
        }
        if let Some(background) = background {
            let background = Some(Arc::new(Mutex::new(background)));
            match overrides {
                Some(methods) => methods.set_background(&view, background)?,
                None => view.set_background_drawable(background)?,
            }
        }
        {
            let mut fields = view.fields.lock().unwrap_or_else(|e| e.into_inner());
            // The background records its own padding first. The XML constructor then
            // restores these local attribute-presence flags at its original suffix.
            fields.left_padding_defined = left_padding_defined;
            fields.right_padding_defined = right_padding_defined;
            if padding >= 0 {
                edges = [padding; 4];
                fields.user_padding_left_initial = padding;
                fields.user_padding_right_initial = padding;
            } else {
                if horizontal >= 0 { edges[0] = horizontal; edges[2] = horizontal;
                    fields.user_padding_left_initial = horizontal;
                    fields.user_padding_right_initial = horizontal; }
                if vertical >= 0 { edges[1] = vertical; edges[3] = vertical; }
            }
        }
        // Preserve both real getApplicationInfo evaluations, including the pre-17
        // short circuit before hasRtlSupport. No flags are guessed from ActivityInfo.
        let rtl_compat = context.application_target_sdk()? < 17
            || context.application_flags()? & (1 << 22) == 0;
        let actual_padding = {
            let mut fields = view.fields.lock().unwrap_or_else(|e| e.into_inner());
            if rtl_compat {
                if !fields.left_padding_defined && start_defined { edges[0] = start; }
                if !fields.right_padding_defined && end_defined { edges[2] = end; }
                if edges[0] >= 0 { fields.user_padding_left_initial = edges[0]; }
                if edges[2] >= 0 { fields.user_padding_right_initial = edges[2]; }
            } else if !start_defined && !end_defined {
                if fields.left_padding_defined { fields.user_padding_left_initial = edges[0]; }
                if fields.right_padding_defined { fields.user_padding_right_initial = edges[2]; }
            }
            [fields.user_padding_left_initial,
                if edges[1] >= 0 { edges[1] } else { fields.padding[1] },
                fields.user_padding_right_initial,
                if edges[3] >= 0 { edges[3] } else { fields.padding[3] }]
        };
        view.internal_set_padding(actual_padding)?;
        if masks != 0 { view.set_constructor_flags(values, masks, overrides)?; }
        if initialize_scrollbars { view.initialize_scrollbars(&attributes)?; }
        if initialize_indicators { view.initialize_scroll_indicators()?; }
        // recycle is the original normal suffix, not an invented finally for failures
        // during obtain/setters. Final Drop still releases this array's source lease.
        attributes.recycle_classified()?;
        if scrollbar_style != 0 {
            let padding = {
                let fields = view.fields.lock().unwrap_or_else(|e| e.into_inner());
                [fields.user_padding_left, fields.padding[1], fields.user_padding_right, fields.user_padding_bottom]
            };
            view.internal_set_padding(padding)?;
        }
        if scroll != [0; 2] { view.scroll_to_during_construction(scroll[0], scroll[1], overrides)?; }
        if transform_set {
            view.set_constructor_transform(Transform::TranslationX, transform[0])?;
            view.set_constructor_transform(Transform::TranslationY, transform[1])?;
            view.set_constructor_transform(Transform::TranslationZ, transform[2])?;
            view.set_elevation(transform[3])?;
            view.set_constructor_transform(Transform::Rotation, transform[4])?;
            view.set_constructor_transform(Transform::RotationX, transform[5])?;
            view.set_constructor_transform(Transform::RotationY, transform[6])?;
            view.set_constructor_transform(Transform::ScaleX, transform[7])?;
            view.set_constructor_transform(Transform::ScaleY, transform[8])?;
        }
        if !scroll_container_set && values & 0x200 != 0 { view.set_scroll_container(true)?; }
        view.compute_opaque_flags()?;
        Ok(view)
    }

    /// Original background setter, retaining this exact Drawable object. Every receiver
    /// borrow releases its field guard before callbacks; callback-last and failed-prefix
    /// state assignments are preserved instead of rolling back a partly changed View.
    /// # Safety
    /// Original virtual View.setBackgroundColor on this same allocation.
    /// # Safety
    /// Original serialized View owner and complete source through callbacks.
    pub unsafe fn set_background_color(self: &Arc<Self>, color: u32)
        -> Result<(), CallbackFailure> {
        if let Some(result) = self.application_class().and_then(|class|
            class.set_background_color(self, color)) { return result; }
        self.set_background_color_super(color)
    }
    /// Explicit View superclass body, including the original ColorDrawable
    /// mutate/setColor path rather than replacing an existing background.
    /// # Safety
    /// Same graphics/hierarchy owner, no View field guard across callbacks.
    pub unsafe fn set_background_color_super(self: &Arc<Self>, color: u32)
        -> Result<(), CallbackFailure> {
        let background = self.background();
        let is_color = background.as_ref().map(|background|
            with_drawable(background, |drawable| Ok(drawable.color_drawable_color().is_some())))
            .transpose()?.unwrap_or(false);
        if is_color {
            let background = background.as_ref().expect("same checked ColorDrawable reference");
            with_drawable(background, |drawable| drawable.mutate()?.set_color(color))?;
            self.compute_opaque_flags()?;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).background_resource = 0;
            Ok(())
        } else {
            let drawable = Arc::new(Mutex::new(crate::native_graphics_drawable::new_color_instance(color)?));
            self.set_background_drawable(Some(drawable))
        }
    }

    /// Invoke synchronously on this View's actual Context/component owner.
    /// # Safety
    /// Retain this complete View/Context and the same old/incoming Drawables on
    /// their original serialized caller through weak callbacks, failure and foreign release RETURN.
    pub unsafe fn set_background_drawable(self: &Arc<Self>, background: Option<DrawableReference>)
        -> Result<(), CallbackFailure> {
        self.compute_opaque_flags()?;
        let old = self.fields.lock().unwrap_or_else(|error| error.into_inner()).background.clone();
        let same = match (&old, &background) {
            (None, None) => true,
            (Some(old), Some(background)) => drawable_handle(old) == drawable_handle(background),
            _ => false,
        };
        if same { return Ok(()); }
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).background_resource = 0;
        if let Some(old) = &old {
            if self.fields.lock().unwrap_or_else(|error| error.into_inner()).attach_info.is_some() {
                with_drawable(old, |drawable| drawable.set_visible(false, false))?;
            }
            with_drawable(old, |drawable| { drawable.set_callback(None); Ok(()) })?;
            self.unschedule_drawable_all(old)?;
        }
        let request_layout = if let Some(background) = &background {
            self.fields.lock().unwrap_or_else(|error| error.into_inner())
                .private_flags2 &= !0x4000_0000;
            let rtl = self.layout_direction()?;
            with_drawable(background, |drawable| drawable.set_layout_direction(rtl == 1))?;
            let (has_padding, padding) = background_padding(background)?;
            let padding = has_padding.then_some(padding);
            if let Some(padding) = padding {
                self.fields.lock().unwrap_or_else(|error| error.into_inner())
                    .private_flags2 &= !0x2000_0000;
                let rtl = with_drawable(background, |drawable| drawable.get_layout_direction())?;
                let edges = if rtl { [padding.right, padding.top, padding.left, padding.bottom] }
                    else { [padding.left, padding.top, padding.right, padding.bottom] };
                {
                    let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
                    fields.user_padding_left_initial = edges[0];
                    fields.user_padding_right_initial = edges[2];
                }
                self.internal_set_padding(edges)?;
                let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
                fields.left_padding_defined = false;
                fields.right_padding_defined = false;
            }
            // Read the current mBackground at this original point, not the value held
            // before callbacks during old removal/padding. Height comparison short-
            // circuits the width getters exactly as in the original boolean expression.
            let current = self.fields.lock().unwrap_or_else(|error| error.into_inner()).background.clone();
            let mut request_layout = match current {
                None => true,
                Some(current) => {
                    with_drawable(&current, |drawable| drawable.minimum_height())?
                        != with_drawable(background, |drawable| drawable.minimum_height())?
                    || with_drawable(&current, |drawable| drawable.minimum_width())?
                        != with_drawable(background, |drawable| drawable.minimum_width())?
                }
            };
            self.fields.lock().unwrap_or_else(|error| error.into_inner()).background = Some(background.clone());
            if with_drawable(background, |drawable| drawable.is_stateful())? {
                let state = self.drawable_state()?;
                with_drawable(background, |drawable| drawable.set_state(state))?;
            }
            if self.fields.lock().unwrap_or_else(|error| error.into_inner()).attach_info.is_some() {
                let visible = self.window_visibility()? == 0 && self.is_shown()?;
                with_drawable(background, |drawable| drawable.set_visible(visible, false))?;
            }
            self.apply_background_tint()?;
            let callback: Arc<dyn crate::native_graphics_drawable::BackgroundDrawableCallback> =
                self.clone();
            with_drawable(background, |drawable| { drawable.set_callback(Some(callback)); Ok(()) })?;
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            if fields.private_flags & 0x80 != 0 {
                fields.private_flags &= !0x80;
                request_layout = true;
            }
            request_layout
        } else {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            fields.background = None;
            if fields.view_flags & 0x80 != 0 && fields.default_focus_highlight.is_none()
                && fields.foreground_info.as_ref().map_or(true, |foreground| foreground.drawable.is_none()) {
                fields.private_flags |= 0x80;
            }
            true
        };
        self.compute_opaque_flags()?;
        if request_layout { self.request_layout()?; }
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).background_size_changed = true;
        self.invalidate_detached(true, true)?;
        self.invalidate_outline()?;
        Ok(())
    }

    /// Same View.setForeground object, retaining callback-last and all partially
    /// committed state. A detached receiver does not create an attached ViewRoot.
    /// # Safety
    /// Run on the actual synchronous View/Context callback owner.
    pub unsafe fn set_foreground(self: &Arc<Self>, foreground: Option<DrawableReference>)
        -> Result<(), CallbackFailure> {
        let old = {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            if fields.foreground_info.is_none() {
                if foreground.is_none() { return Ok(()); }
                fields.foreground_info = Some(super::ForegroundInfo::default());
            }
            fields.foreground_info.as_ref().unwrap().drawable.clone()
        };
        let same = match (&old, &foreground) {
            (None, None) => true,
            (Some(old), Some(foreground)) => drawable_handle(old) == drawable_handle(foreground),
            _ => false,
        };
        if same { return Ok(()); }
        if let Some(old) = &old {
            if self.fields.lock().unwrap_or_else(|error| error.into_inner()).attach_info.is_some() {
                with_drawable(old, |drawable| drawable.set_visible(false, false))?;
            }
            with_drawable(old, |drawable| { drawable.set_callback(None); Ok(()) })?;
            self.unschedule_drawable_all(old)?;
        }
        {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            let info = fields.foreground_info.as_mut().unwrap();
            info.drawable = foreground.clone();
            info.bounds_changed = true;
        }
        if let Some(foreground) = &foreground {
            self.fields.lock().unwrap_or_else(|error| error.into_inner()).private_flags &= !0x80;
            let rtl = self.layout_direction()?;
            with_drawable(foreground, |drawable| drawable.set_layout_direction(rtl == 1))?;
            if with_drawable(foreground, |drawable| drawable.is_stateful())? {
                let state = self.drawable_state()?;
                with_drawable(foreground, |drawable| drawable.set_state(state))?;
            }
            self.apply_foreground_tint()?;
            if self.fields.lock().unwrap_or_else(|error| error.into_inner()).attach_info.is_some() {
                let visible = self.window_visibility()? == 0 && self.is_shown()?;
                with_drawable(foreground, |drawable| drawable.set_visible(visible, false))?;
            }
            let callback: Arc<dyn crate::native_graphics_drawable::BackgroundDrawableCallback> =
                self.clone();
            with_drawable(foreground, |drawable| { drawable.set_callback(Some(callback)); Ok(()) })?;
        } else {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            if fields.view_flags & 0x80 != 0 && fields.background.is_none()
                && fields.default_focus_highlight.is_none() { fields.private_flags |= 0x80; }
        }
        self.request_layout()?;
        self.invalidate_detached(true, true)
    }

    /// Original foreground-gravity normalization and requestLayout; no drawable copy.
    pub fn set_foreground_gravity(&self, mut gravity: i32) -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            let info = fields.foreground_info.get_or_insert_with(super::ForegroundInfo::default);
            if info.gravity == gravity { return Ok(()); }
            if gravity & 0x0080_0007 == 0 { gravity |= 0x0080_0003; }
            if gravity & 0x70 == 0 { gravity |= 0x30; }
            info.gravity = gravity;
        }
        self.request_layout()
    }

    /// Original unscheduleDrawable(who) overload. It does not verify who and
    /// does not touch detached HandlerActionQueue entries or delayed messages.
    /// # Safety
    /// Caller retains this same View/Root and original Drawable on its actual owner.
    pub unsafe fn unschedule_drawable_all(&self, who: &DrawableReference) -> Result<(), CallbackFailure> {
        if let Some(info) = self.attach_info() {
            let root = info.view_root.rooted()
                .ok_or_else(|| unpaired("attached View lost original Root"))?.into_owned()?;
            root.choreographer().remove_callbacks_for_object_token(1, None, drawable_handle(who))?;
        }
        // The original overload does nothing when the actual mAttachInfo is null.
        Ok(())
    }

    /// Shared original saveAttributeDataForStyleable debug guard. No no-op default
    /// claims that the live layout-inspection branch or its Theme queries are available.
    pub fn save_attribute_data_for_styleable(&self) -> Result<(), CallbackFailure> {
        if DEBUG_VIEW_ATTRIBUTES.load(Ordering::Relaxed) {
            Err(unpaired("View attribute-resolution-stack debug inspection"))
        } else { Ok(()) }
    }

    /// Original absolute-padding setter, with its prefix preserved before the shared
    /// padding body. A later requestLayout/outline failure does not revert these fields.
    /// # Safety
    /// Actual outline/Context callbacks stay on this View's original caller.
    pub unsafe fn set_padding(&self, padding: [i32; 4]) -> Result<(), CallbackFailure> {
        if let Some(class) = self.application_class() {
            let view = crate::native_view::ViewObject::inherited_view(self);
            if let Some(result) = class.set_padding(&view, padding) {
                return result;
            }
        }
        let allocation = self.original_allocation_for_rtl()?;
        if let Some(item) = allocation.action_menu_item_view() {
            return item.set_item_padding(padding);
        }
        if let Some(text) = allocation.text_view_superclass() {
            return text.text_view_owner().set_padding_super(padding);
        }
        self.set_padding_super(padding)
    }
    /// The statically selected View superclass body of the SAME object.
    /// # Safety
    /// Use this same View superclass on its original constructor/hierarchy caller.
    /// Keep Context, Drawables and complete component/code through layout/outline callbacks and CF release.
    pub unsafe fn set_padding_super(&self,padding:[i32;4])->Result<(),CallbackFailure>{
        {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            fields.private_flags2 &= !0x2000_0000;
            fields.user_padding_start = i32::MIN;
            fields.user_padding_end = i32::MIN;
            fields.user_padding_left_initial = padding[0];
            fields.user_padding_right_initial = padding[2];
            fields.left_padding_defined = true;
            fields.right_padding_defined = true;
        }
        self.internal_set_padding(padding)
    }

    /// Original relative padding, including later re-resolution on RTL changes.
    /// # Safety
    /// Same complete View and original hierarchy owner through layout callbacks.
    pub unsafe fn set_padding_relative(&self, start: i32, top: i32, end: i32, bottom: i32)
        -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.private_flags2 &= !0x2000_0000;
            fields.user_padding_start = start;
            fields.user_padding_end = end;
            fields.left_padding_defined = true;
            fields.right_padding_defined = true;
        }
        let (left, right) = if self.layout_direction()? == 1 { (end, start) } else { (start, end) };
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.user_padding_left_initial = left;
            fields.user_padding_right_initial = right;
        }
        self.internal_set_padding([left, top, right, bottom])
    }

    pub(super) unsafe fn internal_set_padding(&self, mut padding: [i32; 4]) -> Result<(), CallbackFailure> {
        let flags = {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            fields.user_padding_left = padding[0];
            fields.user_padding_right = padding[2];
            fields.user_padding_bottom = padding[3];
            fields.view_flags
        };
        if flags & 0x200 != 0 {
            let offset = if flags & 0x0100_0000 == 0 { 0 } else { self.scrollbar_size(true)? };
            let position = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).vertical_scrollbar_position;
            match position {
                0 => if self.layout_direction()? == 1 { padding[0] = padding[0].wrapping_add(offset); }
                    else { padding[2] = padding[2].wrapping_add(offset); },
                1 => padding[0] = padding[0].wrapping_add(offset),
                2 => padding[2] = padding[2].wrapping_add(offset),
                _ => {},
            }
        }
        if flags & 0x100 != 0 && flags & 0x0100_0000 != 0 {
            padding[3] = padding[3].wrapping_add(self.scrollbar_size(false)?);
        }
        let changed = {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            let changed = fields.padding != padding;
            fields.padding = padding;
            changed
        };
        if changed {
            self.request_layout()?;
            self.invalidate_outline()?;
        }
        // Original ViewGroup.internalSetPadding suffix follows successful super.
        // The constructor's not-yet-published Group records this same initial
        // flag at allocation, before any concrete consumer can observe it.
        let allocation = self.allocation.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(allocation) = allocation.and_then(|allocation| allocation.upgrade()) {
            if let Some(group) = allocation.inherited_group() { group.update_padding_flag(); }
            allocation.on_internal_padding_set(padding)?;
        }
        Ok(())
    }

    /// Original resetPaddingToInitialValues only resets the resolved left and right padding.
    pub(crate) fn reset_horizontal_padding_to_initial_values(&self) -> Result<(), CallbackFailure> {
        let direction = self.layout_direction()?;
        let context = self.context.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let compatible = context.application_target_sdk()? < 17 || context.application_flags()? & (1 << 22) == 0;
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let initial = [fields.user_padding_left_initial, fields.user_padding_right_initial];
        let relative = [fields.user_padding_start, fields.user_padding_end];
        for side in 0..2 {
            let requested = relative[if direction == 1 { 1 - side } else { side }];
            fields.padding[side * 2] = if compatible || requested < 0 { initial[side] } else { requested };
        }
        Ok(())
    }

    /// Write one resolved horizontal padding value without changing user padding.
    pub(crate) fn set_resolved_horizontal_padding(&self, left: bool, padding: i32) -> bool {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        std::mem::replace(&mut fields.padding[if left { 0 } else { 2 }], padding) != padding
    }

    pub(super) fn compute_opaque_flags(&self) -> Result<(), CallbackFailure> {
        let background = self.fields.lock().unwrap_or_else(|error| error.into_inner()).background.clone();
        let opaque = match background {
            Some(background) => (unsafe { with_drawable(&background, |drawable| drawable.opacity())? }) == -1,
            None => false,
        };
        let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
        if opaque { fields.private_flags |= 0x0080_0000; }
        else { fields.private_flags &= !0x0080_0000; }
        if fields.view_flags & 0x300 == 0 || fields.view_flags & 0x0300_0000 == 0
            || fields.view_flags & 0x0300_0000 == 0x0200_0000 {
            fields.private_flags |= 0x0100_0000;
        } else { fields.private_flags &= !0x0100_0000; }
        Ok(())
    }
}

pub(crate) fn drawable_handle(reference: &DrawableReference) -> *const std::ffi::c_void {
    reference.lock().unwrap_or_else(|error| error.into_inner()).as_native_handle()
}

pub(crate) unsafe fn with_drawable<T>(reference: &DrawableReference,
    action: impl FnOnce(&crate::native_graphics_drawable::DrawableBorrow<'_>)
        -> Result<T, CallbackFailure>) -> Result<T, CallbackFailure> {
    let handle = drawable_handle(reference);
    // The Arc reference retains this same unique allocation while its field guard is
    // already gone. Invalidation may synchronously re-enter its getDirtyBounds here.
    let drawable = crate::native_graphics_drawable::borrow_instance(handle);
    action(&drawable)
}

fn add_boolean_flag(array: &ThemedTypedArray, index: usize, fallback: bool, flag: i32,
    values: &mut i32, masks: &mut i32) -> Result<(), CallbackFailure> {
    if array.get_boolean_classified(index, fallback)? { *values |= flag; *masks |= flag; }
    Ok(())
}

pub(super) fn legacy_read_failure(message: String) -> CallbackFailure {
    // Preserve the old reader's owned unknown diagnostic; it is not an Android
    // Throwable classification and is not used to satisfy a catch/continue branch.
    CallbackFailure::new(native_resources_read_abi::ResourceReadError {
        not_found: false, message, original: None })
}
pub(super) fn unpaired(part: &'static str) -> CallbackFailure {
    CallbackFailure::new(UnpairedConstruction(std::borrow::Cow::Borrowed(part)))
}
// Only already-evaluated constructor parameters and the current loop index.
// No attribute/value query, allocation-owner lookup, callback or lock is added.
fn unpaired_attribute(index: usize, class_name: &[u16], def_style_attribute: u32,
    def_style_resource: u32, source_layout_id: u32, gate: &'static str) -> CallbackFailure {
    CallbackFailure::new(UnpairedConstruction(std::borrow::Cow::Owned(format!(
        "selected advanced View attribute original receiver: index={index} class_utf16={class_name:?} def_style_attr=0x{def_style_attribute:08x} def_style_res=0x{def_style_resource:08x} source_layout=0x{source_layout_id:08x} gate={gate}"))))
}
#[derive(Debug)]
struct UnpairedConstruction(std::borrow::Cow<'static, str>);
impl std::fmt::Display for UnpairedConstruction {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "original View construction branch is not paired: {}", self.0)
    }
}
impl std::error::Error for UnpairedConstruction {}
