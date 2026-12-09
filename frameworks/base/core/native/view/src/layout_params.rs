// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Original ViewGroup.LayoutParams and MarginLayoutParams value objects.
//! A View retains the same mutable parameter allocation; XML construction does
//! not snapshot it, normalize sizes, or move the parameters into a parent cache.
use super::ViewContext;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::{styleables as r, XmlResourceParser};
use native_utf16::ascii_utf16;
use std::sync::{Arc, Mutex};

const WRONG_LINEAR_LAYOUT_TYPE: [u16; 81] =
    ascii_utf16(b"ViewGroup.LayoutParams cannot be cast to android.widget.LinearLayout$LayoutParams");

/// Original same-platform virtual LayoutParams projection. These methods expose
/// actual class membership and its same inherited allocation, not a DTO copy.
pub trait LayoutParamsObject: Send + Sync {
    /// Limited original APP declaring facet over this SAME inherited object.
    fn declaring_class(&self) -> Option<Arc<crate::native_view::layout_params_sdk::DeclaringClass>> { None }
    /// Actual original receiver-class metadata, used only in a cast failure.
    /// This is not reflective Class identity or a Java inheritance protocol.
    fn class_name(&self) -> &'static str;
    /// Same original width/height object.
    fn base(&self) -> &LayoutParams;
    /// Original instanceof FrameLayout.LayoutParams.
    fn is_frame_layout(&self) -> bool;
    /// Original instanceof LinearLayout.LayoutParams.
    fn is_linear_layout(&self) -> bool;
    /// Same MarginLayoutParams superclass, absent for plain LayoutParams.
    fn margin_fields(&self) -> Option<&MarginLayoutParams>;
    /// Original FrameLayout class field, absent for other parameter classes.
    fn frame_gravity(&self) -> Option<i32>;
    /// Borrows the same RelativeLayout.LayoutParams facet when actually present;
    /// other parameter classes retain the original absent projection.
    fn relative_layout(&self) -> Option<&dyn crate::native_view::RelativeLayoutParams> { None }
    /// Same original AbsListView.LayoutParams fields, present only on that class.
    #[cfg(native_framework_libcore)]
    fn list_layout(&self) -> Option<&crate::native_adapter::list_layout_params::ListLayoutParams> { None }
    /// Original ActionMenuView cell fields on the same derived LayoutParams.
    #[cfg(native_framework_libcore)]
    #[allow(private_interfaces, reason = "ActionMenuView layout is internal to Framework")]
    fn action_menu_layout(&self) -> Option<&crate::native_toolbar::action_menu::ActionMenuLayoutParams> { None }
    /// The original Toolbar.LayoutParams fields on the same child parameter object.
    #[cfg(native_framework_libcore)]
    fn toolbar_layout(&self) -> Option<&crate::native_toolbar::ToolbarLayoutParams> { None }
    /// The same inherited margins on ActionBarOverlayLayout.LayoutParams.
    fn action_bar_overlay_layout(&self) -> Option<&MarginLayoutParams> { None }
    /// Actual IconMenuView.MarginLayoutParams subclass and its measured cells.
    #[allow(private_interfaces, reason = "IconMenuView layout stays in Framework")]
    fn icon_menu_layout(&self) -> Option<&crate::native_menu::icon_view::IconMenuLayoutParams> { None }
    /// Writes that same original FrameLayout public field, preserving subclass
    /// storage. Non-Frame parameter classes cannot acquire this projection.
    fn set_frame_gravity(&self,_gravity:i32)->Result<(),CallbackFailure>{
        Err(crate::native_view::construction::unpaired("FrameLayout.LayoutParams gravity writer requires the original superclass"))
    }
    /// Original LinearLayout weight/gravity, absent for other parameter classes.
    fn linear_values(&self) -> Option<(f32, i32)>;
    /// Original public weight field; its actual LinearLayout owner overrides.
    fn set_linear_weight(&self,_value:f32)->Result<(),CallbackFailure>{
        Err(native_throwable_sdk::class_cast_message(Some(&WRONG_LINEAR_LAYOUT_TYPE)))
    }
    /// Original public gravity field, writing only the LinearLayout projection.
    fn set_linear_layout_gravity(&self, _value: i32) -> Result<(), CallbackFailure> {
        Err(native_throwable_sdk::class_cast_message(Some(&WRONG_LINEAR_LAYOUT_TYPE)))
    }
    /// Original virtual resolveLayoutDirection, on the same parameter object.
    fn resolve_layout_direction(&self, direction: i32);
}

