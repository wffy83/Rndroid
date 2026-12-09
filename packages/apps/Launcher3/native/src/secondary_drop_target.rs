// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SecondaryDropTarget cold cache, current-Looper Alarm, and UI setup.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::{
    alarm::Alarm,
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
use std::{
    cell::{Cell, RefCell},
    rc::Weak,
    sync::Arc,
};
pub struct SecondaryDropTarget {
    pub(crate) button: ButtonDropTarget,
    // Native UserHandle identifier -> boolean value; the advanced drag query
    // remains unported. No absent cache value is fabricated as false.
    uninstall_disabled_cache: RefCell<Option<std::collections::HashMap<i32,bool>>>,
    stats: RefCell<Option<Arc<StatsLogManager>>>,
    alarm: RefCell<Option<Alarm>>,
    had_pending_alarm: Cell<bool>,
    current_accessibility_action: Cell<i32>,
}
pub(crate) static CLASS: ViewClass<SecondaryDropTarget> = ViewClass::new();

impl DeclaredClass for SecondaryDropTarget {
    const NAME: &'static str = "com.android.launcher3.SecondaryDropTarget";
    const VIEW_CLASS: &'static ViewClass<Self> = &CLASS;
}
impl SecondaryDropTarget {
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
            uninstall_disabled_cache: RefCell::new(None),
            stats: RefCell::new(None),
            alarm: RefCell::new(None),
            had_pending_alarm: Cell::new(false),
            current_accessibility_action: Cell::new(0),
        };
        let declaration = CLASS.declare::<Self>(fields, Self::NAME);
        let result = native_text_view_client::TextView::new_styled_subclass(
            context, attrs, style, &Self::NAME.to_utf16_vec(), declaration,
        )?;
        let declared = CLASS.borrow(&result)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        let fields = declared.fields();
        fields.button.initialize(context, &result, &activity)?;
        // These are subclass initializers, after the complete Button super.
        *fields.uninstall_disabled_cache.borrow_mut() =
            Some(std::collections::HashMap::with_capacity(1));
        fields.current_accessibility_action.set(-1);
        *fields.alarm.borrow_mut() = Some(Alarm::new()?);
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
        unsafe { self.setup_ui(view, crate::r::ACTION_UNINSTALL as i32) }
    }
    unsafe fn setup_ui(&self, view: &View, action: i32) -> Result<(), CallbackFailure> {
        if action == self.current_accessibility_action.get() {
            return Ok(());
        }
        self.current_accessibility_action.set(action);
        if action == crate::r::ACTION_UNINSTALL as i32 {
            unsafe { self.button
                .set_drawable(view, crate::r::IC_UNINSTALL_NO_SHADOW) }?;
            self.button.update_text_resource(view, crate::r::UNINSTALL_DROP_TARGET_LABEL)?;
        } else {
            return Err(crate::boundary(
                "SecondaryDropTarget advanced drag action is outside cold Home",
            ));
        }
        Ok(())
    }
    fn attached(&self, view: &View) -> Result<(), CallbackFailure> {
        native_text_view_client::TextView::on_attached_to_window(view)?;
        if self.had_pending_alarm.get() {
            return Err(crate::boundary(
                "SecondaryDropTarget active cache alarm is outside cold Home",
            ));
        }
        Ok(())
    }
    fn detached(&self, view: &View) -> Result<(), CallbackFailure> {
        view.on_detached_from_window_super()?;
        let alarm = self.alarm.borrow();
        let alarm = alarm
            .as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if alarm.alarm_pending() {
            alarm.cancel_alarm();
            alarm.clear_on_alarm_listener();
            self.had_pending_alarm.set(true);
        }
        Ok(())
    }
}
impl ViewOverrides<SecondaryDropTarget> for SecondaryDropTarget {
    const CALLBACKS: ViewCallbacks<Self> = ViewCallbacks {
        on_finish_inflate: Some(|entry| unsafe { entry.fields().finish(entry.view()) }),
        on_size_changed: Some(|entry, w, h, oldw, oldh|
            unsafe { entry.fields().button.on_size_changed(entry.view(), w, h, oldw, oldh) }),
        on_attached_to_window: Some(|entry| entry.fields().attached(entry.view())),
        on_detached_from_window: Some(|entry| entry.fields().detached(entry.view())),
        ..ViewCallbacks::INHERITED
    };
}
