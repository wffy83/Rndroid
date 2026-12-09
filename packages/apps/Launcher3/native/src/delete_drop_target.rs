// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DeleteDropTarget's cold TextView subclass and distinct Stats manager.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::{
    button_drop_target::ButtonDropTarget,
    launcher::Launcher,
    logging::stats_log_manager::StatsLogManager,
    views::declared_view::DeclaredClass,
};
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::XmlParserSdkView;
use native_view_client::{
    ConstructorContext, View, ViewCallbacks, ViewClass, ViewOverrides, ViewResult,
};
use std::{cell::RefCell, rc::Weak, sync::Arc};
pub struct DeleteDropTarget {
    pub(crate) button: ButtonDropTarget,
    stats: RefCell<Option<Arc<StatsLogManager>>>,
    launcher_event: RefCell<Option<i32>>,
}
pub(crate) static CLASS: ViewClass<DeleteDropTarget> = ViewClass::new();

impl DeclaredClass for DeleteDropTarget {
    const NAME: &'static str = "com.android.launcher3.DeleteDropTarget";
    const VIEW_CLASS: &'static ViewClass<Self> = &CLASS;
}
impl DeleteDropTarget {
    pub unsafe fn construct(
        context: &ConstructorContext,
        attrs: Option<&XmlParserSdkView>,
        style: i32,
        activity: Weak<Launcher>,
        
    ) -> Result<ViewResult, CallbackFailure> {
        crate::image::class_fields()?
            .button_drop_target_fields
            .initialize();
        let fields = Self {
            button: ButtonDropTarget::uninitialized(),
            stats: RefCell::new(None),
            launcher_event: RefCell::new(None),
        };
        let declaration = CLASS.declare::<Self>(fields, Self::NAME);
        let result = native_text_view_client::TextView::new_styled_subclass(
            context, attrs, style, &Self::NAME.to_utf16_vec(), declaration,
        )?;
        let declared = CLASS.borrow(&result)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        let fields = declared.fields();
        fields.button.initialize(context, &result, &activity)?;
        let launcher = fields.button.activity()?;
        let stats = StatsLogManager::new_instance(context, launcher.application_context())?;
        // The same incoming Context was resolved by ButtonDropTarget above.
        // Its single Activity declaration also covers this manager's inward
        // ActivityContext. The manager itself stays owned by the original field.
        let old = fields.stats.replace(Some(stats));
        drop(old);
        Ok(result)
    }
    unsafe fn finish(&self, view: &View) -> Result<(), CallbackFailure> {
        self.button.finish_inflate(view)?;
        unsafe { self.button
            .set_drawable(view, crate::r::IC_REMOVE_NO_SHADOW) }
    }
}
impl ViewOverrides<DeleteDropTarget> for DeleteDropTarget {
    const CALLBACKS: ViewCallbacks<Self> = ViewCallbacks {
        on_finish_inflate: Some(|entry| unsafe { entry.fields().finish(entry.view()) }),
        on_size_changed: Some(|entry, w, h, oldw, oldh|
            unsafe { entry.fields().button.on_size_changed(entry.view(), w, h, oldw, oldh) }),
        ..ViewCallbacks::INHERITED
    };
}