struct Size { width: i32, height: i32 }

/// Original width/height fields. LayoutAnimationParameters remains genuinely
/// null for these constructors; no animation object is synthesized.
pub struct LayoutParams { size: Mutex<Size> }
impl LayoutParams {
    /// Original integer constructor, with no validation or normalization.
    pub fn new(width: i32, height: i32) -> Self {
        Self { size: Mutex::new(Size { width, height }) }
    }
    /// Original copy constructor copies only width and height.
    pub fn copy_of(source: &Self) -> Self {
        let (width, height) = source.size();
        Self::new(width, height)
    }
    /// Short read of the same mutable public fields.
    pub fn size(&self) -> (i32, i32) {
        let size = self.size.lock().unwrap_or_else(|error| error.into_inner());
        (size.width, size.height)
    }
    /// Original public height write, used by LinearLayout's temporary measure
    /// override. It is restored only after the original measure returns normally.
    pub fn set_height(&self, height: i32) {
        self.size.lock().unwrap_or_else(|error| error.into_inner()).height = height;
    }
    /// Original public width write, including LinearLayout's normal-only
    /// restoration after a temporary child measurement override.
    pub fn set_width(&self, width: i32) {
        self.size.lock().unwrap_or_else(|error| error.into_inner()).width = width;
    }
    /// Original setBaseAttributes writes width before evaluating height.
    fn set_base_attributes(&self, attributes: &native_system_resources_client::ThemedTypedArray,
        width: usize, height: usize) -> Result<(), CallbackFailure> {
        const WIDTH_NAME: [u16; 12] = ascii_utf16(b"layout_width");
        const HEIGHT_NAME: [u16; 13] = ascii_utf16(b"layout_height");
        let value = attributes.get_layout_dimension(width, Some(&WIDTH_NAME))?;
        self.size.lock().unwrap_or_else(|error| error.into_inner()).width = value;
        let value = attributes.get_layout_dimension(height, Some(&HEIGHT_NAME))?;
        self.size.lock().unwrap_or_else(|error| error.into_inner()).height = value;
        Ok(())
    }
    /// Original XML constructor; failed reads do not execute the later recycle.
    /// # Safety
    /// Context and the same live XML cursor remain on their original caller.
    pub unsafe fn new_xml(context: &dyn ViewContext, parser: &mut XmlResourceParser)
        -> Result<Arc<Self>, CallbackFailure> {
        Ok(Arc::new(Self::read_xml(context, parser)?))
    }

    /// Same superclass fields for a derived allocation's XML constructor.
    /// The actual Context and XML remain valid on the original owner.
    pub(crate) unsafe fn read_xml(context: &dyn ViewContext, parser: &mut XmlResourceParser)
        -> Result<Self, CallbackFailure> {
        let layout = Self::new(0, 0);
        let theme = context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut attributes = theme.obtain_styled_attributes_xml_classified(parser, &r::VIEWGROUP_LAYOUT, 0, 0)?;
        layout.set_base_attributes(&attributes, r::VIEWGROUP_LAYOUT_LAYOUT_WIDTH,
            r::VIEWGROUP_LAYOUT_LAYOUT_HEIGHT)?;
        attributes.recycle_classified()?;
        Ok(layout)
    }
}
impl LayoutParamsObject for LayoutParams {
    fn class_name(&self) -> &'static str { "android.view.ViewGroup$LayoutParams" }
    fn base(&self) -> &LayoutParams { self }
    fn is_frame_layout(&self) -> bool { false }
    fn is_linear_layout(&self) -> bool { false }
    fn margin_fields(&self) -> Option<&MarginLayoutParams> { None }
    fn frame_gravity(&self) -> Option<i32> { None }
    fn linear_values(&self) -> Option<(f32, i32)> { None }
    fn resolve_layout_direction(&self, _direction: i32) {
        // Original LayoutParams.resolveLayoutDirection has an empty body.
    }
}

#[derive(Clone)]
struct Margins { left: i32, top: i32, right: i32, bottom: i32,
    start: i32, end: i32, flags: u8 }

