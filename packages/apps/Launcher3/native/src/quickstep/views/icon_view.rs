// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IconView fields and cold/XML behavior on the same Framework View.
use native_drawable_client::class_abi::DrawableValue;
use native_drawable_client::Drawable;
use native_handler_runtime::CallbackFailure;
use native_view_client::{ConstructorContext, View, ViewCallback, ViewCallbacks, ViewClass, ViewOverrides, ViewResult};
use std::cell::{Cell, RefCell};

pub(super) static CLASS: ViewClass<IconView> = ViewClass::new();

pub struct IconView {
    drawable: RefCell<Option<Drawable>>,
    drawable_size: Cell<[i32; 2]>,
}
impl IconView {
    const NAME_UTF16: [u16; Self::NAME.len()] =
        native_activity_client::image::ascii_class(Self::NAME);

    pub const NAME: &'static str = "com.android.quickstep.views.IconView";
    pub fn construct(
        context: &ConstructorContext,
        attributes: Option<&native_system_resources_client::XmlParserSdkView>,
        
    ) -> Result<ViewResult, CallbackFailure> {
        let fields = Self { drawable: RefCell::new(None), drawable_size: Cell::new([0; 2]) };
        let declaration = CLASS.declare_movable::<IconCallbacks>(fields, Self::NAME)
            .with_overlapping_rendering(false);
        View::new_subclass(context, attributes, &Self::NAME_UTF16, declaration)
    }
    pub unsafe fn set_drawable(
        &self,
        view: &View,
        drawable: Option<&Drawable>,
    ) -> Result<(), CallbackFailure> {
        // Original detaches the old callback BEFORE assigning the new field.
        let old = self.drawable.borrow().clone();
        if let Some(old) = old {
            native_view_client::set_drawable_view_callback(&old, None)?;
        }
        let retired = self.drawable.replace(drawable.cloned());
        drop(retired);
        let drawable = self.drawable.borrow().clone();
        if let Some(drawable) = drawable {
            native_view_client::set_drawable_view_callback(&drawable, Some(view))?;
            let bounds = view.bounds()?;
            unsafe { self.set_drawable_size_internal(
                &drawable,
                bounds[2].wrapping_sub(bounds[0]),
                bounds[3].wrapping_sub(bounds[1]),
            ) }?;
        }
        view.invalidate()
    }
    pub unsafe fn set_drawable_size(
        &self,
        view: &View,
        width: i32,
        height: i32,
    ) -> Result<(), CallbackFailure> {
        self.drawable_size.set([width, height]);
        let drawable = self.drawable.borrow().clone();
        if let Some(drawable) = drawable {
            let bounds = view.bounds()?;
            unsafe { self.set_drawable_size_internal(
                &drawable,
                bounds[2].wrapping_sub(bounds[0]),
                bounds[3].wrapping_sub(bounds[1]),
            ) }?;
        }
        Ok(())
    }
    unsafe fn set_drawable_size_internal(
        &self,
        drawable: &Drawable,
        width: i32,
        height: i32,
    ) -> Result<(), CallbackFailure> {
        // Gravity.apply(CENTER,...), including Java int overflow/truncation.
        let size = self.drawable_size.get();
        let left = width.wrapping_sub(size[0]) / 2;
        let top = height.wrapping_sub(size[1]) / 2;
        drawable.set_bounds([
            left,
            top,
            left.wrapping_add(size[0]),
            top.wrapping_add(size[1]),
        ])
    }
    pub fn drawable(&self) -> Option<Drawable> {
        self.drawable.borrow().clone()
    }
    pub fn drawable_size(&self) -> [i32; 2] {
        self.drawable_size.get()
    }
    unsafe fn size_changed(&self, width: i32, height: i32) -> Result<(), CallbackFailure> {
        // View.onSizeChanged is empty; no additional hop or state is introduced.
        let drawable = self.drawable.borrow().clone();
        if let Some(drawable) = drawable {
            unsafe { self.set_drawable_size_internal(&drawable, width, height) }?;
        }
        Ok(())
    }
    fn verify(&self, view: &View, who: &Drawable) -> Result<bool, CallbackFailure> {
        if view.verify_drawable_super(who)? {
            return Ok(true);
        }
        let drawable = self.drawable.borrow().clone();
        drawable
            .as_ref()
            .map_or(Ok(false), |drawable| drawable.is_same_instance(who))
    }
}
struct IconCallbacks;
impl ViewOverrides<IconView> for IconCallbacks {
    const CALLBACKS: ViewCallbacks<IconView> = ViewCallbacks {
        on_draw: Some(on_draw),
        on_size_changed: Some(on_size_changed),
        verify_drawable: Some(verify_drawable),
        ..ViewCallbacks::INHERITED
    };
}

fn on_draw(
    receiver: ViewCallback<'_, IconView>, canvas: &native_canvas_sdk::Canvas,
) -> Result<(), CallbackFailure> {
    if let Some(drawable) = receiver.fields().drawable() {
        drawable.draw(canvas)?;
    }
    Ok(())
}

fn on_size_changed(
    receiver: ViewCallback<'_, IconView>,
    width: i32,
    height: i32,
    _old_width: i32,
    _old_height: i32,
) -> Result<(), CallbackFailure> {
    unsafe { receiver.fields().size_changed(width, height) }
}

fn verify_drawable(
    receiver: ViewCallback<'_, IconView>,
    drawable: &DrawableValue,
) -> Result<bool, CallbackFailure> {
    let who = Drawable::from_callback(drawable);
    receiver.fields().verify(receiver.view(), &who)
}