/// Original margin object, retaining the same inherited width/height fields.
pub struct MarginLayoutParams { base: LayoutParams, margins: Mutex<Margins> }
impl MarginLayoutParams {
    /// Reads the original layout-direction bits of this same mMarginFlags;
    /// this getter neither resolves relative margins nor changes their flags.
    pub fn layout_direction(&self) -> i32 {
        i32::from(self.margins.lock().unwrap_or_else(std::sync::PoisonError::into_inner).flags & 0x03)
    }
    /// Original integer constructor and undefined-left/right flags.
    pub fn new(width: i32, height: i32) -> Self {
        Self { base: LayoutParams::new(width, height), margins: Mutex::new(Margins {
            left: 0, top: 0, right: 0, bottom: 0, start: i32::MIN, end: i32::MIN,
            flags: 0x04 | 0x08 }) }
    }
    /// Original copy of a plain LayoutParams; margins do not come from another object.
    pub fn from_base(source: &LayoutParams) -> Self {
        let (width, height) = source.size();
        Self::new(width, height)
    }
    /// Original MarginLayoutParams copy constructor.
    pub fn copy_of(source: &Self) -> Self {
        Self { base: LayoutParams::copy_of(&source.base), margins: Mutex::new(
            source.margins.lock().unwrap_or_else(|error| error.into_inner()).clone()) }
    }
    /// The same inherited fields, not a copied LayoutParams.
    pub fn base(&self) -> &LayoutParams { &self.base }
    /// Current resolved left/top/right/bottom public fields.
    pub fn margins(&self) -> [i32; 4] {
        let fields = self.margins.lock().unwrap_or_else(|error| error.into_inner());
        [fields.left, fields.top, fields.right, fields.bottom]
    }
    /// Original public field writes (not setMargins: do not change relative flags).
    pub fn set_absolute_margin_fields(&self, edges: [i32; 4]) {
        let mut fields = self.margins.lock().unwrap_or_else(|error| error.into_inner());
        fields.left = edges[0]; fields.top = edges[1];
        fields.right = edges[2]; fields.bottom = edges[3];
    }
    /// A direct public topMargin field store: no flags or layout side effect.
    pub fn set_top_margin_field(&self,top:i32){
        self.margins.lock().unwrap_or_else(std::sync::PoisonError::into_inner).top=top;
    }
    /// Original XML suffix, including its two distinct ApplicationInfo reads.
    /// # Safety
    /// Context getters and the XML cursor execute on their original caller.
    pub unsafe fn new_xml(context: &dyn ViewContext, parser: &mut XmlResourceParser)
        -> Result<Self, CallbackFailure> {
        unsafe { Self::from_attributes(context, Some(parser)) }
    }

    pub(crate) unsafe fn from_attributes(context: &dyn ViewContext, parser: Option<&mut XmlResourceParser>)
        -> Result<Self, CallbackFailure> {
        let layout = Self { base: LayoutParams::new(0, 0), margins: Mutex::new(Margins {
            left: 0, top: 0, right: 0, bottom: 0, start: i32::MIN, end: i32::MIN, flags: 0 }) };
        let theme = context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut attributes = match parser {
            Some(parser) => theme.obtain_styled_attributes_xml_classified(parser, &r::VIEWGROUP_MARGINLAYOUT, 0, 0),
            None => theme.obtain_styled_attributes_null_classified(&r::VIEWGROUP_MARGINLAYOUT, 0, 0),
        }?;
        layout.base.set_base_attributes(&attributes, r::VIEWGROUP_MARGINLAYOUT_LAYOUT_WIDTH,
            r::VIEWGROUP_MARGINLAYOUT_LAYOUT_HEIGHT)?;
        let margin = attributes.get_dimension_pixel_size(r::VIEWGROUP_MARGINLAYOUT_LAYOUT_MARGIN, -1)?;
        if margin >= 0 {
            let mut fields = layout.margins.lock().unwrap_or_else(|error| error.into_inner());
            fields.left = margin; fields.top = margin; fields.right = margin; fields.bottom = margin;
        } else {
            let horizontal = attributes.get_dimension_pixel_size(
                r::VIEWGROUP_MARGINLAYOUT_LAYOUT_MARGINHORIZONTAL, -1)?;
            let vertical = attributes.get_dimension_pixel_size(
                r::VIEWGROUP_MARGINLAYOUT_LAYOUT_MARGINVERTICAL, -1)?;
            if horizontal >= 0 {
                let mut fields = layout.margins.lock().unwrap_or_else(|error| error.into_inner());
                fields.left = horizontal; fields.right = horizontal;
            } else {
                let left = attributes.get_dimension_pixel_size(
                    r::VIEWGROUP_MARGINLAYOUT_LAYOUT_MARGINLEFT, i32::MIN)?;
                {
                    let mut fields = layout.margins.lock().unwrap_or_else(|error| error.into_inner());
                    fields.left = left;
                    if left == i32::MIN { fields.flags |= 0x04; fields.left = 0; }
                }
                let right = attributes.get_dimension_pixel_size(
                    r::VIEWGROUP_MARGINLAYOUT_LAYOUT_MARGINRIGHT, i32::MIN)?;
                let mut fields = layout.margins.lock().unwrap_or_else(|error| error.into_inner());
                fields.right = right;
                if right == i32::MIN { fields.flags |= 0x08; fields.right = 0; }
            }
            let start = attributes.get_dimension_pixel_size(
                r::VIEWGROUP_MARGINLAYOUT_LAYOUT_MARGINSTART, i32::MIN)?;
            layout.margins.lock().unwrap_or_else(|error| error.into_inner()).start = start;
            let end = attributes.get_dimension_pixel_size(
                r::VIEWGROUP_MARGINLAYOUT_LAYOUT_MARGINEND, i32::MIN)?;
            layout.margins.lock().unwrap_or_else(|error| error.into_inner()).end = end;
            if vertical >= 0 {
                let mut fields = layout.margins.lock().unwrap_or_else(|error| error.into_inner());
                fields.top = vertical; fields.bottom = vertical;
            } else {
                let top = attributes.get_dimension_pixel_size(
                    r::VIEWGROUP_MARGINLAYOUT_LAYOUT_MARGINTOP, 0)?;
                layout.margins.lock().unwrap_or_else(|error| error.into_inner()).top = top;
                let bottom = attributes.get_dimension_pixel_size(
                    r::VIEWGROUP_MARGINLAYOUT_LAYOUT_MARGINBOTTOM, 0)?;
                layout.margins.lock().unwrap_or_else(|error| error.into_inner()).bottom = bottom;
            }
            if start != i32::MIN || end != i32::MIN {
                layout.margins.lock().unwrap_or_else(|error| error.into_inner()).flags |= 0x20;
            }
        }
        let rtl_support = context.application_flags()? & 0x0040_0000 != 0;
        let target_sdk = context.application_target_sdk()?;
        if target_sdk < 17 || !rtl_support {
            layout.margins.lock().unwrap_or_else(|error| error.into_inner()).flags |= 0x10;
        }
        attributes.recycle_classified()?;
        Ok(layout)
    }
    /// Original setLayoutDirection followed by the relative-margin resolve guard.
    pub fn resolve_layout_direction(&self, direction: i32) {
        let mut fields = self.margins.lock().unwrap_or_else(|error| error.into_inner());
        let relative = fields.start != i32::MIN || fields.end != i32::MIN;
        if (direction == 0 || direction == 1) && direction != i32::from(fields.flags & 0x03) {
            fields.flags = (fields.flags & !0x03) | direction as u8;
            if relative { fields.flags |= 0x20; } else { fields.flags &= !0x20; }
        }
        if !relative || fields.flags & 0x20 == 0 { return; }
        if fields.flags & 0x10 != 0 {
            if fields.flags & 0x04 != 0 && fields.start > i32::MIN { fields.left = fields.start; }
            if fields.flags & 0x08 != 0 && fields.end > i32::MIN { fields.right = fields.end; }
        } else if fields.flags & 0x03 == 1 {
            fields.left = if fields.end > i32::MIN { fields.end } else { 0 };
            fields.right = if fields.start > i32::MIN { fields.start } else { 0 };
        } else {
            fields.left = if fields.start > i32::MIN { fields.start } else { 0 };
            fields.right = if fields.end > i32::MIN { fields.end } else { 0 };
        }
        fields.flags &= !0x20;
    }
}
impl LayoutParamsObject for MarginLayoutParams {
    fn class_name(&self) -> &'static str { "android.view.ViewGroup$MarginLayoutParams" }
    fn base(&self) -> &LayoutParams { &self.base }
    fn is_frame_layout(&self) -> bool { false }
    fn is_linear_layout(&self) -> bool { false }
    fn margin_fields(&self) -> Option<&MarginLayoutParams> { Some(self) }
    fn frame_gravity(&self) -> Option<i32> { None }
    fn linear_values(&self) -> Option<(f32, i32)> { None }
    fn resolve_layout_direction(&self, direction: i32) { self.resolve_layout_direction(direction); }
}
